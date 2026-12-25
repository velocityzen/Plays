//! Appearance: the theme, the icon's color, how windows lay out their
//! blocks, which panels show over the video, and the empty window's
//! screensaver.

use gpui::{App, Context, Window};

use super::form::{Group, Row, group, row, row_for, set, swatches_of};
use super::{Pane, SettingsView};
use crate::settings::fields::setting;
use crate::settings::{Settings, fields};
use ui::components::{Segmented, Switch};
use ui::motion;
use ui::theme::Theme;
use ui::theme::settings::APPEARANCE_COLOR;

pub(super) struct AppearancePane;

/// Where Plays' icon shows in the color picked (`app::icon`).
const ICON_SHOWN: &str = if cfg!(target_os = "macos") {
    "In the Dock and Finder"
} else {
    "In the desktop's launchers and docks"
};

impl Pane for AppearancePane {
    fn name(&self) -> &'static str {
        "Appearance"
    }

    fn icon(&self) -> &'static str {
        "appearance"
    }

    fn color(&self) -> u32 {
        APPEARANCE_COLOR
    }

    fn content(
        &self,
        _: &mut SettingsView,
        s: &Settings,
        _: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        vec![
            group(
                None,
                vec![
                    row_for(
                        &setting::THEME,
                        None,
                        Segmented::new("theme", &fields::THEMES, s.theme)
                            .on_select(|&v, _, cx| set(&setting::THEME, v, cx)),
                    ),
                    row_for(
                        &setting::ICON_COLOR,
                        Some(ICON_SHOWN.into()),
                        swatches_of(
                            "icon-color",
                            &setting::ICON_COLOR,
                            &fields::ICON_COLORS,
                            s.icon_color,
                            |color| color.gradient().1,
                        ),
                    ),
                ],
            ),
            group(
                Some("Windows"),
                vec![
                    row_for(
                        &setting::COLUMNS,
                        None,
                        Segmented::new("columns", &fields::COLUMNS, s.columns)
                            .on_select(|&v, _, cx| set(&setting::COLUMNS, v, cx)),
                    ),
                    row_for(
                        &setting::LOCK_TO_MEDIA,
                        Some("Resized, it keeps its videos' shapes, with no black bars".into()),
                        Switch::new("lock-to-media", s.lock_to_media)
                            .on_toggle(|&on, _, cx| set(&setting::LOCK_TO_MEDIA, on, cx)),
                    ),
                    row_for(
                        &setting::BLOCK_FOCUS,
                        None,
                        Segmented::new("block-focus", &fields::BLOCK_FOCUSES, s.block_focus)
                            .on_select(|&v, _, cx| set(&setting::BLOCK_FOCUS, v, cx)),
                    ),
                    row_for(
                        &setting::MARK_BLOCK_IN_FRONT,
                        Some(
                            "Its name glows in the accent color, in a window of several blocks"
                                .into(),
                        ),
                        Switch::new("mark-block-in-front", s.mark_block_in_front)
                            .on_toggle(|&on, _, cx| set(&setting::MARK_BLOCK_IN_FRONT, on, cx)),
                    ),
                    row_for(
                        &setting::CONTROLS,
                        None,
                        Segmented::new("controls", &fields::CONTROLS, s.controls)
                            .on_select(|&v, _, cx| set(&setting::CONTROLS, v, cx)),
                    ),
                    row_for(
                        &setting::CONTROLS_SIZE,
                        Some("Compact, they sit in the middle, at the bottom".into()),
                        Segmented::new("controls-size", &fields::CONTROLS_SIZES, s.controls_size)
                            .on_select(|&v, _, cx| set(&setting::CONTROLS_SIZE, v, cx)),
                    ),
                    row_for(
                        &setting::PANELS,
                        Some(
                            "How the controls, notes, menus and sheets show what's under them"
                                .into(),
                        ),
                        Segmented::new("panels", &fields::PANELS, s.panels)
                            .on_select(|&v, _, cx| set(&setting::PANELS, v, cx)),
                    ),
                ]
                .into_iter()
                .chain(file_name_rows(s))
                .chain([row_for(
                    &setting::FLOAT_ON_TOP,
                    None,
                    Segmented::new("float-on-top", &fields::FLOATING, s.float_on_top)
                        .on_select(|&v, _, cx| set(&setting::FLOAT_ON_TOP, v, cx)),
                )])
                .chain(cfg!(target_os = "macos").then(|| full_screen_row(s)))
                .chain([black_out_row(s), launch_row(s), quit_row(s)])
                .chain(
                    cfg!(target_os = "macos")
                        .then(|| menu_bar_rows(s))
                        .into_iter()
                        .flatten(),
                )
                .collect(),
            ),
            group(Some("Over the video"), over_video_rows(s)),
            group(Some("Empty window"), screensaver_rows(s, cx)),
        ]
    }
}

/// How much of a file's name shows in its block's top bar, and its details.
fn file_name_rows(s: &Settings) -> [Row; 2] {
    [
        row_for(
            &setting::FILE_NAMES,
            Some(
                "In each block's top bar. Short of room, the details go first, then the \
                 extension, then the name"
                    .into(),
            ),
            Segmented::new("file-names", &fields::FILE_NAMES, s.file_names)
                .on_select(|&v, _, cx| set(&setting::FILE_NAMES, v, cx)),
        ),
        row_for(
            &setting::FILE_DETAILS,
            Some("The picture's size, frame rate and codecs, beside the name".into()),
            Switch::new("file-details", s.file_details)
                .on_toggle(|&on, _, cx| set(&setting::FILE_DETAILS, on, cx)),
        ),
    ]
}

/// Each panel over the video on or off: its name, what it is, and its
/// setting, whose key is its switch's id.
fn over_video_rows(s: &Settings) -> Vec<Row> {
    let shown = s.over_video;
    [
        (
            "Controls",
            "The seek bar and buttons at the bottom.",
            &setting::OVER_VIDEO_CONTROLS,
            shown.controls,
        ),
        (
            "Top bar",
            "The file's name and buttons at the top.",
            &setting::OVER_VIDEO_TOP_BAR,
            shown.top_bar,
        ),
        (
            "Switcher",
            "The reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked.",
            &setting::OVER_VIDEO_TRACK_SWITCHER,
            shown.track_switcher,
        ),
        (
            "Notes",
            "What a shortcut changed, like the volume. Notes on what's wrong still show.",
            &setting::OVER_VIDEO_NOTES,
            shown.notes,
        ),
    ]
    .into_iter()
    .map(|(name, hint, field, on)| {
        row(
            name,
            Some(hint.into()),
            Switch::new(field.key.as_ref(), on).on_toggle(move |&on, _, cx| set(field, on, cx)),
        )
    })
    .collect()
}

/// The screensaver on or off and, on, how long the window rests first;
/// and, motion reduced, why it doesn't start.
fn screensaver_rows(s: &Settings, cx: &App) -> Vec<Row> {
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
            Segmented::new(
                "screensaver-minutes",
                &fields::SCREENSAVER_MINUTES,
                s.screensaver_minutes,
            )
            .on_select(|&v, _, cx| set(&setting::SCREENSAVER_MINUTES, v, cx)),
        )
    });
    [switch].into_iter().chain(after).collect()
}

/// The other screens in black while a window is full screen.
fn black_out_row(s: &Settings) -> Row {
    row_for(
        &setting::BLACK_OUT_SCREENS,
        Some(
            "While a window is full screen. Moving the mouse onto one, or \
             clicking it, shows it until the mouse rests there."
                .into(),
        ),
        Switch::new("black-out", s.black_out_screens)
            .on_toggle(|&on, _, cx| set(&setting::BLACK_OUT_SCREENS, on, cx)),
    )
}

/// An empty window as Plays launches with nothing to open, or none.
fn launch_row(s: &Settings) -> Row {
    row_for(
        &setting::EMPTY_WINDOW_AT_LAUNCH,
        None,
        Switch::new("empty-window-at-launch", s.empty_window_at_launch)
            .on_toggle(|&on, _, cx| set(&setting::EMPTY_WINDOW_AT_LAUNCH, on, cx)),
    )
}

/// Quitting as the last player window closes, or running on with none.
fn quit_row(s: &Settings) -> Row {
    row_for(
        &setting::QUIT_WITH_LAST_WINDOW,
        Some(
            if cfg!(target_os = "macos") {
                "Off, Plays keeps running with no window open, till it's quit, and a \
                 window closes with the last file closed in it"
            } else {
                "Off, Plays keeps running with no window open, for the command line, till \
                 it's quit, and a window closes with the last file closed in it"
            }
            .into(),
        ),
        Switch::new("quit-with-last-window", s.quit_with_last_window)
            .on_toggle(|&on, _, cx| set(&setting::QUIT_WITH_LAST_WINDOW, on, cx)),
    )
}

/// Running on with no window open, the icon in the menu bar; and, with it,
/// leaving the Dock.
fn menu_bar_rows(s: &Settings) -> impl Iterator<Item = Row> + use<> {
    let icon = (!s.quit_with_last_window).then(|| {
        row_for(
            &setting::MENU_BAR_ICON,
            Some("An icon whose menu controls what plays, while Plays runs".into()),
            Switch::new("menu-bar-icon", s.menu_bar_icon)
                .on_toggle(|&on, _, cx| set(&setting::MENU_BAR_ICON, on, cx)),
        )
    });
    let dock = s.in_menu_bar().then(|| {
        row_for(
            &setting::HIDE_FROM_DOCK,
            Some("While no window is open. With one open, Plays is in the Dock".into()),
            Switch::new("hide-from-dock", s.hide_from_dock)
                .on_toggle(|&on, _, cx| set(&setting::HIDE_FROM_DOCK, on, cx)),
        )
    });
    icon.into_iter().chain(dock)
}

/// Full screen in a Space of its own, as macOS has it, or over the screen
/// the window is on.
fn full_screen_row(s: &Settings) -> Row {
    row_for(
        &setting::FULL_SCREEN,
        Some(
            "Over the screen leaves the other screens as they are, and goes in \
             and out at once."
                .into(),
        ),
        Segmented::new("full-screen", &fields::FULL_SCREENS, s.full_screen)
            .on_select(|&v, _, cx| set(&setting::FULL_SCREEN, v, cx)),
    )
}

#[cfg(test)]
#[path = "tests/appearance_view.rs"]
mod tests;
