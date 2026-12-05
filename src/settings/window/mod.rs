//! The Settings window: a sidebar of panes, and the pane picked. Each pane
//! is drawn in a file of its own, `<pane>_view.rs`, with the name and icon
//! the sidebar shows for it; what a pane decides is apart from its
//! drawing, in a file of its own (`languages`, `default_player`, `file`).

mod about_view;
mod appearance_view;
mod audio_view;
mod casting_view;
mod command_line_view;
mod default_player;
mod default_player_view;
mod file;
mod file_view;
mod form;
mod hotkeys_view;
mod languages;
mod languages_view;
mod music_view;
mod playback_view;
mod screenshots_view;
mod settings_view;
mod subtitles_view;
mod video_view;

pub use about_view::{NAME as ABOUT, ffmpeg_version};
pub use default_player_view::NAME as DEFAULT_PLAYER;
pub use languages_view::bind_keys;
pub use settings_view::SettingsView;
pub use subtitles_view::installed_fonts;

use gpui::{AnyElement, Context, KeyDownEvent, Window};

use crate::settings::Settings;
use crate::ui::theme::Theme;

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
    fn header(
        &self,
        _view: &SettingsView,
        _settings: &Settings,
        _theme: &Theme,
    ) -> Option<AnyElement> {
        None
    }

    /// It's picked, in the sidebar or by opening Settings at it.
    fn enter(
        &self,
        _view: &mut SettingsView,
        _window: &mut Window,
        _cx: &mut Context<SettingsView>,
    ) {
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
    &appearance_view::AppearancePane,
    &playback_view::PlaybackPane,
    &subtitles_view::SubtitlesPane,
    &video_view::VideoPane,
    &audio_view::AudioPane,
    &music_view::MusicPane,
    &casting_view::CastingPane,
    &screenshots_view::ScreenshotsPane,
    &hotkeys_view::HotkeysPane,
    &default_player_view::DefaultPlayerPane,
    &command_line_view::CommandLinePane,
    &about_view::AboutPane,
];
