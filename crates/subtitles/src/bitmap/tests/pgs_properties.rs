use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A segment of `kind` holding `content`, as a packet holds it.
fn segment(kind: u8, content: &[u8]) -> Vec<u8> {
    let size = u16::try_from(content.len()).unwrap().to_be_bytes();
    [&[kind][..], &size, content].concat()
}

/// A packet with a presentation segment among others, its objects of any
/// flags, cropped if their top bit is set; and the crops of those it
/// holds, as many as are kept.
fn packet(tc: &TestCase) -> (Vec<u8>, usize, Vec<Option<[u16; 4]>>) {
    let objects = tc.draw(
        gs::vecs(hegel::tuples!(
            gs::integers::<u8>(),
            gs::arrays::<_, u16, 4>(gs::integers::<u16>())
        ))
        .max_size(4),
    );
    let mut content = vec![0; 10];
    content.push(u8::try_from(objects.len()).unwrap());
    for (flags, crop) in &objects {
        content.extend([0, 1, 0, *flags, 0, 10, 0, 20]);
        if flags & 0x80 != 0 {
            content.extend(crop.map(u16::to_be_bytes).concat());
        }
    }
    let before = segment(0x14, &tc.draw(gs::binary().max_size(10)));
    let presentation = segment(PRESENTATION, &content);
    let through = before.len() + presentation.len();
    let after = segment(0x80, &tc.draw(gs::binary().max_size(10)));
    let crops = objects
        .iter()
        .map(|(flags, crop)| (flags & 0x80 != 0).then_some(*crop))
        .collect();
    ([before, presentation, after].concat(), through, crops)
}

#[hegel::test]
fn a_presentations_crops_read_back_as_written_the_first_two(tc: TestCase) {
    let (packet, _, objects) = packet(&tc);
    let mut crops = Crops([Some([1; 4]); OBJECTS]);
    crops.read(&packet);
    for at in 0..OBJECTS + 1 {
        assert_eq!(
            crops.of(at),
            objects.get(at).copied().flatten().filter(|_| at < OBJECTS)
        );
    }
}

/// A packet cut anywhere is read as far as its segments are whole: its
/// presentation's crops if that's whole, else those before.
#[hegel::test]
fn a_packet_cut_short_is_read_as_far_as_its_whole(tc: TestCase) {
    let (packet, through, objects) = packet(&tc);
    let cut = tc.draw(gs::integers::<usize>().max_value(packet.len()));
    let before = Crops([Some([1; 4]); OBJECTS]);
    let mut crops = before;
    crops.read(&packet[..cut]);
    for at in 0..OBJECTS {
        let expected = if cut >= through {
            objects.get(at).copied().flatten()
        } else {
            before.of(at)
        };
        assert_eq!(crops.of(at), expected, "cut at {cut} of {}", packet.len());
    }
}

#[hegel::test]
fn a_crop_shows_what_of_it_is_in_the_picture(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<usize>().max_value(40)),
        tc.draw(gs::integers::<usize>().max_value(40)),
    );
    let stride = width + tc.draw(gs::integers::<usize>().max_value(4));
    let indices = vec![0; stride * height];
    let crop = tc.draw(gs::optional(gs::arrays::<_, u16, 4>(
        gs::integers::<u16>().max_value(50),
    )));
    let Some((shown, (across, down))) = cropped(&indices, stride, (width, height), crop) else {
        let [x, y, w, h] = crop.unwrap().map(usize::from);
        assert!(x >= width || y >= height || w == 0 || h == 0);
        return;
    };
    match crop.map(|crop| crop.map(usize::from)) {
        None => assert_eq!((shown.len(), across, down), (indices.len(), width, height)),
        Some([x, y, w, h]) => {
            assert!(across > 0 && down > 0);
            assert_eq!((across, down), (w.min(width - x), h.min(height - y)));
            assert_eq!(shown.len(), indices.len() - (y * stride + x));
            // Its last row is within the image.
            assert!((down - 1) * stride + across <= shown.len());
        }
    }
}
