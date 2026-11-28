use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::webvtt::Region;

#[hegel::test]
fn a_headers_regions_read_back_as_written_till_its_first_cue(tc: TestCase) {
    let id = tc.draw(gs::from_regex(r"[a-z][a-z0-9_]{0,8}").fullmatch(true));
    let width = tc.draw(gs::integers::<u8>().max_value(100));
    let lines = tc.draw(gs::integers::<u32>());
    let newline = tc.draw(gs::sampled_from(vec!["\n", "\r\n"]));
    let file = [
        "WEBVTT",
        "",
        "REGION",
        &format!("id:{id} width:{width}%"),
        &format!("lines:{lines}"),
        "",
        "STYLE",
        "::cue { color: red }",
        "",
        "00:00.000 --> 00:01.000",
        "REGION",
        "id:late",
        "",
    ]
    .join(newline);
    let header = Header::read(file.as_bytes()).unwrap();
    let region = Region {
        width: f32::from(width) / 100.0,
        lines,
        ..Region::default()
    };
    assert_eq!(header.regions.named(&id), Some(region));
    assert_eq!(header.regions.named("late"), None);
    assert_ne!(header.sheet, Sheet::default());
}

#[hegel::test]
fn any_bytes_are_a_header(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(200));
    let header = Header::read(&bytes[..]).unwrap();
    let payload = tc.draw(gs::text().max_size(20));
    if let Some(text) = header.text(&payload, None, Some("line:0")) {
        crate::cue::properties::assert_well_formed(&text);
    }
}
