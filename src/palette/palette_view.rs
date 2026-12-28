//! The view that draws the palette over its window.
//!
//! It draws the search field, the rows with their headings, the note and the
//! footer. It handles the keys and clicks that select and pick a row, and
//! reports the command to run as a [`PaletteEvent`]. It also implements
//! [`Lookup`] for the app.

use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, HighlightStyle, Hsla, KeyBinding, ScrollStrategy, SharedString, Stateful,
    StyledText, Subscription, UniformListScrollHandle, Window, actions, div, uniform_list, white,
};
use serde_json::{Map, Value};

use super::asking::{self, Ask, Choice, Question};
use super::commands::{Entry, State};
use super::invocation;
use super::lookup::Lookup;
use super::palette::{Line, Listing, Palette, Pick};
use super::places::{self, Place};
use crate::api::commands::settings::protocols;
use crate::api::{self, Invocation, Spec, Target};
use crate::cast::Protocol;
use crate::hooks::Unhooked;
use crate::hotkeys;
use crate::recents;
use crate::settings::Settings;
use crate::settings::fields;
use ui::components::{Button, ComponentSize, Icon, Panel, Sheet, Sizable};
use ui::fonts::installed_fonts;
use ui::text_input::{Edited, TextInput};
use ui::theme::controls;
use ui::theme::menu;
use ui::theme::palette::{
    FIELD_HEIGHT, FIELD_RADIUS, INSET, KEYCAP_RADIUS, MARGIN, RADIUS, ROW_HEIGHT, ROWS,
    WIDTH as PALETTE_WIDTH,
};
use ui::theme::radius;
use ui::theme::text::TextStyle;
use ui::theme::{Theme, sheet};

actions!(
    palette,
    [
        SelectPrevious,
        SelectNext,
        Confirm,
        Cancel,
        SecondaryConfirm
    ]
);

const CONTEXT: &str = "CommandPalette";

/// Its key context while it waits for keys to add to a command's: keys
/// that work anywhere or in a player then stay out of the way.
const RECORDING: &str = "CommandPalette Recording";

/// Binds the keys that work inside the palette: the arrow keys, Return, Escape
/// and ⌘Return.
pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("enter", Confirm, context),
        KeyBinding::new("escape", Cancel, context),
        KeyBinding::new("secondary-enter", SecondaryConfirm, context),
    ]);
}

/// The palette reads the app through the API, as the command line does,
/// and from Settings.
impl Lookup for App {
    fn query(&mut self, command: &str, target: &Target) -> Value {
        api::run(invocation(command, Value::Null, target.clone()), self).unwrap_or_default()
    }

    fn state(&mut self, command: &str, target: &Target) -> Value {
        api::state(command, target, self).unwrap_or_default()
    }

    fn can_run(&mut self, command: &str, target: &Target) -> bool {
        api::can_run(command, target, self)
    }

    fn keys(&self, command: &str) -> Vec<String> {
        hotkeys::keys(command, self)
    }

    fn folder_files(&self, window: &Target) -> (Vec<PathBuf>, Option<PathBuf>) {
        api::read_block(window, self, |block, _| {
            (
                block.folder_files().map(<[_]>::to_vec).unwrap_or_default(),
                block.file().map(Path::to_owned),
            )
        })
        .unwrap_or_default()
    }

    fn recent_files(&mut self) -> Vec<String> {
        recents::FILES.list(self)
    }

    fn protocols(&self) -> Vec<Protocol> {
        protocols(self)
    }

    fn setting(&self, key: &str) -> Value {
        fields::get(self.global::<Settings>(), key)
    }

    fn fonts(&self) -> Vec<String> {
        installed_fonts(self)
            .into_iter()
            .map(String::from)
            .collect()
    }
}

/// An event of the palette for its window.
#[derive(Clone, Debug)]
pub enum PaletteEvent {
    /// The user picked something, and the window must run this invocation.
    Run(Invocation),
    Dismiss,
}

/// What a row shows: a check, its name, and what goes after it.
pub(super) struct RowParts {
    pub id: SharedString,
    pub check: bool,
    pub label: SharedString,
    /// What it's in, said after its name while there are no headings.
    pub group: Option<&'static str>,
    pub details: Div,
}

/// The view of an open palette.
pub struct PaletteView {
    pub(super) palette: Palette,
    pub(super) input: Entity<TextInput>,
    /// Its own, which has the focus while keys are changing, so they
    /// aren't typed.
    pub(super) focus_handle: FocusHandle,
    /// Waiting to know what to ask next, which is read once the event
    /// that picked a command is handled.
    waiting: bool,
    pub(super) scroll: UniformListScrollHandle,
    sheet: Sheet,
    /// What a test counts of it: nothing outside tests.
    pub(crate) hooks: Hooked,
    _input_changed: Subscription,
}

impl EventEmitter<PaletteEvent> for PaletteView {}

impl PaletteView {
    /// Opens a palette with the content `listing`, whose commands act on
    /// `window_target`.
    ///
    /// `before` is the sheet of a palette that this one replaces. The new
    /// sheet continues its animation. The search field gets the focus.
    pub fn new(
        window_target: Target,
        listing: Listing,
        before: Option<Sheet>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = match listing {
            Listing::Commands { .. } => "Search commands",
            Listing::Places(_) => "Go to a window, block or file",
        };
        let input = cx.new(|cx| TextInput::new(placeholder, cx).bare());
        window.focus(&input.focus_handle(cx));
        let input_changed = cx.subscribe(&input, |this, _, _: &Edited, cx| this.filter(cx));
        Self {
            palette: Palette::new(window_target, listing),
            input,
            focus_handle: cx.focus_handle(),
            waiting: false,
            scroll: UniformListScrollHandle::new(),
            sheet: Sheet::open(before, cx),
            hooks: Hooked::default(),
            _input_changed: input_changed,
        }
    }

    /// Returns the state of the sheet: whether it is open, and how far its
    /// animation is.
    pub fn sheet(&self) -> Sheet {
        self.sheet
    }

    /// Something to run was picked, or it's dismissed, as `event` says: say
    /// so, and fade out.
    fn done(&mut self, event: PaletteEvent, cx: &mut Context<Self>) {
        if self.sheet.close(cx) {
            cx.emit(event);
            cx.notify();
        }
    }

    /// Gives the focus to the search field, or to the palette itself while the
    /// keys of a command are being changed.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.changing.is_some() {
            window.focus(&self.focus_handle);
        } else {
            window.focus(&self.input.focus_handle(cx));
        }
    }

    /// Returns `true` if the palette lists commands, and `false` if it lists
    /// places.
    pub fn lists_commands(&self) -> bool {
        self.palette.lists_commands()
    }

    /// Bring `line` into view, as `strategy` says, and draw again.
    pub(super) fn show_line(&self, line: usize, strategy: ScrollStrategy, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item(line, strategy);
        cx.notify();
    }

    /// Forget the files played lately, as File → Open Recent → Clear
    /// Recent Files does, and list the rest.
    fn clear_recent(&mut self, cx: &mut Context<Self>) {
        api::dispatch(Invocation::new("app.clear_recent_files"), cx);
        let query = self.input.read(cx).text().to_owned();
        let line = self.palette.forget_recent(&query);
        self.show_line(line, ScrollStrategy::Top, cx);
    }

    /// List what's typed finds, the best picked.
    fn filter(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).text().to_owned();
        let line = self.palette.filter(&query);
        self.show_line(line, ScrollStrategy::Center, cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.palette.select_previous();
        self.show_line(line, ScrollStrategy::Top, cx);
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.palette.select_next();
        // With the line before it, which is the heading of a group's first.
        (self.scroll).scroll_to_item_with_offset(line, ScrollStrategy::Top, 1);
        cx.notify();
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        self.pick(cx);
    }

    /// Take the row picked, or what's typed: run the command, or ask for
    /// what it takes next, or go to the place; remove the key, while keys
    /// are changing.
    fn pick(&mut self, cx: &mut Context<Self>) {
        if self.waiting || !self.sheet.is_up() {
            return;
        }
        let typed = self.input.read(cx).text().to_owned();
        let picked = self.palette.pick(&typed);
        self.picked(picked, cx);
    }

    /// As `pick`, but ⌘'s: a file picked is added to this window
    /// (`Palette::pick_added`).
    fn pick_added(&mut self, cx: &mut Context<Self>) {
        if self.waiting || !self.sheet.is_up() {
            return;
        }
        let typed = self.input.read(cx).text().to_owned();
        let picked = self.palette.pick_added(&typed);
        self.picked(picked, cx);
    }

    /// Do what was picked.
    fn picked(&mut self, picked: Pick, cx: &mut Context<Self>) {
        match picked {
            Pick::Nothing => cx.notify(),
            Pick::Go(invocation) => self.done(PaletteEvent::Run(invocation), cx),
            Pick::GoOn { spec, args, asked } => self.go_on(spec, args, asked, cx),
            Pick::Remove(key) => self.remove_key(&key, cx),
        }
    }

    /// Run `spec` with `args`, if there's nothing more to ask for; else
    /// ask for what's next, once the event is handled, when what it's
    /// asked from can be read.
    fn go_on(
        &mut self,
        spec: &'static Spec,
        args: Map<String, Value>,
        asked: Vec<&'static str>,
        cx: &mut Context<Self>,
    ) {
        if asking::all_asked(spec, &args, &asked) {
            self.run(spec, args, cx);
            return;
        }
        self.waiting = true;
        let window = self.palette.window().clone();
        let palette = cx.entity().downgrade();
        cx.defer(move |cx| {
            let question = asking::next(spec, &asked, &args, &window, cx);
            palette
                .update(cx, |palette, cx| {
                    palette.waiting = false;
                    match question {
                        Some(question) => palette.ask(spec, args, asked, question, cx),
                        None => palette.run(spec, args, cx),
                    }
                })
                .ok();
        });
    }

    /// Ask `question` before running `spec`.
    fn ask(
        &mut self,
        spec: &'static Spec,
        args: Map<String, Value>,
        asked: Vec<&'static str>,
        question: Question,
        cx: &mut Context<Self>,
    ) {
        let prompt = question.prompt.clone();
        self.palette.ask(spec, args, asked, question);
        self.input.update(cx, |input, cx| {
            input.set_placeholder(prompt, cx);
            input.set_text("", cx);
        });
        // Setting the text tells `filter`, but only once this update ends.
        self.filter(cx);
    }

    /// Run `spec` with `args` on the palette's window, noting it among
    /// those run lately.
    fn run(&mut self, spec: &'static Spec, args: Map<String, Value>, cx: &mut Context<Self>) {
        recents::COMMANDS.note(spec.id, cx);
        let invocation = self.palette.invocation(spec, args);
        self.done(PaletteEvent::Run(invocation), cx);
    }

    /// Back to the commands, while keys are changing; else close.
    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.changing.is_some() {
            self.stop_changing(window, cx);
        } else {
            self.done(PaletteEvent::Dismiss, cx);
        }
    }

    /// Change the keys of the command picked; while they are changing,
    /// ⌘Return is a key like any other, to add.
    /// ⌘Return: change the shortcut of the command picked, or add the
    /// file picked to this window.
    fn secondary_confirm(
        &mut self,
        _: &SecondaryConfirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette.changing.is_some() {
            cx.propagate();
        } else if let Some(spec) = self
            .palette
            .selected_spec()
            .filter(|spec| spec.takes_keys())
        {
            self.start_changing(spec, window, cx);
        } else if self.palette.selected_has_add_command() {
            self.pick_added(cx);
        }
    }

    /// What a command's row shows.
    fn command_row(entry: &Entry, muted: Hsla) -> RowParts {
        let spec = entry.spec;
        let state = match &entry.state {
            State::Is(value) => Some(value.clone()),
            State::On | State::Nothing => None,
        };
        let keys = (!entry.keys.is_empty()).then(|| entry.keys.join("  "));
        let details = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .text_color(muted)
            .when_some(state, |this, state| this.child(state))
            .when_some(keys, |this, keys| this.child(keys));
        RowParts {
            id: format!("palette-row-{}", spec.id).into(),
            check: entry.state == State::On,
            label: spec.title.into(),
            group: Some(entry.group),
            details,
        }
    }

    /// What a choice's row shows.
    fn choice_row(choice: &Choice, muted: Hsla) -> RowParts {
        RowParts {
            id: format!("palette-choice-{}", choice.label).into(),
            check: choice.current,
            label: choice.label.clone().into(),
            group: None,
            details: div()
                .flex_none()
                .text_color(muted)
                .when_some(choice.detail.clone(), |this, detail| this.child(detail)),
        }
    }

    /// What a place's row shows: what it is, and where.
    fn place_row(place: &Place, muted: Hsla) -> RowParts {
        RowParts {
            id: format!("palette-place-{}", place.label).into(),
            check: place.current,
            label: place.label.clone().into(),
            group: Some(place.kind.name()),
            details: div()
                .flex_none()
                .text_color(muted)
                .when_some(place.detail.clone(), |this, detail| {
                    this.child(div().max_w(PALETTE_WIDTH / 3.).truncate().child(detail))
                }),
        }
    }

    /// The field, filled, with the magnifier and, while a command asks
    /// for what it takes or its keys change, the command, before what's
    /// typed, or what to press.
    fn header(&self, theme: &Theme) -> Div {
        let changing = self.palette.changing.as_ref();
        let command = match (&self.palette.asking, changing) {
            (Some(asking), _) => Some(asking.spec.title),
            (None, Some(changing)) => Some(changing.spec.title),
            (None, None) => None,
        };
        let field = div()
            .debug_selector(|| "palette-field".into())
            .flex()
            .items_center()
            .gap_2()
            .h(FIELD_HEIGHT)
            .px_3()
            .superellipse(FIELD_RADIUS)
            .bg(theme.field)
            .child(
                div()
                    .debug_selector(|| "palette-search-icon".into())
                    .flex_none()
                    .child(
                        Icon::new("search")
                            .size(controls::ICON[1])
                            .color(theme.text_muted),
                    ),
            )
            .when_some(command, |this, command| {
                this.child(
                    div()
                        .debug_selector(|| "palette-asking".into())
                        .flex_none()
                        .px_2()
                        .py_0p5()
                        .superellipse(radius::ROW)
                        .bg(theme.active)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .child(command),
                )
            })
            .map(|this| match changing {
                Some(changing) => this.child(
                    div()
                        .debug_selector(|| "palette-press".into())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.text_muted)
                        .child(format!("Press a shortcut for {}", changing.spec.title)),
                ),
                None => this.child(div().flex_1().min_w_0().h_full().child(self.input.clone())),
            });
        div()
            .p(INSET)
            .border_b_1()
            .border_color(theme.border)
            .child(field)
    }

    /// What Return does and, for a command that takes keys or a file,
    /// ⌘Return, or while its keys change, Escape; each with its keys in a
    /// keycap, and each to be clicked as well.
    fn footer(&self, theme: &Theme, typing: bool, cx: &mut Context<Self>) -> Div {
        let changing = self.palette.changing.is_some();
        let returns = match (&self.palette.asking, &self.palette.listing) {
            _ if changing => "Remove",
            (Some(asking), _) => match asking.question.ask {
                Ask::Choose(_) => "Pick",
                Ask::Type(_) => "OK",
            },
            (None, Listing::Commands { .. }) => "Run",
            (None, Listing::Places(_)) => "Go",
        };
        let changes = self.palette.selected_spec().is_some_and(Spec::takes_keys);
        let adds = self.palette.selected_has_add_command();
        div()
            .debug_selector(|| "palette-footer".into())
            .flex()
            .items_center()
            .justify_end()
            .gap_4()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.text_muted)
            .when(changes, |this| {
                this.child(
                    hint(
                        "palette-change-shortcut",
                        "Change Shortcut",
                        hotkeys::display("secondary-enter"),
                        theme,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.secondary_confirm(&SecondaryConfirm, window, cx);
                    })),
                )
            })
            .when(adds, |this| {
                this.child(
                    hint(
                        "palette-add",
                        "Add to Window",
                        hotkeys::display("secondary-enter"),
                        theme,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.pick_added(cx))),
                )
            })
            .when(changing, |this| {
                this.child(
                    hint("palette-back", "Back", hotkeys::display("escape"), theme).on_click(
                        cx.listener(|this, _, window, cx| this.stop_changing(window, cx)),
                    ),
                )
            })
            .when(typing || !self.palette.rows.is_empty(), |this| {
                this.child(
                    hint("palette-return", returns, hotkeys::display("enter"), theme)
                        .on_click(cx.listener(|this, _, _, cx| this.pick(cx))),
                )
            })
    }

    /// The rows, building only those in view; or, with none, `empty`,
    /// unless something is to be typed.
    fn list(
        &self,
        theme: &Theme,
        typing: bool,
        empty: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lines = self.palette.lines.len();
        if lines > 0 {
            let theme = theme.clone();
            uniform_list(
                "palette-rows",
                lines,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    range
                        .map(|line| match this.palette.lines[line] {
                            Line::Heading(heading) => this.render_heading(heading, &theme, cx),
                            Line::Row(row) => this.render_row(row, &theme, cx),
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(self.scroll.clone())
            .w_full()
            .h(ROW_HEIGHT * lines.min(ROWS) as f32 + menu::PADDING * 2.)
            .py(menu::PADDING)
            .into_any_element()
        } else if typing {
            div().into_any_element()
        } else {
            div()
                .debug_selector(|| "palette-empty".into())
                .px_4()
                .py_3()
                .text_color(theme.text_muted)
                .child(empty)
                .into_any_element()
        }
    }

    /// A row or a heading, which start their names in the same place.
    fn line() -> Div {
        div().h(ROW_HEIGHT).px_2().flex().gap_2()
    }

    /// `line` across the list, as far from its sides as the field is from
    /// the card's. A list lays out each line on its own, where a flex box
    /// is only as wide as what's in it and its margins are dropped; a
    /// plain box fills the list, and so does a line in it.
    fn inset(line: impl IntoElement) -> AnyElement {
        div().px(INSET).child(line).into_any_element()
    }

    /// A heading; Go to…'s over the files played lately has Clear at its
    /// end, to forget them.
    fn render_heading(
        &self,
        heading: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let clears = !self.lists_commands() && heading == places::Kind::Recent.heading();
        // A small ghost button, its pill showing while hovered, centered on
        // the heading's text and taking no room above or below it, so the
        // heading sits where the others do; its pill ends where a row's
        // does, its label where a row's keys do.
        let clear = clears.then(|| {
            let small = ComponentSize::Small;
            Button::new("palette-clear-recent", "Clear")
                .ghost()
                .with_size(small)
                .text_color(theme.text_muted)
                .my(-small.pick(controls::HEIGHT) / 2.)
                .mr(-small.pick(controls::PADDING))
                .on_click(cx.listener(|this, _, _, cx| this.clear_recent(cx)))
        });
        Self::inset(
            Self::line()
                .debug_selector(move || format!("palette-heading-{heading}"))
                .items_end()
                .pb_1()
                .text_label()
                .text_color(theme.text_muted)
                .child(div().flex_none().w(menu::CHECK_WIDTH[1]))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(heading)
                        .children(clear),
                ),
        )
    }

    fn render_row(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let palette = &self.palette;
        let row = &palette.rows[ix];
        let selected = ix == palette.selected;
        let muted = if selected {
            white().opacity(controls::SECONDARY)
        } else {
            theme.text_muted
        };
        let RowParts {
            id,
            check,
            label,
            group,
            details,
        } = match (&palette.asking, &palette.listing) {
            _ if let Some(changing) = &palette.changing => {
                Self::key_row(changing, row.index, muted)
            }
            (None, Listing::Commands { entries, .. }) => {
                Self::command_row(&entries[row.index], muted)
            }
            (None, Listing::Places(places)) => Self::place_row(&places[row.index], muted),
            (Some(asking), _) => {
                let Ask::Choose(choices) = &asking.question.ask else {
                    return div().into_any_element();
                };
                Self::choice_row(&choices[row.index], muted)
            }
        };
        let group = group.filter(|_| !palette.headed());
        let selection = theme.selection;
        let selector = id.clone();
        let line = Self::line()
            .id(id)
            .debug_selector(move || selector.to_string())
            .items_center()
            .superellipse(radius::ROW)
            .cursor_pointer()
            .when(selected, |this| this.bg(selection).text_color(white()))
            // What's pointed at is picked: what Return runs.
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.palette.point_at(ix) {
                    cx.notify();
                }
            }))
            // With ⌘, as ⌘Return picks.
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.palette.point_at(ix);
                if event.modifiers().secondary() {
                    this.pick_added(cx);
                } else {
                    this.pick(cx);
                }
            }))
            // A character rather than an icon, so it turns white with the
            // rest of the row.
            .child(
                div()
                    .flex_none()
                    .w(menu::CHECK_WIDTH[1])
                    .when(check, |this| this.child("✓")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(highlighted(label, &row.offsets)),
                    )
                    .when_some(group, |this, group| {
                        this.child(div().flex_none().text_color(muted).child(group))
                    }),
            )
            .child(details);
        Self::inset(line)
    }
}

/// A hint in the footer: what `keys` do, and the keys in a keycap.
fn hint(id: &'static str, does: &'static str, keys: String, theme: &Theme) -> Stateful<Div> {
    let text = theme.text;
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex()
        .items_center()
        .gap_1p5()
        .cursor_pointer()
        .hover(move |style| style.text_color(text))
        .child(does)
        .child(
            div()
                .px_1p5()
                .border_1()
                .border_color(theme.border)
                .superellipse(KEYCAP_RADIUS)
                .child(keys),
        )
}

/// `text`, its letters at `at` bold.
fn highlighted(text: SharedString, at: &[usize]) -> StyledText {
    let bold = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        ..HighlightStyle::default()
    };
    let ranges = runs(&text, at).into_iter().map(|range| (range, bold));
    StyledText::new(text.clone()).with_highlights(ranges)
}

/// The letters of `text` at `at`, those side by side run together.
fn runs(text: &str, at: &[usize]) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for &start in at {
        let Some(letter) = text.get(start..).and_then(|rest| rest.chars().next()) else {
            continue;
        };
        let end = start + letter.len_utf8();
        match runs.last_mut() {
            Some(run) if run.end == start => run.end = end,
            _ => runs.push(start..end),
        }
    }
    runs
}

impl Render for PaletteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.hooks.rendering();
        let theme = Theme::get(window, cx);
        let palette = &self.palette;
        let asking = palette.asking.as_ref();
        let typing = asking.is_some_and(|asking| matches!(asking.question.ask, Ask::Type(_)));
        let taken = palette
            .changing
            .as_ref()
            .and_then(|changing| changing.note.clone());
        let note: Option<(String, Hsla, &str)> = match (&palette.error, asking) {
            _ if let Some(taken) = taken => Some((taken, theme.text_muted, "palette-taken")),
            (Some(error), _) => Some((error.clone(), theme.danger, "palette-error")),
            (None, Some(asking)) if typing => Some((
                asking.question.prompt.clone(),
                theme.text_muted,
                "palette-prompt",
            )),
            _ => None,
        };
        let empty = match (asking, &palette.listing) {
            _ if palette.changing.is_some() => "It has no shortcut",
            (None, Listing::Commands { .. }) => "No commands found",
            (None, Listing::Places(_)) => "Nowhere found",
            (Some(_), _) => "Nothing to pick",
        };
        let recording = palette.changing.is_some();

        let header = self.header(&theme);
        let list = self.list(&theme, typing, empty, cx);
        let footer = self.footer(&theme, typing, cx);

        let card = Panel::sheet()
            .superellipse(RADIUS)
            .w(PALETTE_WIDTH)
            // No taller than the window has room for: the list gives
            // way, and scrolls.
            .max_h_full()
            // Its header, list and footer keep their own room.
            .gap_0()
            .p_0()
            .child(header)
            .child(list)
            .when_some(note, |this, (note, color, selector)| {
                this.child(
                    div()
                        .debug_selector(move || selector.into())
                        .px_4()
                        .pb_3()
                        .text_xs()
                        .text_color(color)
                        .child(note),
                )
            })
            .child(footer);

        let over = div()
            .id("palette")
            .debug_selector(|| "palette".into())
            .key_context(if recording { RECORDING } else { CONTEXT })
            // On its way out, a click around it leaves the keys where they
            // are.
            .when(self.sheet.is_up(), |this| {
                this.track_focus(&self.focus_handle)
            })
            .on_key_down(cx.listener(Self::record))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::secondary_confirm))
            .pt(sheet::TOP)
            .px(MARGIN)
            .pb(MARGIN);
        let dismiss = cx.listener(|this, _, _, cx| this.done(PaletteEvent::Dismiss, cx));
        self.sheet.draw(over, card, dismiss, window, cx)
    }
}

/// The hooks a palette's view calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a palette's view tells a test.
trait Hooks {
    /// It is rendered.
    fn rendering(&mut self) {}
}

#[cfg(test)]
#[path = "tests/palette_view_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/palette_view.rs"]
pub(super) mod tests;
