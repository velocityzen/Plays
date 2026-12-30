use super::*;
use crate::tracks::FileStream;

/// A track of `kind` at `index`, in `language`.
fn track(index: usize, kind: TrackKind, language: Option<&str>) -> Track {
    Track {
        index,
        kind,
        language: language.map(str::to_owned),
        title: None,
        codec: "aac".to_owned(),
        format: None,
        default: false,
        forced: false,
        hearing_impaired: false,
        file: None,
        class: None,
        loudness: None,
        captions: None,
    }
}

fn audio(index: usize, language: &str) -> Track {
    track(index, TrackKind::Audio, Some(language))
}

fn subtitles(index: usize, language: &str) -> Track {
    track(index, TrackKind::Subtitle, Some(language))
}

fn default(mut track: Track) -> Track {
    track.default = true;
    track
}

fn forced(mut track: Track) -> Track {
    track.forced = true;
    track
}

/// As PGS, whose events FFmpeg marks forced.
fn pictures(mut track: Track) -> Track {
    track.codec = "hdmv_pgs_subtitle".to_owned();
    track
}

/// Shown, its forced events `alone` or not.
fn shown(index: usize, alone: bool) -> Option<Showing> {
    Some(Showing {
        index,
        forced: alone,
    })
}

fn beside(mut track: Track) -> Track {
    track.file = Some(FileStream {
        path: "Movie.srt".into(),
        stream: 0,
    });
    track
}

fn wanting(audio: &[&str], subtitles: &[&str]) -> Wanted {
    Wanted {
        picked: Picked::default(),
        audio_languages: audio.iter().map(|&l| l.to_owned()).collect(),
        subtitle_languages: subtitles.iter().map(|&l| l.to_owned()).collect(),
        carried_subtitles: None,
        added: Vec::new(),
        measured: None,
    }
}

/// What `subtitle_track` shows while no audio plays, which is whole.
trait Whole {
    fn whole(&self, tracks: &[Track]) -> Option<usize>;
}

impl Whole for Wanted {
    fn whole(&self, tracks: &[Track]) -> Option<usize> {
        let showing = self.subtitle_track(tracks, None)?;
        assert!(!showing.forced, "{showing:?} whole");
        Some(showing.index)
    }
}

#[test]
fn audio_plays_in_the_first_language_preferred_the_file_has() {
    let tracks = [
        track(0, TrackKind::Video, None),
        default(audio(1, "jpn")),
        audio(2, "eng"),
        audio(3, "fre"),
        subtitles(4, "eng"),
    ];
    assert_eq!(wanting(&[], &[]).audio_track(&tracks), None, "the file's");
    assert_eq!(wanting(&["eng"], &[]).audio_track(&tracks), Some(2));
    assert_eq!(
        wanting(&["ger", "fre", "eng"], &[]).audio_track(&tracks),
        Some(3)
    );
    assert_eq!(
        wanting(&["en"], &[]).audio_track(&tracks),
        Some(2),
        "any code"
    );
    assert_eq!(wanting(&["ger"], &[]).audio_track(&tracks), None);
    assert_eq!(
        wanting(&["eng"], &["fre"]).audio_track(&tracks),
        Some(2),
        "subtitles' languages are theirs"
    );
}

#[test]
fn audio_in_a_language_is_its_default_track_else_its_first() {
    let tracks = [
        audio(1, "eng"),
        default(audio(2, "eng")),
        audio(3, "fre"),
        audio(4, "fre"),
        track(5, TrackKind::Audio, None),
    ];
    assert_eq!(wanting(&["eng"], &[]).audio_track(&tracks), Some(2));
    assert_eq!(wanting(&["fre"], &[]).audio_track(&tracks), Some(3));
}

#[test]
fn audio_picked_in_the_file_plays_again_if_it_has_it() {
    let tracks = [
        track(0, TrackKind::Video, None),
        audio(1, "eng"),
        audio(2, "fre"),
        subtitles(3, "ger"),
    ];
    let mut wanted = wanting(&["eng"], &[]);
    wanted.picked.audio = Some(2);
    assert_eq!(wanted.audio_track(&tracks), Some(2), "over the language");
    for gone in [0, 3, 9] {
        wanted.picked.audio = Some(gone);
        assert_eq!(wanted.audio_track(&tracks), Some(1), "no audio {gone}");
    }
}

#[test]
fn subtitles_show_in_the_first_language_preferred_the_file_has() {
    let tracks = [
        default(audio(1, "eng")),
        default(subtitles(2, "eng")),
        subtitles(3, "fre"),
        subtitles(4, "ger"),
    ];
    assert_eq!(wanting(&[], &[]).whole(&tracks), Some(2), "the default");
    assert_eq!(wanting(&[], &["fre"]).whole(&tracks), Some(3));
    assert_eq!(wanting(&[], &["ita", "de", "fr"]).whole(&tracks), Some(4));
    assert_eq!(wanting(&[], &["ita"]).whole(&tracks), Some(2));
    assert_eq!(
        wanting(&["ger"], &[]).whole(&tracks),
        Some(2),
        "audio's languages are its own"
    );
}

#[test]
fn subtitles_in_a_language_are_a_file_beside_else_the_default_else_the_first_whole() {
    let tracks = [
        forced(subtitles(1, "eng")),
        subtitles(2, "eng"),
        default(subtitles(3, "eng")),
        beside(subtitles(4, "eng")),
        forced(subtitles(5, "fre")),
        subtitles(6, "ger"),
        subtitles(7, "ger"),
    ];
    let show = |language: &str, tracks: &[Track]| wanting(&[], &[language]).whole(tracks);
    assert_eq!(show("eng", &tracks), Some(4), "the file beside");
    assert_eq!(show("eng", &tracks[..3]), Some(3), "the default");
    assert_eq!(show("eng", &tracks[..2]), Some(2), "the first whole");
    assert_eq!(show("eng", &tracks[..1]), Some(1), "forced, if that's all");
    assert_eq!(show("fre", &tracks), Some(5), "forced, if that's all");
    assert_eq!(show("ger", &tracks), Some(6));
    let mut forced_beside = beside(subtitles(8, "ita"));
    forced_beside.forced = true;
    let tracks = [subtitles(1, "ita"), forced_beside];
    assert_eq!(show("ita", &tracks), Some(1), "whole first");
}

#[test]
fn whole_subtitles_are_in_a_language_preferred_else_spoken_else_any() {
    let whole = |languages: &[&str], tracks: &[Track]| {
        let languages: Vec<_> = languages.iter().map(|&code| code.to_owned()).collect();
        whole_subtitles(&languages, tracks, Some(1))
    };
    let tracks = [
        audio(0, "ger"),
        audio(1, "eng"),
        forced(default(subtitles(2, "eng"))),
        subtitles(3, "ger"),
        subtitles(4, "eng"),
        default(subtitles(5, "fre")),
    ];
    assert_eq!(whole(&["ita", "fr", "de"], &tracks), Some(5));
    assert_eq!(whole(&["ita"], &tracks), Some(4), "the sound's");
    assert_eq!(whole(&[], &tracks), Some(4), "the sound's");
    // In no language wanted: the default ones, else the first, but none that
    // are forced.
    assert_eq!(whole(&["ita"], &tracks[..4]), Some(3));
    let others = [subtitles(3, "ger"), default(subtitles(5, "fre"))];
    assert_eq!(whole(&["ita"], &others), Some(5));
    let others = [default(subtitles(3, "ger")), beside(subtitles(5, "fre"))];
    assert_eq!(whole(&["ita"], &others), Some(5), "a file beside");
    assert_eq!(whole(&["eng"], &tracks[..3]), None, "only forced ones");
    assert_eq!(whole(&["eng"], &tracks[..2]), None);
}

#[test]
fn subtitles_with_no_language_preferred_are_as_the_file_wants() {
    let none = wanting(&[], &[]);
    let show = |tracks: &[Track]| none.whole(tracks);
    let tracks = [
        subtitles(1, "eng"),
        forced(subtitles(2, "eng")),
        default(subtitles(3, "fre")),
        beside(subtitles(4, "ger")),
        default(beside(subtitles(5, "ita"))),
        forced(beside(subtitles(6, "spa"))),
    ];
    assert_eq!(show(&tracks), Some(5), "the default file beside");
    assert_eq!(show(&tracks[..5]), Some(5));
    assert_eq!(show(&tracks[..4]), Some(4), "a file beside");
    assert_eq!(show(&tracks[..3]), Some(3), "the default");
    assert_eq!(show(&tracks[..2]), Some(2), "a forced one");
    assert_eq!(show(&tracks[..1]), None, "none it wants");
    assert_eq!(show(&[forced(beside(subtitles(6, "spa")))]), Some(6));
    assert_eq!(show(&[]), None);
}

#[test]
fn subtitles_picked_in_the_file_show_again_or_stay_hidden() {
    let tracks = [
        audio(1, "eng"),
        default(subtitles(2, "eng")),
        subtitles(3, "fre"),
    ];
    let mut wanted = wanting(&[], &["eng"]);
    wanted.picked.subtitles = Some(whole_track(3));
    assert_eq!(wanted.whole(&tracks), Some(3), "over the language");
    for hidden in [3, 9] {
        wanted.picked.subtitles = Some(hidden_track(hidden));
        assert_eq!(wanted.whole(&tracks), None, "hidden {hidden}");
    }
    for gone in [1, 9] {
        wanted.picked.subtitles = Some(whole_track(gone));
        assert_eq!(wanted.whole(&tracks), Some(2), "no subtitles {gone}");
    }
}

#[test]
fn picking_notes_audio_and_subtitles_but_not_video() {
    let mut picked = Picked::default();
    assert!(picked.is_empty());
    picked.pick(TrackKind::Video, 0);
    assert!(picked.is_empty(), "video isn't kept");
    picked.pick(TrackKind::Audio, 2);
    assert_eq!(picked.audio, Some(2));
    assert!(!picked.is_empty());
    picked.pick(TrackKind::Subtitle, 4);
    assert_eq!(picked.subtitles, Some(whole_track(4)));
    picked.hide_subtitles(4);
    assert_eq!(picked.subtitles, Some(hidden_track(4)));
    assert_eq!(picked.audio, Some(2), "as it was");
    picked.pick(TrackKind::Subtitle, 3);
    assert_eq!(picked.subtitles, Some(whole_track(3)), "shown again");
    let mut subtitles_only = Picked::default();
    subtitles_only.hide_subtitles(4);
    assert!(!subtitles_only.is_empty());
}

#[test]
fn picks_are_kept_short() {
    let json = |picked: Picked| serde_json::to_string(&picked).unwrap();
    assert_eq!(json(Picked::default()), "{}");
    let picked = Picked {
        audio: Some(2),
        subtitles: Some(whole_track(4)),
    };
    assert_eq!(json(picked), r#"{"audio":2,"subtitles":{"track":4}}"#);
    let hidden = Picked {
        audio: None,
        subtitles: Some(hidden_track(4)),
    };
    assert_eq!(
        json(hidden),
        r#"{"subtitles":{"track":4,"visibility":"hidden"}}"#
    );
    let forced = Picked {
        audio: None,
        subtitles: Some(forced_of(3)),
    };
    assert_eq!(
        json(forced),
        r#"{"subtitles":{"track":3,"visibility":"forced"}}"#
    );
    for picked in [Picked::default(), picked, hidden, forced] {
        let read: Picked = serde_json::from_str(&json(picked)).unwrap();
        assert_eq!(read, picked);
    }
}

#[test]
fn subtitles_that_cannot_be_read_are_not_picked_and_lose_nothing_else() {
    let heard = Picked {
        audio: Some(2),
        subtitles: None,
    };
    for unreadable in [
        r#""none""#,
        "null",
        "4",
        "[]",
        "{}",
        r#"{"track":-1}"#,
        r#"{"track":"4"}"#,
        r#"{"visibility":"hidden"}"#,
        r#"{"track":4,"visibility":"half"}"#,
    ] {
        let json = format!(r#"{{"audio":2,"subtitles":{unreadable}}}"#);
        let read: Picked = serde_json::from_str(&json).unwrap();
        assert_eq!(read, heard, "{unreadable}");
    }
}

/// The subtitles picked in a file: `track`, whole.
fn whole_track(track: usize) -> Subtitles {
    Subtitles {
        track,
        visibility: Visibility::Whole,
    }
}

/// The subtitles picked in a file: the forced events of `track` alone.
fn forced_of(track: usize) -> Subtitles {
    Subtitles {
        track,
        visibility: Visibility::Forced,
    }
}

/// The subtitles hidden in a file while `track` showed.
fn hidden_track(track: usize) -> Subtitles {
    Subtitles {
        track,
        visibility: Visibility::Hidden,
    }
}

/// The subtitles that a file before this one had, in `language`.
fn carried_in(language: Option<&str>, visibility: Visibility) -> Option<CarriedSubtitles> {
    Some(CarriedSubtitles {
        language: language.map(str::to_owned),
        visibility,
    })
}

fn languages(codes: &[&str]) -> Vec<String> {
    codes.iter().map(|&code| code.to_owned()).collect()
}

#[test]
fn the_languages_picked_go_on_past_files_nothing_is_picked_in() {
    let tracks = [
        audio(1, "eng"),
        audio(2, "jpn"),
        subtitles(3, "eng"),
        subtitles(4, "fre"),
        track(5, TrackKind::Audio, None),
    ];
    let picked = Picked {
        audio: Some(2),
        subtitles: Some(whole_track(4)),
    };
    let carried = Carried::default().updated_by(picked, &tracks);
    let japanese_french = Carried {
        audio: Some("jpn".to_owned()),
        subtitles: carried_in(Some("fre"), Visibility::Whole),
    };
    assert_eq!(carried, japanese_french);
    assert_eq!(
        carried.clone().updated_by(Picked::default(), &[]),
        carried,
        "on past a file nothing is picked in"
    );

    let hidden = Picked {
        audio: Some(5),
        subtitles: Some(hidden_track(4)),
    };
    let unknown = Carried {
        audio: None,
        subtitles: carried_in(Some("fre"), Visibility::Hidden),
    };
    assert_eq!(
        carried.updated_by(hidden, &tracks),
        unknown,
        "hidden, and heard in no language known"
    );
    let not_audio = Picked {
        audio: Some(3),
        subtitles: None,
    };
    assert_eq!(
        Carried::default().updated_by(not_audio, &tracks),
        Carried::default(),
        "a track of its kind"
    );
}

#[test]
fn hidden_subtitles_go_on_hidden_and_their_language_before_those_preferred() {
    let tracks = [
        audio(1, "eng"),
        subtitles(2, "eng"),
        subtitles(3, "fre"),
        track(4, TrackKind::Subtitle, None),
    ];
    let german = Carried {
        audio: None,
        subtitles: carried_in(Some("ger"), Visibility::Whole),
    };
    let hiding = |track| Picked {
        audio: None,
        subtitles: Some(hidden_track(track)),
    };
    // One in no known language, one that is gone, and the sound.
    for (hidden, language) in [(3, Some("fre")), (4, None), (9, None), (1, None)] {
        let carried = german.clone().updated_by(hiding(hidden), &tracks);
        let expected = carried_in(language, Visibility::Hidden);
        assert_eq!(carried.subtitles, expected, "{hidden}");
        let wanted = wanting(&[], &["eng"]).carrying(&carried);
        assert_eq!(wanted.whole(&tracks), None, "{hidden}: still hidden");
    }

    let preferred = languages(&["eng", "fr"]);
    let french = Carried::default().updated_by(hiding(3), &tracks);
    assert_eq!(french.subtitle_languages(&preferred), ["fre", "eng"]);
    assert_eq!(french.subtitle_languages(&[]), ["fre"]);
    assert_eq!(german.subtitle_languages(&preferred), ["ger", "eng", "fr"]);
    let unknown = german.updated_by(hiding(4), &tracks);
    for none in [Carried::default(), unknown] {
        assert_eq!(none.subtitle_languages(&preferred), preferred);
    }
}

#[test]
fn a_file_plays_in_the_languages_carried_to_it_unless_picked_in_it() {
    let tracks = [
        audio(1, "eng"),
        audio(2, "jpn"),
        subtitles(3, "eng"),
        subtitles(4, "fre"),
    ];
    let preferred = Wanted {
        picked: Picked::default(),
        audio_languages: languages(&["eng"]),
        subtitle_languages: languages(&["eng", "fre"]),
        carried_subtitles: None,
        added: Vec::new(),
        measured: None,
    };
    let tracks_for = |wanted: &Wanted| (wanted.audio_track(&tracks), wanted.whole(&tracks));
    let japanese_french = Carried {
        audio: Some("ja".to_owned()),
        subtitles: carried_in(Some("fre"), Visibility::Whole),
    };
    let carrying = preferred.clone().carrying(&japanese_french);
    assert_eq!(carrying.audio_languages, ["ja", "eng"]);
    assert_eq!(carrying.subtitle_languages, ["fre", "eng"], "once");
    assert_eq!(
        tracks_for(&carrying),
        (Some(2), Some(4)),
        "before those preferred"
    );

    let picked = Wanted {
        picked: Picked {
            audio: Some(1),
            subtitles: Some(whole_track(3)),
        },
        ..preferred.clone()
    };
    assert_eq!(
        tracks_for(&picked.carrying(&japanese_french)),
        (Some(1), Some(3)),
        "after those picked in it"
    );

    let hidden = Carried {
        audio: None,
        subtitles: carried_in(Some("fre"), Visibility::Hidden),
    };
    assert_eq!(
        tracks_for(&preferred.clone().carrying(&hidden)),
        (Some(1), None)
    );
    let french = Wanted {
        picked: Picked {
            audio: None,
            subtitles: Some(whole_track(4)),
        },
        ..preferred.clone()
    };
    assert_eq!(
        tracks_for(&french.carrying(&hidden)),
        (Some(1), Some(4)),
        "hidden, but picked in it"
    );
    let gone = Wanted {
        picked: Picked {
            audio: None,
            subtitles: Some(whole_track(9)),
        },
        ..preferred.clone()
    };
    assert_eq!(
        tracks_for(&gone.carrying(&hidden)),
        (Some(1), Some(3)),
        "hidden, but some picked in it, though they are gone"
    );
    assert_eq!(preferred.clone().carrying(&Carried::default()), preferred);
}

#[test]
fn forced_events_alone_are_picked_kept_and_shown_again() {
    let mut picked = Picked::default();
    picked.pick_forced(3, true);
    assert_eq!(picked.subtitles, Some(forced_of(3)));
    picked.pick_forced(3, false);
    assert_eq!(picked.subtitles, Some(whole_track(3)));
    let tracks = [
        audio(1, "eng"),
        default(subtitles(2, "eng")),
        pictures(subtitles(3, "eng")),
        subtitles(4, "fre"),
    ];
    let mut wanted = wanting(&["eng"], &["fre"]);
    wanted.picked.subtitles = Some(forced_of(3));
    assert_eq!(wanted.subtitle_track(&tracks, Some(1)), shown(3, true));
    // Text has no forced events: as if none were picked; as a track gone.
    for whole in [2, 4, 9] {
        wanted.picked.subtitles = Some(forced_of(whole));
        assert_eq!(
            wanted.subtitle_track(&tracks, Some(1)),
            shown(4, false),
            "{whole}"
        );
    }
}

#[test]
fn forced_events_alone_go_on_in_their_language_before_those_preferred() {
    let tracks = [
        audio(1, "eng"),
        subtitles(2, "eng"),
        pictures(subtitles(3, "fre")),
        default(pictures(subtitles(4, "fre"))),
        default(subtitles(5, "fre")),
    ];
    let picked = Picked {
        audio: None,
        subtitles: Some(forced_of(3)),
    };
    let carried = Carried::default().updated_by(picked, &tracks);
    assert_eq!(
        carried.subtitles,
        carried_in(Some("fre"), Visibility::Forced)
    );
    let wanted = wanting(&[], &["eng"]).carrying(&carried);
    assert_eq!(wanted.subtitle_languages, ["eng"], "not shown whole");
    assert_eq!(
        wanted.subtitle_track(&tracks, Some(1)),
        shown(4, true),
        "its default"
    );
    assert_eq!(wanted.subtitle_track(&tracks[..3], Some(1)), shown(3, true));
    assert_eq!(
        wanted.subtitle_track(&tracks[..2], Some(1)),
        shown(2, false),
        "with no pictures in it, as preferred"
    );
    let mut own = wanted.clone();
    own.picked.subtitles = Some(whole_track(5));
    assert_eq!(
        own.subtitle_track(&tracks, Some(1)),
        shown(5, false),
        "picked"
    );
    own.picked.subtitles = Some(hidden_track(5));
    assert_eq!(own.subtitle_track(&tracks, Some(1)), None, "hidden");
    // Pictures in no known language carry none, as a track does.
    let unknown = [track(6, TrackKind::Subtitle, None)].map(pictures);
    let picked = Picked {
        audio: None,
        subtitles: Some(forced_of(6)),
    };
    assert_eq!(carried.updated_by(picked, &unknown).subtitles, None);
}

#[test]
fn where_nothing_shows_pictures_in_the_audios_language_show_their_forced_events() {
    let tracks = [
        audio(1, "eng"),
        audio(2, "jpn"),
        track(3, TrackKind::Audio, None),
        subtitles(4, "jpn"),
        pictures(subtitles(5, "en")),
        pictures(subtitles(6, "jpn")),
        pictures(subtitles(7, "jpn")),
    ];
    let none = wanting(&[], &[]);
    assert_eq!(
        none.subtitle_track(&tracks, Some(1)),
        shown(5, true),
        "any code"
    );
    assert_eq!(
        none.subtitle_track(&tracks, Some(2)),
        shown(6, true),
        "the first"
    );
    assert_eq!(
        none.subtitle_track(&tracks[..5], Some(2)),
        None,
        "text has no forced events"
    );
    assert_eq!(none.subtitle_track(&tracks, Some(3)), None, "no language");
    assert_eq!(none.subtitle_track(&tracks, None), None, "no audio");
    assert_eq!(none.subtitle_track(&tracks, Some(5)), None, "not audio");
    let mut off = none.clone();
    off.picked.subtitles = Some(hidden_track(5));
    assert_eq!(off.subtitle_track(&tracks, Some(1)), None, "hidden");
    // Any shown whole first: in a language preferred, or the default.
    let preferred = wanting(&[], &["jpn"]);
    assert_eq!(preferred.subtitle_track(&tracks, Some(1)), shown(4, false));
    let mut defaulted = tracks.to_vec();
    defaulted[6].default = true;
    assert_eq!(none.subtitle_track(&defaulted, Some(1)), shown(7, false));
}
