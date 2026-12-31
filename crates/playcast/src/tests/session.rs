use airplay::receiver::{Paired, Received};

use super::*;

fn told(session: &mut Session, told: Told) {
    session.heard(&Heard::Told(told));
}

fn queue(session: &mut Session, uuid: &str, url: &str, start: f64) {
    told(
        session,
        Told::Queue {
            uuid: uuid.into(),
            url: url.into(),
            start,
        },
    );
}

fn setup(said: &[(&str, &str)]) -> Heard {
    let mut body = plist::Dictionary::new();
    for (key, value) in said {
        body.insert((*key).into(), (*value).into());
    }
    let mut bytes = Vec::new();
    Value::Dictionary(body)
        .to_writer_binary(&mut bytes)
        .unwrap();
    Heard::Request(Received {
        method: "SETUP".into(),
        uri: "rtsp://192.0.2.1/1".into(),
        headers: Vec::new(),
        body: bytes,
        sealed: true,
    })
}

fn url(session: &Session) -> Option<&str> {
    session.playing().map(|item| item.url.as_str())
}

/// The PIN shows while a sender pairs, and goes once it's paired.
#[test]
fn the_pin_shows_while_a_sender_pairs() {
    let mut session = Session::default();
    session.heard(&Heard::Connected);
    session.heard(&Heard::ShowPin("1234".into()));
    assert_eq!(session.pin.as_deref(), Some("1234"));
    session.heard(&Heard::Paired(Paired {
        id: "Plays".into(),
        key: [0; 32],
    }));
    assert_eq!(session.pin, None);
}

/// A sender that gives up pairing leaves with the PIN; one closing a
/// connection while another stays open doesn't take it.
#[test]
fn the_pin_goes_with_the_last_connection() {
    let mut session = Session::default();
    session.heard(&Heard::Connected);
    session.heard(&Heard::Connected);
    session.heard(&Heard::ShowPin("0042".into()));
    session.heard(&Heard::Closed);
    assert_eq!(session.pin.as_deref(), Some("0042"));
    assert_eq!(session.connections, 1);
    session.heard(&Heard::Closed);
    assert_eq!(session.pin, None);
    session.heard(&Heard::Closed);
    assert_eq!(session.connections, 0, "never fewer than none");
}

#[test]
fn a_session_says_who_its_sender_is_till_it_ends() {
    let mut session = Session::default();
    session.heard(&setup(&[
        ("name", "Plays"),
        ("deviceID", "02:11:22:33:44:55"),
    ]));
    assert_eq!(session.sender.as_deref(), Some("Plays (02:11:22:33:44:55)"));
    session.heard(&setup(&[("deviceID", "02:00:00:00:00:00")]));
    assert_eq!(
        session.sender.as_deref(),
        Some("Plays (02:11:22:33:44:55)"),
        "a stream set up, which names no one"
    );
    session.heard(&Heard::EventsClosed);
    assert_eq!(session.sender, None);
    session.heard(&setup(&[("name", "iPhone")]));
    assert_eq!(session.sender.as_deref(), Some("iPhone"));
}

/// What `/play` says plays, from where and at what rate, in place of what
/// played.
#[test]
fn what_play_says_plays_in_place_of_what_did() {
    let mut session = Session::default();
    queue(&mut session, "a", "http://a", 0.0);
    let play = |url: &str, start| Told::Play {
        url: url.into(),
        start,
        rate: 1.0,
    };
    told(&mut session, play("http://b", Start::Share(0.25)));
    assert_eq!(session.queue.len(), 1);
    assert_eq!(url(&session), Some("http://b"));
    assert_eq!(session.playing().unwrap().position, Start::Share(0.25));
    assert_eq!(session.rate, 1.0);
    told(&mut session, Told::Rate(0.0));
    assert_eq!(session.rate, 0.0);
    told(&mut session, Told::Stop);
    assert_eq!(url(&session), None);
}

/// On the queue, the first plays; taken off, the next does; a seek moves
/// only the one playing.
#[test]
fn the_first_queued_plays_and_a_seek_moves_it_alone() {
    let mut session = Session::default();
    queue(&mut session, "a", "http://a", 5.0);
    told(&mut session, Told::Rate(1.0));
    queue(&mut session, "b", "http://b", 0.0);
    assert_eq!(url(&session), Some("http://a"));
    assert_eq!(session.rate, 1.0, "the next queued sets no rate");
    let seek = |item: &str, to| Told::Seek {
        item: Some(item.into()),
        to,
    };
    told(&mut session, seek("b", 30.0));
    assert_eq!(session.playing().unwrap().position, Start::Seconds(5.0));
    told(&mut session, seek("a", 30.0));
    assert_eq!(session.playing().unwrap().position, Start::Seconds(30.0));
    told(
        &mut session,
        Told::Seek {
            item: None,
            to: 7.0,
        },
    );
    assert_eq!(session.playing().unwrap().position, Start::Seconds(7.0));

    told(&mut session, Told::Unqueue { uuid: None });
    assert_eq!(session.queue.len(), 2, "naming none takes none");
    told(
        &mut session,
        Told::Unqueue {
            uuid: Some("a".into()),
        },
    );
    assert_eq!(url(&session), Some("http://b"));
    assert_eq!(session.playing().unwrap().position, Start::Seconds(0.0));
    told(
        &mut session,
        Told::Unqueue {
            uuid: Some("b".into()),
        },
    );
    assert_eq!(url(&session), None);
    queue(&mut session, "c", "http://c", 0.0);
    assert_eq!(
        session.rate, 0.0,
        "a new queue is still till it's set a rate"
    );
}

/// Changed from another thread, it nudges the window, and says how it is.
#[test]
fn a_change_nudges_the_window() {
    let (nudge, mut nudged) = futures::channel::mpsc::unbounded();
    let shown = Shown::new(Session::default(), nudge);
    assert!(nudged.try_recv().is_err(), "nothing yet");
    let changing = Arc::clone(&shown);
    std::thread::spawn(move || changing.change(|session| session.rate = 2.0))
        .join()
        .unwrap();
    assert_eq!(nudged.try_recv().ok(), Some(()));
    assert_eq!(shown.get().rate, 2.0);
    drop(nudged);
    shown.change(|session| session.rate = 1.0);
    assert_eq!(shown.get().rate, 1.0, "changed once the window is gone too");
}

/// What a Plays asked of how it plays is said as the window shows it:
/// what the media has as such, and each change.
#[test]
fn what_a_plays_asked_is_said_as_it_is() {
    let load = Load::new("http://192.0.2.1/film.mkv");
    let as_cast = Taken::of(&load);
    assert_eq!(
        as_cast.rows(),
        [
            ("Volume", "100%".into()),
            ("Tracks", "video default, audio default".into()),
            ("Subtitles", "None".into()),
            ("Changes", "None".into()),
            ("Speed", "×1".into()),
            ("Frame steps", "None".into()),
        ]
    );
    let mut effects = Changes::default().effects;
    effects.night_mode = true;
    effects.dialogue_boost = true;
    effects.same_loudness = true;
    effects.skip_silence = true;
    effects.equalizer.on = true;
    effects.equalizer.bands = effects.equalizer.bands.with_gain(9, -1.5);
    let changed = Taken {
        volume: 0.25,
        muted: true,
        video: Pick::Stream(0),
        audio: Pick::Off,
        subtitles: Some(Subtitles::Captions {
            video: 0,
            cea708: true,
        }),
        changes: Changes {
            audio_delay: -0.5,
            subtitle_delay: 1.5,
            subtitle_speed: 1.25,
            turns: 3,
            mirrored: true,
            aspect: Some(2.0),
            crop: Some(2.39),
            colors: "hdr-p3".into(),
            own_curves: false,
            tone_curve: "bt2390".into(),
            deinterlace: true,
            deblock: "strong".into(),
            deband: "light".into(),
            effects,
            loudness: Some(Loudness {
                stream: 1,
                lufs: -12.5,
            }),
        },
        speed: 0.5,
        stepped: (3, 0),
    };
    assert_eq!(
        changed.rows(),
        [
            ("Volume", "25%, muted".into()),
            ("Tracks", "video stream 0, audio off".into()),
            ("Subtitles", "CEA-708 of video 0".into()),
            (
                "Changes",
                "sound -0.5 s, subtitles +1.5 s, subtitles ×1.25, mirrored, turned 270°, \
                 aspect 2, cropped to 2.39, read as hdr-p3, not by its own curves, tone curve bt2390, \
                 deinterlaced, deblocked strong, debanded light, night mode, dialogue boost, \
                 same loudness, skip silence, equalizer 0 0 0 0 0 0 0 0 0 -1.5, \
                 stream 1 at -12.5 LUFS"
                    .into()
            ),
            ("Speed", "×0.5".into()),
            ("Frame steps", "3 forward".into()),
        ]
    );
    let back = Taken {
        stepped: (1, 2),
        ..changed
    };
    assert_eq!(back.rows()[5].1, "1 forward, 2 back");
}

/// Subtitles are said by where they come from, and whether only their
/// forced events show.
#[test]
fn subtitles_asked_are_said_by_where_they_come_from() {
    let said = |subtitles| {
        let taken = Taken {
            subtitles: Some(subtitles),
            ..Taken::of(&Load::new("http://192.0.2.1/film.mkv"))
        };
        taken.rows()[2].1.clone()
    };
    let stream = Subtitles::Stream {
        index: 2,
        forced: true,
    };
    assert_eq!(said(stream), "stream 2, forced only");
    let captions = Subtitles::Captions {
        video: 1,
        cea708: false,
    };
    assert_eq!(said(captions), "CEA-608 of video 1");
    let file = |stream, class: Option<&str>| Subtitles::File {
        url: "http://192.0.2.1/film.smi".into(),
        certificate: None,
        stream,
        forced: false,
        class: class.map(Into::into),
    };
    assert_eq!(said(file(0, None)), "http://192.0.2.1/film.smi");
    assert_eq!(
        said(file(1, Some("ENCC"))),
        "http://192.0.2.1/film.smi, stream 1, class ENCC"
    );
}

/// What a sender said of what it cast is said with what it's of, and its
/// volumes, muted or not; what it didn't say isn't.
#[test]
fn what_a_sender_said_of_the_media_is_said() {
    let mut given = Given {
        kind: Some("audio/flac".into()),
        title: Some("Song".into()),
        artist: Some("Band".into()),
        album: Some("Album".into()),
        cover: Some("http://192.0.2.1/cover.jpg".into()),
        subtitles: Some("http://192.0.2.1/film.srt".into()),
        volume: 40,
        muted: false,
        stream: Some((100, true)),
    };
    let said = |what: &'static str, said: &str| (what, said.to_owned());
    assert_eq!(
        given.rows(),
        [
            said("Type", "audio/flac"),
            said("Title", "Song"),
            said("Artist", "Band"),
            said("Album", "Album"),
            said("Cover", "http://192.0.2.1/cover.jpg"),
            said("Subtitles", "http://192.0.2.1/film.srt"),
            said("Volume", "40%"),
            said("Stream volume", "100%, muted"),
        ]
    );
    given.kind = None;
    given.stream = None;
    given.artist = None;
    given.album = None;
    given.cover = None;
    given.subtitles = None;
    given.muted = true;
    let brief = [said("Title", "Song"), said("Volume", "40%, muted")];
    assert_eq!(given.rows(), brief);
}

/// Stopped, nothing plays, and a player started before is no longer the
/// last; who's connected stays.
#[test]
fn stopped_nothing_plays_and_who_is_connected_stays() {
    let mut session = Session {
        connections: 1,
        sender: Some("192.0.2.2".into()),
        players: 3,
        rate: 1.0,
        rated: true,
        given: Some(Given {
            kind: None,
            title: None,
            artist: None,
            album: None,
            cover: None,
            subtitles: None,
            volume: 40,
            muted: false,
            stream: None,
        }),
        ..Session::default()
    };
    queue(&mut session, "1", "http://192.0.2.1/film.mp4", 0.0);
    session.stop();
    let stopped = Session {
        connections: 1,
        sender: Some("192.0.2.2".into()),
        players: 4,
        ..Session::default()
    };
    assert_eq!(session, stopped);
}
