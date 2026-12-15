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

/// Words of the characters of G0 and G1, Latin-1's, and the definition
/// of any window as shown, one row as wide as them, at the bottom middle.
fn window_and_words(tc: &TestCase) -> ([u8; 7], String) {
    let words = tc.draw(gs::from_regex(r"[!-~¡-ÿ]{1,6}( [!-~¡-ÿ]{1,6}){0,3}").fullmatch(true));
    let window = tc.draw(gs::integers::<u8>().max_value(7));
    let columns = u8::try_from(words.chars().count()).unwrap();
    let define = [0x98 + window, 0x20, 74, 105, 0x70, columns - 1, 1 << 3 | 1];
    (define, words)
}

/// Each character's code, a byte.
fn latin1(words: &str) -> Vec<u8> {
    words.chars().map(|c| u8::try_from(c).unwrap()).collect()
}

#[hegel::test]
fn words_written_to_a_visible_window_show(tc: TestCase) {
    let (define, words) = window_and_words(&tc);
    let mut captions = Cea708::new(tc.draw(gs::booleans()));
    let mut changed = false;
    for triplet in packet(&[&define, &latin1(&words)]) {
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
}

/// Cleared, after a seek, part way through a packet or not, it shows
/// nothing, and drops what it gathered: the next packet shows alone.
#[hegel::test]
fn cleared_anywhere_it_starts_afresh(tc: TestCase) {
    let (define, words) = window_and_words(&tc);
    let before = packet(&[&define, &latin1(&words)]);
    let cut = tc.draw(gs::integers::<usize>().max_value(before.len()));
    let mut captions = Cea708::new(tc.draw(gs::booleans()));
    for &triplet in &before[..cut] {
        captions.push(triplet);
    }
    captions.clear();
    let mut texts = Vec::new();
    captions.shown(&mut texts);
    assert!(texts.is_empty(), "{texts:?}");
    let (define, words) = window_and_words(&tc);
    for triplet in packet(&[&define, &latin1(&words)]) {
        captions.push(triplet);
    }
    captions.shown(&mut texts);
    let [text] = &texts[..] else {
        panic!("one window, not {}", texts.len());
    };
    assert_eq!(text.text, words, "cut at {cut} of {}", before.len());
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
