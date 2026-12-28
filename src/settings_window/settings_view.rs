//! The main view of the Settings window: the search field, the sidebar, the
//! selected pane, and the state that the panes keep between two frames.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Div, Entity, FocusHandle, Focusable as _, Font, Global, KeyDownEvent,
    Pixels, Point, ScrollHandle, SharedString, Subscription, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions, div, font, rgb, white,
};

use super::form::{Group, TypedField};
use super::place::{note_settings_place, save_settings_place, settings_place};
use super::search::{Finder, narrow};
use super::{PANES, default_player, file_view, languages_view, shortcuts_view, subtitles_view};
use crate::api::socket::NotListening;
use crate::block::{Edits, EqualizerView};
use crate::cast::{AppPlaysPairings, Casting};
use crate::player_window::float_with_players;
use crate::receiving::Receiving;
use crate::screens;
use crate::settings::Settings;
use ui::APP_ID;
use ui::components::{Icon, MenuFade};
use ui::focus::{self, KeyFocus};
use ui::frame::{buttons_room, drawn_by_app, framed, moves_window};
use ui::text_input::{Edited, TextInput};
use ui::theme::controls::FOCUS_RING;
use ui::theme::layout::{SETTINGS_WINDOW_MIN_SIZE, SETTINGS_WINDOW_SIZE, TRAFFIC_LIGHTS};
use ui::theme::settings::{
    PANE_GAP, SIDEBAR_ROW_HEIGHT, SIDEBAR_TOP, SIDEBAR_TOP_MAC, SIDEBAR_WIDTH, TITLE_HEIGHT,
};
use ui::theme::text::TextStyle;
use ui::theme::{Theme, radius};

/// The main view of the Settings window.
pub struct SettingsView {
    pub(super) focus_handle: FocusHandle,
    /// The sidebar's, a tab stop on the pane showing, which ↑ and ↓
    /// change.
    sidebar_focus: FocusHandle,
    /// The pane showing, in `PANES`.
    pane: usize,
    /// The pane picked, which shows whenever the search finds something in
    /// it.
    picked: usize,
    /// What's typed to find settings by, over the panes.
    search: Entity<TextInput>,
    /// The panes the sidebar lists, in `PANES`: those with something
    /// found, all with nothing typed.
    listed: Vec<usize>,
    /// Whether each slider is being dragged, by its id.
    drags: HashMap<&'static str, Rc<Cell<bool>>>,
    /// The menu of each `form::select` opened, by its id.
    pub(super) selects: HashMap<&'static str, MenuFade>,
    pub(super) font_menu: subtitles_view::FontMenu,
    /// Whether the menu of audio outputs is open.
    pub(super) device_menu: MenuFade,
    /// The equalizer that new files start with.
    pub(super) equalizer: Entity<EqualizerView>,
    /// The menu of languages to add to a list, while it's open.
    pub(super) language_menu: Option<languages_view::Menu>,
    /// The field this Plays' name is typed in, once Plays on Plays shows.
    pub(super) receive_name: Option<TypedField>,
    /// The field the pattern of a playlist's rows is typed in, once it
    /// shows.
    pub(super) row_pattern: Option<TypedField>,
    /// Whether the settings file's menu is open.
    pub(super) file_menu: MenuFade,
    pub(super) default_player: default_player::State,
    pub(super) recording: shortcuts_view::Recording,
    /// Where the pane showing is scrolled to.
    scroll: ScrollHandle,
    /// Where the sidebar's panes are scrolled to, in a window too short
    /// for them all.
    sidebar_scroll: ScrollHandle,
    /// Another pane shows, whose row the sidebar scrolls to as it draws.
    pane_changed: bool,
    /// The credit in About whose license shows.
    pub(super) license: Option<SharedString>,
    /// Shows the protocols and devices in Casting as they change, other
    /// Plays and receiving in Plays on Plays, and why Plays doesn't answer
    /// the command line; and what's found as what's typed in the search
    /// changes.
    _shows: [Subscription; 5],
    /// Notes where the window is as it moves and is resized, and saves it
    /// once it closes.
    _place: [Subscription; 2],
    /// Stops Tab going through the window once it closes.
    _navigated: Subscription,
}

/// The Settings window, once it has been opened.
struct SettingsWindow(WindowHandle<SettingsView>);
impl Global for SettingsWindow {}

impl SettingsView {
    /// Opens the Settings window, or brings it to the front if it is open.
    ///
    /// The window has its last position and size. The first time, or if its
    /// screen is gone, it opens in the center of the current screen.
    pub fn open_window(cx: &mut App) {
        if let Some(handle) = cx.try_global::<SettingsWindow>().map(|open| open.0)
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        let last = settings_place(cx);
        let (screen, bounds, kept) = match last.as_ref().and_then(|last| last.on_its_screen(cx)) {
            Some((screen, bounds)) => (Some(screen), bounds, true),
            None => {
                let screen = screens::in_use(cx);
                let size = last.map_or(SETTINGS_WINDOW_SIZE, |last| last.bounds().size);
                (screen, Bounds::centered(screen, size, cx), false)
            }
        };
        // On macOS the sidebar runs up under the traffic lights, as in System
        // Settings.
        let mac = cfg!(target_os = "macos");
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: screen,
                keep_position: kept,
                titlebar: Some(TitlebarOptions {
                    title: Some("Plays Settings".into()),
                    appears_transparent: mac,
                    traffic_light_position: mac.then_some(TRAFFIC_LIGHTS),
                }),
                window_min_size: Some(SETTINGS_WINDOW_MIN_SIZE),
                app_id: Some(APP_ID.into()),
                focus: true,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Self::new(window, cx)),
        );
        match opened {
            Ok(handle) => {
                cx.set_global(SettingsWindow(handle));
                float_with_players(cx);
            }
            Err(err) => log::error!("could not open settings: {err:#}"),
        }
    }

    /// Opens the Settings window at the pane with this `name`, with an empty
    /// search field.
    pub fn open_at(name: &str, cx: &mut App) {
        Self::open_window(cx);
        let Some(index) = PANES.iter().position(|pane| pane.name() == name) else {
            return;
        };
        if let Some(handle) = cx.try_global::<SettingsWindow>().map(|open| open.0) {
            handle
                .update(cx, |view, window, cx| {
                    view.search.update(cx, |search, cx| search.set_text("", cx));
                    view.show(index, window);
                    cx.notify();
                })
                .ok();
        }
    }

    /// Creates the view.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle);
        focus::navigate(window, cx);
        let id = window.window_handle().window_id();
        let search = cx.new(|cx| TextInput::new("Search", cx).bare());
        // Each pane found shows from its top.
        let searched = cx.subscribe(&search, |view, _, _: &Edited, cx| {
            view.scroll.set_offset(Point::default());
            cx.notify();
        });
        Self {
            focus_handle,
            sidebar_focus: cx.focus_handle().tab_stop(true),
            pane: 0,
            picked: 0,
            search,
            listed: (0..PANES.len()).collect(),
            drags: HashMap::new(),
            selects: HashMap::new(),
            font_menu: subtitles_view::FontMenu::default(),
            device_menu: MenuFade::default(),
            equalizer: cx.new(|cx| EqualizerView::new(Edits::NewFiles, cx)),
            language_menu: None,
            receive_name: None,
            row_pattern: None,
            file_menu: MenuFade::default(),
            default_player: default_player::State::default(),
            recording: shortcuts_view::Recording::default(),
            scroll: ScrollHandle::new(),
            sidebar_scroll: ScrollHandle::new(),
            pane_changed: false,
            license: None,
            _shows: [
                cx.observe_global::<Casting>(|_, cx| cx.notify()),
                cx.observe_global::<Receiving>(|_, cx| cx.notify()),
                cx.observe_global::<AppPlaysPairings>(|_, cx| cx.notify()),
                cx.observe_global::<NotListening>(|_, cx| cx.notify()),
                searched,
            ],
            _place: [
                cx.observe_window_bounds(window, |_, window, cx| note_settings_place(window, cx)),
                cx.on_release(|_, cx| save_settings_place(cx)),
            ],
            _navigated: cx.on_release(move |_, cx| focus::forget(id, cx)),
        }
    }

    /// Show the pane `index` in `PANES`, at its top, the keys going to the
    /// window till the pane takes them, or staying in the sidebar, the
    /// pane taking none.
    fn show(&mut self, index: usize, window: &mut Window) {
        let in_sidebar = self.sidebar_focus.is_focused(window);
        self.picked = index;
        self.leave_for(index);
        window.focus(&self.focus_handle);
        if in_sidebar {
            window.focus(&self.sidebar_focus);
        }
    }

    /// Leave the pane showing for the pane `index` in `PANES`, at its top.
    fn leave_for(&mut self, index: usize) {
        PANES[self.pane].leave(self);
        self.pane = index;
        self.pane_changed = true;
        self.scroll.set_offset(Point::default());
    }

    /// The pane `by` after the one showing in the sidebar, or before it, as
    /// far as it lists panes.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.listed.iter().position(|&index| index == self.pane) else {
            return;
        };
        let to = at.saturating_add_signed(by).min(self.listed.len() - 1);
        if to != at {
            self.show(self.listed[to], window);
            cx.notify();
        }
    }

    /// The groups of the pane showing, narrowed to what the search finds,
    /// noting the panes it finds something in for the sidebar to list: the
    /// pane picked, if it finds something there, or else the first pane it
    /// finds something in; if nothing anywhere, there are none.
    fn found(
        &mut self,
        settings: &Settings,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Group> {
        let finder = Finder::new(self.search.read(cx).text());
        if finder.is_empty() {
            self.listed = (0..PANES.len()).collect();
            if self.pane != self.picked {
                self.leave_for(self.picked);
            }
            return PANES[self.pane].content(self, settings, theme, window, cx);
        }
        let mut found: Vec<(usize, Vec<Group>)> = Vec::new();
        for (index, pane) in PANES.iter().enumerate() {
            let groups = pane.content(self, settings, theme, window, cx);
            let groups = narrow(groups, &finder.under(pane.name()));
            if !groups.is_empty() {
                found.push((index, groups));
            }
        }
        self.listed = found.iter().map(|&(index, _)| index).collect();
        if found.is_empty() {
            return Vec::new();
        }
        let at = found
            .iter()
            .position(|&(index, _)| index == self.picked)
            .unwrap_or(0);
        let (index, groups) = found.swap_remove(at);
        if index != self.pane {
            self.leave_for(index);
        }
        groups
    }

    /// A key pressed in the window, after the pane showing had it: Tab and
    /// ⇧Tab go through the controls, ⌘[ and ⌘] (Ctrl elsewhere) to the
    /// pane before or after in the sidebar, ⌘F to the search, and Escape
    /// empties it; none while a shortcut is recorded.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let recording = self.recording.is_on();
        PANES[self.pane].key_down(self, event, cx);
        if recording {
            return;
        }
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        let command = modifiers.secondary() && !modifiers.shift;
        match key.key.as_str() {
            "tab" if !(modifiers.secondary() || modifiers.alt) => {
                focus::tab(!modifiers.shift, window, cx);
            }
            "[" if command => self.step(-1, window, cx),
            "]" if command => self.step(1, window, cx),
            "f" if command => {
                window.focus(&self.search.focus_handle(cx));
                focus::show_ring(window, cx);
            }
            "escape" if !modifiers.modified() && !self.search.read(cx).text().is_empty() => {
                self.search.update(cx, |search, cx| search.set_text("", cx));
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Whether the slider `id` is being dragged, which it keeps between
    /// frames.
    pub(super) fn drag(&mut self, id: &'static str) -> Rc<Cell<bool>> {
        self.drags.entry(id).or_default().clone()
    }

    /// Open the menu of the `form::select` `id`, or close it.
    pub(super) fn open_select(&mut self, id: &'static str, open: bool, cx: &mut Context<Self>) {
        self.selects.entry(id).or_default().set_open(open, cx);
        cx.notify();
    }

    /// The search, as tall as a pane's row, its text in the middle, on the
    /// same line as theirs.
    fn render_search(&self, theme: &Theme, window: &Window, cx: &App) -> impl IntoElement {
        let focused = self.search.focus_handle(cx).is_focused(window);
        div()
            .debug_selector(|| "settings-search".into())
            .flex_none()
            .flex()
            .items_center()
            .gap_1p5()
            .h(SIDEBAR_ROW_HEIGHT)
            .mb_2()
            .px_1p5()
            .superellipse(radius::ROW)
            .border_1()
            .border_color(if focused { theme.accent } else { theme.border })
            .bg(theme.background)
            .text_sm()
            .child(Icon::new("search").color(theme.text_muted))
            .child(div().flex_1().min_w_0().h_full().child(self.search.clone()))
    }

    /// The search, the panes it finds something in, scrolling between them
    /// where the window's too short for them all, and the settings file at
    /// the foot.
    fn render_sidebar(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Another pane showing, its row.
        if std::mem::take(&mut self.pane_changed)
            && let Some(at) = self.listed.iter().position(|&index| index == self.pane)
        {
            self.sidebar_scroll.scroll_to_item(at);
        }
        div()
            .flex_none()
            .w(SIDEBAR_WIDTH)
            .h_full()
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2p5()
            // Below the traffic lights, which sit over the sidebar on macOS.
            .pt(if cfg!(target_os = "macos") {
                SIDEBAR_TOP_MAC
            } else {
                SIDEBAR_TOP
            })
            .pb_2p5()
            .bg(theme.block)
            .border_r_1()
            .border_color(theme.border)
            .child(self.render_search(theme, window, cx))
            .child(
                div()
                    .id("settings-panes")
                    .debug_selector(|| "settings-panes".into())
                    .flex_1()
                    // Out as far as the rows' room for their ring, the
                    // rows where they were.
                    .m(-FOCUS_RING)
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll)
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(self.render_panes(theme, window, cx)),
            )
            .child(file_view::file_menu(self, theme, cx))
    }

    /// A row for each pane the sidebar lists, the one showing selected,
    /// each with room round it for the ring, which what scrolls would cut
    /// off: scrolled to, it's in sight with its ring. The rooms overlap,
    /// for the rows to be as far apart as without.
    fn render_panes(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<impl IntoElement> {
        self.listed
            .iter()
            .enumerate()
            .map(|(at, &index)| {
                let pane = PANES[index];
                let selected = index == self.pane;
                let name = pane.name();
                let row = div()
                    .id(name)
                    .debug_selector(move || format!("pane-{name}"))
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(SIDEBAR_ROW_HEIGHT)
                    .px_1p5()
                    .superellipse(radius::ROW)
                    .text_sm()
                    // As tall as the row, for the pane's title to sit on
                    // the first's baseline.
                    .line_height(SIDEBAR_ROW_HEIGHT)
                    .map(|this| {
                        if selected {
                            this.bg(theme.accent).text_color(white())
                        } else {
                            this.hover(|style| style.bg(theme.surface_hover))
                        }
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show(index, window);
                        cx.notify();
                    }))
                    // The pane showing is the sidebar's tab stop, ↑ and ↓
                    // going to the one before and after.
                    .when(selected, |this| {
                        this.key_focus(Some(&self.sidebar_focus), Some(radius::ROW), window, cx)
                            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                                let by = match event.keystroke.key.as_str() {
                                    _ if event.keystroke.modifiers.modified() => return,
                                    "up" => -1,
                                    "down" => 1,
                                    _ => return,
                                };
                                cx.stop_propagation();
                                this.step(by, window, cx);
                                focus::show_ring(window, cx);
                            }))
                    })
                    // White on the selected row, where the pane's color
                    // would sink into the accent.
                    .child(Icon::new(pane.icon()).color(if selected {
                        white()
                    } else {
                        rgb(pane.color()).into()
                    }))
                    .child(pane.name());
                div()
                    .p(FOCUS_RING)
                    .when(at > 0, |room| room.mt(-FOCUS_RING * 2.))
                    .child(row)
            })
            .collect()
    }
}

/// How much higher than the sidebar's first row's the pane's title's line
/// is centred for their baselines to meet: the bigger letters' baseline
/// lies further below their middle.
fn title_lift(theme: &Theme, window: &Window) -> Pixels {
    baseline_below_middle(TextStyle::text_title, theme, window)
        - baseline_below_middle(Styled::text_sm, theme, window)
}

/// How far below the middle of a line of text in `style` its baseline lies.
fn baseline_below_middle(style: fn(Div) -> Div, theme: &Theme, window: &Window) -> Pixels {
    let text = style(div()).text_style().clone().unwrap_or_default();
    let rem = window.rem_size();
    let size = text.font_size.map_or(rem, |size| size.to_pixels(rem));
    let font = Font {
        weight: text.font_weight.unwrap_or_default(),
        ..font(theme.font.clone())
    };
    let system = window.text_system();
    let id = system.resolve_font(&font);
    // The descent is below the baseline, so negative.
    (system.ascent(id, size) + system.descent(id, size)) / 2.
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let settings = cx.global::<Settings>().clone();
        let groups = self.found(&settings, &theme, window, cx);
        let index = self.pane;
        let pane = PANES[index];
        let pane_id = ("settings-pane", index);
        let app_drawn = drawn_by_app(window);
        // Where the title's line is, and how tall: in line with the
        // traffic lights on macOS; elsewhere over the search's, the
        // sidebar's first row, from its top, shorter by twice the lift for
        // their baselines to meet. Both lines start at the same pixel,
        // which a line moved by part of one wouldn't.
        let (title_top, title_line) = if cfg!(target_os = "macos") {
            ((TITLE_HEIGHT - SIDEBAR_ROW_HEIGHT) / 2., SIDEBAR_ROW_HEIGHT)
        } else {
            (
                SIDEBAR_TOP,
                SIDEBAR_ROW_HEIGHT - title_lift(&theme, window) * 2.,
            )
        };
        let none = self.listed.is_empty();
        let header = pane.header(self, &settings, &theme).filter(|_| !none);
        let rows = div()
            // Each pane scrolls on its own and opens at the top.
            .id(pane_id)
            .debug_selector(|| "settings-pane".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(PANE_GAP)
            .px_5()
            // Under what stays over them, the room is the header's, so
            // they're cut off as far under it as they start.
            .when(header.is_none(), |rows| rows.pt_2())
            .pb_5()
            .child(focus::reveal_from())
            .children(groups.into_iter().map(Group::into_element))
            .when(none, |rows| {
                rows.child(
                    div()
                        .debug_selector(|| "settings-none".into())
                        .text_sm()
                        .text_color(theme.text_muted)
                        .child("No settings found"),
                )
            })
            .child(focus::reveal_in(&self.scroll));

        let body = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                // The window's title bar where the app draws its
                // decorations, the frame's buttons at its end.
                div()
                    .flex_none()
                    .h(TITLE_HEIGHT)
                    .flex()
                    .child(
                        div()
                            .id("settings-title")
                            .debug_selector(|| "settings-title".into())
                            .flex_1()
                            .h_full()
                            .px_5()
                            .pt(title_top)
                            .text_title()
                            .line_height(title_line)
                            .child(pane.name())
                            .when(app_drawn, moves_window),
                    )
                    .pr(buttons_room(true, window)),
            )
            .when_some(header, |this, header| {
                this.child(
                    div().flex_none().px_5().pt_2().pb(PANE_GAP).child(
                        div()
                            .debug_selector(|| "settings-header".into())
                            .child(header),
                    ),
                )
            })
            .child(rows);

        let root = div()
            .id("settings")
            // Keys that work anywhere leave the ones pressed to record a
            // shortcut to it.
            .key_context(if self.recording.is_on() {
                "Settings Recording"
            } else {
                "Settings"
            })
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::key_down))
            // The mouse takes the ring away till keys move again.
            .capture_any_mouse_down(|_, window, cx| focus::hide_ring(window, cx))
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .relative()
            .child(self.render_sidebar(&theme, window, cx))
            .child(body)
            .children((self.equalizer).update(cx, |view, cx| view.name_sheet(cx)));
        framed(root, true, window, &theme)
    }
}

#[cfg(test)]
#[path = "tests/settings_view.rs"]
mod tests;
