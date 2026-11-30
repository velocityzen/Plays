//! The Settings window: a sidebar of panes, and the pane picked. Each pane
//! is in its own file, with the name and icon the sidebar shows for it.

mod about;
mod appearance;
mod audio;
mod casting;
mod command_line;
mod default_player;
mod file;
mod form;
mod hotkeys;
mod languages;
mod music;
mod playback;
mod screenshots;
mod subtitles;
#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
mod video;

pub use about::{NAME as ABOUT, ffmpeg_version};
pub use default_player::NAME as DEFAULT_PLAYER;
pub use languages::bind_keys;
pub use subtitles::installed_fonts;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Div, FocusHandle, Font, Global, KeyDownEvent, Pixels, Point,
    ScrollHandle, SharedString, Subscription, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, div, font, rgb, white,
};

use super::APP_ID;
use super::components::Icon;
use super::displays;
use super::frame::framed;
use super::theme::layout::{SETTINGS_WINDOW_MIN_SIZE, SETTINGS_WINDOW_SIZE, TRAFFIC_LIGHTS};
use super::theme::settings::{
    SIDEBAR_ROW_HEIGHT, SIDEBAR_TOP, SIDEBAR_TOP_MAC, SIDEBAR_WIDTH, TITLE_HEIGHT,
};
use super::theme::text::TextStyle;
use super::theme::{Theme, radius};
use super::title_bar::{Controls, drawn_by_app, moves_window, window_buttons};
use super::workspace::{
    float_with_players, note_settings_place, save_settings_place, settings_place,
};
use crate::api::socket::NotListening;
use crate::cast::Casting;
use crate::settings::Settings;

/// A pane of the Settings window, and its entry in the sidebar.
trait Pane {
    /// Its name, in the sidebar and as the pane's title.
    fn name(&self) -> &'static str;

    /// Its icon, in its color in the sidebar.
    fn icon(&self) -> &'static str;

    /// The icon's color, from `theme::settings`.
    fn color(&self) -> u32;

    /// Its groups of rows, which scroll.
    fn content(
        &self,
        view: &mut SettingsView,
        settings: &Settings,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<AnyElement>;

    /// What stays in view above the rows while they scroll.
    fn header(&self, _settings: &Settings, _theme: &Theme) -> Option<AnyElement> {
        None
    }

    /// A key pressed while the pane shows.
    fn key_down(
        &self,
        _view: &mut SettingsView,
        _event: &KeyDownEvent,
        _cx: &mut Context<SettingsView>,
    ) {
    }

    /// Another pane is picked: close what was left open in this one.
    fn leave(&self, _view: &mut SettingsView) {}
}

/// The panes, in the sidebar's order.
const PANES: [&dyn Pane; 12] = [
    &appearance::AppearancePane,
    &playback::PlaybackPane,
    &subtitles::SubtitlesPane,
    &video::VideoPane,
    &audio::AudioPane,
    &music::MusicPane,
    &casting::CastingPane,
    &screenshots::ScreenshotsPane,
    &hotkeys::HotkeysPane,
    &default_player::DefaultPlayerPane,
    &command_line::CommandLinePane,
    &about::AboutPane,
];

pub struct SettingsView {
    focus_handle: FocusHandle,
    /// The pane showing, in `PANES`.
    pane: usize,
    /// Whether each slider is being dragged, by its id.
    drags: HashMap<&'static str, Rc<Cell<bool>>>,
    font_menu: subtitles::FontMenu,
    /// Whether the menu of audio outputs is open.
    device_menu: bool,
    /// The menu of languages to add to a list, while it's open.
    language_menu: Option<languages::Menu>,
    /// Whether the settings file's menu is open.
    file_menu: bool,
    default_player: default_player::State,
    recording: hotkeys::Recording,
    /// Where the pane showing is scrolled to.
    scroll: ScrollHandle,
    /// The credit in About whose license shows.
    license: Option<SharedString>,
    /// Shows the protocols and devices in Casting as they change, and
    /// why Plays doesn't answer the command line.
    _globals: [Subscription; 2],
    /// Notes where the window is as it moves and is resized, and saves it
    /// once it closes.
    _place: [Subscription; 2],
}

/// The Settings window, once it has been opened.
struct SettingsWindow(WindowHandle<SettingsView>);
impl Global for SettingsWindow {}

impl SettingsView {
    /// Bring the Settings window to the front, opening it if it isn't open:
    /// where it was last, at its size, or centered on the display in use
    /// (`displays::in_use`) the first time, or with its display gone.
    pub fn open_window(cx: &mut App) {
        if let Some(handle) = cx.try_global::<SettingsWindow>().map(|open| open.0)
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        let last = settings_place(cx);
        let (display, bounds, kept) = match last.as_ref().and_then(|last| last.on_its_display(cx)) {
            Some((display, bounds)) => (Some(display), bounds, true),
            None => {
                let display = displays::in_use(cx);
                let size = last.map_or(SETTINGS_WINDOW_SIZE, |last| last.bounds().size);
                (display, Bounds::centered(display, size, cx), false)
            }
        };
        // On macOS the sidebar runs up under the traffic lights, as in System
        // Settings.
        let mac = cfg!(target_os = "macos");
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: display,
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
                .update(cx, |view, _, cx| {
                    view.show(index);
                    cx.notify();
                })
                .ok();
        }
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle);
        Self {
            focus_handle,
            pane: 0,
            drags: HashMap::new(),
            font_menu: subtitles::FontMenu::default(),
            device_menu: false,
            language_menu: None,
            file_menu: false,
            default_player: default_player::State::default(),
            recording: hotkeys::Recording::default(),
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
        }
    }

    /// Show the pane `index` in `PANES`, at its top.
    fn show(&mut self, index: usize) {
        PANES[self.pane].leave(self);
        self.pane = index;
        self.scroll.set_offset(Point::default());
    }

    /// Whether the slider `id` is being dragged, which it keeps between
    /// frames.
    fn drag(&mut self, id: &'static str) -> Rc<Cell<bool>> {
        self.drags.entry(id).or_default().clone()
    }

    /// The panes, and the settings file at the foot.
    fn render_sidebar(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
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
                    .superellipse(radius::FRAME)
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show(index);
                        cx.notify();
                    }))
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
            .child(file::file_menu(self, theme, cx))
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
        // Where the title's line is, and the window's buttons on it, and
        // how tall: in line with the traffic lights on macOS; elsewhere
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
            .gap_5()
            .px_5()
            .pt_2()
            .pb_5()
            .children(pane.content(self, &settings, &theme, window, cx));

        let body = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                // The window's title bar where the app draws its
                // decorations.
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
                    .when(app_drawn, |this| {
                        this.child(
                            window_buttons(Controls::ALL, &theme, |_, window, _| {
                                window.remove_window();
                            })
                            .mt(title_top)
                            .h(title_line)
                            .pr_2(),
                        )
                    }),
            )
            .when_some(pane.header(&settings, &theme), |this, header| {
                this.child(div().flex_none().px_5().pt_2().pb_1().child(header))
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
            .on_key_down(
                cx.listener(|this, event, _, cx| PANES[this.pane].key_down(this, event, cx)),
            )
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .child(self.render_sidebar(&theme, cx))
            .child(body);
        framed(root, true, window, &theme)
    }
}
