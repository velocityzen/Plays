use std::collections::HashMap;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn what_a_plays_can_do_is_read_back_from_its_txt_record(tc: TestCase) {
    let capabilities = Capabilities {
        decodes: tc
            .draw(gs::vecs(gs::sampled_from(Codec::ALL.to_vec())).max_size(Codec::ALL.len()))
            .into_iter()
            .collect(),
        hdr: tc
            .draw(gs::vecs(gs::sampled_from(Hdr::ALL.to_vec())).max_size(2))
            .into_iter()
            .collect(),
        screen: tc.draw(gs::optional(hegel::tuples!(
            gs::integers::<u32>().min_value(1).max_value(MOST_PIXELS),
            gs::integers::<u32>().min_value(1).max_value(MOST_PIXELS),
        ))),
        channels: tc.draw(gs::optional(
            gs::integers::<u16>().min_value(1).max_value(MOST_CHANNELS),
        )),
    };
    let txt: HashMap<&str, String> = capabilities.txt().into_iter().collect();
    let read = Capabilities::from_txt(|key| txt.get(key).map(String::as_str));
    assert_eq!(read, capabilities);
}

/// Whatever a TXT record says, what's read of it is in range.
#[hegel::test]
fn any_txt_record_is_read_in_range(tc: TestCase) {
    let value = |tc: &TestCase| {
        tc.draw(hegel::one_of!(
            gs::text().max_size(30),
            gs::from_regex(r"[0-9]{0,6}[xX,]?[0-9]{0,6}").fullmatch(true),
            gs::from_regex(r"((h264|HEVC|av1|vp9|prores|pq|hlg|zz) ?,){0,5}").fullmatch(true),
        ))
    };
    let txt: HashMap<&str, String> = ["dec", "hdr", "px", "ch"]
        .into_iter()
        .filter(|_| tc.draw(gs::booleans()))
        .map(|key| (key, value(&tc)))
        .collect();
    let read = Capabilities::from_txt(|key| txt.get(key).map(String::as_str));
    if let Some((across, down)) = read.screen {
        assert!((1..=MOST_PIXELS).contains(&across) && (1..=MOST_PIXELS).contains(&down));
    }
    if let Some(channels) = read.channels {
        assert!((1..=MOST_CHANNELS).contains(&channels));
    }
    // Read again from what it says, it's the same.
    let again: HashMap<&str, String> = read.txt().into_iter().collect();
    assert_eq!(
        Capabilities::from_txt(|key| again.get(key).map(String::as_str)),
        read
    );
}
