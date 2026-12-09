use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;
use crate::testing::{mov_text_entry, mov_text_sample};

#[hegel::test]
fn a_samples_text_and_boxes_read_back_as_written(tc: TestCase) {
    let text = tc.draw(gs::text().max_size(60));
    let records = tc.draw(gs::vecs(gs::arrays::<_, u8, 12>(gs::integers::<u8>())).max_size(4));
    let highlight = tc.draw(gs::arrays::<_, u16, 2>(gs::integers::<u16>()));
    let color = tc.draw(gs::integers::<u32>());
    let text_box = tc.draw(gs::arrays::<_, i16, 4>(gs::integers::<i16>()));
    let delay = tc.draw(gs::integers::<u32>());
    let count = u16::try_from(records.len()).unwrap().to_be_bytes();
    let styles = [&count[..], &records.concat()].concat();
    let bytes = mov_text_sample(
        &text,
        &[
            (b"styl", styles),
            (b"hlit", highlight.map(u16::to_be_bytes).concat()),
            (b"hclr", color.to_be_bytes().to_vec()),
            (b"tbox", text_box.map(i16::to_be_bytes).concat()),
            (b"dlay", delay.to_be_bytes().to_vec()),
        ],
    );
    let sample = Sample::read(&bytes).unwrap();
    assert_eq!(sample.text, text);
    assert_eq!(sample.styles, records);
    assert_eq!(sample.highlight, Some((highlight[0], highlight[1])));
    assert_eq!(sample.highlight_color, Some(color));
    assert_eq!(sample.text_box, Some(text_box));
    assert_eq!(sample.delay, delay);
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
    let Some(sample) = sample else {
        return;
    };
    assert!(sample.styles.len() * 12 <= bytes.len());
    let entry = Entry::read(&mov_text_entry(tc.draw(gs::integers::<u32>()), [0, 0]));
    let start = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(1000.0));
    let length = tc.draw(gs::optional(
        gs::floats::<f64>().min_value(0.0).max_value(600.0),
    ));
    let end = length.map(|length| start + length);
    let mut shown: Vec<(f64, Option<f64>)> = Vec::new();
    sample.shows(&entry, (start, end), 0.001, |from, till, text| {
        assert_well_formed(&text);
        shown.push((from, till));
    });
    // In order, each from its start till its end, within its sample.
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
    for pair in shown.windows(2) {
        assert_eq!(pair[0].1, Some(pair[1].0));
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
        0.001,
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
