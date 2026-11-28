use super::*;
use crate::testing::mp4_box;

#[test]
fn a_samples_cues_are_its_vttc_boxes_each_its_parts() {
    let first = [
        mp4_box(b"iden", b"one"),
        mp4_box(b"sttg", b"line:0"),
        mp4_box(b"payl", b"Hi"),
    ]
    .concat();
    let second = [mp4_box(b"vtta", b"a note"), mp4_box(b"payl", b"there")].concat();
    let sample = [mp4_box(b"vttc", &first), mp4_box(b"vttc", &second)].concat();
    assert_eq!(
        cues(&sample).collect::<Vec<_>>(),
        [
            Parts {
                identifier: Some("one".into()),
                settings: Some("line:0".into()),
                payload: "Hi".into(),
            },
            Parts {
                identifier: None,
                settings: None,
                payload: "there".into(),
            }
        ]
    );
    // An empty sample, and what's no cue.
    assert_eq!(cues(&mp4_box(b"vtte", b"")).count(), 0);
    assert_eq!(cues(&mp4_box(b"vttc", &mp4_box(b"iden", b"x"))).count(), 0);
    assert_eq!(cues(&mp4_box(b"vtta", &mp4_box(b"payl", b"x"))).count(), 0);
    // Bytes that aren't UTF-8.
    let odd = [mp4_box(b"iden", b"\xFF"), mp4_box(b"payl", b"a\xFF")].concat();
    let odd = mp4_box(b"vttc", &odd);
    let cue = cues(&odd).next().unwrap();
    assert_eq!(
        (cue.identifier.as_deref(), &*cue.payload),
        (Some("\u{FFFD}"), "a\u{FFFD}")
    );
}

#[test]
fn a_tracks_header_is_its_sample_entrys_vttc_box() {
    let config = mp4_box(
        b"vttC",
        b"WEBVTT\n\nSTYLE\n::cue { color: red }\n\nREGION\nid:r\n",
    );
    let entry = [mp4_box(b"vlab", b"x"), config, mp4_box(b"btrt", &[0; 12])].concat();
    let read = header(&entry);
    assert_eq!(
        read.text("a", None, None).unwrap().spans[0].color,
        Some(0xFF_00_00)
    );
    assert!(read.regions.named("r").is_some());
    assert_eq!(header(&mp4_box(b"vlab", b"x")), Header::default());
    assert_eq!(TAG.to_le_bytes(), *b"wvtt");
}
