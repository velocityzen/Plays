//! A block's playlist in a window of its own (`playlist_window`): a row a
//! file, by its place and name, the one playing marked; one taken out of
//! it as it played shows where it was, unnumbered. A click picks a row,
//! with ⌘ another, with ⇧ a run of them (`Selection`), and ↑ and ↓ move
//! through them; a double click or Return plays a row's file. Rows picked
//! move together, dragged, and Delete or the cross shown over a row takes
//! them out; right-clicked, they have a menu. Files dropped on it from
//! elsewhere are added there; below, Add Files…, Add URL… and Save…. Add
//! URL… asks for streams' URLs in a sheet over it (`AddUrlsSheet`), and ⌘V
//! adds the URLs on the clipboard, or shows them there where one won't
//! do; what's added goes after the rows picked. Its block's keys work
//! here too. What's done here is done by the `block.playlist` commands.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, AnyWindowHandle, App, Background, Bounds, ClickEvent, Context, Corner, Div, Entity,
    ExternalPaths, FocusHandle, FontFeatures, Hsla, KeyBinding, MouseButton, MouseDownEvent,
    Pixels, Point, ScrollStrategy, SharedString, Subscription, TextRun, TitlebarOptions,
    UniformListScrollHandle, WeakEntity, Window, WindowBounds, WindowHandle, WindowOptions,
    actions, div, font, linear_color_stop, linear_gradient, point, px, uniform_list, white,
};
use serde_json::{Value, json};

use super::add_urls_view::{AddUrlsEvent, AddUrlsSheet, urls};
use super::block::{self, Block};
use super::playlist::Place;
use super::playlist_editing::PlaylistRow;
use super::playlist_selection::{Selection, next_after};
use super::playlist_window;
use crate::api::{self, Run, Scope};
use crate::id::Id;
use crate::player_window::float_with_players;
use crate::screens;
use media::Source;
use ui::APP_ID;
use ui::components::{Button, ComponentSize, Icon, MenuFade, MenuRow, Panel, Popover, Sizable};
use ui::frame::{framed, title_bar};
use ui::theme::Theme;
use ui::theme::controls::ICON;
use ui::theme::layout::{TOOLBAR_HEIGHT, TRAFFIC_LIGHTS};
use ui::theme::menu;
use ui::theme::playlist::{
    FADE_FROM, LIST_PADDING, MENU_WIDTH, NUMBER_SIZE, ROW_HEIGHT, TOP, WINDOW_MIN_SIZE, WINDOW_SIZE,
};
use ui::theme::text::TextStyle;

actions!(
    playlist_window,
    [
        Paste,
        Up,
        Down,
        StretchUp,
        StretchDown,
        PickAll,
        Unpick,
        PlayPicked,
        TakeOut
    ]
);

/// The window's, where its block's keys work too (`hotkeys`).
const CONTEXT: &str = "PlaylistWindow";
/// Its rows', whose keys win there over its block's.
const ROWS_CONTEXT: &str = "PlaylistRows";
/// Each row's, showing its cross while hovered.
const ROW_GROUP: &str = "playlist-row";
/// Said beside the name of the one playing once it's taken out of the
/// playlist: its play mark says that it plays.
const NOT_LISTED: &str = "not in playlist";

/// Its rows' keys: ↑ and ↓ move through them, with ⇧ picking the run, ⌘A
/// picks all, Escape none, Return plays the row the keys are at, Delete
/// takes out those picked, and ⌘V adds the URLs on the clipboard.
pub fn bind_keys(cx: &mut App) {
    let context = Some(ROWS_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("shift-up", StretchUp, context),
        KeyBinding::new("shift-down", StretchDown, context),
        KeyBinding::new("secondary-a", PickAll, context),
        KeyBinding::new("escape", Unpick, context),
        KeyBinding::new("enter", PlayPicked, context),
        KeyBinding::new("backspace", TakeOut, context),
        KeyBinding::new("delete", TakeOut, context),
        KeyBinding::new("secondary-backspace", TakeOut, context),
        KeyBinding::new("secondary-v", Paste, context),
    ]);
}

/// A row as it's known across changes to what's listed: its file, and
/// how many rows above it list that file too.
type RowKey = (Source, usize);

/// The key of each of `rows`.
fn row_keys(rows: &[PlaylistRow]) -> Vec<RowKey> {
    let mut seen: HashMap<&Source, usize> = HashMap::new();
    (rows.iter())
        .map(|row| {
            let before = seen.entry(&row.source).or_default();
            *before += 1;
            (row.source.clone(), *before - 1)
        })
        .collect()
}

pub struct PlaylistWindowView {
    pub(super) block: WeakEntity<Block>,
    /// The block's, which what's done here is sent to.
    id: Id,
    /// Its window's title, as last set.
    title: SharedString,
    /// What it lists, as last drawn, and each row's key.
    rows: Vec<PlaylistRow>,
    keys: Vec<RowKey>,
    /// The rows picked.
    selection: Selection<RowKey>,
    /// The menu of the rows picked, where it opens, and the row it was
    /// opened on.
    menu: MenuFade,
    menu_at: Point<Pixels>,
    menu_row: Option<RowKey>,
    /// Whether its block has a playlist, not just the one it plays.
    listed: bool,
    /// How wide its rows' numbers are, as wide as the longest of them.
    number_width: Pixels,
    /// What its rows were drawn from (`Block::playlist_state`).
    drawn_from: Option<(u64, Option<Place>, Source)>,
    scroll: UniformListScrollHandle,
    /// Its list's, which takes the keys once it's in front.
    focus_handle: FocusHandle,
    /// The sheet asking for URLs to add, while it's up.
    add_urls: Option<(Entity<AddUrlsSheet>, Subscription)>,
    /// Draws it again as its block's playlist changes.
    _changes: Subscription,
    /// Gives its list the keys as it comes to the front.
    _activation: Subscription,
    /// Closes it as its block closes.
    _closes: Subscription,
}

/// Rows being dragged to another place: the block's, and their places
/// from 1, in order.
#[derive(Clone)]
struct DraggedPlaylistRow {
    block: Id,
    from: Vec<usize>,
}

/// What follows the mouse while rows are dragged: the name of one, or how
/// many.
struct DraggedName(SharedString);

impl Render for DraggedName {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        div()
            .debug_selector(|| "dragged-playlist-row".into())
            .px_3()
            .py_1()
            .rounded_md()
            .bg(theme.surface)
            .shadow_lg()
            .font_family(theme.font.clone())
            .text_sm()
            .text_color(theme.text)
            .child(self.0.clone())
    }
}

impl PlaylistWindowView {
    /// Open the playlist window of `block`, beside `beside`, the player
    /// window it's in, on its screen.
    pub(super) fn open_window(
        block: &Entity<Block>,
        beside: AnyWindowHandle,
        cx: &mut App,
    ) -> anyhow::Result<WindowHandle<Self>> {
        let placed = beside
            .update(cx, |_, window, cx| (window.bounds(), window.display(cx)))
            .ok();
        let (screen, bounds) = match placed {
            Some((from, Some(screen))) => (
                Some(screen.id()),
                screens::next_to(from, WINDOW_SIZE, screen.bounds()),
            ),
            _ => {
                let screen = screens::in_use(cx);
                (screen, Bounds::centered(screen, WINDOW_SIZE, cx))
            }
        };
        let title = title_of(block.read(cx));
        let handle = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: screen,
                titlebar: Some(titlebar(title.clone())),
                window_min_size: Some(WINDOW_MIN_SIZE),
                app_id: Some(APP_ID.into()),
                // Keys stay with the video, ⇧P there closing it again.
                focus: false,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Self::new(block, title, window, cx)),
        )?;
        float_with_players(cx);
        Ok(handle)
    }

    fn new(
        block: &Entity<Block>,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let closes = cx.observe_release_in(block, window, |_, _, window, _| {
            window.remove_window();
        });
        // As it goes, by its own button, ⌘W or its block's command, its
        // block has none open.
        let handle = window.window_handle().downcast::<Self>();
        let weak = block.downgrade();
        cx.on_release(move |_, cx| {
            if let (Some(block), Some(handle)) = (weak.upgrade(), handle) {
                playlist_window::closed(&block, handle, cx);
            }
        })
        .detach();
        // Its block draws as it plays: only a change to what's listed
        // draws it again.
        let changes = cx.observe(block, |this, block, cx| {
            if this.drawn_from.as_ref() != Some(&block.read(cx).playlist_state()) {
                cx.notify();
            }
        });
        // Opened, it leaves the keys with the video; brought to the front,
        // its list takes them, unless something in it has them.
        // The rows picked show dimmer while it's behind.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && window.focused(cx).is_none() {
                window.focus(&this.focus_handle);
            }
            cx.notify();
        });
        Self {
            block: block.downgrade(),
            id: block.read(cx).id(),
            title,
            rows: Vec::new(),
            keys: Vec::new(),
            selection: Selection::default(),
            menu: MenuFade::default(),
            menu_at: point(px(0.), px(0.)),
            menu_row: None,
            listed: false,
            number_width: px(0.),
            drawn_from: None,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            add_urls: None,
            _changes: changes,
            _activation: activation,
            _closes: closes,
        }
    }

    /// Run `command` on its block, given `args` (null for none).
    fn send(&self, command: &str, args: Value, cx: &mut App) {
        block::send(self.id, command, args, cx);
    }

    /// Ask for URLs to add to its block's playlist, in a sheet over it, its
    /// field holding `text`, if any. One up already takes the keys.
    pub(super) fn ask_for_urls(
        &mut self,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((sheet, _)) = &self.add_urls {
            sheet.update(cx, |sheet, cx| sheet.focus(window, cx));
            return;
        }
        let sheet = cx.new(|cx| AddUrlsSheet::new(text.as_deref(), window, cx));
        let subscription = cx.subscribe_in(&sheet, window, |this, _, event, window, cx| {
            if let AddUrlsEvent::Add(sources) = event {
                this.add_streams(sources, cx);
            }
            this.add_urls = None;
            window.focus(&this.focus_handle);
            cx.notify();
        });
        self.add_urls = Some((sheet, subscription));
        cx.notify();
    }

    /// Whether it asks for URLs to add.
    #[cfg(test)]
    pub(super) fn asks_for_urls(&self) -> bool {
        self.add_urls.is_some()
    }

    /// Where the rows picked are among its rows.
    #[cfg(test)]
    fn picked(&self) -> Vec<usize> {
        self.selection.places(&self.keys)
    }

    /// Add `streams` to its block's playlist, after the rows picked or the
    /// rest.
    fn add_streams(&self, streams: &[Source], cx: &mut App) {
        let paths: Vec<String> = streams.iter().map(Source::address).collect();
        self.send(
            "block.playlist.add",
            self.adding(json!({"paths": paths})),
            cx,
        );
    }

    /// `args` of adding to its block's playlist, with where: after the
    /// last row picked, if any, else after the rest.
    fn adding(&self, mut args: Value) -> Value {
        let picked = self.selection.places(&self.keys);
        if let Some(&last) = picked.last() {
            let after = self.rows[last + 1..].iter().find_map(|row| row.number);
            args["at"] = after.unwrap_or(self.count() + 1).into();
        }
        args
    }

    /// How many files its block's playlist has.
    fn count(&self) -> usize {
        self.rows.iter().filter(|row| row.number.is_some()).count()
    }

    /// The places, from 1, of the rows picked in the playlist, in order.
    fn picked_numbers(&self) -> Vec<usize> {
        (self.selection.places(&self.keys).into_iter())
            .filter_map(|at| self.rows[at].number)
            .collect()
    }

    /// A key or menu item for a block, pressed here, is for its block,
    /// not the one keys go to in the window in front; others go on.
    fn run(&mut self, Run(invocation): &Run, _: &mut Window, cx: &mut Context<Self>) {
        let for_block =
            api::find(&invocation.command).is_some_and(|spec| spec.scope == Scope::Block);
        if !for_block || !invocation.target.is_empty() {
            cx.propagate();
            return;
        }
        let invocation = invocation.clone().on_block(self.id.to_string());
        api::dispatch(invocation, cx);
    }

    /// The row at `at` clicked: picked alone, with ⌘ added or dropped, with
    /// ⇧ the run to it; clicked twice, played.
    fn clicked(&mut self, at: usize, event: &ClickEvent, cx: &mut Context<Self>) {
        if !event.standard_click() {
            return;
        }
        let modifiers = event.modifiers();
        if event.click_count() > 1 && !modifiers.modified() {
            self.play(at, cx);
        } else if modifiers.shift {
            self.selection.stretch_to(&self.keys, at);
        } else if modifiers.secondary() {
            self.selection.toggle(&self.keys, at);
        } else {
            self.selection.pick(&self.keys, at);
        }
        cx.notify();
    }

    /// Play the file of the row at `at`, if it's in the playlist.
    fn play(&self, at: usize, cx: &mut App) {
        if let Some(number) = self.rows.get(at).and_then(|row| row.number) {
            self.send("block.playlist.play", json!({"number": number}), cx);
        }
    }

    /// Move the keys a row `down`, or up, picking the row there or,
    /// `stretching`, the run to it, and scroll to it.
    fn step(&mut self, down: bool, stretching: bool, cx: &mut Context<Self>) {
        self.menu.close_now();
        self.selection.step(&self.keys, down, stretching);
        if let Some(lead) = self.selection.lead(&self.keys) {
            self.scroll.scroll_to_item(lead, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        self.step(false, false, cx);
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        self.step(true, false, cx);
    }

    fn stretch_up(&mut self, _: &StretchUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(false, true, cx);
    }

    fn stretch_down(&mut self, _: &StretchDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(true, true, cx);
    }

    fn pick_all(&mut self, _: &PickAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selection.pick_all(&self.keys);
        cx.notify();
    }

    /// Escape: the menu closed, else none picked.
    fn unpick(&mut self, _: &Unpick, _: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_open() {
            self.menu.set_open(false, cx);
        } else {
            self.selection.clear();
        }
        cx.notify();
    }

    /// Return: the row the keys are at played.
    fn play_picked(&mut self, _: &PlayPicked, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(lead) = self.selection.lead(&self.keys) {
            self.play(lead, cx);
        }
    }

    fn take_out(&mut self, _: &TakeOut, _: &mut Window, cx: &mut Context<Self>) {
        self.take_out_picked(cx);
    }

    /// Take the rows picked out of the playlist, and pick the row after
    /// them.
    fn take_out_picked(&mut self, cx: &mut Context<Self>) {
        let taken: Vec<usize> = (self.selection.places(&self.keys).into_iter())
            .filter(|&at| self.rows[at].number.is_some())
            .collect();
        if !self.listed || taken.is_empty() {
            return;
        }
        let numbers: Vec<usize> = taken
            .iter()
            .filter_map(|&at| self.rows[at].number)
            .collect();
        match next_after(self.rows.len(), &taken) {
            Some(next) => self.selection.pick(&self.keys, next),
            None => self.selection.clear(),
        }
        self.send("block.playlist.remove", json!({"numbers": numbers}), cx);
        cx.notify();
    }

    /// Open the menu of the rows picked at `position`, right-clicked on
    /// the row at `at`, picking it alone unless it's picked.
    fn open_menu(&mut self, at: usize, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(key) = self.keys.get(at).cloned() else {
            return;
        };
        if !self.selection.is_picked(&key) {
            self.selection.pick(&self.keys, at);
        }
        self.menu_row = Some(key);
        if !self.menu_items().is_empty() {
            self.menu_at = position;
            self.menu.set_open(true, cx);
        }
        cx.notify();
    }

    /// The row the menu was opened on.
    fn menu_row(&self) -> Option<usize> {
        let key = self.menu_row.as_ref()?;
        self.keys.iter().position(|listed| listed == key)
    }

    /// How many of the rows picked in the playlist are files, and how many
    /// streams.
    fn picked_kinds(&self) -> (usize, usize) {
        let picked = self.selection.places(&self.keys).into_iter();
        let sources = picked.filter(|&at| self.rows[at].number.is_some());
        let files = sources
            .filter(|&at| !self.rows[at].source.is_network())
            .count();
        (files, self.picked_numbers().len() - files)
    }

    /// What its menu offers, for the rows picked.
    fn menu_items(&self) -> Vec<Item> {
        let clicked_in = self
            .menu_row()
            .is_some_and(|at| self.rows[at].number.is_some());
        let (files, streams) = self.picked_kinds();
        items(clicked_in, files, streams, self.count(), self.listed)
    }

    /// Do what `item` of its menu says, closing it.
    fn pick_item(&mut self, item: Item, cx: &mut Context<Self>) {
        self.menu.set_open(false, cx);
        let numbers = self.picked_numbers();
        match item {
            Item::Play => {
                if let Some(at) = self.menu_row() {
                    self.play(at, cx);
                }
            }
            Item::Reveal => self.send("block.playlist.reveal", json!({"numbers": numbers}), cx),
            Item::Copy => self.send("block.playlist.copy", json!({"numbers": numbers}), cx),
            Item::ToTop => {
                self.send("block.playlist.move", json!({"from": numbers, "to": 1}), cx);
            }
            Item::ToBottom => {
                let to = self.count() + 1 - numbers.len();
                self.send(
                    "block.playlist.move",
                    json!({"from": numbers, "to": to}),
                    cx,
                );
            }
            Item::TakeOut => self.take_out_picked(cx),
        }
        cx.notify();
    }

    /// Add the URLs on the clipboard after the rows picked or the rest;
    /// where one won't do, show them all in the sheet asking for URLs, to
    /// put right there.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        match urls(&text) {
            Ok(streams) => self.add_streams(&streams, cx),
            Err(_) => self.ask_for_urls(Some(text), window, cx),
        }
    }

    /// Take what it lists, and its title, from `block`: those picked that
    /// are still listed stay picked.
    fn take_rows(&mut self, block: &Block, window: &mut Window) {
        self.drawn_from = Some(block.playlist_state());
        self.rows = block.playlist_rows();
        self.keys = row_keys(&self.rows);
        self.selection.keep(&self.keys);
        self.listed = block.has_playlist();
        let title = title_of(block);
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }
}

impl Render for PlaylistWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        if let Some(block) = self.block.upgrade() {
            self.take_rows(block.read(cx), window);
        }
        let count = self.count();
        self.number_width = number_width(count, &theme, window);
        let top = top(window);
        let under_top = top.as_ref().map_or(px(0.), |(_, height)| *height);
        let rows = self.rows.len();
        let row_theme = theme.clone();
        let active = window.is_window_active();
        let list = uniform_list(
            "playlist-rows",
            rows,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .map(|at| this.render_row(at, &row_theme, active, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.scroll.clone())
        .flex_1()
        .min_h_0()
        .pt(under_top + LIST_PADDING)
        .pb(LIST_PADDING);
        let footer = self.render_footer(count, &theme, cx);
        let sheet = self.add_urls.as_ref().map(|(sheet, _)| sheet.clone());
        let menu = Popover::new("playlist-menu-backdrop", div())
            .anchor_in_window(Corner::TopLeft, self.menu_at)
            .when(self.menu.drawn(cx), |this| {
                this.menu(self.render_menu(&theme, cx), self.menu)
            })
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.menu.set_open(false, cx);
                cx.notify();
            }));
        let content = div()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::run))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .text_sm()
            .child(
                div()
                    .id("playlist-window")
                    .debug_selector(|| "playlist-window".into())
                    .key_context(ROWS_CONTEXT)
                    .track_focus(&self.focus_handle)
                    .on_action(cx.listener(Self::paste))
                    .on_action(cx.listener(Self::up))
                    .on_action(cx.listener(Self::down))
                    .on_action(cx.listener(Self::stretch_up))
                    .on_action(cx.listener(Self::stretch_down))
                    .on_action(cx.listener(Self::pick_all))
                    .on_action(cx.listener(Self::unpick))
                    .on_action(cx.listener(Self::play_picked))
                    .on_action(cx.listener(Self::take_out))
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .drag_over::<ExternalPaths>(move |style, _, _, _| {
                        style.bg(theme.drop_highlight)
                    })
                    // Dropped past the rows, after them.
                    .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                        this.add(paths, None, cx);
                    }))
                    .on_drop(cx.listener(|this, dragged: &DraggedPlaylistRow, _, cx| {
                        if dragged.block == this.id {
                            let to = this.count() + 1 - dragged.from.len();
                            let args = json!({"from": dragged.from, "to": to});
                            this.send("block.playlist.move", args, cx);
                        }
                    }))
                    .child(list)
                    // Over the rows, which scroll under it fading out. It
                    // takes no clicks from them, but the wheel scrolls them.
                    .children(top.map(|(top, _)| {
                        top.debug_selector(|| "playlist-top".into())
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bg(fade(theme.background))
                            .block_mouse_except_scroll()
                    })),
            )
            .child(footer)
            .children(sheet)
            .child(div().absolute().top_0().left_0().child(menu));
        framed(content, true, window, &theme)
    }
}

impl PlaylistWindowView {
    /// Below its rows: how many files it lists, `count`, and its buttons.
    fn render_footer(&self, count: usize, theme: &Theme, cx: &mut Context<Self>) -> Div {
        // Add Files… adds after the rows picked too.
        let button = |id: &'static str, label: &'static str, command: &'static str| {
            Button::new(id, label)
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let args = match command {
                        "block.playlist.add" => this.adding(json!({})),
                        _ => Value::Null,
                    };
                    this.send(command, args, cx);
                }))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme.border)
            // Short of room, the count is cut short, not the buttons.
            .child(
                div()
                    .debug_selector(|| "playlist-count".into())
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(files(count)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_2()
                    .child(button("playlist-add", "Add Files…", "block.playlist.add"))
                    .child(button(
                        "playlist-add-urls",
                        "Add URL…",
                        "block.playlist.add_urls",
                    ))
                    .child(button("playlist-save", "Save…", "block.playlist.save")),
            )
    }

    /// What the row at `at` shows, left to right: the play mark where it's
    /// the one playing, its place and its name, with a note beside it where
    /// it's out of the playlist; `lit`, in white, as it's picked in the
    /// window in front.
    fn cells(&self, at: usize, lit: bool, theme: &Theme) -> [Div; 3] {
        let row = &self.rows[at];
        let (accent, muted) = if lit {
            (white(), white().opacity(0.7))
        } else {
            (theme.accent, theme.text_muted)
        };
        // As wide as the play mark, with no room around it: the row's gap
        // alone keeps it from the number.
        let marker = div()
            .debug_selector(move || format!("playlist-marker-{at}"))
            .w(ComponentSize::Small.pick(ICON))
            .flex_none()
            .when(row.current, |this| {
                this.child(Icon::new("play").small().color(accent))
            });
        let label = div()
            .debug_selector(move || format!("playlist-number-{at}"))
            .w(self.number_width)
            .flex_none()
            .text_right()
            .text_size(NUMBER_SIZE)
            .text_figures_even()
            .text_color(muted)
            .child(
                row.number
                    .map_or_else(String::new, |number| number.to_string()),
            );
        // Short of room, the name is cut short, not what's said beside it.
        let title = div()
            .debug_selector(move || format!("playlist-name-{at}"))
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(row.current, |this| this.text_color(accent))
                    .child(SharedString::from(row.source.name())),
            )
            .when(row.number.is_none(), |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_size(NUMBER_SIZE)
                        .text_color(muted)
                        .child(NOT_LISTED),
                )
            });
        [marker, label, title]
    }

    /// The row at `at`, from edge to edge of the window: its place, its
    /// name, the one playing marked, lit where it's picked; its cross at its
    /// end while hovered, where there's more than the one playing alone.
    fn render_row(
        &self,
        at: usize,
        theme: &Theme,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = &self.rows[at];
        let block = self.id;
        let number = row.number;
        let picked = self.selection.is_picked(&self.keys[at]);
        // Where what's dropped here goes: in its place, or after the one
        // playing taken out of it, next.
        let next = self.rows[at..]
            .iter()
            .find_map(|row| row.number)
            .unwrap_or(self.count() + 1);
        let place = number.unwrap_or(next);
        let elsewhere = move |dragged: &DraggedPlaylistRow| {
            dragged.block == block && number.is_none_or(|number| !dragged.from.contains(&number))
        };
        let highlight = theme.drop_highlight;
        let element = div()
            .id(("playlist-row", at))
            .debug_selector(move || format!("playlist-row-{at}"))
            .group(ROW_GROUP)
            .w_full()
            .h(ROW_HEIGHT)
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .map(|this| match (picked, active) {
                (true, true) => this.bg(theme.accent).text_color(white()),
                (true, false) => this.bg(theme.surface_active),
                (false, _) => this.hover(|style| style.bg(theme.surface_hover)),
            })
            .children(self.cells(at, picked && active, theme))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.clicked(at, event, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.open_menu(at, event.position, cx);
                }),
            )
            .drag_over::<DraggedPlaylistRow>(move |style, dragged, _, _| {
                if elsewhere(dragged) {
                    style.bg(highlight)
                } else {
                    style
                }
            })
            .on_drop(
                cx.listener(move |this, dragged: &DraggedPlaylistRow, _, cx| {
                    if elsewhere(dragged) {
                        let to = moved_to(&dragged.from, number, next);
                        let args = json!({"from": dragged.from, "to": to});
                        this.send("block.playlist.move", args, cx);
                    }
                }),
            )
            // Taken here, the list's own drop doesn't see it.
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                this.add(paths, Some(place), cx);
            }));
        let Some(number) = number else {
            return element.into_any_element();
        };
        // Picked, those picked go with it; else it alone.
        let from = if picked {
            self.picked_numbers()
        } else {
            vec![number]
        };
        let name: SharedString = match from.len() {
            1 => row.source.name().into(),
            several => format!("{several} files").into(),
        };
        element
            .on_drag(DraggedPlaylistRow { block, from }, move |_, _, _, cx| {
                cx.new(|_| DraggedName(name.clone()))
            })
            .when(self.listed, |this| {
                this.child(
                    div()
                        .invisible()
                        .group_hover(ROW_GROUP, |style| style.visible())
                        .child(
                            Button::icon(("playlist-remove", at), "close")
                                .small()
                                .ghost()
                                .tooltip("Take Out of the Playlist")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let args = json!({"numbers": [number]});
                                    this.send("block.playlist.remove", args, cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    /// The menu of the rows picked: playing the one right-clicked, showing
    /// and copying where they are, moving them, and taking them out.
    fn render_menu(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let items = self.menu_items();
        let (files, streams) = self.picked_kinds();
        let rows = items.iter().enumerate().map(|(at, &item)| {
            let apart = at > 0 && items[at - 1].group() != item.group();
            let row = MenuRow::new(item.id(), item.label(files, streams))
                .uncheckable()
                .mx_1()
                .on_click(cx.listener(move |this, _, _, cx| this.pick_item(item, cx)));
            div()
                .when(apart, |this| {
                    this.child(div().mx_2().my_1().border_t_1().border_color(theme.border))
                })
                .child(row)
        });
        Panel::new()
            .occlude()
            .w(MENU_WIDTH)
            .child(div().py(menu::PADDING).children(rows))
            .into_any_element()
    }

    /// Add the files in `paths` to its block's playlist at `at`, from 1,
    /// or after the rest.
    fn add(&self, paths: &ExternalPaths, at: Option<usize>, cx: &mut App) {
        let paths: Vec<String> = (paths.paths().iter())
            .map(|path| path.display().to_string())
            .collect();
        let mut args = json!({"paths": paths});
        if let Some(at) = at {
            args["at"] = at.into();
        }
        self.send("block.playlist.add", args, cx);
    }
}

/// Where the first of the rows at `from`, from 1, in order, goes, they
/// dropped on the row of the one at `onto`, or on the one playing taken
/// out of the playlist (none), before the one at `next`: above them all,
/// in its place; else after it; on the one taken out, where it is.
fn moved_to(from: &[usize], onto: Option<usize>, next: usize) -> usize {
    // Those before a place fewer once they're out from among them.
    let before = |place: usize| from.iter().filter(|&&at| at < place).count();
    match onto {
        Some(onto) if from.first().is_some_and(|&first| onto < first) => onto,
        Some(onto) => onto - before(onto) + 1,
        None => next - before(next),
    }
}

/// What the menu of the rows picked offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// The row right-clicked played.
    Play,
    /// Its files shown in their folders.
    Reveal,
    /// Their paths and URLs copied, one a line.
    Copy,
    ToTop,
    ToBottom,
    TakeOut,
}

/// "Show in Finder", as the system calls it.
const REVEAL: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else {
    "Show in Folder"
};

impl Item {
    /// What its row says, `files` and `streams` picked.
    fn label(self, files: usize, streams: usize) -> &'static str {
        match self {
            Self::Play => "Play",
            Self::Reveal => REVEAL,
            Self::Copy => match (files, streams) {
                (1, 0) => "Copy Path",
                (0, 1) => "Copy URL",
                (_, 0) => "Copy Paths",
                (0, _) => "Copy URLs",
                _ => "Copy Paths and URLs",
            },
            Self::ToTop => "Move to Top",
            Self::ToBottom => "Move to Bottom",
            Self::TakeOut => "Take Out of Playlist",
        }
    }

    /// What its row is tagged with.
    fn id(self) -> &'static str {
        match self {
            Self::Play => "playlist-menu-play",
            Self::Reveal => "playlist-menu-reveal",
            Self::Copy => "playlist-menu-copy",
            Self::ToTop => "playlist-menu-top",
            Self::ToBottom => "playlist-menu-bottom",
            Self::TakeOut => "playlist-menu-take-out",
        }
    }

    /// Which part of the menu it's in, a line between each.
    fn group(self) -> u8 {
        match self {
            Self::Play => 0,
            Self::Reveal | Self::Copy => 1,
            Self::ToTop | Self::ToBottom => 2,
            Self::TakeOut => 3,
        }
    }
}

/// What the menu offers, in order, for `files` and `streams` picked in a
/// playlist of `count`: playing the row right-clicked, where it's in the
/// playlist (`clicked_in`); showing the files; copying where they are;
/// and, where there's a playlist (`listed`), moving them, unless they're
/// all of it, and taking them out.
fn items(clicked_in: bool, files: usize, streams: usize, count: usize, listed: bool) -> Vec<Item> {
    let picked = files + streams;
    let moves = listed && picked > 0 && picked < count;
    [
        (Item::Play, clicked_in),
        (Item::Reveal, files > 0),
        (Item::Copy, picked > 0),
        (Item::ToTop, moves),
        (Item::ToBottom, moves),
        (Item::TakeOut, listed && picked > 0),
    ]
    .into_iter()
    .filter_map(|(item, offered)| offered.then_some(item))
    .collect()
}

/// How wide the longest of the numbers 1 to `count` is, in figures all as
/// wide as each other, as a row shows it: one figure for nine rows or fewer,
/// two for up to 99, and so on.
fn number_width(count: usize, theme: &Theme, window: &Window) -> Pixels {
    let figures: SharedString = "0".repeat(count.to_string().len()).into();
    let mut font = font(theme.font.clone());
    font.features = FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
    let run = TextRun {
        len: figures.len(),
        font,
        color: theme.text_muted,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let size = NUMBER_SIZE.to_pixels(window.rem_size());
    window
        .text_system()
        .shape_line(figures, size, &[run], None)
        .width
}

/// "3 files", or "1 file".
fn files(count: usize) -> String {
    match count {
        1 => "1 file".into(),
        count => format!("{count} files"),
    }
}

/// What runs along its window's top, over the rows, with how high it is:
/// where the app draws the window's decorations, the strip that moves the
/// window, with room for its buttons; else, on macOS, room for the traffic
/// lights; elsewhere nothing, the system's title bar above.
fn top(window: &Window) -> Option<(Div, Pixels)> {
    match title_bar(None, true, window) {
        Some(bar) => Some((bar, TOOLBAR_HEIGHT)),
        None => cfg!(target_os = "macos").then(|| (div().h(TOP), TOP)),
    }
}

/// The window's `background` down its top, fading out from `FADE_FROM` of
/// the way to nothing at its foot.
fn fade(background: Hsla) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(background, FADE_FROM),
        linear_color_stop(background.opacity(0.), 1.),
    )
}

/// Its window's title bar: none to see. On macOS the traffic lights sit
/// over the window's top, as in Settings. The title still names the window
/// in the Window menu.
fn titlebar(title: SharedString) -> TitlebarOptions {
    let mac = cfg!(target_os = "macos");
    TitlebarOptions {
        title: Some(title),
        appears_transparent: mac,
        traffic_light_position: mac.then_some(TRAFFIC_LIGHTS),
    }
}

/// Its window's title: the playlist of what the block is called.
fn title_of(block: &Block) -> SharedString {
    format!("Playlist — {}", block.header_title()).into()
}

#[cfg(test)]
#[path = "tests/playlist_window_view.rs"]
mod tests;
