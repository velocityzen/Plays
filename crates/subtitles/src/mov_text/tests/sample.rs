use std::sync::Arc;

use super::*;
use crate::mov_text::{Frame, SCROLL_IN, SCROLL_OUT};
use crate::testing::{mov_text_entry, mov_text_sample};
use crate::{Align, Placement, Span};

/// What a part of a line looks like: its words, then whether they're
/// bold, italic and underlined, their color and background.
type Look = (String, [bool; 3], Option<u32>, Option<u32>);

/// Each run of `text` alike.
fn looks(text: &Text) -> Vec<Look> {
    let mut at = 0;
    text.spans
        .iter()
        .map(|span: &Span| {
            let words = text.text[at..at + span.len].to_owned();
            at += span.len;
            let faced = [span.bold, span.italic, span.underline];
            (words, faced, span.color, span.background)
        })
        .collect()
}

/// The words of `looks`, those with a background (highlighted, sung)
/// in brackets.
fn marked(looks: &[Look]) -> String {
    looks
        .iter()
        .map(|(words, _, _, background)| match background {
            Some(_) => format!("[{words}]"),
            None => words.clone(),
        })
        .collect()
}

/// A run of words in the default style, `color` and `background`.
fn plain(words: &str, color: Option<u32>, background: Option<u32>) -> Look {
    (words.to_owned(), [false; 3], color, background)
}

/// What `sample` shows from `start` till `end`, starting from `entry`,
/// its ticks milliseconds: each text's times and runs.
fn shown(
    sample: &[u8],
    entry: &Entry,
    times: (f64, Option<f64>),
) -> Vec<(f64, Option<f64>, Vec<Look>)> {
    let mut texts = Vec::new();
    Sample::read(sample)
        .unwrap()
        .shows(entry, times, 0.001, |start, end, text| {
            texts.push((start, end, looks(&text)));
        });
    texts
}

/// The runs of the one text `sample` shows from 0 till 1.
fn once(sample: &[u8], entry: &Entry) -> Vec<Look> {
    let mut texts = shown(sample, entry, (0.0, Some(1.0)));
    assert_eq!(texts.len(), 1);
    texts.remove(0).2
}

/// A range of characters, as boxes hold one.
fn range(first: u16, past: u16) -> Vec<u8> {
    [first.to_be_bytes(), past.to_be_bytes()].concat()
}

/// A style record of characters `first` till `past`: `face` and `color`.
fn record(first: u16, past: u16, face: u8, color: u32) -> Vec<u8> {
    [
        &range(first, past)[..],
        &[0, 1, face, 18],
        &color.to_be_bytes(),
    ]
    .concat()
}

/// A `krok` box starting at `start` ms, of `events`: each its end and
/// characters.
fn karaoke(start: u32, events: &[(u32, u16, u16)]) -> Vec<u8> {
    let count = u16::try_from(events.len()).unwrap().to_be_bytes();
    let events = events
        .iter()
        .flat_map(|&(end, first, past)| [&end.to_be_bytes()[..], &range(first, past)].concat());
    [&start.to_be_bytes()[..], &count]
        .concat()
        .into_iter()
        .chain(events)
        .collect()
}

#[test]
fn a_samples_text_is_utf_8_or_utf_16_its_lines_its_own() {
    let entry = Entry::default();
    let text = |bytes: &[u8]| -> String {
        let looks = once(bytes, &entry);
        looks.into_iter().map(|(words, ..)| words).collect()
    };
    assert_eq!(
        text(&mov_text_sample("Caf\u{e9}\r\nau lait", &[])),
        "Caf\u{e9}\nau lait"
    );
    // As it's written, not as ASS: braces and backslashes are words.
    assert_eq!(text(&mov_text_sample("{\\i1}a\\Nb", &[])), "{\\i1}a\\Nb");
    let utf16 = |big: bool| {
        let units = "\u{FEFF}H\u{e9}".encode_utf16();
        let bytes: Vec<u8> = units
            .flat_map(|unit| {
                if big {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                }
            })
            .collect();
        [
            &u16::try_from(bytes.len()).unwrap().to_be_bytes()[..],
            &bytes,
        ]
        .concat()
    };
    assert_eq!(text(&utf16(true)), "H\u{e9}");
    assert_eq!(text(&utf16(false)), "H\u{e9}");
    // A lone surrogate, bytes that aren't UTF-8.
    assert_eq!(text(&[0, 4, 0xFE, 0xFF, 0xD8, 0]), "\u{FFFD}");
    assert_eq!(text(&[0, 2, b'a', 0xFF]), "a\u{FFFD}");
    // Its length past its bytes.
    assert_eq!(text(&[0, 9, b'a']), "a");
    assert_eq!(shown(&[0, 0], &entry, (0.0, None)), []);
    assert_eq!(
        shown(&mov_text_sample(" \n ", &[]), &entry, (0.0, None)),
        []
    );
    assert_eq!(Sample::read(&[0]), None);
    let placed = Entry {
        placement: Placement::Top,
        align: Align::Left,
        ..entry
    };
    let mut texts = Vec::new();
    let sample = mov_text_sample("Up", &[]);
    Sample::read(&sample)
        .unwrap()
        .shows(&placed, (0.0, None), 0.001, |_, _, text| texts.push(text));
    assert_eq!(
        (texts[0].placement, texts[0].align),
        (Placement::Top, Align::Left)
    );
}

#[test]
fn style_records_style_their_characters_over_the_default() {
    let entry = Entry {
        style: Style {
            italic: true,
            ..Style::default()
        },
        ..Entry::default()
    };
    // Counted in characters: é is one.
    let styles = [
        &[0, 2][..],
        &record(1, 3, 1, 0xFF00_00FF),
        &record(4, 5, 4, 0xFFFF_FFFF),
    ]
    .concat();
    let sample = mov_text_sample("\u{e9}t\u{e9} ok", &[(b"styl", styles)]);
    assert_eq!(
        once(&sample, &entry),
        [
            ("\u{e9}".to_owned(), [false, true, false], None, None),
            (
                "t\u{e9}".to_owned(),
                [true, false, false],
                Some(0xFF_0000),
                None
            ),
            (" ".to_owned(), [false, true, false], None, None),
            ("o".to_owned(), [false, false, true], None, None),
            ("k".to_owned(), [false, true, false], None, None),
        ]
    );
    // One after another.
    let styles = [&[0, 2][..], &record(0, 1, 1, !0), &record(1, 2, 2, !0)].concat();
    let looks = once(
        &mov_text_sample("abc", &[(b"styl", styles)]),
        &Entry::default(),
    );
    let faces: Vec<_> = looks.iter().map(|(_, faced, ..)| *faced).collect();
    assert_eq!(
        faces,
        [[true, false, false], [false, true, false], [false; 3]]
    );
    // More records said than there are, one cut short; fewer, the rest
    // passed over; none.
    let styles = [&[0, 9][..], &record(0, 1, 1, 0xFFFF_FFFF), &[0; 6]].concat();
    let looks = once(
        &mov_text_sample("ab", &[(b"styl", styles)]),
        &Entry::default(),
    );
    assert_eq!(looks[0].1, [true, false, false]);
    let styles = [&[0, 1][..], &record(0, 1, 1, !0), &record(1, 2, 1, !0)].concat();
    let looks = once(
        &mov_text_sample("ab", &[(b"styl", styles)]),
        &Entry::default(),
    );
    assert_eq!(looks[1], plain("b", None, None));
    let looks = once(
        &mov_text_sample("ab", &[(b"styl", vec![0])]),
        &Entry::default(),
    );
    assert_eq!(looks, [plain("ab", None, None)]);
}

/// A style record of characters `first` till `past` in font `font`,
/// `size` tall, white.
fn sized(first: u16, past: u16, font: u16, size: u8) -> Vec<u8> {
    [
        &range(first, past)[..],
        &font.to_be_bytes(),
        &[0, size, 0xFF, 0xFF, 0xFF, 0xFF],
    ]
    .concat()
}

/// The one text `sample` shows from 0 till 1, starting from `entry`.
fn text_of(sample: &[u8], entry: &Entry) -> Text {
    let mut texts = Vec::new();
    Sample::read(sample)
        .unwrap()
        .shows(entry, (0.0, Some(1.0)), 0.001, |_, _, text| {
            texts.push(text)
        });
    assert_eq!(texts.len(), 1);
    texts.remove(0)
}

#[test]
fn style_records_size_their_text_and_name_its_fonts() {
    // Its default style is in font 1, 18 tall.
    let mut entry = Entry::read(&mov_text_entry(0, [0, 0]));
    entry.fonts = vec![(1, "Serif".into()), (2, "Mono".into()), (4, "Sans".into())];
    let styled_in = |entry: &Entry, records: &[Vec<u8>]| {
        let count = u16::try_from(records.len()).unwrap().to_be_bytes();
        let styl = [&count[..], &records.concat()].concat();
        text_of(&mov_text_sample("big rest", &[(b"styl", styl)]), entry)
    };
    let styled = |records: &[Vec<u8>]| styled_in(&entry, records);
    let fonts = |text: &Text| -> Vec<(usize, u8)> {
        text.spans
            .iter()
            .map(|span| (span.len, span.font))
            .collect()
    };
    // As its first letter's size is to the default's; a font not in the
    // table, or the default's, the settings'.
    let text = styled(&[sized(0, 3, 2, 36), sized(4, 8, 3, 9)]);
    assert_eq!(text.size, 2.0);
    assert_eq!(text.fonts, [Arc::from("Mono")]);
    assert_eq!(fonts(&text), [(3, 1), (5, 0)]);
    // Its first letter in the default style, whatever follows.
    assert_eq!(styled(&[sized(4, 8, 2, 36)]).size, 1.0);
    let text = styled(&[sized(0, 3, 4, 9), sized(4, 8, 2, 9), sized(8, 9, 1, 9)]);
    assert_eq!(text.size, 0.5);
    assert_eq!(text.fonts, [Arc::from("Sans"), Arc::from("Mono")]);
    assert_eq!(fonts(&text), [(3, 1), (1, 0), (4, 2)]);
    let text = styled(&[sized(0, 8, 1, 18)]);
    assert_eq!((text.size, text.fonts.len()), (1.0, 0));
    // Sizes of none: the default's.
    assert_eq!(styled(&[sized(0, 8, 1, 0)]).size, 1.0);
    let sizeless = Entry {
        style: Style {
            size: 0,
            ..entry.style
        },
        ..entry.clone()
    };
    assert_eq!(styled_in(&sizeless, &[sized(0, 8, 1, 36)]).size, 1.0);
    // As FFmpeg's decoder starts a track whose entry it can't read: 16.
    assert_eq!(
        styled_in(&Entry::default(), &[sized(0, 8, 1, 32)]).size,
        2.0
    );
    // Its first letter, past spaces.
    let styl = [&[0, 2][..], &sized(0, 2, 1, 9), &sized(2, 5, 1, 36)].concat();
    let spaced = text_of(&mov_text_sample("  big", &[(b"styl", styl)]), &entry);
    assert_eq!(spaced.size, 2.0);
}

#[test]
fn highlighted_text_is_behind_its_color_or_in_inverse_video() {
    let entry = Entry {
        background: 0x1122_33FF,
        ..Entry::default()
    };
    let lit = mov_text_sample("abc", &[(b"hlit", range(1, 2))]);
    assert_eq!(
        once(&lit, &entry),
        [
            plain("a", None, None),
            plain("b", Some(0x11_2233), Some(0xFFFF_FFFF)),
            plain("c", None, None),
        ]
    );
    let colored = mov_text_sample(
        "abc",
        &[(b"hclr", vec![1, 2, 3, 4]), (b"hlit", range(1, 9))],
    );
    assert_eq!(
        once(&colored, &entry),
        [plain("a", None, None), plain("bc", None, Some(0x0102_0304))]
    );
    // Boxes too short for what they hold, passed over.
    let short = mov_text_sample("abc", &[(b"hlit", vec![0, 1]), (b"hclr", vec![1])]);
    assert_eq!(once(&short, &entry), [plain("abc", None, None)]);
    let after = mov_text_sample(
        "abc",
        &[
            (b"hlit", range(0, 1)),
            (b"hclr", vec![1, 2, 3, 4]),
            (b"hlit", vec![0, 1]),
            (b"hclr", vec![1]),
        ],
    );
    assert_eq!(once(&after, &entry)[0], plain("a", None, Some(0x0102_0304)));
}

#[test]
fn karaoke_highlights_what_it_sings_as_its_events_go() {
    let entry = Entry::default();
    let inverse = Some(0xFFFF_FFFF);
    let sung = |words: &str| plain(words, Some(0), inverse);
    // From 125 ms: "ab" till 375, a pause till 500, "c" till 750.
    let krok = karaoke(125, &[(375, 0, 2), (500, 2, 2), (750, 2, 3)]);
    let sample = mov_text_sample("abc", &[(b"krok", krok)]);
    assert_eq!(
        shown(&sample, &entry, (1.0, Some(2.0))),
        [
            (1.0, Some(1.125), vec![plain("abc", None, None)]),
            (1.125, Some(1.375), vec![sung("ab"), plain("c", None, None)]),
            (1.375, Some(1.5), vec![plain("abc", None, None)]),
            (1.5, Some(1.75), vec![plain("ab", None, None), sung("c")]),
            (1.75, Some(2.0), vec![plain("abc", None, None)]),
        ]
    );
    // Continuous: from the first character on, and kept sung.
    let continuous = Entry {
        flags: CONTINUOUS_KARAOKE,
        ..entry.clone()
    };
    assert_eq!(
        shown(&sample, &continuous, (1.0, None)),
        [
            (1.0, Some(1.125), vec![plain("abc", None, None)]),
            (1.125, Some(1.5), vec![sung("ab"), plain("c", None, None)]),
            (1.5, None, vec![sung("abc")]),
        ]
    );
    // Pauses keep what's sung, the last too.
    let paused = karaoke(0, &[(250, 0, 2), (500, 3, 3), (750, 3, 4), (900, 4, 4)]);
    let paused = mov_text_sample("ab c", &[(b"krok", paused)]);
    let kept: Vec<_> = shown(&paused, &continuous, (0.0, Some(1.0)))
        .iter()
        .map(|(start, end, looks)| (*start, *end, marked(looks)))
        .collect();
    assert_eq!(
        kept,
        [
            (0.0, Some(0.5), "[ab] c".to_owned()),
            (0.5, Some(1.0), "[ab c]".to_owned())
        ]
    );
    // Events past its end are cut off; one starting with it, as soon as
    // it starts.
    let late = mov_text_sample("ab", &[(b"krok", karaoke(0, &[(500, 0, 1), (900, 1, 2)]))]);
    assert_eq!(
        shown(&late, &entry, (0.0, Some(0.7))),
        [
            (0.0, Some(0.5), vec![sung("a"), plain("b", None, None)]),
            (0.5, Some(0.7), vec![plain("a", None, None), sung("b")]),
        ]
    );
    // With a highlight color, behind what it sings.
    let colored = mov_text_sample(
        "ab",
        &[
            (b"hclr", vec![9, 9, 9, 0xFF]),
            (b"krok", karaoke(0, &[(500, 1, 2)])),
        ],
    );
    assert_eq!(
        shown(&colored, &entry, (0.0, Some(0.5))),
        [(
            0.0,
            Some(0.5),
            vec![plain("a", None, None), plain("b", None, Some(0x0909_09FF))]
        )]
    );
    // More events said than there are.
    let mut said = karaoke(0, &[(500, 0, 1)]);
    said[5] = 3;
    let cut = mov_text_sample("ab", &[(b"krok", said)]);
    assert_eq!(shown(&cut, &entry, (0.0, Some(1.0))).len(), 2);
    // Fewer, the rest passed over.
    let mut said = karaoke(0, &[(250, 0, 1), (500, 1, 2)]);
    said[5] = 1;
    let fewer = mov_text_sample("ab", &[(b"krok", said)]);
    assert_eq!(shown(&fewer, &entry, (0.0, Some(1.0))).len(), 2);
    let short = mov_text_sample("ab", &[(b"krok", vec![0; 5])]);
    assert_eq!(shown(&short, &entry, (0.0, Some(1.0))).len(), 1);
}

#[test]
fn a_sample_sings_its_first_karaoke_events_each_in_its_time_and_no_more() {
    let entry = Entry::default();
    let letters = 64;
    let text = "x".repeat(letters);
    // A letter sung a millisecond, over and over, more than are sung.
    let events: Vec<(u32, u16, u16)> = (0..2 * MOST_EVENTS)
        .map(|n| {
            let sung = u16::try_from(n % letters).unwrap();
            (u32::try_from(n).unwrap() + 1, sung, sung + 1)
        })
        .collect();
    let sample = mov_text_sample(&text, &[(b"krok", karaoke(0, &events))]);
    let shown = shown(&sample, &entry, (0.0, Some(10.0)));
    assert_eq!(shown.len(), MOST_EVENTS + 1);
    for (n, (start, end, looks)) in shown[..MOST_EVENTS].iter().enumerate() {
        let at = |n: usize| n as f64 * 0.001;
        assert_eq!((*start, *end), (at(n), Some(at(n + 1))));
        let before = n % letters;
        let after = letters - before - 1;
        let sung = format!("{}[x]{}", "x".repeat(before), "x".repeat(after));
        assert_eq!(marked(looks), sung);
    }
    // Then as it is, the rest not sung.
    let (start, end, looks) = &shown[MOST_EVENTS];
    assert_eq!((*start, *end), (0.001 * MOST_EVENTS as f64, Some(10.0)));
    assert_eq!(marked(looks), text);
}

/// A sample whose every letter has its own look, sung a letter at a time:
/// each moment holds all of them, so past some it's all shown at once.
#[test]
fn a_sample_that_takes_too_much_to_sing_shows_unsung_to_its_end() {
    let letters = 4096_u16;
    let text = "x".repeat(letters.into());
    let mut styles = letters.to_be_bytes().to_vec();
    for n in 0..letters {
        let color = 0xFF | (u32::from(n) << 8);
        styles.extend(record(n, n + 1, 0, color));
    }
    let events: Vec<(u32, u16, u16)> = (0..1000).map(|n| (u32::from(n) + 1, n, n + 1)).collect();
    let boxes = [
        (b"styl", styles),
        (b"krok", karaoke(0, &events)),
        (b"blnk", range(0, 2)),
    ];
    let bytes = mov_text_sample(&text, &boxes);
    let shown = shown(&bytes, &Entry::default(), (0.0, Some(10.0)));
    let size = |looks: &[Look]| usize::from(letters) + looks.len() * size_of::<Span>();
    let whole: usize = shown.iter().map(|(.., looks)| size(looks)).sum();
    let most = (KEPT * bytes.len()).max(KEPT_AT_LEAST) + 2 * size(&shown[0].2);
    assert!(whole <= most, "{whole} bytes, {most} at most");
    let (last, sung) = shown.split_last().unwrap();
    assert!(sung.len() > 1, "it's sung till then");
    for (n, (start, end, looks)) in sung.iter().enumerate() {
        assert_eq!(
            (*start, *end),
            (0.001 * n as f64, Some(0.001 * (n + 1) as f64))
        );
        assert!(marked(looks).starts_with(&format!("{}[x]x", "x".repeat(n))));
    }
    assert_eq!((last.0, last.1), (0.001 * sung.len() as f64, Some(10.0)));
    assert_eq!(marked(&last.2), text, "none sung, and none out");
}

#[test]
fn a_sample_links_and_blinks_its_first_ranges_and_no_more() {
    let entry = Entry::default();
    let letters = MOST_RANGES + 44;
    let text = "x".repeat(letters);
    let each = |kind: &'static [u8; 4]| {
        (0..u16::try_from(letters).unwrap()).map(move |n| match kind {
            b"href" => (kind, [&range(n, n + 1)[..], &[1], b"a", &[0]].concat()),
            _ => (kind, range(n, n + 1)),
        })
    };
    let links: Vec<_> = each(b"href").collect();
    let linked = (
        "x".repeat(MOST_RANGES),
        [false, false, true],
        Some(LINK),
        None,
    );
    assert_eq!(
        once(&mov_text_sample(&text, &links), &entry),
        [linked, plain(&"x".repeat(44), None, None)]
    );
    let blinks: Vec<_> = each(b"blnk").collect();
    let shown = shown(&mov_text_sample(&text, &blinks), &entry, (0.0, Some(1.0)));
    assert_eq!(
        shown,
        [
            (0.0, Some(0.5), vec![plain(&text, None, None)]),
            (0.5, Some(1.0), vec![plain(&"x".repeat(44), None, None)]),
        ]
    );
}

#[test]
fn links_are_underlined_and_blue() {
    let href = [&range(0, 2)[..], &[3], b"a.b", &[1], b"x"].concat();
    let sample = mov_text_sample("Go on", &[(b"href", href)]);
    assert_eq!(
        once(&sample, &Entry::default()),
        [
            ("Go".to_owned(), [false, false, true], Some(LINK), None),
            plain(" on", None, None),
        ]
    );
}

#[test]
fn blinking_text_goes_every_other_moment() {
    let entry = Entry::default();
    let sample = mov_text_sample("a b", &[(b"blnk", range(2, 3))]);
    let (on, out) = (vec![plain("a b", None, None)], vec![plain("a", None, None)]);
    assert_eq!(
        shown(&sample, &entry, (1.0, Some(2.2))),
        [
            (1.0, Some(1.5), on.clone()),
            (1.5, Some(2.0), out.clone()),
            (2.0, Some(2.2), on.clone()),
        ]
    );
    // Open, it shows throughout.
    assert_eq!(
        shown(&sample, &entry, (1.0, None)),
        [(1.0, None, on.clone())]
    );
    // A while, and then it stops blinking.
    let long = shown(&sample, &entry, (0.0, Some(1000.0)));
    assert_eq!(long.len(), BLINKS as usize + 1);
    let last = long.last().unwrap();
    assert_eq!(
        (last.0, last.1, &last.2),
        (f64::from(BLINKS) * BLINK, Some(1000.0), &on)
    );
    // As its karaoke sings, before and after it stops blinking.
    let krok = karaoke(750, &[(1250, 0, 1), (150_750, 0, 1)]);
    let sung = mov_text_sample("a b", &[(b"blnk", range(2, 3)), (b"krok", krok)]);
    let changes: Vec<(f64, String)> = shown(&sung, &entry, (0.0, Some(200.0)))
        .iter()
        .map(|(start, _, looks)| (*start, marked(looks)))
        .collect();
    fn changed(changes: &[(f64, String)]) -> Vec<(f64, &str)> {
        changes
            .iter()
            .map(|(at, words)| (*at, words.as_str()))
            .collect()
    }
    assert_eq!(
        changed(&changes[..5]),
        [
            (0.0, "a b"),
            (0.5, "a"),
            (0.75, "[a]"),
            (1.0, "[a] b"),
            (1.5, "[a]")
        ]
    );
    assert_eq!(
        changed(&changes[changes.len() - 3..]),
        [(119.5, "[a]"), (120.0, "[a] b"), (150.75, "a b")]
    );
    // All of it blinking: nothing while it's out.
    let all = mov_text_sample("ab", &[(b"blnk", range(0, 2))]);
    let times: Vec<_> = shown(&all, &entry, (0.0, Some(1.5)))
        .into_iter()
        .map(|(start, end, _)| (start, end))
        .collect();
    assert_eq!(times, [(0.0, Some(0.5)), (1.0, Some(1.5))]);
}

#[test]
fn a_sample_shows_nothing_from_a_moment_that_starts_at_its_end() {
    // From 0.6 till 1.1 is a little more than 0.5, when blinking text
    // goes; but 0.6 and 0.5 is 1.1.
    let sample = mov_text_sample("a b", &[(b"blnk", range(2, 3))]);
    let times: Vec<_> = shown(&sample, &Entry::default(), (0.6, Some(1.1)))
        .into_iter()
        .map(|(start, end, _)| (start, end))
        .collect();
    assert_eq!(times, [(0.6, Some(1.1))]);
}

#[test]
fn a_samples_text_box_and_scroll_delay_are_its_own() {
    // Its entry's box its region, the bottom half of a picture 640 × 480;
    // scrolled in, then out.
    let entry = Entry {
        flags: SCROLL_IN | SCROLL_OUT,
        frame: Some(Frame {
            picture: (640.0, 480.0),
            region: [0.0, 240.0, 640.0, 240.0],
        }),
        ..Entry::default()
    };
    let text_box = |sample: &[u8]| *text_of(sample, &entry).text_box.unwrap();
    let region = [0.0, 0.5, 1.0, 1.0];
    let plain = mov_text_sample("Hi", &[]);
    assert_eq!(text_box(&plain).rect, region);
    assert_eq!(text_box(&plain).marquee.unwrap().delay, 0.0);
    // Its entry's own box, where it has none.
    let boxed = Entry {
        text_box: [48, 64, 192, 576],
        ..entry.clone()
    };
    let entrys = text_of(&plain, &boxed).text_box.unwrap();
    assert_eq!(entrys.rect, [0.1, 0.6, 0.9, 0.9]);
    // Its own box over its entry's, and held still 250 of its ticks.
    let tbox = vec![0, 48, 0, 64, 0, 192, 2, 64];
    let dlay = 250u32.to_be_bytes().to_vec();
    let own = mov_text_sample("Hi", &[(b"tbox", tbox.clone()), (b"dlay", dlay.clone())]);
    assert_eq!(text_box(&own).rect, [0.1, 0.6, 0.9, 0.9]);
    assert_eq!(text_box(&own).marquee.unwrap().delay, 0.25);
    // Too short for what they hold, passed over.
    let short = mov_text_sample(
        "Hi",
        &[(b"tbox", tbox[..7].to_vec()), (b"dlay", dlay[..3].to_vec())],
    );
    assert_eq!(text_box(&short).rect, region);
    assert_eq!(text_box(&short).marquee.unwrap().delay, 0.0);
    // The last whole one of each.
    let whole = vec![0, 0, 0, 0, 0, 240, 2, 128];
    let again = mov_text_sample(
        "Hi",
        &[
            (b"tbox", whole),
            (b"tbox", tbox.clone()),
            (b"tbox", tbox[..7].to_vec()),
            (b"dlay", dlay.clone()),
            (b"dlay", dlay[..3].to_vec()),
        ],
    );
    assert_eq!(text_box(&again).rect, [0.1, 0.6, 0.9, 0.9]);
    assert_eq!(text_box(&again).marquee.unwrap().delay, 0.25);
    // Each text it shows as its karaoke sings is as far into it as it is.
    let sung = mov_text_sample("Hi", &[(b"krok", karaoke(500, &[(1000, 0, 2)]))]);
    let mut froms = Vec::new();
    Sample::read(&sung)
        .unwrap()
        .shows(&entry, (2.0, Some(4.0)), 0.001, |start, _, text| {
            let marquee = text.marquee().copied().unwrap();
            froms.push((start, marquee.from, marquee.at, marquee.length));
        });
    assert_eq!(
        froms,
        [
            (2.0, 0.0, 0.0, 2.0),
            (2.5, 0.25, 0.25, 2.0),
            (3.0, 0.5, 0.5, 2.0)
        ]
    );
    // Where it's not known where its track is, nowhere.
    let unframed = Entry {
        frame: None,
        ..entry.clone()
    };
    assert_eq!(text_of(&own, &unframed).cue_box, None);
}
