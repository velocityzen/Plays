use filters::{Deband, Deblock, Filters};
use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cast::Changes;
use media::hdr::{ColorFormat, ToneMapping};
use media::{Bands, Effects, Equalizer};

/// Whether `name` is one a file is kept by: of letters, digits, dots,
/// dashes and underscores, at most 64 of them, not starting with a dot.
fn is_safe(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// A URL as a sender might give for subtitles: often with folders going
/// up, a query, a fragment, escapes and names of any characters.
fn url(tc: &TestCase) -> String {
    let piece = |tc: &TestCase| {
        tc.draw(hegel::one_of!(
            gs::sampled_from(
                [
                    "..",
                    ".",
                    "",
                    "%2F..",
                    "..%2F..%2Fetc%2Fpasswd",
                    "~",
                    ".hidden",
                    "a b"
                ]
                .map(String::from)
                .to_vec()
            ),
            gs::from_regex(r"[A-Za-z0-9._-]{1,70}").fullmatch(true),
            gs::from_regex(r"[A-Za-z0-9_-][A-Za-z0-9._-]{60,70}").fullmatch(true),
            gs::text().max_size(20),
        ))
    };
    let pieces: Vec<String> = (0..tc.draw(gs::integers::<usize>().max_value(4)))
        .map(|_| piece(tc))
        .collect();
    let mut url = format!("http://host/{}", pieces.join("/"));
    if tc.draw(gs::booleans()) {
        url.push(tc.draw(gs::sampled_from(vec!['?', '#'])));
        url.push_str(&piece(tc));
    }
    url
}

/// Whatever URL a sender gives, its subtitle file is kept in a folder of
/// its own in the temp folder, by a name that's safe; and
/// by the name the URL ends in, cut to 64 characters, where that one is.
#[hegel::test]
fn subtitles_from_any_url_are_kept_in_their_own_folder_by_a_safe_name(tc: TestCase) {
    let url = url(&tc);
    let kept = kept_as(&url);
    let folder = kept.parent().unwrap();
    assert_eq!(folder.parent().unwrap(), std::env::temp_dir());
    let own = folder.file_name().unwrap().to_str().unwrap();
    let own = own.strip_prefix("plays-received-").unwrap();
    assert!(
        own.len() == 16 && own.bytes().all(|b| b.is_ascii_hexdigit()),
        "{own}"
    );
    let name = kept.file_name().unwrap().to_str().unwrap();
    assert!(is_safe(name), "{url:?} kept as {name:?}");

    let last = url
        .split(['?', '#'])
        .next()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap();
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    let cut: String = last.chars().take(64).collect();
    if is_safe(&cut) && last.chars().all(safe) {
        assert_eq!(name, cut);
    }
}

/// Seconds to the millisecond, as a block's shortcuts set a delay, within
/// what a receiver takes.
fn delay(tc: &TestCase) -> f64 {
    f64::from(
        tc.draw(
            gs::integers::<i32>()
                .min_value(-3_600_000)
                .max_value(3_600_000),
        ),
    ) / 1000.0
}

/// Whatever a block does to what it plays, as Plays has it to do, another
/// Plays is told it, takes what it's told, and plays it the same: but the
/// video's own curves, which it fits to its screen as its tone mapping
/// says (`Tone::Auto`).
#[hegel::test(test_cases = 300)]
fn what_a_block_does_another_plays_does_the_same(tc: TestCase) {
    let ratio = |tc: &TestCase, ratios: &[Ratio]| {
        tc.draw(gs::booleans())
            .then(|| tc.draw(gs::sampled_from(ratios.to_vec())))
    };
    let picture = Adjustments {
        orientation: Orientation::new(
            tc.draw(gs::integers::<i32>().min_value(0).max_value(3)),
            tc.draw(gs::booleans()),
        ),
        aspect: ratio(&tc, &ASPECT_RATIOS),
        crop: ratio(&tc, &CROPS),
        projection: None,
        colors: (tc.draw(gs::booleans()))
            .then(|| tc.draw(gs::sampled_from(ColorFormat::ALL.to_vec()))),
    };
    let speed = tc.draw(gs::sampled_from(speeds()));
    let tone = ToneMapping {
        own: tc.draw(gs::booleans()),
        curve: tc.draw(gs::sampled_from(ToneCurve::ALL.to_vec())),
    };
    let any_filters = || Filters {
        deinterlace: tc.draw(gs::booleans()),
        deblock: tc.draw(gs::sampled_from(vec![
            Deblock::Off,
            Deblock::Light,
            Deblock::Strong,
        ])),
        deband: tc.draw(gs::sampled_from(vec![
            Deband::Off,
            Deband::Light,
            Deband::Strong,
        ])),
    };
    let filters = any_filters();
    let block = Changes {
        audio_delay: delay(&tc),
        subtitle_delay: delay(&tc),
        subtitle_speed: speed.ratio(),
        picture,
        tone,
        filters,
        effects: effects(&tc),
        loudness: tc.draw(gs::booleans()).then(|| Measured {
            track: tc.draw(gs::integers::<usize>().max_value(100)),
            loudness: tc.draw(gs::floats::<f32>().min_value(-70.0).max_value(10.0)),
        }),
        ..Changes::default()
    };

    let told = crate::cast::plays::changes(&block);
    let taken = peers::Command::Changes(told).checked();
    let Ok(peers::Command::Changes(taken)) = taken else {
        panic!("{block:?} refused: {taken:?}");
    };
    // What the receiver plays with now, which none of this leaves to it.
    let own_tone = tc.draw(gs::sampled_from(
        std::iter::once(Tone::Auto)
            .chain(ToneCurve::ALL.map(Tone::Curve))
            .collect::<Vec<_>>(),
    ));
    let played = played_as(&taken, own_tone, any_filters());
    let expected = PlayedAs {
        picture,
        audio_delay: block.audio_delay,
        subtitle_delay: block.subtitle_delay,
        subtitle_speed: speed,
        tone: if tone.own {
            Tone::Auto
        } else {
            Tone::Curve(tone.curve)
        },
        deinterlace: filters.deinterlace,
        deblocking: match filters.deblock {
            Deblock::Off => Deblocking::Off,
            Deblock::Light => Deblocking::Light,
            Deblock::Strong => Deblocking::Strong,
        },
        debanding: match filters.deband {
            Deband::Off => Debanding::Off,
            Deband::Light => Debanding::Light,
            Deband::Strong => Debanding::Strong,
        },
        effects: block.effects,
        loudness: block.loudness,
    };
    assert_eq!(played, expected);
}

fn effects(tc: &TestCase) -> Effects {
    let gain = || gs::floats::<f32>().min_value(-12.0).max_value(12.0);
    Effects {
        night_mode: tc.draw(gs::booleans()),
        dialogue_boost: tc.draw(gs::booleans()),
        same_loudness: tc.draw(gs::booleans()),
        equalizer: Equalizer {
            on: tc.draw(gs::booleans()),
            bands: Bands::new(std::array::from_fn(|_| tc.draw(gain()))),
        },
        skip_silence: tc.draw(gs::booleans()),
    }
}

/// A URL as a sender might give one: of the web, of any case, often with
/// odd characters after it, or any text.
fn any_url(tc: &TestCase) -> String {
    let scheme = tc.draw(gs::sampled_from(vec![
        "http://", "https://", "HTTP://", "hTtPs://", "http:/", "file://", "",
    ]));
    let rest = tc.draw(hegel::one_of!(
        gs::from_regex(r"[a-z0-9.\-]{1,12}(:[0-9]{1,5})?(/[a-zA-Z0-9._%\-]{0,12}){0,3}")
            .fullmatch(true),
        gs::from_regex(r"[/?#][a-z]{0,4}").fullmatch(true),
        gs::text().max_size(24),
    ));
    format!("{scheme}{rest}")
}

/// A URL that a sender's load can have, the receiver reads as a stream's.
#[hegel::test(test_cases = 500)]
fn a_url_a_sender_can_load_is_read_as_a_streams(tc: TestCase) {
    let url = any_url(&tc);
    if peers::Command::Load(Box::new(Load::new(url.clone())))
        .checked()
        .is_ok()
    {
        let read = Source::parse_url(&url);
        assert!(matches!(read, Ok(Source::Url(_))), "{url:?}: {read:?}");
    }
}
