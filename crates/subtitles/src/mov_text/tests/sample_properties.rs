use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;
use crate::cue::properties::assert_well_formed;
use crate::testing::{mov_text_entry, mov_text_sample};

/// A count of `written` things: as many, fewer, or any.
fn count(tc: &TestCase, written: usize) -> u16 {
    let written = u16::try_from(written).unwrap();
    tc.draw(hegel::one_of!(
        gs::just(written),
        gs::integers::<u16>().max_value(written),
        gs::integers::<u16>(),
    ))
}

/// Any of a sample's boxes, in any order, any of them again or not at all,
/// some cut short: each read back as written, as far as there's room for
/// it, and one too short for what it holds passed over.
#[hegel::test]
fn a_samples_text_and_boxes_read_back_as_written(tc: TestCase) {
    let text = tc.draw(gs::text().max_size(60));
    let kinds: [&[u8; 4]; 8] = [
        b"styl", b"hlit", b"hclr", b"krok", b"href", b"blnk", b"tbox", b"dlay",
    ];
    let mut boxes: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
    // What's read of them so far.
    let mut styles: Vec<[u8; 12]> = Vec::new();
    let (mut highlight, mut highlight_color, mut text_box) = (None, None, None);
    let mut karaoke: Option<(u32, Vec<[u8; 8]>)> = None;
    let (mut links, mut blinks) = (Vec::new(), Vec::new());
    let mut delay = 0;
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(8)) {
        let kind = kinds[tc.draw(gs::integers::<usize>().max_value(kinds.len() - 1))];
        let pair = || tc.draw(gs::arrays::<_, u16, 2>(gs::integers::<u16>()));
        let range = |[first, past]: [u16; 2]| [first.to_be_bytes(), past.to_be_bytes()].concat();
        // Its content, what it holds after a count of them saying how
        // many.
        let content = match kind {
            b"styl" => {
                let records =
                    tc.draw(gs::vecs(gs::arrays::<_, u8, 12>(gs::integers::<u8>())).max_size(4));
                let count = count(&tc, records.len());
                [&count.to_be_bytes()[..], &records.concat()].concat()
            }
            b"hlit" => range(pair()),
            b"hclr" => tc.draw(gs::integers::<u32>()).to_be_bytes().to_vec(),
            b"krok" => {
                let events =
                    tc.draw(gs::vecs(gs::arrays::<_, u8, 8>(gs::integers::<u8>())).max_size(4));
                let start = tc.draw(gs::integers::<u32>()).to_be_bytes();
                let count = count(&tc, events.len()).to_be_bytes();
                [&start[..], &count, &events.concat()].concat()
            }
            b"href" => [&range(pair())[..], &[1], b"a", &[0]].concat(),
            b"blnk" => range(pair()),
            b"tbox" => {
                let text_box = tc.draw(gs::arrays::<_, i16, 4>(gs::integers::<i16>()));
                text_box.map(i16::to_be_bytes).concat()
            }
            _ => tc.draw(gs::integers::<u32>()).to_be_bytes().to_vec(),
        };
        // What's read of it, as far as it holds it.
        let cut = tc.draw(gs::optional(
            gs::integers::<usize>().max_value(content.len()),
        ));
        let content = content[..cut.unwrap_or(content.len())].to_vec();
        let u16_at = |at: usize| u16::from_be_bytes([content[at], content[at + 1]]);
        let u32_at = |at: usize| u32::from_be_bytes(content[at..at + 4].try_into().unwrap());
        match kind {
            b"styl" if content.len() >= 2 => {
                let held = content[2..].as_chunks::<12>().0;
                styles = held[..usize::from(u16_at(0)).min(held.len())].to_vec();
            }
            b"hlit" if content.len() >= 4 => highlight = Some((u16_at(0), u16_at(2))),
            b"hclr" if content.len() >= 4 => highlight_color = Some(u32_at(0)),
            b"krok" if content.len() >= 6 => {
                let held = content[6..].as_chunks::<8>().0;
                let sung = usize::from(u16_at(4)).min(held.len()).min(MOST_EVENTS);
                karaoke = Some((u32_at(0), held[..sung].to_vec()));
            }
            b"href" if content.len() >= 4 => links.push((u16_at(0), u16_at(2))),
            b"blnk" if content.len() >= 4 => blinks.push((u16_at(0), u16_at(2))),
            b"tbox" if content.len() >= 8 => {
                text_box = Some([0, 2, 4, 6].map(|at| u16_at(at).cast_signed()));
            }
            b"dlay" if content.len() >= 4 => delay = u32_at(0),
            _ => {}
        }
        boxes.push((kind, content));
    }
    let bytes = mov_text_sample(&text, &boxes);
    let sample = Sample::read(&bytes).unwrap();
    assert_eq!(
        sample,
        Sample {
            text: text.as_str().into(),
            styles: &styles,
            highlight,
            highlight_color,
            karaoke: karaoke
                .as_ref()
                .map(|(start, events)| (*start, &events[..])),
            links,
            blinks,
            text_box,
            delay,
            read: bytes.len(),
        }
    );
}

#[hegel::test]
fn utf_16_after_its_mark_reads_back_as_written(tc: TestCase) {
    let text = tc.draw(gs::text().max_size(30));
    let big = tc.draw(gs::booleans());
    let units = text.encode_utf16().flat_map(|unit| {
        if big {
            unit.to_be_bytes()
        } else {
            unit.to_le_bytes()
        }
    });
    let mark = if big { [0xFE, 0xFF] } else { [0xFF, 0xFE] };
    let written: Vec<u8> = mark.into_iter().chain(units).collect();
    let length = u16::try_from(written.len()).unwrap().to_be_bytes();
    let bytes = [&length[..], &written].concat();
    let sample = Sample::read(&bytes).unwrap();
    assert_eq!(sample.text, text);
}

#[hegel::test]
fn any_bytes_are_a_sample_but_too_few_for_its_length(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(100));
    let sample = Sample::read(&bytes);
    assert_eq!(sample.is_none(), bytes.len() < 2);
    if let Some(sample) = sample {
        assert!(sample.styles.len() * 12 <= bytes.len());
    }
}

/// How long a track's ticks last: a second over any number of them up to
/// 90,000.
fn tick(tc: &TestCase) -> f64 {
    1.0 / f64::from(tc.draw(gs::integers::<u32>().min_value(1).max_value(90_000)))
}

/// A sample of any text, sung by karaoke events at any times, some of it
/// blinking, from any time and as long as any or open, in a track of any
/// ticks: it shows its texts one after another, each from its start till
/// its end, within the sample.
#[hegel::test]
fn a_sample_shows_its_texts_one_after_another_within_it(tc: TestCase) {
    let text = tc.draw(gs::from_regex(r"[a-z ]{1,12}").fullmatch(true));
    let length = u16::try_from(text.len()).unwrap();
    let at = || tc.draw(gs::integers::<u16>().max_value(length));
    let mut boxes: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
    let tick = tick(&tc);
    // When its karaoke starts and each event ends, in ticks: any, or
    // within as long as a sample's start goes, where its end, worked out
    // from its start, is as often a little later as earlier.
    let near = (1000.0 / tick).min(f64::from(u32::MAX)) as u32;
    let ticks = || hegel::one_of!(gs::integers::<u32>(), gs::integers::<u32>().max_value(near));
    let mut sung_at = Vec::new();
    if tc.draw(gs::booleans()) {
        let events = tc.draw(gs::vecs(ticks()).max_size(8));
        let sung = events
            .iter()
            .flat_map(|&end| [&end.to_be_bytes()[..], &range(at(), at())].concat());
        let count = u16::try_from(events.len()).unwrap().to_be_bytes();
        let start = tc.draw(ticks());
        sung_at.push(start);
        sung_at.extend(&events);
        let start = start.to_be_bytes();
        let krok = [&start[..], &count]
            .concat()
            .into_iter()
            .chain(sung)
            .collect();
        boxes.push((b"krok", krok));
    }
    let blinks = tc.draw(gs::integers::<usize>().max_value(3));
    for _ in 0..blinks {
        boxes.push((b"blnk", range(at(), at())));
    }
    let sample = mov_text_sample(&text, &boxes);
    let sample = Sample::read(&sample).unwrap();
    let entry = Entry::read(&mov_text_entry(tc.draw(gs::integers::<u32>()), [0, 0]));
    // When it may change, from its start: its karaoke's times and its
    // blinking's.
    let changes: Vec<f64> = sung_at
        .iter()
        .map(|&at| f64::from(at) * tick)
        .chain(
            (1..=BLINKS)
                .map(|n| f64::from(n) * BLINK)
                .filter(|_| blinks > 0),
        )
        .collect();
    // Any start, or a whole millisecond, as a track's times often are.
    let mut start = tc.draw(hegel::one_of!(
        gs::floats::<f64>().min_value(0.0).max_value(1000.0),
        gs::integers::<u32>()
            .max_value(1_000_000)
            .map(|ms| f64::from(ms) / 1000.0)
    ));
    let length = tc.draw(gs::optional(
        gs::floats::<f64>().min_value(0.0).max_value(600.0),
    ));
    // Any length, or one that ends at a change, or an ulp either side of
    // it: there, its length worked out from its end can round past the
    // change, which random lengths almost never meet. It does where its
    // start and the change add up to more than they are, and the change
    // is less than its start, so that their sum is in a binade above the
    // change's: so mostly it starts a whole millisecond, no binary
    // fraction, from the change to four times it.
    let end = length.map(|length| {
        if changes.is_empty() || tc.draw(gs::integers::<u8>().max_value(3)) == 0 {
            return start + length;
        }
        let at = tc.draw(gs::sampled_from(changes.clone()));
        if tc.draw(gs::integers::<u8>().max_value(3)) > 0 {
            let least = (at * 1000.0).ceil() as u64;
            let ms = tc.draw(
                gs::integers::<u64>()
                    .min_value(least)
                    .max_value(least.saturating_mul(4).max(least + 1000)),
            );
            start = ms as f64 / 1000.0;
        }
        let ends = [(start + at).next_down(), start + at, (start + at).next_up()];
        // Mostly, where there's one, an end at the change whose length
        // rounds past it.
        let past: Vec<f64> = ends
            .into_iter()
            .filter(|&end| start + at >= end && end - start > at)
            .collect();
        let end = if !past.is_empty() && tc.draw(gs::integers::<u8>().max_value(3)) > 0 {
            tc.draw(gs::sampled_from(past))
        } else {
            tc.draw(gs::sampled_from(ends.to_vec()))
        };
        end.max(start)
    });
    let mut shown: Vec<(f64, Option<f64>)> = Vec::new();
    sample.shows(&entry, (start, end), tick, |from, till, text| {
        assert_well_formed(&text);
        shown.push((from, till));
    });
    for &(from, till) in &shown {
        assert!(start <= from);
        if let Some(till) = till {
            // A sample of no length from its start till then.
            assert!(
                from < till || from == till && end == Some(start),
                "{from} till {till}"
            );
            assert!(end.is_none_or(|end| till <= end));
        }
    }
    // Each from its start, or when its karaoke sings or its blinking text
    // goes or comes back.
    let sung_at: Vec<f64> = sung_at.iter().map(|&at| f64::from(at) * tick).collect();
    let blinked = |from: f64| (1..=BLINKS).any(|n| start + f64::from(n) * BLINK == from);
    for &(from, _) in &shown {
        assert!(
            from == start
                || sung_at.iter().any(|&at| start + at == from)
                || blinks > 0 && blinked(from),
            "{from} from {start}, its karaoke at {sung_at:?}"
        );
    }
    // One after another: each from when the one before ends, or later
    // where nothing shows between them, as blinking text all out.
    for pair in shown.windows(2) {
        let (till, next) = (pair[0].1, pair[1].0);
        assert!(till.is_some_and(|till| till <= next), "{pair:?}");
        assert!(till == Some(next) || blinks > 0, "{pair:?}");
    }
}

/// A range of characters, as boxes hold one.
fn range(first: u16, past: u16) -> Vec<u8> {
    [first.to_be_bytes(), past.to_be_bytes()].concat()
}

/// However many karaoke events, links and blinking ranges a sample has,
/// thousands where few are read, and however long it shows, it shows no
/// more texts than its first karaoke events and its blinking come to, a
/// few more, each no more than its text.
#[hegel::test(test_cases = 40)]
fn a_sample_shows_no_more_than_its_text_a_few_times_over(tc: TestCase) {
    let letters = tc.draw(gs::integers::<u16>().min_value(1).max_value(400));
    let text = tc
        .draw(gs::from_regex(r"[a-z ]{1,4}").fullmatch(true))
        .repeat(usize::from(letters))
        .chars()
        .take(usize::from(letters))
        .collect::<String>();
    let length = u16::try_from(text.len()).unwrap();
    let within = |n: u16| (n % length, n % length + 1);
    let mut boxes: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
    let events = tc.draw(gs::integers::<u16>().max_value(4000));
    if events > 0 {
        let step = tc.draw(gs::integers::<u32>().min_value(1).max_value(1000));
        let sung = (0..events).flat_map(|n| {
            let (first, past) = within(n);
            [
                &((u32::from(n) + 1) * step).to_be_bytes()[..],
                &range(first, past),
            ]
            .concat()
        });
        let krok = [&0_u32.to_be_bytes()[..], &events.to_be_bytes()]
            .concat()
            .into_iter()
            .chain(sung)
            .collect();
        boxes.push((b"krok", krok));
    }
    for n in 0..tc.draw(gs::integers::<u16>().max_value(600)) {
        let (first, past) = within(n);
        boxes.push((
            b"href",
            [&range(first, past)[..], &[1], b"a", &[0]].concat(),
        ));
    }
    for n in 0..tc.draw(gs::integers::<u16>().max_value(600)) {
        let (first, past) = within(n);
        boxes.push((b"blnk", range(first, past)));
    }
    let sample = mov_text_sample(&text, &boxes);
    let lasting = tc.draw(gs::floats::<f64>().min_value(0.001).max_value(1e6));
    let mut shown = Vec::new();
    Sample::read(&sample).unwrap().shows(
        &Entry::default(),
        (0.0, Some(lasting)),
        tick(&tc),
        |_, _, text| shown.push((text.text.len(), text.spans.len())),
    );
    let most = MOST_EVENTS + BLINKS as usize + 2;
    assert!(
        shown.len() <= most,
        "{} texts of {events} events",
        shown.len()
    );
    for (bytes, spans) in shown {
        assert!(
            bytes <= text.len() && spans <= text.len(),
            "{bytes}, {spans} of {}",
            text.len()
        );
    }
}
