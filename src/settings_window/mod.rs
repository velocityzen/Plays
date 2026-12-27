//! The Settings window, with a sidebar and the selected pane.
//!
//! Each pane is in its own file with the name `<pane>_view.rs`, together with
//! its name and its icon for the sidebar. The logic of a pane is in a separate
//! file without drawing code, such as `languages`, `default_player` and
//! `file`.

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
mod languages;
mod languages_view;
mod music_view;
mod place;
mod playback_view;
mod plays_on_plays_view;
mod screenshots_view;
mod search;
mod settings_view;
mod shortcuts_view;
mod subtitles_view;
mod video_view;
mod windows_view;

pub use about_view::NAME as ABOUT;
pub use default_player_view::NAME as DEFAULT_PLAYER;
pub use languages_view::bind_keys;
pub use settings_view::SettingsView;

use gpui::{AnyElement, Context, KeyDownEvent, Window};

use form::Group;

use crate::settings::Settings;
use ui::theme::Theme;

/// A pane of the Settings window, and its entry in the sidebar.
trait Pane {
    /// Its name, in the sidebar and as the pane's title.
    fn name(&self) -> &'static str;

    /// Its icon, in its color in the sidebar.
    fn icon(&self) -> &'static str;

    /// The icon's color, from `theme::settings`.
    fn color(&self) -> u32;

    /// Its groups of rows, which scroll, and which the search narrows.
    fn content(
        &self,
        view: &mut SettingsView,
        settings: &Settings,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group>;

    /// What stays in view above the rows while they scroll.
    fn header(
        &self,
        _view: &SettingsView,
        _settings: &Settings,
        _theme: &Theme,
    ) -> Option<AnyElement> {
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
const PANES: [&dyn Pane; 14] = [
    &appearance_view::AppearancePane,
    &windows_view::WindowsPane,
    &playback_view::PlaybackPane,
    &subtitles_view::SubtitlesPane,
    &video_view::VideoPane,
    &audio_view::AudioPane,
    &music_view::MusicPane,
    &casting_view::CastingPane,
    &plays_on_plays_view::PlaysOnPlaysPane,
    &screenshots_view::ScreenshotsPane,
    &shortcuts_view::ShortcutsPane,
    &default_player_view::DefaultPlayerPane,
    &command_line_view::CommandLinePane,
    &about_view::AboutPane,
];
