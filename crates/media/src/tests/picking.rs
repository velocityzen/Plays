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
        forced_language: None,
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
    wanted.picked.subtitles = Some(Subtitles::Track(3));
    assert_eq!(wanted.whole(&tracks), Some(3), "over the language");
    wanted.picked.subtitles = Some(Subtitles::Off);
    assert_eq!(wanted.whole(&tracks), None, "hidden");
    for gone in [1, 9] {
        wanted.picked.subtitles = Some(Subtitles::Track(gone));
        assert_eq!(wanted.whole(&tracks), Some(2), "no subtitles {gone}");
    }
}

#[test]
fn picking_notes_audio_and_subtitles_but_not_video() {
    let mut picked = Picked::default();
    assert!(picked.is_empty());
    picked.pick(TrackKind::Video, Some(0));
    assert!(picked.is_empty(), "video isn't kept");
    picked.pick(TrackKind::Audio, Some(2));
    assert_eq!(picked.audio, Some(2));
    assert!(!picked.is_empty());
    picked.pick(TrackKind::Audio, None);
    assert_eq!(picked.audio, Some(2), "audio can't be turned off");
    picked.pick(TrackKind::Subtitle, Some(4));
    assert_eq!(picked.subtitles, Some(Subtitles::Track(4)));
    picked.pick(TrackKind::Subtitle, None);
    assert_eq!(picked.subtitles, Some(Subtitles::Off));
    let subtitles_only = Picked {
        audio: None,
        subtitles: Some(Subtitles::Off),
    };
    assert!(!subtitles_only.is_empty());
}

#[test]
fn picks_are_kept_short() {
    let json = |picked: Picked| serde_json::to_string(&picked).unwrap();
    assert_eq!(json(Picked::default()), "{}");
    let picked = Picked {
        audio: Some(2),
        subtitles: Some(Subtitles::Track(4)),
    };
    assert_eq!(json(picked), r#"{"audio":2,"subtitles":{"track":4}}"#);
    let off = Picked {
        audio: None,
        subtitles: Some(Subtitles::Off),
    };
    assert_eq!(json(off), r#"{"subtitles":"off"}"#);
    let forced = Picked {
        audio: None,
        subtitles: Some(Subtitles::Forced(3)),
    };
    assert_eq!(json(forced), r#"{"subtitles":{"forced":3}}"#);
    for picked in [Picked::default(), picked, off, forced] {
        let read: Picked = serde_json::from_str(&json(picked)).unwrap();
        assert_eq!(read, picked);
    }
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
        subtitles: Some(Subtitles::Track(4)),
    };
    let carried = Carried::default().updated_by(picked, &tracks);
    let japanese_french = Carried {
        audio: Some("jpn".to_owned()),
        subtitles: Some(Shown::In("fre".to_owned())),
    };
    assert_eq!(carried, japanese_french);
    assert_eq!(
        carried.clone().updated_by(Picked::default(), &[]),
        carried,
        "on past a file nothing is picked in"
    );

    let hidden = Picked {
        audio: Some(5),
        subtitles: Some(Subtitles::Off),
    };
    let unknown = Carried {
        audio: None,
        subtitles: Some(Shown::Off),
    };
    assert_eq!(
        carried.updated_by(hidden, &tracks),
        unknown,
        "hidden, and in no language known"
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
        forced_language: None,
        added: Vec::new(),
        measured: None,
    };
    let tracks_for = |wanted: &Wanted| (wanted.audio_track(&tracks), wanted.whole(&tracks));
    let japanese_french = Carried {
        audio: Some("ja".to_owned()),
        subtitles: Some(Shown::In("fre".to_owned())),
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
            subtitles: Some(Subtitles::Track(3)),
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
        subtitles: Some(Shown::Off),
    };
    assert_eq!(
        tracks_for(&preferred.clone().carrying(&hidden)),
        (Some(1), None)
    );
    let french = Wanted {
        picked: Picked {
            audio: None,
            subtitles: Some(Subtitles::Track(4)),
        },
        ..preferred.clone()
    };
    assert_eq!(
        tracks_for(&french.carrying(&hidden)),
        (Some(1), Some(4)),
        "hidden, but picked in it"
    );
    assert_eq!(preferred.clone().carrying(&Carried::default()), preferred);
}

#[test]
fn forced_events_alone_are_picked_kept_and_shown_again() {
    let mut picked = Picked::default();
    picked.pick_forced(3, true);
    assert_eq!(picked.subtitles, Some(Subtitles::Forced(3)));
    picked.pick_forced(3, false);
    assert_eq!(picked.subtitles, Some(Subtitles::Track(3)));
    let tracks = [
        audio(1, "eng"),
        default(subtitles(2, "eng")),
        pictures(subtitles(3, "eng")),
        subtitles(4, "fre"),
    ];
    let mut wanted = wanting(&["eng"], &["fre"]);
    wanted.picked.subtitles = Some(Subtitles::Forced(3));
    assert_eq!(wanted.subtitle_track(&tracks, Some(1)), shown(3, true));
    // Text has no forced events: as if none were picked; as a track gone.
    for whole in [2, 4, 9] {
        wanted.picked.subtitles = Some(Subtitles::Forced(whole));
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
        subtitles: Some(Subtitles::Forced(3)),
    };
    let carried = Carried::default().updated_by(picked, &tracks);
    assert_eq!(carried.subtitles, Some(Shown::Forced("fre".to_owned())));
    let wanted = wanting(&[], &["eng"]).carrying(&carried);
    assert_eq!(wanted.forced_language.as_deref(), Some("fre"));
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
    own.picked.subtitles = Some(Subtitles::Track(5));
    assert_eq!(
        own.subtitle_track(&tracks, Some(1)),
        shown(5, false),
        "picked"
    );
    own.picked.subtitles = Some(Subtitles::Off);
    assert_eq!(own.subtitle_track(&tracks, Some(1)), None, "hidden");
    // Pictures in no known language carry none, as a track does.
    let unknown = [track(6, TrackKind::Subtitle, None)].map(pictures);
    let picked = Picked {
        audio: None,
        subtitles: Some(Subtitles::Forced(6)),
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
    off.picked.subtitles = Some(Subtitles::Off);
    assert_eq!(off.subtitle_track(&tracks, Some(1)), None, "hidden");
    // Any shown whole first: in a language preferred, or the default.
    let preferred = wanting(&[], &["jpn"]);
    assert_eq!(preferred.subtitle_track(&tracks, Some(1)), shown(4, false));
    let mut defaulted = tracks.to_vec();
    defaulted[6].default = true;
    assert_eq!(none.subtitle_track(&defaulted, Some(1)), shown(7, false));
}
