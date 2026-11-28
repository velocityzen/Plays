use super::*;
use crate::testing::mp4_box;

fn kinds(bytes: &[u8]) -> Vec<[u8; 4]> {
    boxes(bytes).map(|(kind, _)| kind).collect()
}

#[test]
fn a_header_is_its_type_its_length_and_its_boxs_of_32_or_64_bits_or_to_the_end() {
    assert_eq!(
        header(&mp4_box(b"free", b"ab")),
        Some((*b"free", 8, Some(10)))
    );
    assert_eq!(header(b"\0\0\0\0free"), Some((*b"free", 8, None)));
    let large = [&[0, 0, 0, 1][..], b"mdat", &16_u64.to_be_bytes()].concat();
    assert_eq!(header(&large), Some((*b"mdat", 16, Some(16))));
    assert_eq!(header(&mp4_box(b"free", b"")), Some((*b"free", 8, Some(8))));
    // Cut short, or shorter than itself.
    assert_eq!(header(b"\0\0\0\x08fre"), None);
    assert_eq!(header(&large[..15]), None);
    assert_eq!(header(b"\0\0\0\x07free"), None);
    let small = [&[0, 0, 0, 1][..], b"mdat", &15_u64.to_be_bytes()].concat();
    assert_eq!(header(&small), None);
}

#[test]
fn boxes_are_read_as_far_as_theyre_whole() {
    let payload = mp4_box(b"payl", b"Hi");
    let cue = mp4_box(b"vttc", &payload);
    assert_eq!(boxes(&cue).collect::<Vec<_>>(), [(*b"vttc", &payload[..])]);
    let mut cut = [cue.clone(), cue.clone()].concat();
    cut.pop();
    assert_eq!(kinds(&cut), [*b"vttc"]);
    assert!(kinds(b"\0\0\0").is_empty());
    // Sized to the end, and in 64 bits.
    let to_end = [&[0, 0, 0, 0][..], b"vttc", &payload, &cue].concat();
    assert_eq!(
        boxes(&to_end).collect::<Vec<_>>(),
        [(*b"vttc", &[&payload[..], &cue].concat()[..])]
    );
    let size = u64::try_from(16 + payload.len()).unwrap().to_be_bytes();
    let large = [&[0, 0, 0, 1][..], b"vttc", &size, &payload, &cue].concat();
    assert_eq!(
        boxes(&large).collect::<Vec<_>>(),
        [(*b"vttc", &payload[..]), (*b"vttc", &payload[..])]
    );
    // Sized smaller than their headers, or bigger than what holds them.
    for size in [4_u32, 7, 100] {
        let wrong = [&size.to_be_bytes()[..], b"vttc", &payload].concat();
        assert!(kinds(&wrong).is_empty(), "{size}");
    }
    let small = [&[0, 0, 0, 1][..], b"vttc", &15_u64.to_be_bytes(), &payload].concat();
    assert!(kinds(&small).is_empty());
    let huge = [
        &[0, 0, 0, 1][..],
        b"vttc",
        &u64::MAX.to_be_bytes(),
        &payload,
    ]
    .concat();
    assert!(kinds(&huge).is_empty());
}
