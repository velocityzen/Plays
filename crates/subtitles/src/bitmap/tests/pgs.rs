use super::*;
use crate::testing::{pgs, pgs_cropped};

/// The segments of a `.sup` file's display sets, each a packet as
/// Matroska holds it: without their headers, from a composition to its
/// end.
fn packets(sup: &[u8]) -> Vec<Vec<u8>> {
    let mut packets = vec![Vec::new()];
    let mut rest = sup;
    while let [
        b'P',
        b'G',
        _,
        _,
        _,
        _,
        _,
        _,
        _,
        _,
        kind,
        high,
        low,
        after @ ..,
    ] = rest
    {
        let (payload, next) = after.split_at(usize::from(u16::from_be_bytes([*high, *low])));
        let packet = packets.last_mut().unwrap();
        packet.extend([*kind, *high, *low]);
        packet.extend(payload);
        if *kind == 0x80 {
            packets.push(Vec::new());
        }
        rest = next;
    }
    packets.pop();
    packets
}

/// A presentation segment of `objects`, each its flags and what follows
/// its place.
fn presentation(count: u8, objects: &[(u8, &[u8])]) -> Vec<u8> {
    let mut segment = vec![2, 208, 1, 224, 0x10, 0, 0, 0x80, 0, 0, count];
    for (flags, after) in objects {
        segment.extend([0, 0, 0, *flags, 0, 10, 0, 20]);
        segment.extend(*after);
    }
    let length = u16::try_from(segment.len()).unwrap().to_be_bytes();
    [&[0x16][..], &length, &segment].concat()
}

/// A crop's bytes.
fn crop(crop: Crop) -> Vec<u8> {
    crop.map(u16::to_be_bytes).concat()
}

fn read(packet: &[u8]) -> Crops {
    let mut crops = Crops::default();
    crops.read(packet);
    crops
}

#[test]
fn each_objects_crop_is_read_from_the_latest_composition() {
    let sets = packets(&pgs_cropped(
        (720, 480),
        ((100, 400), (200, 20)),
        [10, 5, 50, 8],
    ));
    assert_eq!(sets.len(), 2);
    let mut crops = read(&sets[0]);
    assert_eq!((crops.of(0), crops.of(1)), (Some([10, 5, 50, 8]), None));
    // One that clears takes them all.
    crops.read(&sets[1]);
    assert_eq!(crops, Crops::default());
    let plain = packets(&pgs((720, 480), (100, 400), (200, 20)));
    assert_eq!(read(&plain[0]), Crops::default());
    // Of the first two objects, as FFmpeg reads them.
    let three = presentation(
        3,
        &[
            (0x40, &[]),
            (0x80, &crop([1, 2, 3, 4])),
            (0x80, &crop([5, 6, 7, 8])),
        ],
    );
    let crops = read(&three);
    assert_eq!(
        [0, 1, 2].map(|index| crops.of(index)),
        [None, Some([1, 2, 3, 4]), None]
    );
    // A segment before it that's not one.
    let palette = [&[0x14, 0, 2, 0x16, 0][..], &three].concat();
    assert_eq!(read(&palette), crops);
    // As many as it counts, whatever follows.
    let one = presentation(1, &[(0, &[]), (0x80, &crop([1, 2, 3, 4]))]);
    assert_eq!(read(&one), Crops::default());
}

#[test]
fn a_composition_cut_short_crops_what_it_has_whole() {
    let whole = presentation(
        2,
        &[(0x80, &crop([1, 2, 3, 4])), (0x80, &crop([5, 6, 7, 8]))],
    );
    assert_eq!(read(&whole).of(1), Some([5, 6, 7, 8]));
    // Short of the second object's crop, or of its place.
    for cut in [4, 9] {
        let length = u16::try_from(whole.len() - 3 - cut).unwrap().to_be_bytes();
        let short = [&[0x16][..], &length, &whole[3..whole.len() - cut]].concat();
        let crops = read(&short);
        assert_eq!(
            (crops.of(0), crops.of(1)),
            (Some([1, 2, 3, 4]), None),
            "{cut}"
        );
    }
    // Short of its count, it has none.
    let mut crops = read(&whole);
    crops.read(&[0x16, 0, 10, 2, 208, 1, 224, 0x10, 0, 0, 0x80, 0, 0]);
    assert_eq!(crops, Crops::default());
    // A segment past the packet's end is no segment, nor what follows it.
    let mut crops = read(&whole);
    crops.read(&[&[0x14, 0, 200, 0][..], &presentation(0, &[])].concat());
    assert_eq!(crops, read(&whole));
}

#[test]
fn a_crop_shows_as_much_of_its_part_as_is_in_the_picture() {
    // Four rows of four, five bytes apart.
    let indices: Vec<u8> = (0..19).collect();
    let shown = |crop| cropped(&indices, 5, (4, 4), crop).map(|(from, size)| (from[0], size));
    assert_eq!(shown(None), Some((0, (4, 4))));
    assert_eq!(shown(Some([1, 1, 2, 2])), Some((6, (2, 2))));
    assert_eq!(shown(Some([3, 2, 5, 5])), Some((13, (1, 2))));
    assert_eq!(shown(Some([0, 3, 4, 1])), Some((15, (4, 1))));
    for nothing in [
        [4, 0, 1, 1],
        [0, 4, 1, 1],
        [5, 0, 1, 1],
        [0, 0, 0, 1],
        [0, 0, 1, 0],
    ] {
        assert_eq!(shown(Some(nothing)), None, "{nothing:?}");
    }
}
