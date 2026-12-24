//! Playback: what files do when they open, several at once too, how far
//! seeking goes, and the seek bar: its frame preview, chapters and the
//! time under it; and what a playlist's rows say of their files.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Corner, KeyDownEvent, SharedString, Window, div, point};

use super::form::{Group, Row, TypedField, group, percent_slider, row_for, set};
use super::{Pane, SettingsView};
use crate::pattern::{self, Pattern};
use crate::progress::{self, KEEP_DAYS};
use crate::settings::fields::setting;
use crate::settings::{RowFormat, Settings, fields};
use media::{Source, Tags};
use ui::components::{Button, MenuRow, Panel, Popover, Segmented, Switch};
use ui::theme::Theme;
use ui::theme::menu;
use ui::theme::settings::{MENU_TOP, PLAYBACK_COLOR, ROW_FORMAT_WIDTH, ROW_PATTERN_WIDTH};

pub(super) struct PlaybackPane;

impl Pane for PlaybackPane {
    fn name(&self) -> &'static str {
        "Playback"
    }

    fn icon(&self) -> &'static str {
        "play"
    }

    fn color(&self) -> u32 {
        PLAYBACK_COLOR
    }

    fn content(
        &self,
        view: &mut SettingsView,
        s: &Settings,
        _: &Theme,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        let playlist = playlist_rows(view, s, window, cx);
        vec![
            group(
                None,
                vec![
                    row_for(
                        &setting::AUTOPLAY,
                        None,
                        Switch::new("autoplay", s.autoplay)
                            .on_toggle(|&on, _, cx| set(&setting::AUTOPLAY, on, cx)),
                    ),
                    row_for(
                        &setting::SEVERAL_FILES,
                        Some(
                            "Opened or dropped at once, or a folder's: a block each, all \
                             playing, one block playing them in turn, or a window each. More \
                             than 32 always play in turn"
                                .into(),
                        ),
                        Segmented::new("several-files", &fields::SEVERAL_FILES, s.several_files)
                            .on_select(|&v, _, cx| set(&setting::SEVERAL_FILES, v, cx)),
                    ),
                    row_for(
                        &setting::OPEN_IN_NEW_WINDOW,
                        Some(
                            "Each time, unless the window in front is empty. Files dropped on \
                             a window play in that window"
                                .into(),
                        ),
                        Switch::new("open-in-new-window", s.open_in_new_window)
                            .on_toggle(|&on, _, cx| set(&setting::OPEN_IN_NEW_WINDOW, on, cx)),
                    ),
                    row_for(
                        &setting::PLAY_NEXT_EPISODE,
                        Some(
                            "A video's, once it ends: the file in its folder numbered one more"
                                .into(),
                        ),
                        Switch::new("next-episode", s.play_next_episode)
                            .on_toggle(|&on, _, cx| set(&setting::PLAY_NEXT_EPISODE, on, cx)),
                    ),
                    row_for(
                        &setting::NEXT_EPISODE_COUNTDOWN,
                        Some(
                            "Over a video's last seconds, before its next episode or the next \
                             file in its playlist plays"
                                .into(),
                        ),
                        Switch::new("countdown", s.next_episode_countdown)
                            .on_toggle(|&on, _, cx| set(&setting::NEXT_EPISODE_COUNTDOWN, on, cx)),
                    ),
                    gapless_row(s),
                    row_for(
                        &setting::LOOP_BY_DEFAULT,
                        None,
                        Switch::new("loop", s.loop_by_default)
                            .on_toggle(|&on, _, cx| set(&setting::LOOP_BY_DEFAULT, on, cx)),
                    ),
                    resume_row(s),
                    resume_in_playlists_row(s),
                    row_for(
                        &setting::DEFAULT_VOLUME,
                        None,
                        percent_slider(
                            view,
                            "default-volume",
                            &setting::DEFAULT_VOLUME,
                            s.default_volume(),
                        ),
                    ),
                    row_for(
                        &setting::SEEK_STEP_SECONDS,
                        None,
                        Segmented::new("seek-step", &fields::SEEK_STEPS, s.seek_step_seconds)
                            .on_select(|&v, _, cx| set(&setting::SEEK_STEP_SECONDS, v, cx)),
                    ),
                    row_for(
                        &setting::LIVE_RECORDING_MEGABYTES,
                        Some(
                            "As much as is kept to seek back and pause in: in the cache \
                             folder, gone as the stream closes"
                                .into(),
                        ),
                        Segmented::new(
                            "live-recording",
                            &fields::LIVE_RECORDINGS,
                            s.live_recording_megabytes,
                        )
                        .on_select(|&v, _, cx| set(&setting::LIVE_RECORDING_MEGABYTES, v, cx)),
                    ),
                ],
            ),
            group(Some("Seek bar"), seek_bar_rows(s)),
            group(Some("Playlist"), playlist),
        ]
    }

    /// Return takes the pattern typed.
    fn key_down(
        &self,
        view: &mut SettingsView,
        event: &KeyDownEvent,
        cx: &mut Context<SettingsView>,
    ) {
        if event.keystroke.key == "enter" {
            take_pattern(view, cx);
        }
    }
}

/// What the rows of a playlist's window say of their files, with how one
/// shows; and, for Custom, the field its pattern is typed in.
fn playlist_rows(
    view: &mut SettingsView,
    s: &Settings,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Vec<Row> {
    let rows = &s.playlist_rows;
    let custom = rows.format == RowFormat::Custom;
    let format = row_for(
        &setting::PLAYLIST_ROWS_FORMAT,
        Some(match custom {
            true => format!(
                "In the pattern, {} stand for what a file's tags say. What they don't say is \
                 left out",
                pattern::tags()
            )
            .into(),
            false => such_as(rows.pattern()),
        }),
        format_picker(view, rows.format, cx),
    )
    .found_by(["tags", "pattern", "title", "artist", "album"]);
    if !custom {
        return vec![format];
    }
    let field = (view.row_pattern)
        .get_or_insert_with(|| TypedField::new("{file}", take_pattern, window, cx));
    let input = field.show(&rows.pattern, cx);
    let pattern = row_for(
        &setting::PLAYLIST_ROWS_PATTERN,
        Some(such_as(field.typed(cx))),
        div()
            .debug_selector(|| "playlist-pattern".into())
            .w(ROW_PATTERN_WIDTH)
            .flex_none()
            .child(input),
    );
    vec![format, pattern]
}

/// The button that shows the format picked and opens the menu of them.
fn format_picker(
    view: &SettingsView,
    picked: RowFormat,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let name = (fields::ROW_FORMATS.iter())
        .find(|(format, _)| *format == picked)
        .map_or("", |(_, name)| name);
    Popover::new(
        "playlist-rows-backdrop",
        Button::new("playlist-rows", name)
            .icon_right("chevron-up-down")
            .w(ROW_FORMAT_WIDTH)
            .on_click(cx.listener(|view, _, _, cx| {
                view.row_format_menu.set_open(true, cx);
                cx.notify();
            })),
    )
    .anchor(Corner::TopRight, point(ROW_FORMAT_WIDTH, MENU_TOP))
    .when(view.row_format_menu.drawn(cx), |this| {
        this.menu(format_menu(picked, cx), view.row_format_menu)
    })
    .on_dismiss(cx.listener(|view, _, _, cx| {
        view.row_format_menu.set_open(false, cx);
        cx.notify();
    }))
    .into_any_element()
}

fn format_menu(picked: RowFormat, cx: &mut Context<SettingsView>) -> impl IntoElement {
    let rows = fields::ROW_FORMATS.map(|(format, name)| {
        MenuRow::new(SharedString::from(format!("playlist-rows-{name}")), name)
            .checked(format == picked)
            .mx_1()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.row_format_menu.set_open(false, cx);
                set(&setting::PLAYLIST_ROWS_FORMAT, format, cx);
                cx.notify();
            }))
    });
    Panel::new()
        .occlude()
        .w(ROW_FORMAT_WIDTH)
        .py(menu::PADDING)
        .children(rows)
}

/// A song's file as it shows by `pattern`, to see what it does.
fn such_as(pattern: &str) -> SharedString {
    let file = Source::File("03 Teardrop.flac".into());
    let said = |text: &str| Some(text.to_owned());
    let tags = Tags {
        title: said("Teardrop"),
        artist: said("Massive Attack"),
        album: said("Mezzanine"),
        album_artist: said("Massive Attack"),
        track: Some(3),
        disc: Some(1),
        year: Some(1998),
    };
    let line = Pattern::new(pattern).line(&file, &tags);
    format!("Such as: {}", pattern::text(&line)).into()
}

/// Take the pattern typed.
fn take_pattern(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(field) = &view.row_pattern else {
        return;
    };
    let typed = pattern::fitted(field.typed(cx));
    if typed != cx.global::<Settings>().playlist_rows.pattern {
        set(&setting::PLAYLIST_ROWS_PATTERN, typed, cx);
    }
}

/// What the seek bar shows: the frame under the pointer, chapters, and
/// how the time under it shows, as right-clicking that picks too.
fn seek_bar_rows(s: &Settings) -> Vec<Row> {
    let time = s.time;
    vec![
        row_for(
            &setting::SEEK_PREVIEW,
            Some("A picture of the frame under the pointer, over its time".into()),
            Switch::new("seek-preview", s.seek_preview)
                .on_toggle(|&on, _, cx| set(&setting::SEEK_PREVIEW, on, cx)),
        ),
        row_for(
            &setting::CHAPTER_MARKS,
            Some("Where each starts, and the name of the one under the pointer".into()),
            Switch::new("chapter-marks", s.chapter_marks)
                .on_toggle(|&on, _, cx| set(&setting::CHAPTER_MARKS, on, cx)),
        ),
        row_for(
            &setting::TIME_PRECISION,
            Some(
                "Of the time under it: frames as timecode, for a video; sound shows milliseconds"
                    .into(),
            ),
            Segmented::new("time-precision", &fields::TIME_PRECISIONS, time.precision)
                .on_select(|&v, _, cx| set(&setting::TIME_PRECISION, v, cx)),
        ),
        row_for(
            &setting::TIME_DURATION,
            Some("After where it is: how long it is, or how long is left".into()),
            Segmented::new("time-duration", &fields::TIME_DURATIONS, time.duration)
                .on_select(|&v, _, cx| set(&setting::TIME_DURATION, v, cx)),
        ),
        row_for(
            &setting::TIME_ENDS,
            Some("The time of day it ends, at the speed it plays".into()),
            Switch::new("time-ends", time.ends)
                .on_toggle(|&on, _, cx| set(&setting::TIME_ENDS, on, cx)),
        ),
    ]
}

/// Whether sound files run straight into the next.
fn gapless_row(s: &Settings) -> Row {
    row_for(
        &setting::GAPLESS,
        Some(
            "In a playlist, each runs straight into the next, as an album's tracks \
             do"
            .into(),
        ),
        Switch::new("gapless", s.gapless).on_toggle(|&on, _, cx| set(&setting::GAPLESS, on, cx)),
    )
}

/// Whether files resume where they were left.
fn resume_row(s: &Settings) -> Row {
    row_for(
        &setting::RESUME_FILES,
        Some(
            format!(
                "Each opens where it was and as it was set, for {KEEP_DAYS} days since it last played"
            )
            .into(),
        ),
        Switch::new("resume", s.resume_files).on_toggle(|&on, _, cx| {
            set(&setting::RESUME_FILES, on, cx);
            // Stopping keeps no places behind.
            if !on {
                progress::forget_all(cx);
            }
        }),
    )
}

/// Whether files in a playlist resume too, as files do.
fn resume_in_playlists_row(s: &Settings) -> Row {
    row_for(
        &setting::RESUME_IN_PLAYLISTS,
        Some(
            "Off, each file in a playlist opens from its beginning, as if it had \
             never played"
                .into(),
        ),
        Switch::new("resume-in-playlists", s.resume_in_playlists)
            .disabled(!s.resume_files)
            .on_toggle(|&on, _, cx| set(&setting::RESUME_IN_PLAYLISTS, on, cx)),
    )
}

#[cfg(test)]
#[path = "tests/playback_view.rs"]
mod tests;
