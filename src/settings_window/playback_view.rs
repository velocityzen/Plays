//! The Playback pane: how files open and continue, the next episode, the seek
//! steps, the seek bar, and playlists.

use gpui::prelude::*;
use gpui::{App, Context, KeyDownEvent, PromptButton, PromptLevel, SharedString, Window, div};

use super::form::{Group, Row, TypedField, group, row, row_for, select, set};
use super::{Pane, SettingsView};
use crate::api::{self, Invocation};
use crate::pattern::{self, Pattern};
use crate::progress::{self, KEEP_DAYS};
use crate::settings::fields::setting;
use crate::settings::{RowFormat, Settings, fields};
use media::{Source, Tags};
use ui::components::{Button, Segmented, Switch};
use ui::theme::Theme;
use ui::theme::settings::{PLAYBACK_COLOR, ROW_PATTERN_WIDTH};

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
        let mut playlist = playlist_rows(view, s, window, cx);
        playlist.extend([gapless_row(s), resume_in_playlists_row(s)]);
        vec![
            group(Some("Opening files"), opening_rows(s)),
            group(Some("Next episode"), next_episode_rows(s)),
            group(Some("Seeking"), seeking_rows(view, s, cx)),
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

/// What files do as they open, several at once too; and on macOS, whether
/// Finder shows their details.
fn opening_rows(s: &Settings) -> Vec<Row> {
    let mut rows = vec![
        row_for(
            &setting::AUTOPLAY,
            None,
            Switch::new("autoplay", s.autoplay)
                .on_toggle(|&on, _, cx| set(&setting::AUTOPLAY, on, cx)),
        ),
        row_for(
            &setting::SEVERAL_FILES,
            None,
            Segmented::new("several-files", &fields::SEVERAL_FILES, s.several_files)
                .on_select(|&v, _, cx| set(&setting::SEVERAL_FILES, v, cx)),
        ),
        row_for(
            &setting::OPEN_IN_NEW_WINDOW,
            None,
            Switch::new("open-in-new-window", s.open_in_new_window)
                .on_toggle(|&on, _, cx| set(&setting::OPEN_IN_NEW_WINDOW, on, cx)),
        ),
        resume_row(s),
        saved_file_settings_row(),
        row_for(
            &setting::LOOP_BY_DEFAULT,
            None,
            Switch::new("loop", s.loop_by_default)
                .on_toggle(|&on, _, cx| set(&setting::LOOP_BY_DEFAULT, on, cx)),
        ),
    ];
    if cfg!(target_os = "macos") {
        rows.push(get_info_row(s));
    }
    rows
}

/// The details of the files that macOS reads itself, which Finder shows only if
/// the files have them.
fn get_info_row(s: &Settings) -> Row {
    row_for(
        &setting::GET_INFO_DETAILS,
        Some("Written into the MP4, MOV, M4V, 3GP and MPG files that you open".into()),
        Switch::new("get-info-details", s.get_info_details)
            .on_toggle(|&on, _, cx| set(&setting::GET_INFO_DETAILS, on, cx)),
    )
    .found_by(["finder", "codecs", "metadata", "spotlight"])
}

/// Whether the next episode plays once a video ends, and the countdown to
/// it, or to the next file in a playlist.
fn next_episode_rows(s: &Settings) -> Vec<Row> {
    vec![
        row_for(
            &setting::PLAY_NEXT_EPISODE,
            Some("Once a video ends, the file in its folder with the next number".into()),
            Switch::new("next-episode", s.play_next_episode)
                .on_toggle(|&on, _, cx| set(&setting::PLAY_NEXT_EPISODE, on, cx)),
        ),
        row_for(
            &setting::NEXT_EPISODE_COUNTDOWN,
            None,
            Switch::new("countdown", s.next_episode_countdown)
                .on_toggle(|&on, _, cx| set(&setting::NEXT_EPISODE_COUNTDOWN, on, cx)),
        )
        .found_by(["playlist"]),
    ]
}

/// How far seeking goes, and how much of a live stream is kept for it.
fn seeking_rows(view: &SettingsView, s: &Settings, cx: &mut Context<SettingsView>) -> Vec<Row> {
    vec![
        row_for(
            &setting::SEEK_STEP_SECONDS,
            None,
            Segmented::new("seek-step", &fields::SEEK_STEPS, s.seek_step_seconds)
                .on_select(|&v, _, cx| set(&setting::SEEK_STEP_SECONDS, v, cx)),
        ),
        row_for(
            &setting::LIVE_RECORDING_MEGABYTES,
            Some("How much is kept to pause and seek back in, until the stream closes".into()),
            select(
                view,
                "live-recording",
                &setting::LIVE_RECORDING_MEGABYTES,
                &fields::LIVE_RECORDINGS,
                s.live_recording_megabytes,
                cx,
            ),
        )
        .found_by(["cache"]),
    ]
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
            true => format!("The pattern can have {}", pattern::tags()).into(),
            false => such_as(rows.pattern()),
        }),
        select(
            view,
            "playlist-rows",
            &setting::PLAYLIST_ROWS_FORMAT,
            &fields::ROW_FORMATS,
            rows.format,
            cx,
        ),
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
            None,
            Switch::new("seek-preview", s.seek_preview)
                .on_toggle(|&on, _, cx| set(&setting::SEEK_PREVIEW, on, cx)),
        ),
        row_for(
            &setting::CHAPTER_MARKS,
            None,
            Switch::new("chapter-marks", s.chapter_marks)
                .on_toggle(|&on, _, cx| set(&setting::CHAPTER_MARKS, on, cx)),
        ),
        row_for(
            &setting::TIME_PRECISION,
            None,
            Segmented::new("time-precision", &fields::TIME_PRECISIONS, time.precision)
                .on_select(|&v, _, cx| set(&setting::TIME_PRECISION, v, cx)),
        )
        .found_by(["timecode"]),
        row_for(
            &setting::TIME_DURATION,
            None,
            Segmented::new("time-duration", &fields::TIME_DURATIONS, time.duration)
                .on_select(|&v, _, cx| set(&setting::TIME_DURATION, v, cx)),
        ),
        row_for(
            &setting::TIME_ENDS,
            None,
            Switch::new("time-ends", time.ends)
                .on_toggle(|&on, _, cx| set(&setting::TIME_ENDS, on, cx)),
        ),
    ]
}

/// Whether audio files run straight into the next.
fn gapless_row(s: &Settings) -> Row {
    row_for(
        &setting::GAPLESS,
        None,
        Switch::new("gapless", s.gapless).on_toggle(|&on, _, cx| set(&setting::GAPLESS, on, cx)),
    )
    .found_by(["gapless", "album"])
}

/// Whether files resume where they were left.
fn resume_row(s: &Settings) -> Row {
    row_for(
        &setting::RESUME_FILES,
        Some(format!("For {KEEP_DAYS} days after they last play").into()),
        Switch::new("resume", s.resume_files).on_toggle(|&on, _, cx| {
            set(&setting::RESUME_FILES, on, cx);
            // Stopping keeps no places behind.
            if !on {
                progress::forget_all(cx);
            }
        }),
    )
}

/// Forgets what is saved for every file.
fn saved_file_settings_row() -> Row {
    row(
        "Saved file settings",
        Some("Positions, tracks, delays, picture and added files".into()),
        Button::new("clear-saved-file-settings", "Clear…")
            .on_click(|_, window, cx| clear_saved_file_settings(window, cx)),
    )
    .found_by(["resume", "forget", "progress"])
}

/// Forget what is saved for every file, once the user says so.
fn clear_saved_file_settings(window: &mut Window, cx: &mut App) {
    let answer = window.prompt(
        PromptLevel::Warning,
        "Clear the saved settings of all files?",
        Some(
            "Plays forgets where you left each file, its tracks, delays, picture and added files. \
             The files themselves do not change.",
        ),
        &[PromptButton::ok("Clear"), PromptButton::cancel("Cancel")],
        cx,
    );
    cx.spawn(async move |cx| {
        if answer.await == Ok(0) {
            let clear = Invocation::new("app.clear_saved_file_settings");
            cx.update(|cx| api::dispatch(clear, cx)).ok();
        }
    })
    .detach();
}

/// Whether files in a playlist resume too, as files do.
fn resume_in_playlists_row(s: &Settings) -> Row {
    row_for(
        &setting::RESUME_IN_PLAYLISTS,
        None,
        Switch::new("resume-in-playlists", s.resume_in_playlists)
            .disabled(!s.resume_files)
            .on_toggle(|&on, _, cx| set(&setting::RESUME_IN_PLAYLISTS, on, cx)),
    )
}

#[cfg(test)]
#[path = "tests/playback_view.rs"]
mod tests;
