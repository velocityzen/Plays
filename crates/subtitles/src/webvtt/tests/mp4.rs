use super::*;

/// A box of `kind` holding `content`, sized in 32 bits.
fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let size = u32::try_from(content.len() + 8).unwrap();
    [&size.to_be_bytes()[..], kind, content].concat()
}

#[test]
fn a_samples_cues_are_its_vttc_boxes_each_its_parts() {
    let first = [
        boxed(b"iden", b"one"),
        boxed(b"sttg", b"line:0"),
        boxed(b"payl", b"Hi"),
    ]
    .concat();
    let second = [boxed(b"vtta", b"a note"), boxed(b"payl", b"there")].concat();
    let sample = [boxed(b"vttc", &first), boxed(b"vttc", &second)].concat();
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
    assert_eq!(cues(&boxed(b"vtte", b"")).count(), 0);
    assert_eq!(cues(&boxed(b"vttc", &boxed(b"iden", b"x"))).count(), 0);
    assert_eq!(cues(&boxed(b"vtta", &boxed(b"payl", b"x"))).count(), 0);
    // Bytes that aren't UTF-8.
    let odd = [boxed(b"iden", b"\xFF"), boxed(b"payl", b"a\xFF")].concat();
    let odd = boxed(b"vttc", &odd);
    let cue = cues(&odd).next().unwrap();
    assert_eq!(
        (cue.identifier.as_deref(), &*cue.payload),
        (Some("\u{FFFD}"), "a\u{FFFD}")
    );
}

#[test]
fn boxes_are_read_as_far_as_theyre_whole() {
    let payload = boxed(b"payl", b"Hi");
    let cue = boxed(b"vttc", &payload);
    let mut cut = [cue.clone(), cue.clone()].concat();
    cut.pop();
    assert_eq!(cues(&cut).count(), 1);
    assert_eq!(cues(b"\0\0\0").count(), 0);
    // Sized to the end, and in 64 bits.
    let to_end = [&[0, 0, 0, 0][..], b"vttc", &payload].concat();
    assert_eq!(
        cues(&to_end).map(|cue| cue.payload).collect::<Vec<_>>(),
        ["Hi"]
    );
    let size = u64::try_from(16 + payload.len()).unwrap().to_be_bytes();
    let large = [&[0, 0, 0, 1][..], b"vttc", &size, &payload, &cue].concat();
    assert_eq!(cues(&large).count(), 2);
    // Sized smaller than their headers.
    for size in [4_u32, 7] {
        let small = [&size.to_be_bytes()[..], b"vttc", &payload].concat();
        assert_eq!(cues(&small).count(), 0, "{size}");
    }
    let small = [&[0, 0, 0, 1][..], b"vttc", &15_u64.to_be_bytes(), &payload].concat();
    assert_eq!(cues(&small).count(), 0);
}

#[test]
fn a_tracks_header_is_its_sample_entrys_vttc_box() {
    let config = boxed(
        b"vttC",
        b"WEBVTT\n\nSTYLE\n::cue { color: red }\n\nREGION\nid:r\n",
    );
    let entry = [boxed(b"vlab", b"x"), config, boxed(b"btrt", &[0; 12])].concat();
    let read = header(&entry);
    assert_eq!(
        read.text("a", None, None).unwrap().spans[0].color,
        Some(0xFF_00_00)
    );
    assert!(read.regions.named("r").is_some());
    assert_eq!(header(&boxed(b"vlab", b"x")), Header::default());
    assert_eq!(TAG.to_le_bytes(), *b"wvtt");
}
