use std::fs;

use super::*;
use crate::testing::fixture;

/// The one track of `kind` the file at `path` adds to `video`: its kind,
/// stream in it, language, title and whether it's forced.
fn one_track(
    path: &Path,
    kind: TrackKind,
    video: Option<&Path>,
) -> (Option<String>, Option<String>, bool) {
    let added = tracks(path, kind, video).unwrap();
    let [track] = added.as_slice() else {
        panic!("{}: {added:?}", path.display());
    };
    assert_eq!(track.kind, kind);
    assert_eq!(
        track.file,
        Some(FileStream {
            path: path.to_owned(),
            stream: 0
        })
    );
    (track.language.clone(), track.title.clone(), track.forced)
}

#[test]
fn a_subtitle_file_from_anywhere_is_named_as_its_name_says() {
    let folder = crate::testing::test_folder("added-subtitles");
    fs::create_dir_all(&folder).unwrap();
    let names = ["clip.de.forced.srt", "Commentary.en.srt", "notes.txt"];
    for name in names {
        fs::copy(fixture("clip.srt"), folder.join(name)).unwrap();
    }
    let video = fixture("clip.mp4");
    let named = |name: &str| one_track(&folder.join(name), TrackKind::Subtitle, Some(&video));

    // After the video's name, as one beside it is.
    assert_eq!(named(names[0]), (Some("de".into()), None, true));
    // After another's, all of it.
    assert_eq!(
        named(names[1]),
        (Some("en".into()), Some("Commentary".into()), false)
    );
    // Without an extension of subtitles, as FFmpeg reads it.
    assert_eq!(named(names[2]), (None, Some("notes".into()), false));
    // Nothing playing, all of it.
    assert_eq!(
        one_track(&folder.join(names[0]), TrackKind::Subtitle, None),
        (Some("de".into()), Some("clip".into()), true)
    );
}

#[test]
fn a_files_sound_is_its_audio_tracks_called_as_it_is_where_they_say_nothing() {
    let tone = fixture("tone.m4a");
    let video = fixture("clip-one-key.mp4");
    assert_eq!(
        one_track(&tone, TrackKind::Audio, Some(&video)),
        (None, Some("tone.m4a".into()), false)
    );

    // A video's, each in the language it says, as it numbers them.
    let languages = fixture("clip-languages.mkv");
    let added = tracks(&languages, TrackKind::Audio, Some(&video)).unwrap();
    let said: Vec<_> = added
        .iter()
        .map(|track| {
            (
                track.kind,
                track.label(0),
                track.file.as_ref().map(|file| file.stream),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            (TrackKind::Audio, "English".to_owned(), Some(1)),
            (TrackKind::Audio, "German".to_owned(), Some(2)),
        ]
    );
}

#[test]
fn a_file_without_what_its_added_for_adds_nothing_saying_why() {
    let why = |name: &str, kind| {
        tracks(&fixture(name), kind, None)
            .map(|tracks| format!("{tracks:?}"))
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        why("tone.m4a", TrackKind::Subtitle),
        "it has no subtitles FFmpeg can decode"
    );
    assert_eq!(
        why("clip.srt", TrackKind::Audio),
        "it has no sound FFmpeg can decode"
    );
    assert_eq!(
        why("clip.mp4", TrackKind::Video),
        "only audio and subtitles can be added"
    );
    assert_eq!(
        why("missing.srt", TrackKind::Subtitle),
        "FFmpeg can't read it"
    );
    assert_eq!(why("missing.m4a", TrackKind::Audio), "FFmpeg can't read it");

    // Added before, it adds what it holds of that, else nothing.
    let added = |kind| {
        Added {
            path: fixture("clip-languages.mkv"),
            kind,
        }
        .tracks(None)
        .iter()
        .map(|track| track.kind)
        .collect::<Vec<_>>()
    };
    assert_eq!(added(AddedKind::Audio), [TrackKind::Audio; 2]);
    assert_eq!(added(AddedKind::Subtitles), [TrackKind::Subtitle; 2]);
    let gone = Added {
        path: fixture("missing.srt"),
        kind: AddedKind::Subtitles,
    };
    assert!(gone.tracks(None).is_empty());
}

/// Whatever the file is called, as it's kept with a video's place.
#[cfg(unix)]
#[test]
fn a_file_added_is_the_same_again_from_json() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let names: [(&[u8], &str); 2] = [
        (b"/media/a b.srt", "/media/a b.srt"),
        (b"/media/a\xff.srt", "file:///media/a%FF.srt"),
    ];
    for (name, kept) in names {
        let added = Added {
            path: OsStr::from_bytes(name).into(),
            kind: AddedKind::Subtitles,
        };
        let json = serde_json::to_value(&added).unwrap();
        assert_eq!(json["path"], kept);
        assert_eq!(serde_json::from_value::<Added>(json).unwrap(), added);
    }
}

#[test]
fn what_a_file_is_added_for_is_its_tracks_kind() {
    for kind in [TrackKind::Audio, TrackKind::Subtitle] {
        assert_eq!(AddedKind::of(kind).map(AddedKind::track_kind), Some(kind));
    }
    assert_eq!(AddedKind::of(TrackKind::Video), None);
}
