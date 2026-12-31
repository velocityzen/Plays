use gpui::TestAppContext;
use serde_json::json;

use super::*;
use crate::files;
use crate::settings::Save;
use media::Orientation;
use media::added::AddedKind;
use media::framing::{ASPECT_RATIOS, CROPS};
use media::hdr::ColorFormat;
use media::picking::{Subtitles, Visibility};
use media::sphere::Projection;

const DAY: u64 = 24 * 60 * 60;

/// `file` at `position` of `duration`, with no tracks picked.
fn at(file: &Path, position: f64, duration: f64) -> Note {
    Note {
        file: file.to_owned(),
        position,
        duration,
        kept: Kept::default(),
    }
}

/// `file` at `position` of `duration`, with `picked`.
fn with(file: &Path, position: f64, duration: f64, picked: Picked) -> Note {
    Note {
        kept: Kept {
            picked,
            ..Kept::default()
        },
        ..at(file, position, duration)
    }
}

/// Subtitles picked in a file.
fn picked_as(track: usize, visibility: Visibility) -> Subtitles {
    Subtitles { track, visibility }
}

/// The app, as far as places go: Settings as they start out, which
/// resume files, and the places loaded from `folder`, kept there.
fn start(cx: &mut TestAppContext, folder: &Folder) {
    cx.update(|cx| {
        cx.set_global(folder.clone());
        cx.set_global(Settings::default());
        cx.set_global(Progress::load(folder));
    });
}

/// Save the places, noting none, and let them be written.
fn save(cx: &mut TestAppContext) {
    cx.update(|cx| note(std::iter::empty(), true, cx));
    cx.run_until_parked();
}

#[test]
fn a_file_barely_begun_or_nearly_over_starts_over() {
    let movie = 2.0 * 60.0 * 60.0;
    assert!(!worth_resuming(5.0, movie), "barely begun");
    assert!(worth_resuming(10.0, movie));
    assert!(worth_resuming(movie * 0.95, movie));
    assert!(!worth_resuming(movie * 0.96, movie), "the credits");
    // A short one: a twentieth of it is begun.
    assert!(worth_resuming(1.0, 2.0));
    assert!(!worth_resuming(0.05, 2.0));
    assert!(!worth_resuming(1.95, 2.0));
    assert!(!worth_resuming(0.0, 0.0), "no length");
}

#[test]
fn a_place_is_kept_for_thirty_days_since_it_last_played() {
    let mut progress = Progress::default();
    let file = Path::new("/videos/movie.mkv");
    progress.note(&at(file, 600.0, 7200.0), 0);
    assert_eq!(progress.recall(file, 0), Some(600.0));
    assert!(progress.changed);

    progress.changed = false;
    progress.note(&at(file, 600.0, 7200.0), 10 * DAY);
    assert!(!progress.changed, "not played since: still from then");
    assert_eq!(progress.recall(file, 30 * DAY), Some(600.0));
    assert_eq!(progress.recall(file, 31 * DAY), None, "gone");

    progress.note(&at(file, 900.0, 7200.0), 20 * DAY);
    assert_eq!(progress.recall(file, 31 * DAY), Some(900.0), "played since");
    progress.forget_old(51 * DAY);
    assert!(progress.files.is_empty());

    progress.note(&at(file, 600.0, 7200.0), 0);
    progress.note(&at(file, 7190.0, 7200.0), 0);
    assert_eq!(progress.recall(file, 0), None, "played to its end");
}

#[test]
fn the_tracks_picked_are_kept_with_the_place_or_without_one() {
    let mut progress = Progress::default();
    let file = Path::new("/videos/movie.mkv");
    let picked = Picked {
        audio: Some(2),
        subtitles: Some(picked_as(4, Visibility::Whole)),
    };
    progress.note(&with(file, 600.0, 7200.0, picked), 0);
    assert_eq!(progress.recall(file, 0), Some(600.0));
    assert_eq!(progress.kept(file, 0).picked, picked);

    progress.changed = false;
    progress.note(&with(file, 600.0, 7200.0, picked), DAY);
    assert!(!progress.changed, "as it was");
    let hidden = Picked {
        subtitles: Some(picked_as(4, Visibility::Hidden)),
        ..picked
    };
    progress.note(&with(file, 600.0, 7200.0, hidden), DAY);
    assert!(progress.changed, "subtitles hidden since");
    assert_eq!(
        progress.kept(file, 31 * DAY).picked,
        hidden,
        "and played then"
    );

    for (position, why) in [(3.0, "barely begun"), (7190.0, "played to its end")] {
        progress.note(&with(file, position, 7200.0, picked), 0);
        assert_eq!(progress.recall(file, 0), None, "{why}: starts over");
        assert_eq!(progress.kept(file, 0).picked, picked, "{why}: with them");
    }
    assert_eq!(
        progress.kept(file, 31 * DAY).picked,
        Picked::default(),
        "gone"
    );
    progress.note(&at(file, 3.0, 7200.0), 0);
    assert!(progress.files.is_empty(), "nothing to keep");
    assert_eq!(progress.kept(file, 0).picked, Picked::default());
}

/// Turned, mirrored, at 2.35:1, cropped to 2.39:1 (each a ratio only its
/// own menu has), the sound a quarter of a second late and subtitles one
/// and a half early.
fn adjusted() -> Kept {
    Kept {
        picture: Adjustments {
            orientation: Orientation::new(1, true),
            aspect: Some(ASPECT_RATIOS[5]),
            crop: Some(CROPS[5]),
            projection: Some(Projection::Half),
            colors: Some(ColorFormat::HdrP3),
        },
        audio_delay: 0.25,
        subtitle_delay: -1.5,
        ..Kept::default()
    }
}

#[test]
fn the_picture_and_delays_are_kept_with_the_place_or_without_one() {
    let mut progress = Progress::default();
    let file = Path::new("/videos/movie.mkv");
    let kept = adjusted();
    progress.note(
        &Note {
            kept: kept.clone(),
            ..at(file, 600.0, 7200.0)
        },
        0,
    );
    assert_eq!(progress.recall(file, 0), Some(600.0));
    assert_eq!(progress.kept(file, 0), kept);

    progress.note(
        &Note {
            kept: kept.clone(),
            ..at(file, 3.0, 7200.0)
        },
        0,
    );
    assert_eq!(progress.recall(file, 0), None, "barely begun: starts over");
    assert_eq!(progress.kept(file, 0), kept, "as it was set to play");
    progress.changed = false;
    let delayed = Kept {
        subtitle_delay: 0.0,
        ..kept.clone()
    };
    progress.note(
        &Note {
            kept: delayed,
            ..at(file, 3.0, 7200.0)
        },
        0,
    );
    assert!(progress.changed, "the subtitles set back since");
    progress.note(&at(file, 3.0, 7200.0), 0);
    assert!(progress.files.is_empty(), "nothing to keep");
}

#[test]
fn the_picture_is_saved_by_the_names_of_its_ratios_and_read_back() {
    let spot = Spot {
        position: Some(600.0),
        played: 5,
        kept: adjusted(),
    };
    let saved = serde_json::to_string(&spot).unwrap();
    assert_eq!(
        saved,
        r#"{"position":600.0,"played":5,"picture":{"turns":1,"mirrored":true,"aspect_ratio":"2.35:1","crop":"2.39:1","projection":"180","color_format":"hdr-p3"},"audio_delay":0.25,"subtitle_delay":-1.5}"#
    );
    assert_eq!(serde_json::from_str::<Spot>(&saved).unwrap(), spot);
    let plain = Spot {
        position: None,
        played: 5,
        kept: Kept::default(),
    };
    assert_eq!(serde_json::to_string(&plain).unwrap(), r#"{"played":5}"#);

    // Saved before more than the tracks were kept.
    let tracks: Spot = serde_json::from_str(r#"{"played":5,"picked":{"audio":1}}"#).unwrap();
    let picked = Picked {
        audio: Some(1),
        subtitles: None,
    };
    assert_eq!(
        tracks.kept,
        Kept {
            picked,
            ..Kept::default()
        }
    );
    // A ratio, a projection or a format the menus no longer name is left out.
    let renamed = r#"{"played":5,"picture":{"turns":2,"aspect_ratio":"4:3","crop":"3:2","projection":"dome","color_format":"hdr99"}}"#;
    let renamed: Spot = serde_json::from_str(renamed).unwrap();
    let picture = Adjustments {
        orientation: Orientation::new(2, false),
        aspect: Some(ASPECT_RATIOS[1]),
        crop: None,
        projection: None,
        colors: None,
    };
    assert_eq!(renamed.kept.picture, picture);
}

#[test]
fn places_are_saved_by_whole_path() {
    let mut progress = Progress::default();
    progress.note(&at(Path::new("/videos/movie.mkv"), 600.0, 7200.0), 7);
    let json = serde_json::to_string(&progress.files).unwrap();
    assert_eq!(
        json,
        r#"{"/videos/movie.mkv":{"position":600.0,"played":7}}"#
    );
    let picked = Picked {
        audio: None,
        subtitles: Some(picked_as(4, Visibility::Hidden)),
    };
    progress.note(
        &with(Path::new("/videos/movie.mkv"), 1.0, 7200.0, picked),
        7,
    );
    let json = serde_json::to_string(&progress.files).unwrap();
    assert_eq!(
        json,
        r#"{"/videos/movie.mkv":{"played":7,"picked":{"subtitles":{"track":4,"visibility":"hidden"}}}}"#
    );
    let read: HashMap<String, Spot> = serde_json::from_str(&json).unwrap();
    assert_eq!(read, progress.files);
    let relative = Path::new("movie.mkv");
    progress.note(&at(relative, 60.0, 7200.0), 7);
    assert!(progress.files.contains_key(&key(relative)));
    assert!(Path::new(&key(relative)).is_absolute());
}

/// Subtitles picked that can't be read are left out, not the place in the file
/// and the sound picked with them.
#[test]
fn a_place_is_read_without_subtitles_that_cannot_be() {
    let spot = json!({
        "position": 600.0,
        "played": 7,
        "picked": {"audio": 2, "subtitles": "none"},
        "audio_delay": 0.5,
    });
    let read: Spot = serde_json::from_value(spot).unwrap();
    assert_eq!((read.position, read.played), (Some(600.0), 7));
    assert_eq!(read.kept.audio_delay, 0.5);
    let heard = Picked {
        audio: Some(2),
        subtitles: None,
    };
    assert_eq!(read.kept.picked, heard);
}

/// Two files whose names are alike but for bytes that aren't UTF-8 are
/// kept apart, each its own place, saved and read back.
#[cfg(unix)]
#[test]
fn files_named_alike_but_for_bytes_not_utf8_are_kept_apart() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let one = Path::new(OsStr::from_bytes(b"/videos/a\xff.mkv"));
    let other = Path::new(OsStr::from_bytes(b"/videos/a\xfe.mkv"));
    let mut progress = Progress::default();
    progress.note(&at(one, 600.0, 7200.0), 7);
    progress.note(&at(other, 900.0, 7200.0), 7);
    let json = serde_json::to_string(&progress.files).unwrap();
    let read = Progress {
        files: serde_json::from_str(&json).unwrap(),
        ..Progress::default()
    };
    let position = |file| read.spot(file, 7).and_then(|spot| spot.position);
    assert_eq!(position(one), Some(600.0));
    assert_eq!(position(other), Some(900.0));
    assert_eq!(position(Path::new("/videos/a\u{fffd}.mkv")), None);
}

#[gpui::test]
fn places_are_saved_in_the_apps_folder_and_read_back(cx: &mut TestAppContext) {
    let folder = Folder::for_test("progress-saved");
    let path = folder.file(FILE).unwrap();
    start(cx, &folder);
    let movie = Path::new("/videos/movie.mkv");
    cx.update(|cx| note([at(movie, 600.0, 7200.0)], false, cx));
    cx.run_until_parked();
    assert!(!path.exists(), "not saved unless asked");
    save(cx);
    let loaded = Progress::load(&folder);
    assert_eq!(loaded.recall(movie, now()), Some(600.0));
    assert!(!loaded.changed);
    #[cfg(unix)]
    assert_eq!(
        files::mode(&path),
        0o600,
        "what was watched is the user's alone"
    );
}

/// A save is written off the UI thread, as a full flush takes a while:
/// the latest places, those noted before them never written after them.
#[gpui::test]
fn places_are_written_off_the_ui_thread_the_latest_last(cx: &mut TestAppContext) {
    let folder = Folder::for_test("progress-soon");
    let path = folder.file(FILE).unwrap();
    start(cx, &folder);
    let movie = Path::new("/videos/movie.mkv");
    cx.update(|cx| {
        note([at(movie, 600.0, 7200.0)], true, cx);
        note([at(movie, 900.0, 7200.0)], true, cx);
        assert!(!path.exists(), "not on this thread");
    });
    cx.run_until_parked();
    assert_eq!(Progress::load(&folder).recall(movie, now()), Some(900.0));
}

#[gpui::test]
fn places_too_old_are_left_out_of_the_file(cx: &mut TestAppContext) {
    let folder = Folder::for_test("progress-old");
    let path = folder.file(FILE).unwrap();
    let now = now();
    let json = format!(
        r#"{{"/videos/old.mkv":{{"position":60.0,"played":{}}},"/videos/new.mkv":{{"position":90.0,"played":{}}}}}"#,
        now - 31 * DAY,
        now - DAY
    );
    files::write_whole(&path, json.as_bytes()).unwrap();
    start(cx, &folder);
    cx.update(|cx| {
        assert_eq!(recall(Path::new("/videos/old.mkv"), false, cx), None);
        assert_eq!(recall(Path::new("/videos/new.mkv"), false, cx), Some(90.0));
    });
    save(cx);
    let saved = fs::read_to_string(&path).unwrap();
    assert!(
        !saved.contains("old.mkv") && saved.contains("new.mkv"),
        "{saved}"
    );
}

/// A file in a playlist resumes as one alone does, unless Settings say
/// files in a playlist don't: then it's as if it had never played. Alone,
/// it resumes either way; with files not resuming, neither.
#[gpui::test]
fn a_file_in_a_playlist_resumes_only_as_settings_say(cx: &mut TestAppContext) {
    start(cx, &Folder::for_test("progress-playlists"));
    let movie = Path::new("/videos/movie.mkv");
    let picked = Picked {
        audio: Some(2),
        subtitles: None,
    };
    cx.update(|cx| note([with(movie, 600.0, 7200.0, picked)], false, cx));
    let resumed = |resume_files, resume_in_playlists, cx: &mut TestAppContext| {
        cx.update(|cx| {
            gpui::BorrowAppContext::update_global::<Settings, _>(cx, |settings, _| {
                settings.resume_files = resume_files;
                settings.resume_in_playlists = resume_in_playlists;
            });
            [false, true].map(|in_playlist| {
                let place = recall(movie, in_playlist, cx);
                (place, kept(movie, in_playlist, cx).picked.audio)
            })
        })
    };
    let (there, fresh) = ((Some(600.0), Some(2)), (None, None));
    assert_eq!(resumed(true, true, cx), [there, there], "as they start");
    assert_eq!(resumed(true, false, cx), [there, fresh]);
    assert_eq!(resumed(false, true, cx), [fresh, fresh]);
    assert_eq!(resumed(false, false, cx), [fresh, fresh]);
}

#[gpui::test]
fn a_broken_file_is_no_places_and_is_saved_over(cx: &mut TestAppContext) {
    for (name, text) in [
        ("half", r#"{"/videos/movie.mkv":{"position":6"#),
        ("other", "[1, 2]"),
        ("empty", ""),
    ] {
        let folder = Folder::for_test(&format!("progress-{name}"));
        files::write_whole(&folder.file(FILE).unwrap(), text.as_bytes()).unwrap();
        assert!(Progress::load(&folder).files.is_empty(), "{name}");
        assert_eq!(aside(&folder).as_deref(), Some(text));
    }
    let folder = Folder::for_test("progress-over");
    files::write_whole(&folder.file(FILE).unwrap(), b"[1, 2]").unwrap();
    start(cx, &folder);
    let movie = Path::new("/videos/movie.mkv");
    cx.update(|cx| note([at(movie, 600.0, 7200.0)], true, cx));
    cx.run_until_parked();
    assert_eq!(Progress::load(&folder).recall(movie, now()), Some(600.0));
    assert_eq!(aside(&folder).as_deref(), Some("[1, 2]"));
}

/// What's kept of a file of places that wasn't read whole.
fn aside(folder: &Folder) -> Option<String> {
    fs::read_to_string(files::with_suffix(&folder.file(FILE).unwrap(), ".bad")).ok()
}

/// A file added with a name that isn't UTF-8 is kept, and keeps no other
/// place from being saved.
#[cfg(unix)]
#[test]
fn a_file_added_is_kept_whatever_its_name() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let folder = Folder::for_test("progress-added-name");
    let [movie, show] = ["/videos/movie.mkv", "/videos/show.mkv"].map(Path::new);
    for name in [&b"/videos/a b.srt"[..], b"/videos/a\xff.srt"] {
        let added = vec![Added {
            path: OsStr::from_bytes(name).into(),
            kind: AddedKind::Subtitles,
        }];
        let mut note = at(movie, 600.0, 7200.0);
        note.kept.added.clone_from(&added);
        let mut progress = Progress::default();
        progress.note(&note, now());
        progress.note(&at(show, 900.0, 7200.0), now());
        let json = progress.take_unsaved().expect("places to save");
        files::write_whole(&folder.file(FILE).unwrap(), &json).unwrap();
        let again = Progress::load(&folder);
        assert_eq!(again.kept(movie, now()).added, added);
        assert_eq!(again.recall(show, now()), Some(900.0));
    }
}

#[test]
fn a_damaged_place_loses_only_itself() {
    let folder = Folder::for_test("progress-damaged-place");
    let path = folder.file(FILE).unwrap();
    let [movie, show] = ["/videos/movie.mkv", "/videos/show.mkv"];
    let good = json!({ "position": 600.0, "played": now() });
    let write = |places: Value| files::write_whole(&path, places.to_string().as_bytes()).unwrap();
    write(json!({ movie: good, show: good }));
    let both = Progress::load(&folder);
    assert_eq!(both.files.len(), 2);
    assert_eq!(aside(&folder), None);

    for damaged in [json!({ "position": "600" }), json!([]), Value::Null] {
        let places = json!({ movie: good, show: damaged });
        write(places.clone());
        let read = Progress::load(&folder);
        assert_eq!(read.recall(Path::new(movie), now()), Some(600.0));
        assert_eq!(read.recall(Path::new(show), now()), None);
        assert_eq!(aside(&folder), Some(places.to_string()));
    }
}

#[gpui::test]
fn forgetting_every_place_removes_the_file(cx: &mut TestAppContext) {
    let folder = Folder::for_test("progress-forget");
    let path = folder.file(FILE).unwrap();
    start(cx, &folder);
    let movie = Path::new("/videos/movie.mkv");
    cx.update(|cx| note([at(movie, 600.0, 7200.0)], true, cx));
    cx.run_until_parked();
    assert!(path.exists());
    files::write_whole(&files::with_suffix(&path, ".bad"), b"{").unwrap();
    cx.update(|cx| {
        // One waiting to be written, too.
        note([at(movie, 900.0, 7200.0)], true, cx);
        assert_eq!(forget_all(cx), 1);
        assert_eq!(recall(movie, false, cx), None);
        assert_eq!(forget_all(cx), 0, "nothing left");
    });
    cx.run_until_parked();
    assert!(!path.exists());
    assert!(Progress::load(&folder).files.is_empty());
}

#[gpui::test]
fn the_tracks_picked_are_saved_and_read_back(cx: &mut TestAppContext) {
    let folder = Folder::for_test("progress-picked");
    start(cx, &folder);
    let movie = Path::new("/videos/movie.mkv");
    let picked = Picked {
        audio: Some(1),
        subtitles: Some(picked_as(3, Visibility::Whole)),
    };
    cx.update(|cx| {
        note([with(movie, 1.0, 7200.0, picked)], true, cx);
        assert_eq!(super::kept(movie, false, cx).picked, picked);
        assert_eq!(recall(movie, false, cx), None);
    });
    cx.run_until_parked();
    let loaded = Progress::load(&folder);
    assert_eq!(loaded.kept(movie, now()).picked, picked);
}

#[gpui::test]
fn no_places_are_kept_when_settings_say_not_to(cx: &mut TestAppContext) {
    let folder = Folder::for_test("progress-off");
    start(cx, &folder);
    let movie = Path::new("/videos/movie.mkv");
    let picked = Picked {
        audio: Some(1),
        subtitles: None,
    };
    cx.update(|cx| {
        note([with(movie, 600.0, 7200.0, picked)], false, cx);
        assert_eq!(super::kept(movie, false, cx).picked, picked);
        Settings::update(cx, Save::Later, |settings| settings.resume_files = false);
        assert_eq!(
            super::kept(movie, false, cx).picked,
            Picked::default(),
            "nor picks"
        );
        note([at(movie, 600.0, 7200.0)], true, cx);
        assert_eq!(recall(movie, false, cx), None);
    });
    cx.run_until_parked();
    assert!(!folder.file(FILE).unwrap().exists());
}

#[test]
fn subtitles_speed_is_saved_by_its_frame_rates_names_and_read_back() {
    use media::fitting::speeds;

    let pal = speeds()
        .into_iter()
        .find(|speed| {
            matches!(
                speed,
                Speed::Rates {
                    from: "25",
                    to: "23.976",
                    ..
                }
            )
        })
        .unwrap();
    let spot = Spot {
        position: None,
        played: 5,
        kept: Kept {
            subtitle_delay: -1.5,
            subtitle_speed: pal,
            ..Kept::default()
        },
    };
    let saved = serde_json::to_string(&spot).unwrap();
    assert_eq!(
        saved,
        r#"{"played":5,"subtitle_delay":-1.5,"subtitle_speed":{"from":"25","to":"23.976"}}"#
    );
    assert_eq!(serde_json::from_str::<Spot>(&saved).unwrap(), spot);

    // The sound's effects and loudness, where it has any of its own.
    let night = Spot {
        position: None,
        played: 5,
        kept: Kept {
            effects: Some(media::Effects {
                night_mode: true,
                skip_silence: true,
                ..media::Effects::default()
            }),
            equalizer: BlockEqualizer::On {
                bands: media::Bands::default().with_gain(5, -3.3),
            },
            measured: Some(media::loudness::Measured {
                track: 1,
                loudness: -9.5,
            }),
            ..Kept::default()
        },
    };
    let saved = serde_json::to_string(&night).unwrap();
    assert_eq!(
        saved,
        r#"{"played":5,"effects":{"night_mode":true,"dialogue_boost":false,"same_loudness":false,"skip_silence":true},"equalizer":{"state":"on","bands":[0.0,0.0,0.0,0.0,0.0,-3.3,0.0,0.0,0.0,0.0]},"measured":{"track":1,"loudness":-9.5}}"#
    );
    assert_eq!(serde_json::from_str::<Spot>(&saved).unwrap(), night);

    // As they're timed where the names aren't of a speed tried, and where
    // they're not names.
    for saved in [
        r#"{"played":5,"subtitle_speed":{"from":"25","to":"25"}}"#,
        r#"{"played":5,"subtitle_speed":{"from":"48","to":"23.976"}}"#,
        r#"{"played":5,"subtitle_speed":{"from":"","to":""}}"#,
    ] {
        let read: Spot = serde_json::from_str(saved).unwrap();
        assert_eq!(read.kept.subtitle_speed, Speed::AsTimed, "{saved}");
    }
    assert!(serde_json::from_str::<Spot>(r#"{"played":5,"subtitle_speed":1.04}"#).is_err());
}
