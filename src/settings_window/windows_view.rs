//! The Windows pane: the layout of blocks, full screen, what happens without a
//! window, and the screensaver of an empty window.

use gpui::{Context, Window};

use super::form::{Group, Row, group, row_for, select, set};
use super::{Pane, SettingsView};
use crate::settings::fields::setting;
use crate::settings::{Settings, fields};
use ui::components::{Segmented, Switch};
use ui::motion;
use ui::theme::Theme;
use ui::theme::settings::WINDOWS_COLOR;

pub(super) struct WindowsPane;

impl Pane for WindowsPane {
    fn name(&self) -> &'static str {
        "Windows"
    }

    fn icon(&self) -> &'static str {
        "window"
    }

    fn color(&self) -> u32 {
        WINDOWS_COLOR
    }

    fn content(
        &self,
        view: &mut SettingsView,
        s: &Settings,
        _: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        vec![
            group(Some("Layout"), layout_rows(s)),
            group(Some("Full screen"), full_screen_rows(s)),
            group(Some("Launch and quit"), launch_rows(s)),
            group(Some("Empty window"), screensaver_rows(view, s, cx)),
        ]
    }
}

/// How a window lays out its blocks, and which of them it focuses.
fn layout_rows(s: &Settings) -> Vec<Row> {
    vec![
        row_for(
            &setting::COLUMNS,
            None,
            Segmented::new("columns", &fields::COLUMNS, s.columns)
                .on_select(|&v, _, cx| set(&setting::COLUMNS, v, cx)),
        ),
        row_for(
            &setting::LOCK_TO_MEDIA,
            Some("Resizing keeps the shape of the video, with no black bars".into()),
            Switch::new("lock-to-media", s.lock_to_media)
                .on_toggle(|&on, _, cx| set(&setting::LOCK_TO_MEDIA, on, cx)),
        ),
        row_for(
            &setting::FLOAT_ON_TOP,
            None,
            Segmented::new("float-on-top", &fields::FLOATING, s.float_on_top)
                .on_select(|&v, _, cx| set(&setting::FLOAT_ON_TOP, v, cx)),
        ),
        row_for(
            &setting::BLOCK_FOCUS,
            None,
            Segmented::new("block-focus", &fields::BLOCK_FOCUSES, s.block_focus)
                .on_select(|&v, _, cx| set(&setting::BLOCK_FOCUS, v, cx)),
        ),
        row_for(
            &setting::MARK_BLOCK_IN_FRONT,
            None,
            Switch::new("mark-block-in-front", s.mark_block_in_front)
                .on_toggle(|&on, _, cx| set(&setting::MARK_BLOCK_IN_FRONT, on, cx)),
        )
        .found_by(["highlight", "accent"]),
    ]
}

/// On macOS, full screen in a Space of its own or over the screen the
/// window is on; and the other screens in black meanwhile.
fn full_screen_rows(s: &Settings) -> Vec<Row> {
    let mode = cfg!(target_os = "macos").then(|| {
        row_for(
            &setting::FULL_SCREEN,
            Some("Over the screen opens at once and leaves other screens as they are".into()),
            Segmented::new("full-screen", &fields::FULL_SCREENS, s.full_screen)
                .on_select(|&v, _, cx| set(&setting::FULL_SCREEN, v, cx)),
        )
    });
    let black_out = row_for(
        &setting::BLACK_OUT_SCREENS,
        None,
        Switch::new("black-out", s.black_out_screens)
            .on_toggle(|&on, _, cx| set(&setting::BLACK_OUT_SCREENS, on, cx)),
    )
    .found_by(["monitors", "displays"]);
    mode.into_iter().chain([black_out]).collect()
}

/// The windows of the last time as Plays launches, or none; an empty window
/// with nothing to open or to bring back, or none; quitting as the last player
/// window closes, or running on with none; and on macOS, running on, the icon
/// in the menu bar and, with it, leaving the Dock.
fn launch_rows(s: &Settings) -> Vec<Row> {
    let mac = cfg!(target_os = "macos");
    let back = row_for(
        &setting::BRING_BACK_WINDOWS,
        Some("With their files and playlists, paused".into()),
        Switch::new("bring-back-windows", s.bring_back_windows)
            .on_toggle(|&on, _, cx| set(&setting::BRING_BACK_WINDOWS, on, cx)),
    );
    let launch = row_for(
        &setting::EMPTY_WINDOW_AT_LAUNCH,
        (s.bring_back_windows).then(|| "If there are no windows to bring back".into()),
        Switch::new("empty-window-at-launch", s.empty_window_at_launch)
            .on_toggle(|&on, _, cx| set(&setting::EMPTY_WINDOW_AT_LAUNCH, on, cx)),
    );
    let quit = row_for(
        &setting::QUIT_WITH_LAST_WINDOW,
        Some("When off, Plays keeps running, and a window closes with its last file".into()),
        Switch::new("quit-with-last-window", s.quit_with_last_window)
            .on_toggle(|&on, _, cx| set(&setting::QUIT_WITH_LAST_WINDOW, on, cx)),
    );
    let icon = (mac && !s.quit_with_last_window).then(|| {
        row_for(
            &setting::MENU_BAR_ICON,
            None,
            Switch::new("menu-bar-icon", s.menu_bar_icon)
                .on_toggle(|&on, _, cx| set(&setting::MENU_BAR_ICON, on, cx)),
        )
    });
    let dock = (mac && s.in_menu_bar()).then(|| {
        row_for(
            &setting::HIDE_FROM_DOCK,
            Some("Plays then has no menu bar of its own, and ⌘⇥ skips it".into()),
            Switch::new("hide-from-dock", s.hide_from_dock)
                .on_toggle(|&on, _, cx| set(&setting::HIDE_FROM_DOCK, on, cx)),
        )
    });
    ([back, launch, quit].into_iter())
        .chain(icon)
        .chain(dock)
        .collect()
}

/// The screensaver on or off and, on, how long the window rests first;
/// and, motion reduced, why it doesn't start.
fn screensaver_rows(view: &SettingsView, s: &Settings, cx: &mut Context<SettingsView>) -> Vec<Row> {
    let switch = row_for(
        &setting::SCREENSAVER,
        motion::reduced(cx)
            .then(|| "It doesn't start while the system is set to reduce motion".into()),
        Switch::new("screensaver", s.screensaver)
            .on_toggle(|&on, _, cx| set(&setting::SCREENSAVER, on, cx)),
    );
    let after = s.screensaver.then(|| {
        row_for(
            &setting::SCREENSAVER_MINUTES,
            None,
            select(
                view,
                "screensaver-minutes",
                &setting::SCREENSAVER_MINUTES,
                &fields::SCREENSAVER_MINUTES,
                s.screensaver_minutes,
                cx,
            ),
        )
    });
    [switch].into_iter().chain(after).collect()
}

#[cfg(test)]
#[path = "tests/windows_view.rs"]
mod tests;
