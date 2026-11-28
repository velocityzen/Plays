use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;

/// The `cc_data` triplets of a DTVCC packet of service 1's `blocks`.
fn packet(blocks: &[&[u8]]) -> Vec<[u8; 3]> {
    let mut data = vec![0];
    for bytes in blocks {
        data.push(1 << 5 | u8::try_from(bytes.len()).unwrap());
        data.extend(*bytes);
    }
    if data.len() % 2 == 1 {
        data.push(0);
    }
    data[0] = u8::try_from(data.len() / 2).unwrap();
    data.chunks(2)
        .enumerate()
        .map(|(at, pair)| [if at == 0 { 0xFF } else { 0xFE }, pair[0], pair[1]])
        .collect()
}

#[hegel::test]
fn words_written_to_a_visible_window_show(tc: TestCase) {
    let words = tc.draw(gs::from_regex(r"[!-~]{1,6}( [!-~]{1,6}){0,3}").fullmatch(true));
    let wide = tc.draw(gs::booleans());
    // Window 0, shown, one row as wide as the words, at the bottom middle.
    let columns = u8::try_from(words.len()).unwrap();
    let define = [0x98, 0x20, 74, 105, 0x70, columns - 1, 1 << 3 | 1];
    let mut captions = Cea708::new(wide);
    let mut changed = false;
    for triplet in packet(&[&define, words.as_bytes()]) {
        changed |= captions.push(triplet);
    }
    assert!(changed);
    let mut texts = Vec::new();
    captions.shown(&mut texts);
    let [text] = &texts[..] else {
        panic!("one window, not {}", texts.len());
    };
    assert_well_formed(text);
    assert_eq!(text.text, words);
    captions.clear();
    captions.shown(&mut texts);
    assert!(texts.is_empty());
}

#[hegel::test]
fn any_triplets_show_well_formed_text_in_eight_windows_at_most(tc: TestCase) {
    let pairs = tc.draw(gs::binary().max_size(300));
    let mut captions = Cea708::new(tc.draw(gs::booleans()));
    captions.read(&pairs);
    let mut texts = Vec::new();
    captions.shown(&mut texts);
    assert!(texts.len() <= WINDOWS);
    for text in &texts {
        assert_well_formed(text);
    }
}

#[hegel::test]
fn any_service_blocks_show_well_formed_text(tc: TestCase) {
    let blocks = tc.draw(gs::vecs(gs::binary().max_size(31)).max_size(6));
    let blocks: Vec<&[u8]> = blocks.iter().map(Vec::as_slice).collect();
    let mut captions = Cea708::new(true);
    // Window 0 shown first, so that what's written may show.
    for triplet in packet(&[&[0x98, 0x20, 74, 105, 0x72, 31, 1 << 3 | 1]]) {
        captions.push(triplet);
    }
    for block in blocks.chunks(2) {
        for triplet in packet(block) {
            captions.push(triplet);
        }
    }
    let mut texts = Vec::new();
    captions.shown(&mut texts);
    assert!(texts.len() <= WINDOWS);
    for text in &texts {
        assert_well_formed(text);
    }
}

#[hegel::test]
fn a_picture_is_wide_nearer_16_9_than_4_3(tc: TestCase) {
    let width = tc.draw(gs::integers::<u32>().min_value(1).max_value(8000));
    let height = tc.draw(gs::integers::<u32>().min_value(1).max_value(8000));
    let shape = tc.draw(gs::floats::<f64>().min_value(0.25).max_value(4.0));
    let ratio = f64::from(width) * shape / f64::from(height);
    let wide = Cea708::is_wide((width, height), shape);
    assert_eq!(
        wide,
        (ratio - 16.0 / 9.0).abs() < (ratio - 4.0 / 3.0).abs() || ratio > 16.0 / 9.0,
        "{width}x{height} of {shape}"
    );
}
