use effects::{Bands, Equalizer};
use serde_json::json;

use super::*;

fn command(value: serde_json::Value) -> Command {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_load_left_short_plays_from_the_start_as_the_media_has_it() {
    let load = command(json!({"id": 1, "do": "load", "url": "http://10.0.0.2:7000/a/film.mkv"}));
    assert_eq!(
        load,
        Command::Load(Box::new(Load::new("http://10.0.0.2:7000/a/film.mkv")))
    );
    let Command::Load(load) = load else {
        unreachable!()
    };
    assert!(load.autoplay);
    assert_eq!(load.volume, 1.0);
    assert_eq!(load.changes.subtitle_speed, 1.0);
    assert!(load.changes.own_curves);
}

#[test]
fn changes_can_have_effects_and_how_loud_the_sound_is() {
    let louder = command(json!({
        "do": "changes",
        "effects": {
            "night_mode": true,
            // More than a band goes to.
            "equalizer": {"on": true, "bands": [99.0, 0, 0, 0, 0, 0, 0, 0, 0, 1.5]}
        },
        "loudness": {"stream": 1, "lufs": -12.5}
    }));
    let mut bands = Bands::FLAT.with_gain(9, 1.5);
    bands = bands.with_gain(0, 12.0);
    assert_eq!(
        louder,
        Command::Changes(Changes {
            effects: Effects {
                night_mode: true,
                equalizer: Equalizer { on: true, bands },
                ..Effects::default()
            },
            loudness: Some(Loudness {
                stream: 1,
                lufs: -12.5
            }),
            ..Changes::default()
        })
    );
}

#[test]
fn each_command_has_its_own_words() {
    let said = |command: &Command| serde_json::to_value(command).unwrap();
    assert_eq!(said(&Command::Play), json!({"do": "play"}));
    assert_eq!(
        said(&Command::Seek { time: 3.5 }),
        json!({"do": "seek", "time": 3.5})
    );
    assert_eq!(
        said(&Command::Tracks {
            video: Pick::Off,
            audio: Pick::Stream(2)
        }),
        json!({"do": "tracks", "video": "off", "audio": {"stream": 2}})
    );
    assert_eq!(
        said(&Command::Subtitles {
            subtitles: Some(Subtitles::File {
                url: "http://h/t/beside1.srt".into(),
                certificate: None,
                stream: 0,
                forced: false,
                class: None,
            })
        }),
        json!({"do": "subtitles", "subtitles": {
            "from": "file", "url": "http://h/t/beside1.srt", "stream": 0, "forced": false
        }})
    );
    assert_eq!(
        command(json!({"do": "subtitles", "subtitles": {"from": "stream", "index": 3}})),
        Command::Subtitles {
            subtitles: Some(Subtitles::Stream {
                index: 3,
                forced: false
            })
        }
    );
    assert_eq!(
        command(json!({"do": "subtitles", "subtitles": {"from": "captions", "video": 0}})),
        Command::Subtitles {
            subtitles: Some(Subtitles::Captions {
                video: 0,
                cea708: false
            })
        }
    );
    let changes = command(json!({"do": "changes", "audio_delay": 0.25, "turns": 1}));
    assert_eq!(
        changes,
        Command::Changes(Changes {
            audio_delay: 0.25,
            turns: 1,
            ..Changes::default()
        })
    );
    let status = Said::Status {
        re: 4,
        status: Status {
            state: State::Playing,
            position: 12.0,
            duration: Some(60.0),
            speed: 1.0,
        },
    };
    assert_eq!(
        serde_json::to_value(&status).unwrap(),
        json!({"said": "status", "re": 4, "status": {"state": "playing", "position": 12.0, "duration": 60.0, "speed": 1.0}})
    );
    assert_eq!(
        serde_json::to_value(Said::Ended).unwrap(),
        json!({"said": "ended"})
    );
    assert_eq!(
        serde_json::to_value(Said::Forgot).unwrap(),
        json!({"said": "forgot"})
    );
    let forget = Request {
        id: 1,
        command: Opening::Forget,
    };
    assert_eq!(
        serde_json::to_value(&forget).unwrap(),
        json!({"id": 1, "do": "forget"})
    );
}

/// `url` asked for as subtitles.
fn subtitles_at(url: &str) -> Command {
    Command::Subtitles {
        subtitles: Some(Subtitles::File {
            url: url.to_owned(),
            certificate: None,
            stream: 0,
            forced: false,
            class: None,
        }),
    }
}

#[test]
fn network_streams_are_played_and_subtitles_fetched_only_from_the_web() {
    for url in [
        "http://10.0.0.2/film.mkv",
        "HTTPS://example.com/live.m3u8?token=1",
        "http://[fe80::1%25en0]:7000/a",
    ] {
        assert!(
            Command::Load(Box::new(Load::new(url))).checked().is_ok(),
            "{url}"
        );
        assert!(subtitles_at(url).checked().is_ok(), "{url}");
    }
    for url in [
        "rtsp://10.0.0.2:8554/cam",
        "RTMP://example.com/live/key",
        "udp://@:1234",
        "udp://239.0.0.1:1234?pkt_size=1316",
        "srt://example.com:9000?mode=caller",
        "Rtp://10.0.0.2:5004",
        "tcp://10.0.0.2:9000",
        "ftp://example.com/film.mkv",
    ] {
        assert!(
            Command::Load(Box::new(Load::new(url))).checked().is_ok(),
            "{url}"
        );
        let Err(why) = subtitles_at(url).checked() else {
            panic!("{url} taken for subtitles");
        };
        assert!(why.contains("only http and https"), "{why}");
    }
}

#[test]
fn files_and_schemes_plays_does_not_play_are_refused() {
    for url in [
        "file:///etc/passwd",
        "FILE://localhost/etc/passwd",
        "/Users/someone/film.mkv",
        "smb://nas/film.mkv",
        "pipe://0",
        "concat:http://a|http://b",
        "subfile,,start,0,end,0,,:http://a",
        "data:video/mp4;base64,AAAA",
        "http://",
        "rtsp:///cam",
        "http:///etc/passwd",
        "http://example.com/a film.mkv",
        "http://example.com/\nfilm.mkv",
        "",
    ] {
        let Err(why) = Command::Load(Box::new(Load::new(url))).checked() else {
            panic!("{url} taken");
        };
        assert!(why.contains("only network streams"), "{why}");
        assert!(
            subtitles_at(url).checked().is_err(),
            "{url} taken for subtitles"
        );
    }
}

#[test]
fn the_picture_or_the_sound_turned_off_is_refused_saying_so() {
    let load = |video, audio| {
        Command::Load(Box::new(Load {
            video,
            audio,
            ..Load::new("http://h/a.mkv")
        }))
    };
    let tracks = |video, audio| Command::Tracks { video, audio };
    for command in [load, tracks] {
        for (video, audio, why) in [
            (Pick::Off, Pick::Default, "the picture can't be turned off"),
            (Pick::Stream(0), Pick::Off, "the sound can't be turned off"),
            (Pick::Off, Pick::Off, "the picture can't be turned off"),
        ] {
            assert_eq!(command(video, audio).checked(), Err(why.to_owned()));
        }
        for (video, audio) in [
            (Pick::Default, Pick::Default),
            (Pick::Stream(0), Pick::Stream(1)),
        ] {
            assert!(
                command(video, audio).checked().is_ok(),
                "{video:?} {audio:?}"
            );
        }
    }
}

#[test]
fn a_cover_is_fetched_over_http_alone() {
    let load = |cover: &str| Load {
        cover: Some(Cover {
            url: cover.into(),
            certificate: None,
        }),
        ..Load::new("http://h/a.flac")
    };
    let taken = load("https://h/beside1.png");
    let said = serde_json::to_value(Command::Load(Box::new(taken.clone()))).unwrap();
    assert_eq!(said["cover"], json!({"url": "https://h/beside1.png"}));
    let heard = command(said);
    assert_eq!(heard, Command::Load(Box::new(taken)));
    assert_eq!(heard.clone().checked(), Ok(heard));
    let without = serde_json::to_value(Command::Load(Box::new(Load::new("http://h/a")))).unwrap();
    assert_eq!(without.get("cover"), None);

    for url in [
        "/etc/passwd",
        "file:///home/me/cover.jpg",
        "rtsp://h/cover.jpg",
        "http://",
        "http://h/a cover.jpg",
        "",
    ] {
        let Err(why) = Command::Load(Box::new(load(url))).checked() else {
            panic!("{url} taken for a cover");
        };
        assert!(why.contains("only http and https URLs"), "{why}");
    }
}

/// A certificate as a sender's server has it.
const CERTIFICATE: &str =
    "-----BEGIN CERTIFICATE-----\nMIIBAz+/\nAA==\n-----END CERTIFICATE-----\n";

/// Each URL of a load with its server's certificate.
fn proven(url: &str, certificate: &str) -> [Command; 3] {
    let certificate = Some(certificate.to_owned());
    let load = Load {
        certificate: certificate.clone(),
        ..Load::new(url)
    };
    let covered = Load {
        cover: Some(Cover {
            url: url.into(),
            certificate: certificate.clone(),
        }),
        ..Load::new("http://h/a.flac")
    };
    let subtitles = Subtitles::File {
        url: url.into(),
        certificate,
        stream: 0,
        forced: false,
        class: None,
    };
    [
        Command::Load(Box::new(load)),
        Command::Load(Box::new(covered)),
        Command::Subtitles {
            subtitles: Some(subtitles),
        },
    ]
}

#[test]
fn a_certificate_goes_with_the_url_its_server_is_at() {
    let [load, covered, subtitles] = proven("https://10.0.0.2:7000/t/a", CERTIFICATE);
    let said = |command: &Command| serde_json::to_value(command).unwrap();
    assert_eq!(said(&load)["certificate"], json!(CERTIFICATE));
    assert_eq!(said(&covered).get("certificate"), None);
    assert_eq!(said(&covered)["cover"]["certificate"], json!(CERTIFICATE));
    assert_eq!(
        said(&subtitles)["subtitles"]["certificate"],
        json!(CERTIFICATE)
    );
    for asked in [load, covered, subtitles] {
        let heard = command(said(&asked));
        assert_eq!(heard, asked);
        assert_eq!(heard.checked(), Ok(asked));
    }
    let without = Command::Load(Box::new(Load::new("https://h/a")));
    assert_eq!(said(&without).get("certificate"), None);
}

/// A certificate says nothing of a server that shows none.
#[test]
fn a_certificate_for_a_url_without_tls_is_refused() {
    for url in ["http://10.0.0.2:7000/t/a", "HTTP://10.0.0.2/a"] {
        for asked in proven(url, CERTIFICATE) {
            let why = asked.checked().unwrap_err();
            assert!(why.contains("which isn't https"), "{why}");
        }
    }
}

/// Only one certificate is taken, as PEM: nothing else goes to what reads
/// it.
#[test]
fn what_isnt_one_certificate_is_refused() {
    let (first, last) = (
        "-----BEGIN CERTIFICATE-----\n",
        "-----END CERTIFICATE-----\n",
    );
    let long = |bytes: usize| format!("{first}{}\n{last}", "A".repeat(bytes));
    let around = first.len() + last.len() + 1;
    assert!(
        proven("https://h/a", &long(MAX_CERTIFICATE - around))
            .into_iter()
            .all(|asked| asked.checked().is_ok())
    );
    for not_one in [
        String::new(),
        "MIIBAz==".into(),
        first.into(),
        format!("{first}{last}"),
        format!("{first}\n{last}"),
        format!("{CERTIFICATE}{CERTIFICATE}"),
        format!("{first}MIIB: Az\n{last}"),
        CERTIFICATE.replace("CERTIFICATE", "PRIVATE KEY"),
        format!(" {CERTIFICATE}"),
        long(MAX_CERTIFICATE - around + 1),
    ] {
        for asked in proven("https://h/a", &not_one) {
            let why = asked.checked().unwrap_err();
            assert_eq!(why, "a certificate that isn't one", "{not_one:?}");
        }
    }
}

#[test]
fn a_load_says_which_block_casts_it_in_a_word_of_its_own() {
    let load = Load {
        cast: "7f0c".into(),
        ..Load::new("http://h/a.mkv")
    };
    let said = serde_json::to_value(Command::Load(Box::new(load.clone()))).unwrap();
    assert_eq!(said["cast"], json!("7f0c"));
    assert_eq!(command(said), Command::Load(Box::new(load)));
    let unsaid = command(json!({"do": "load", "url": "http://h/a.mkv"}));
    assert_eq!(unsaid, Command::Load(Box::new(Load::new("http://h/a.mkv"))));
}

#[test]
fn a_cast_id_of_more_than_its_most_bytes_is_refused() {
    let load = |cast: String| {
        Command::Load(Box::new(Load {
            cast,
            ..Load::new("http://h/a.mkv")
        }))
    };
    assert!(load("c".repeat(MAX_CAST)).checked().is_ok());
    assert!(load("é".repeat(MAX_CAST / 2)).checked().is_ok());
    assert_eq!(
        load("c".repeat(MAX_CAST + 1)).checked(),
        Err("a cast id of 65 bytes".to_owned())
    );
    assert!(load("é".repeat(MAX_CAST / 2 + 1)).checked().is_err());
}

#[test]
fn each_new_cast_id_is_another_and_taken() {
    let ids: Vec<String> = (0..64).map(|_| cast_id()).collect();
    for id in &ids {
        assert_eq!(id.len(), 32, "{id}");
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
        let load = Command::Load(Box::new(Load {
            cast: id.clone(),
            ..Load::new("http://h/a.mkv")
        }));
        assert!(load.checked().is_ok());
    }
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len());
}

#[test]
fn numbers_out_of_their_range_are_refused() {
    let load = |change: fn(&mut Load)| {
        let mut load = Load::new("http://h/f.mkv");
        change(&mut load);
        Command::Load(Box::new(load)).checked()
    };
    assert!(load(|load| load.start = f64::NAN).is_err());
    assert!(load(|load| load.start = -1.0).is_err());
    assert!(load(|load| load.volume = 2.01).is_err());
    assert!(load(|load| load.volume = f32::NAN).is_err());
    assert!(load(|load| load.changes.audio_delay = f64::INFINITY).is_err());
    assert!(load(|load| load.changes.subtitle_delay = -4000.0).is_err());
    assert!(load(|load| load.changes.subtitle_speed = 0.0).is_err());
    assert!(load(|load| load.changes.turns = 4).is_err());
    assert!(load(|load| load.changes.aspect = Some(0.0)).is_err());
    assert!(load(|load| load.changes.crop = Some(f64::NAN)).is_err());
    assert!(load(|load| load.changes.crop = Some(-0.5)).is_err());
    assert!(load(|load| load.changes.crop = Some(0.01)).is_err());
    assert!(load(|load| load.changes.tone_curve = "../../x".into()).is_err());
    assert!(load(|load| load.changes.deblock = "a".repeat(33)).is_err());
    assert!(load(|load| load.changes.deband = "very strong".into()).is_err());
    assert!(load(|load| load.changes.colors = "hdr p3".into()).is_err());
    fn loud(lufs: f32) -> Option<Loudness> {
        Some(Loudness { stream: 1, lufs })
    }
    assert!(load(|load| load.changes.loudness = loud(f32::NAN)).is_err());
    assert!(load(|load| load.changes.loudness = loud(f32::NEG_INFINITY)).is_err());
    assert!(load(|load| load.changes.loudness = loud(-70.0)).is_ok());
    assert!(Command::Seek { time: -0.1 }.checked().is_err());
    assert!(
        Command::Volume {
            volume: -0.1,
            muted: false
        }
        .checked()
        .is_err()
    );

    // At their ends, they're taken.
    assert!(
        load(|load| {
            load.volume = 0.0;
            load.changes.audio_delay = -3600.0;
            load.changes.subtitle_speed = 4.0;
            load.changes.turns = 3;
            load.changes.aspect = Some(16.0);
            load.changes.crop = Some(1.0 / 16.0);
            load.changes.tone_curve = "bt2390".into();
            load.changes.deblock = "strong_1".into();
            load.changes.deband = "a".repeat(32);
            load.changes.colors = "hdr-p3".into();
        })
        .is_ok()
    );
    // A crop of 0 cuts the bars, but an aspect ratio of 0 is none.
    assert!(load(|load| load.changes.crop = Some(0.0)).is_ok());
    assert!(load(|load| load.changes.aspect = Some(0.0)).is_err());
}

#[test]
fn a_title_is_shown_without_what_cant_be_shown_and_cut_short() {
    let mut load = Load::new("http://h/f.mkv");
    load.title = format!("\u{202e}Film\u{0}{}", "x".repeat(300));
    let Ok(Command::Load(load)) = Command::Load(Box::new(load)).checked() else {
        panic!("refused");
    };
    assert!(load.title.starts_with("Filmxxx"), "{}", load.title);
    assert_eq!(load.title.chars().count(), 256);
}

#[test]
fn a_load_says_whose_a_song_is_shown_and_cut_as_its_title() {
    let load = Load {
        artist: Some(format!("\u{202e}Simon\u{0}{}", "x".repeat(300))),
        album: Some("Bookends".into()),
        album_artist: Some(" \u{202e} ".into()),
        ..Load::new("http://h/a.flac")
    };
    let said = serde_json::to_value(Command::Load(Box::new(load.clone()))).unwrap();
    assert_eq!(said["album"], json!("Bookends"));
    assert_eq!(command(said), Command::Load(Box::new(load.clone())));
    let Ok(Command::Load(load)) = Command::Load(Box::new(load)).checked() else {
        panic!("refused");
    };
    let artist = load.artist.unwrap();
    assert!(artist.starts_with("Simonxxx"), "{artist}");
    assert_eq!(artist.chars().count(), 256);
    assert_eq!(load.album.as_deref(), Some("Bookends"));
    // One with nothing to show is none.
    assert_eq!(load.album_artist, None);
    // A sender that says nothing of them.
    let unsaid = command(json!({"do": "load", "url": "http://h/a.flac"}));
    assert_eq!(
        unsaid,
        Command::Load(Box::new(Load::new("http://h/a.flac")))
    );
}

/// A title cut where a space is ends before the space.
#[test]
fn a_title_cut_at_a_space_ends_before_it() {
    let mut load = Load::new("http://h/f.mkv");
    load.title = format!("{} b", "a".repeat(255));
    let Ok(Command::Load(load)) = Command::Load(Box::new(load)).checked() else {
        panic!("refused");
    };
    assert_eq!(load.title, "a".repeat(255));
}

/// Subtitles of a class as a SAMI file names it, of any characters but
/// control ones, are taken; one too long or with a control character
/// isn't.
#[test]
fn subtitles_of_a_class_as_the_file_names_it_are_taken() {
    let subtitles = |class: &str| Command::Subtitles {
        subtitles: Some(Subtitles::File {
            url: "http://h/f.smi".into(),
            certificate: None,
            stream: 0,
            forced: false,
            class: Some(class.into()),
        }),
    };
    for class in ["KRCC", "EN-US.CC", "ENUS CC", "日本語", &"c".repeat(64)] {
        assert!(subtitles(class).checked().is_ok(), "{class}");
    }
    for class in ["EN\u{7}CC", &"c".repeat(65)] {
        assert!(subtitles(class).checked().is_err(), "{class}");
    }
}

/// A speed and a frame step have words of their own. Told nothing of
/// how fast, a receiver plays at its own speed, and says so where it
/// says nothing of its own.
#[test]
fn a_speed_and_a_step_have_their_own_words() {
    let said = |command: &Command| serde_json::to_value(command).unwrap();
    assert_eq!(
        said(&Command::Speed { speed: 1.5 }),
        json!({"do": "speed", "speed": 1.5})
    );
    assert_eq!(
        command(json!({"do": "step", "forward": false})),
        Command::Step { forward: false }
    );
    let Command::Load(load) = command(json!({"do": "load", "url": "http://h/f.mkv"})) else {
        unreachable!()
    };
    assert_eq!(load.speed, 1.0);
    let status: Status =
        serde_json::from_value(json!({"state": "playing", "position": 1.0})).unwrap();
    assert_eq!(status.speed, 1.0);
}

/// A speed up to 4 times faster or slower is taken, told alone or with a
/// load; past that, or not a number, it's refused.
#[test]
fn a_speed_past_four_times_either_way_is_refused() {
    let checked = |speed: f64| {
        let mut load = Load::new("http://h/f.mkv");
        load.speed = speed;
        [
            Command::Speed { speed }.checked().is_ok(),
            Command::Load(Box::new(load)).checked().is_ok(),
        ]
    };
    for speed in [0.25, 1.0, 1.5, 4.0] {
        assert_eq!(checked(speed), [true, true], "{speed}");
    }
    for speed in [0.0, 0.24, 4.01, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(checked(speed), [false, false], "{speed}");
    }
}
