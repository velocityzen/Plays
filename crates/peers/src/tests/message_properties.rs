use effects::{Bands, Equalizer};
use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::receiver::request;
use crate::sender::heard;

/// A number from `low` to `high`, at its ends, or none in range: out of
/// it, or not a number, where `any`.
pub(crate) fn number(tc: &TestCase, low: f64, high: f64, any: bool) -> f64 {
    if any && tc.draw(gs::weighted_booleans(0.2)) {
        return tc.draw(hegel::one_of!(
            gs::sampled_from(vec![
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
                low - 1.0,
                high + 1.0,
                -1e300,
            ]),
            gs::floats::<f64>(),
        ));
    }
    tc.draw(hegel::one_of!(
        gs::floats::<f64>().min_value(low).max_value(high),
        gs::sampled_from(vec![low, high]),
    ))
}

/// A URL, of a stream or not, or any text.
pub(crate) fn url(tc: &TestCase) -> String {
    let scheme = tc.draw(gs::sampled_from(vec![
        "http://", "https://", "HTTP://", "rtsp://", "Udp://", "file://", "File://", "smb://",
        "pipe://", "data:", "", "/", "http:",
    ]));
    let rest = tc.draw(hegel::one_of!(
        gs::from_regex(r"[a-z0-9.\-]{1,12}(:[0-9]{1,5})?(/[a-zA-Z0-9._%\-]{0,12}){0,3}")
            .fullmatch(true),
        gs::text().max_size(24),
    ));
    format!("{scheme}{rest}")
}

/// A certificate as PEM, for a server at `url` where that's https; or for
/// any and of any text, where `any`.
fn certificate(tc: &TestCase, url: &str, any: bool) -> Option<String> {
    let https = url.to_ascii_lowercase().starts_with("https://");
    if tc.draw(gs::booleans()) || !(https || any) {
        return None;
    }
    if any && tc.draw(gs::weighted_booleans(0.3)) {
        return Some(tc.draw(gs::text().max_size(40)));
    }
    let lines = tc.draw(
        gs::vecs(gs::from_regex(r"[A-Za-z0-9+/=]{1,64}").fullmatch(true))
            .min_size(1)
            .max_size(6),
    );
    let inside = lines.join("\n");
    Some(format!(
        "-----BEGIN CERTIFICATE-----\n{inside}\n-----END CERTIFICATE-----\n"
    ))
}

/// Cover art at `url`.
fn cover(tc: &TestCase, url: String, any: bool) -> Cover {
    Cover {
        certificate: certificate(tc, &url, any),
        url,
    }
}

/// A pick a receiver can act on: never off.
fn played(tc: &TestCase) -> Pick {
    if tc.draw(gs::booleans()) {
        Pick::Default
    } else {
        Pick::Stream(tc.draw(gs::integers::<u32>()))
    }
}

fn pick(tc: &TestCase) -> Pick {
    match tc.draw(gs::integers::<u8>().max_value(2)) {
        0 => Pick::Default,
        1 => Pick::Off,
        _ => Pick::Stream(tc.draw(gs::integers::<u32>())),
    }
}

fn subtitles(tc: &TestCase) -> Option<Subtitles> {
    match tc.draw(gs::integers::<u8>().max_value(3)) {
        0 => None,
        1 => Some(Subtitles::Stream {
            index: tc.draw(gs::integers::<u32>()),
            forced: tc.draw(gs::booleans()),
        }),
        2 => Some(Subtitles::Captions {
            video: tc.draw(gs::integers::<u32>()),
            cea708: tc.draw(gs::booleans()),
        }),
        _ => {
            let url = url(tc);
            Some(Subtitles::File {
                certificate: certificate(tc, &url, true),
                url,
                stream: tc.draw(gs::integers::<u32>()),
                forced: tc.draw(gs::booleans()),
                class: tc.draw(gs::booleans()).then(|| class(tc)),
            })
        }
    }
}

/// A class as a SAMI file might name it: often of letters, dots and
/// dashes, near the longest taken, or of any characters.
fn class(tc: &TestCase) -> String {
    tc.draw(hegel::one_of!(
        gs::from_regex(r"[A-Za-z0-9.\- ]{0,12}").fullmatch(true),
        gs::from_regex(r"[A-Za-z]{62,66}").fullmatch(true),
        gs::text().max_size(70),
    ))
}

/// A title or a name: often one of letters about where it's cut, at 256
/// characters, with a space there, or any text past it.
/// The id of a sender block's casts: any text, or one near `MAX_CAST`
/// bytes long; cut to `MAX_CAST` bytes unless `any`.
fn cast(tc: &TestCase, any: bool) -> String {
    let mut cast = if tc.draw(gs::booleans()) {
        "c".repeat(tc.draw(gs::integers::<usize>().min_value(60).max_value(68)))
    } else {
        tc.draw(gs::text().max_size(80))
    };
    while !any && cast.len() > MAX_CAST {
        cast.pop();
    }
    cast
}

fn title(tc: &TestCase) -> String {
    if tc.draw(gs::booleans()) {
        let before = tc.draw(hegel::one_of!(
            gs::sampled_from(vec![254usize, 255, 256]),
            gs::integers::<usize>().min_value(250).max_value(260),
        ));
        let after = tc.draw(gs::text().max_size(8));
        return format!("{} {after}", "a".repeat(before));
    }
    tc.draw(hegel::one_of!(
        gs::text().max_size(40),
        gs::text().min_size(250).max_size(300),
    ))
}

/// Whose a song is, or its album, as a title is, or none.
fn tag(tc: &TestCase) -> Option<String> {
    tc.draw(gs::booleans()).then(|| title(tc))
}

/// A URL a receiver fetches: http or https, of any case, and a host.
fn web_url(tc: &TestCase) -> String {
    let scheme = tc.draw(gs::sampled_from(vec!["http", "https"]));
    url_at(tc, scheme)
}

/// A URL a receiver plays: a scheme Plays streams from, of any case, and a
/// host.
fn stream_url(tc: &TestCase) -> String {
    let scheme = tc.draw(gs::sampled_from(file_types::STREAM_SCHEMES.to_vec()));
    url_at(tc, scheme)
}

/// A URL at `scheme`, its letters of any case, with a host.
fn url_at(tc: &TestCase, scheme: &str) -> String {
    let scheme: String = scheme
        .chars()
        .map(|c| {
            if tc.draw(gs::booleans()) {
                c.to_ascii_uppercase()
            } else {
                c
            }
        })
        .collect();
    let rest = tc.draw(
        gs::from_regex(r"[a-z0-9.\-@]{1,12}(:[0-9]{1,5})?(/[a-zA-Z0-9._%\-]{0,12}){0,3}")
            .fullmatch(true),
    );
    format!("{scheme}://{rest}")
}

/// A name a receiver takes for a tone curve, deblocking or debanding.
fn name(tc: &TestCase) -> String {
    tc.draw(gs::from_regex(r"[A-Za-z0-9_\-]{0,32}").fullmatch(true))
}

/// A class a receiver takes: as a SAMI file names it, or any characters
/// but control ones, `MAX_CLASS` bytes at most.
fn taken_class(tc: &TestCase) -> String {
    let any: String = tc.draw(gs::text().max_size(64));
    let mut class = String::new();
    for c in any.chars().filter(|c| !c.is_control()) {
        if class.len() + c.len_utf8() > 64 {
            break;
        }
        class.push(c);
    }
    tc.draw(hegel::one_of!(
        gs::from_regex(r"[A-Za-z0-9.\- ]{0,12}").fullmatch(true),
        gs::from_regex(r"[A-Za-z]{60,64}").fullmatch(true),
        gs::just(class),
    ))
}

/// A command a receiver can act on: URLs of streams Plays plays, subtitles
/// on the web, numbers in range, names it knows the form of, and classes as
/// files name them.
fn taken(tc: &TestCase) -> Command {
    let subtitles = |tc: &TestCase| match tc.draw(gs::integers::<u8>().max_value(2)) {
        0 => None,
        1 => subtitles(tc).filter(|s| !matches!(s, Subtitles::File { .. })),
        _ => {
            let url = web_url(tc);
            Some(Subtitles::File {
                certificate: certificate(tc, &url, false),
                url,
                stream: tc.draw(gs::integers::<u32>()),
                forced: tc.draw(gs::booleans()),
                class: tc.draw(gs::booleans()).then(|| taken_class(tc)),
            })
        }
    };
    let changes = |tc: &TestCase| Changes {
        tone_curve: name(tc),
        deblock: name(tc),
        deband: name(tc),
        colors: name(tc),
        ..changes(tc, false)
    };
    match tc.draw(gs::integers::<u8>().max_value(5)) {
        0 | 1 => {
            let url = stream_url(tc);
            Command::Load(Box::new(Load {
                certificate: certificate(tc, &url, false),
                url,
                title: title(tc),
                artist: tag(tc),
                album: tag(tc),
                album_artist: tag(tc),
                cover: tc
                    .draw(gs::booleans())
                    .then(|| cover(tc, web_url(tc), false)),
                start: number(tc, 0.0, 1e6, false),
                autoplay: tc.draw(gs::booleans()),
                volume: number(tc, 0.0, f64::from(effects::MAX_VOLUME), false) as f32,
                muted: tc.draw(gs::booleans()),
                speed: number(tc, 0.25, 4.0, false),
                video: played(tc),
                audio: played(tc),
                subtitles: subtitles(tc),
                changes: changes(tc),
                cast: cast(tc, false),
            }))
        }
        2 => Command::Subtitles {
            subtitles: subtitles(tc),
        },
        3 => Command::Changes(changes(tc)),
        4 => Command::Tracks {
            video: played(tc),
            audio: played(tc),
        },
        _ => match command(tc, false) {
            Command::Load(_)
            | Command::Subtitles { .. }
            | Command::Changes(_)
            | Command::Tracks { .. } => Command::Play,
            command => command,
        },
    }
}

fn word(tc: &TestCase) -> String {
    tc.draw(hegel::one_of!(
        gs::from_regex(r"[a-z0-9_-]{0,12}").fullmatch(true),
        gs::text().max_size(40),
    ))
}

fn changes(tc: &TestCase, any: bool) -> Changes {
    let shape = |tc: &TestCase| {
        tc.draw(gs::booleans())
            .then(|| number(tc, 1.0 / 16.0, 16.0, any))
    };
    Changes {
        audio_delay: number(tc, -3600.0, 3600.0, any),
        subtitle_delay: number(tc, -3600.0, 3600.0, any),
        subtitle_speed: number(tc, 0.25, 4.0, any),
        turns: tc.draw(gs::integers::<u8>().max_value(if any { 255 } else { 3 })),
        mirrored: tc.draw(gs::booleans()),
        aspect: shape(tc),
        // Or 0, to cut the bars.
        crop: if tc.draw(gs::weighted_booleans(0.1)) {
            Some(0.0)
        } else {
            shape(tc)
        },
        own_curves: tc.draw(gs::booleans()),
        tone_curve: word(tc),
        deinterlace: tc.draw(gs::booleans()),
        deblock: word(tc),
        deband: word(tc),
        colors: word(tc),
        effects: Effects {
            night_mode: tc.draw(gs::booleans()),
            dialogue_boost: tc.draw(gs::booleans()),
            same_loudness: tc.draw(gs::booleans()),
            equalizer: Equalizer {
                on: tc.draw(gs::booleans()),
                bands: Bands::new(std::array::from_fn(|_| number(tc, -12.0, 12.0, any) as f32)),
            },
            skip_silence: tc.draw(gs::booleans()),
        },
        loudness: tc.draw(gs::booleans()).then(|| Loudness {
            stream: tc.draw(gs::integers::<u32>()),
            lufs: number(tc, -200.0, 200.0, any) as f32,
        }),
    }
}

/// A command, its numbers in range, else any where `any`.
pub(crate) fn command(tc: &TestCase, any: bool) -> Command {
    let volume = |tc: &TestCase| number(tc, 0.0, f64::from(effects::MAX_VOLUME), any) as f32;
    let speed = |tc: &TestCase| number(tc, 0.25, 4.0, any);
    match tc.draw(gs::integers::<u8>().max_value(11)) {
        0 => {
            let at = url(tc);
            Command::Load(Box::new(Load {
                certificate: certificate(tc, &at, true),
                url: at,
                title: title(tc),
                artist: tag(tc),
                album: tag(tc),
                album_artist: tag(tc),
                cover: tc.draw(gs::booleans()).then(|| cover(tc, url(tc), true)),
                start: number(tc, 0.0, 1e6, any),
                autoplay: tc.draw(gs::booleans()),
                volume: volume(tc),
                muted: tc.draw(gs::booleans()),
                speed: speed(tc),
                video: pick(tc),
                audio: pick(tc),
                subtitles: subtitles(tc),
                changes: changes(tc, any),
                cast: cast(tc, any),
            }))
        }
        1 => Command::Play,
        2 => Command::Pause,
        3 => Command::Seek {
            time: number(tc, 0.0, 1e6, any),
        },
        4 => Command::Volume {
            volume: volume(tc),
            muted: tc.draw(gs::booleans()),
        },
        5 => Command::Tracks {
            video: pick(tc),
            audio: pick(tc),
        },
        6 => Command::Subtitles {
            subtitles: subtitles(tc),
        },
        7 => Command::Changes(changes(tc, any)),
        8 => Command::Status,
        9 => Command::Speed { speed: speed(tc) },
        10 => Command::Step {
            forward: tc.draw(gs::booleans()),
        },
        _ => Command::Stop,
    }
}

/// What a receiver says.
pub(crate) fn said(tc: &TestCase) -> Said {
    let re = tc.draw(gs::integers::<u64>());
    match tc.draw(gs::integers::<u8>().max_value(7)) {
        0 => Said::Done { re },
        1 => Said::Status {
            re,
            status: Status {
                state: tc.draw(gs::sampled_from(vec![
                    State::Buffering,
                    State::Playing,
                    State::Paused,
                    State::Ended,
                ])),
                position: number(tc, 0.0, 1e6, false),
                duration: tc.draw(gs::booleans()).then(|| number(tc, 0.0, 1e6, false)),
                speed: number(tc, 0.25, 4.0, false),
            },
        },
        2 => Said::Refused {
            re,
            why: tc.draw(gs::text().max_size(40)),
        },
        3 => Said::Ended,
        4 => Said::Stopped,
        5 => Said::Replaced,
        6 => Said::Forgot,
        _ => Said::Failed {
            why: tc.draw(gs::text().max_size(40)),
        },
    }
}

#[hegel::test]
fn each_command_goes_over_the_wire_as_it_is(tc: TestCase) {
    let id = tc.draw(gs::integers::<u64>());
    let command = command(&tc, false);
    let line = serde_json::to_vec(&Request {
        id,
        command: command.clone(),
    })
    .unwrap();
    assert!(!line.contains(&b'\n'));
    let (read, taken) = request::<Command>(&line).unwrap();
    assert_eq!(read, id);
    assert_eq!(taken, Ok(command));
}

#[hegel::test]
fn what_a_receiver_says_goes_over_the_wire_as_it_is(tc: TestCase) {
    let said = said(&tc);
    let line = serde_json::to_vec(&said).unwrap();
    assert!(!line.contains(&b'\n'));
    assert_eq!(heard(&line), Ok(Some(said)));
}

/// What a receiver can act on, it takes.
#[hegel::test]
fn a_command_a_receiver_can_act_on_is_taken(tc: TestCase) {
    let command = taken(&tc);
    let checked = command.clone().checked();
    assert!(checked.is_ok(), "{command:?}: {checked:?}");
}

/// A command taken is taken again as it is: what's cut short or dropped
/// from it is what the receiver acts on.
#[hegel::test]
fn a_command_taken_is_taken_again_as_it_is(tc: TestCase) {
    let checked = taken(&tc).checked().unwrap();
    assert_eq!(checked.clone().checked(), Ok(checked));
}

/// Whatever is asked, what a receiver acts on plays only a stream at a
/// scheme Plays streams from, of any case, fetches subtitles only from the
/// web, has its numbers in range, and is as it would be checked again.
#[hegel::test]
fn a_command_checked_is_one_a_receiver_can_act_on(tc: TestCase) {
    let command = command(&tc, true);
    let Ok(checked) = command.clone().checked() else {
        return;
    };
    assert_eq!(checked.clone().checked(), Ok(checked.clone()));
    let at = |url: &str, schemes: &[&str]| {
        let lower = url.to_ascii_lowercase();
        (schemes.iter()).any(|scheme| lower.starts_with(&format!("{scheme}://")))
    };
    let web = |url: &str| at(url, &["http", "https"]);
    let named = |word: &str| {
        word.len() <= 32
            && word
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    let proves = |certificate: &Option<String>, url: &str| {
        certificate.as_deref().is_none_or(|certificate| {
            at(url, &["https"])
                && certificate.matches("-----BEGIN").count() == 1
                && certificate.starts_with("-----BEGIN CERTIFICATE-----")
                && certificate.len() <= 4096
        })
    };
    let a_class = |class: &str| class.len() <= 64 && !class.chars().any(char::is_control);
    let changes_hold = |changes: &Changes| {
        [
            changes.audio_delay,
            changes.subtitle_delay,
            changes.subtitle_speed,
        ]
        .into_iter()
        .chain(changes.aspect)
        .chain(changes.crop)
        .all(f64::is_finite)
            && changes.turns <= 3
            && named(&changes.tone_curve)
            && named(&changes.deblock)
            && named(&changes.deband)
            && named(&changes.colors)
    };
    let on = |video: Pick, audio: Pick| video != Pick::Off && audio != Pick::Off;
    let a_speed = |speed: f64| (0.25..=4.0).contains(&speed);
    match &checked {
        Command::Load(load) => {
            assert!(on(load.video, load.audio), "{load:?}");
            assert!(at(&load.url, file_types::STREAM_SCHEMES), "{}", load.url);
            assert!(load.start.is_finite() && load.start >= 0.0);
            assert!((0.0..=effects::MAX_VOLUME).contains(&load.volume));
            assert!(a_speed(load.speed), "{}", load.speed);
            assert!(changes_hold(&load.changes));
            assert!(load.cast.len() <= MAX_CAST, "{}", load.cast.len());
            assert!(proves(&load.certificate, &load.url), "{load:?}");
            if let Some(cover) = &load.cover {
                assert!(web(&cover.url), "{cover:?}");
                assert!(proves(&cover.certificate, &cover.url), "{cover:?}");
            }
            if let Some(Subtitles::File {
                url,
                certificate,
                class,
                ..
            }) = &load.subtitles
            {
                assert!(web(url), "{url}");
                assert!(proves(certificate, url), "{certificate:?}");
                assert!(class.as_deref().is_none_or(a_class), "{class:?}");
            }
        }
        Command::Subtitles {
            subtitles:
                Some(Subtitles::File {
                    url,
                    certificate,
                    class,
                    ..
                }),
        } => {
            assert!(web(url), "{url}");
            assert!(proves(certificate, url), "{certificate:?}");
            assert!(class.as_deref().is_none_or(a_class), "{class:?}");
        }
        Command::Seek { time } => assert!(time.is_finite() && *time >= 0.0),
        Command::Volume { volume, .. } => {
            assert!((0.0..=effects::MAX_VOLUME).contains(volume))
        }
        Command::Speed { speed } => assert!(a_speed(*speed), "{speed}"),
        Command::Changes(changes) => assert!(changes_hold(changes)),
        Command::Tracks { video, audio } => {
            assert!(on(*video, *audio));
            assert_eq!(checked, command);
        }
        _ => assert_eq!(checked, command),
    }
}
