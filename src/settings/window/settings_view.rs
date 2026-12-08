//! `SettingsView`, the Settings window's root: the sidebar of panes, the
//! pane picked under its title, and what the panes keep open between
//! frames.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Div, FocusHandle, Font, Global, KeyDownEvent, Pixels, Point,
    ScrollHandle, SharedString, Subscription, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, div, font, rgb, white,
};

use super::{PANES, default_player, file_view, hotkeys_view, languages_view, subtitles_view};
use crate::api::socket::NotListening;
use crate::cast::Casting;
use crate::player_window::{
    float_with_players, note_settings_place, save_settings_place, settings_place,
};
use crate::screens;
use crate::settings::Settings;
use crate::ui::APP_ID;
use crate::ui::components::{Icon, MenuFade};
use crate::ui::focus::{self, KeyFocus};
use crate::ui::frame::{buttons_room, drawn_by_app, framed, moves_window};
use crate::ui::theme::layout::{SETTINGS_WINDOW_MIN_SIZE, SETTINGS_WINDOW_SIZE, TRAFFIC_LIGHTS};
use crate::ui::theme::settings::{
    PANE_GAP, SIDEBAR_ROW_HEIGHT, SIDEBAR_TOP, SIDEBAR_TOP_MAC, SIDEBAR_WIDTH, TITLE_HEIGHT,
};
use crate::ui::theme::text::TextStyle;
use crate::ui::theme::{Theme, radius};

pub struct SettingsView {
    pub(super) focus_handle: FocusHandle,
    /// The sidebar's, a tab stop on the pane showing, which ↑ and ↓
    /// change.
    sidebar_focus: FocusHandle,
    /// The pane showing, in `PANES`.
    pane: usize,
    /// Whether each slider is being dragged, by its id.
    drags: HashMap<&'static str, Rc<Cell<bool>>>,
    pub(super) font_menu: subtitles_view::FontMenu,
    /// Whether the menu of audio outputs is open.
    pub(super) device_menu: MenuFade,
    /// The menu of languages to add to a list, while it's open.
    pub(super) language_menu: Option<languages_view::Menu>,
    /// Whether the settings file's menu is open.
    pub(super) file_menu: MenuFade,
    pub(super) default_player: default_player::State,
    pub(super) recording: hotkeys_view::Recording,
    pub(super) hotkeys_search: hotkeys_view::Search,
    /// Where the pane showing is scrolled to.
    scroll: ScrollHandle,
    /// The credit in About whose license shows.
    pub(super) license: Option<SharedString>,
    /// Shows the protocols and devices in Casting as they change, and
    /// why Plays doesn't answer the command line.
    _globals: [Subscription; 2],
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
    /// Bring the Settings window to the front, opening it if it isn't open:
    /// where it was last, at its size, or centered on the screen in use
    /// (`screens::in_use`) the first time, or with its screen gone.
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

    /// Bring the Settings window to the front at the pane named `name`.
    pub fn open_at(name: &str, cx: &mut App) {
        Self::open_window(cx);
        let Some(index) = PANES.iter().position(|pane| pane.name() == name) else {
            return;
        };
        if let Some(handle) = cx.try_global::<SettingsWindow>().map(|open| open.0) {
            handle
                .update(cx, |view, window, cx| {
                    view.show(index, window, cx);
                    cx.notify();
                })
                .ok();
        }
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle);
        focus::navigate(window, cx);
        let id = window.window_handle().window_id();
        Self {
            focus_handle,
            sidebar_focus: cx.focus_handle().tab_stop(true),
            pane: 0,
            drags: HashMap::new(),
            font_menu: subtitles_view::FontMenu::default(),
            device_menu: MenuFade::default(),
            language_menu: None,
            file_menu: MenuFade::default(),
            default_player: default_player::State::default(),
            recording: hotkeys_view::Recording::default(),
            hotkeys_search: hotkeys_view::Search::new(cx),
            scroll: ScrollHandle::new(),
            license: None,
            _globals: [
                cx.observe_global::<Casting>(|_, cx| cx.notify()),
                cx.observe_global::<NotListening>(|_, cx| cx.notify()),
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
    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let in_sidebar = self.sidebar_focus.is_focused(window);
        PANES[self.pane].leave(self);
        self.pane = index;
        self.scroll.set_offset(Point::default());
        window.focus(&self.focus_handle);
        PANES[index].enter(self, window, cx);
        if in_sidebar {
            window.focus(&self.sidebar_focus);
        }
    }

    /// The pane `by` after the one showing, or before it, as far as there
    /// are panes.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.pane.saturating_add_signed(by).min(PANES.len() - 1);
        if index != self.pane {
            self.show(index, window, cx);
            cx.notify();
        }
    }

    /// A key pressed in the window, after the pane showing had it: Tab and
    /// ⇧Tab go through the controls, and ⌘[ and ⌘] (Ctrl elsewhere) to
    /// the pane before or after; none while a shortcut is recorded.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let recording = self.recording.is_on();
        PANES[self.pane].key_down(self, event, cx);
        if recording {
            return;
        }
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        match key.key.as_str() {
            "tab" if !(modifiers.secondary() || modifiers.alt) => {
                focus::tab(!modifiers.shift, window, cx);
            }
            "[" if modifiers.secondary() && !modifiers.shift => self.step(-1, window, cx),
            "]" if modifiers.secondary() && !modifiers.shift => self.step(1, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Whether the slider `id` is being dragged, which it keeps between
    /// frames.
    pub(super) fn drag(&mut self, id: &'static str) -> Rc<Cell<bool>> {
        self.drags.entry(id).or_default().clone()
    }

    /// The panes, and the settings file at the foot.
    fn render_sidebar(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
            .children(PANES.iter().enumerate().map(|(index, pane)| {
                let selected = index == self.pane;
                let name = pane.name();
                div()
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
                        this.show(index, window, cx);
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
                                focus::moved(window, cx);
                            }))
                    })
                    // White on the selected row, where the pane's color
                    // would sink into the accent.
                    .child(Icon::new(pane.icon()).color(if selected {
                        white()
                    } else {
                        rgb(pane.color()).into()
                    }))
                    .child(pane.name())
            }))
            .child(div().flex_1())
            .child(file_view::file_menu(self, theme, cx))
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
        let index = self.pane;
        let pane = PANES[index];
        let pane_id = ("settings-pane", index);
        let app_drawn = drawn_by_app(window);
        // Where the title's line is, and how tall: in line with the
        // traffic lights on macOS; elsewhere
        // over the sidebar's first row's, from its top, shorter by twice
        // the lift for their baselines to meet. Both lines start at the
        // same pixel, which a line moved by part of one wouldn't.
        let (title_top, title_line) = if cfg!(target_os = "macos") {
            ((TITLE_HEIGHT - SIDEBAR_ROW_HEIGHT) / 2., SIDEBAR_ROW_HEIGHT)
        } else {
            (
                SIDEBAR_TOP,
                SIDEBAR_ROW_HEIGHT - title_lift(&theme, window) * 2.,
            )
        };
        let header = pane.header(self, &settings, &theme);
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
            .children(pane.content(self, &settings, &theme, window, cx))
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
            .capture_any_mouse_down(|_, window, cx| focus::pressed(window, cx))
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .child(self.render_sidebar(&theme, window, cx))
            .child(body);
        framed(root, true, window, &theme)
    }
}

#[cfg(test)]
#[path = "tests/settings_view.rs"]
mod tests;
