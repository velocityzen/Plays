use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A box's size: in 32 bits, in 64, or to the end of what holds it.
#[derive(Clone, Copy, Debug)]
enum Sized {
    Short,
    Long,
    ToEnd,
}

/// `kind` holding `content`, sized as `sized` says.
fn written(kind: [u8; 4], content: &[u8], sized: Sized) -> Vec<u8> {
    match sized {
        Sized::Short => {
            let size = u32::try_from(content.len() + 8).unwrap();
            [&size.to_be_bytes()[..], &kind, content].concat()
        }
        Sized::Long => {
            let size = u64::try_from(content.len() + 16).unwrap();
            [
                &1_u32.to_be_bytes()[..],
                &kind,
                &size.to_be_bytes(),
                content,
            ]
            .concat()
        }
        Sized::ToEnd => [&[0; 4][..], &kind, content].concat(),
    }
}

#[hegel::test]
fn boxes_read_back_as_written_of_any_size(tc: TestCase) {
    let boxes_written = tc.draw(
        gs::vecs(hegel::tuples!(
            gs::arrays::<_, u8, 4>(gs::integers::<u8>()),
            gs::binary().max_size(40),
        ))
        .max_size(6),
    );
    let mut bytes = Vec::new();
    for (at, (kind, content)) in boxes_written.iter().enumerate() {
        let last = at + 1 == boxes_written.len();
        let sized = match tc.draw(gs::integers::<u8>().max_value(2)) {
            0 => Sized::Short,
            1 => Sized::Long,
            _ if last => Sized::ToEnd,
            _ => Sized::Short,
        };
        bytes.extend(written(*kind, content, sized));
    }
    let read: Vec<([u8; 4], Vec<u8>)> = boxes(&bytes)
        .map(|(kind, content)| (kind, content.to_vec()))
        .collect();
    assert_eq!(read, boxes_written);
}

#[hegel::test]
fn any_bytes_are_whole_boxes_within_them_as_far_as_they_go(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(64));
    let start = bytes.as_ptr() as usize;
    let mut end = start;
    for (_, content) in boxes(&bytes) {
        let at = content.as_ptr() as usize;
        // After the box before and its own header, within the bytes.
        assert!(at >= end + 8 || content.is_empty() && at >= end);
        end = at + content.len();
        assert!(end <= start + bytes.len());
    }
    if let Some((_, length, size)) = header(&bytes) {
        assert!(length == 8 || length == 16);
        assert!(size.is_none_or(|size| size >= u64::from(length)));
        assert!(bytes.len() >= usize::from(length));
    } else {
        assert!(boxes(&bytes).next().is_none());
    }
}
