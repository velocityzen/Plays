use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn any_bytes_but_utf8_are_named_an_encoding(tc: TestCase) {
    let bytes = tc.draw(gs::binary());
    let unicode =
        std::str::from_utf8(&bytes).is_ok() || encoding_rs::Encoding::for_bom(&bytes).is_some();
    assert_eq!(encoding(&bytes, true).is_none(), unicode);
}

#[hegel::test]
fn utf8_cut_short_by_the_sample_is_utf8(tc: TestCase) {
    let text = tc.draw(gs::text());
    let cut = tc.draw(gs::integers::<usize>().max_value(3));
    let bytes = &text.as_bytes()[..text.len().saturating_sub(cut)];
    assert_eq!(encoding(bytes, false), None);
}

#[hegel::test]
fn a_file_named_after_a_video_is_its_whatever_the_bytes_of_the_name(tc: TestCase) {
    let stem = tc.draw(gs::binary());
    let name = [&stem[..], b".en.SRT"].concat();
    let (base, extension) = split_extension(&name).unwrap();
    assert_eq!(extension, "srt");
    assert_eq!(middle(base, Some(&stem)), Some(&b"en"[..]));
}

#[hegel::test]
fn a_name_in_utf8_is_put_in_lowercase_as_text_is(tc: TestCase) {
    let name = tc.draw(gs::text());
    assert_eq!(lowercase(name.as_bytes()), name.to_lowercase().as_bytes());
}

/// Sorted and paired by it, names that differ in such bytes alone are told
/// apart.
#[hegel::test]
fn a_names_bytes_that_arent_utf8_are_kept_in_lowercase(tc: TestCase) {
    let name = tc.draw(gs::binary());
    let odd = |bytes: &[u8]| -> Vec<u8> {
        let chunks = bytes.utf8_chunks();
        chunks.flat_map(|chunk| chunk.invalid().to_vec()).collect()
    };
    assert_eq!(odd(&lowercase(&name)), odd(&name));
}
