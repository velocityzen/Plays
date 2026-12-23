use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::testing::broken_bytes;

/// A name table of a family's names, as Windows and the Macintosh have
/// them, with a language of its own (format 1).
fn names() -> Vec<u8> {
    let wide: Vec<u8> = "Fira".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let records = [
        [WINDOWS, 1, 0x409, FAMILY, 8, 0],
        [WINDOWS, 1, 0x409, POSTSCRIPT, 8, 0],
        [MACINTOSH, 0, 0, FULL, 4, 8],
        [UNICODE, 3, 0x8000, TYPOGRAPHIC, 8, 0],
    ];
    let strings_at = 6 + 12 * records.len() as u16 + 6;
    let head = [1, records.len() as u16, strings_at];
    let tags = [1, 4, 12];
    let fields = head.into_iter().chain(records.concat()).chain(tags);
    let mut table: Vec<u8> = fields.flat_map(u16::to_be_bytes).collect();
    table.extend(wide);
    table.extend(b"Firaen");
    table.extend([0, 0]);
    table
}

/// A broken font, or a collection of it twice, is as many faces, each
/// itself once renamed, its names prefixed; or it's none.
#[hegel::test]
fn a_broken_fonts_faces_can_be_named_and_renamed(tc: TestCase) {
    let table = names();
    let tables = vec![
        (*b"head", Cow::Owned(vec![7; 54])),
        (*b"name", Cow::Borrowed(&table[..])),
        (*b"glyf", Cow::Borrowed(&[1, 2, 3][..])),
    ];
    let font = file([0, 1, 0, 0], tables);
    let [face] = &Face::all(&font)[..] else {
        panic!("a face");
    };
    assert_eq!(face.names(), [(FAMILY, "Fira".to_owned())]);
    let whole = if tc.draw(gs::booleans()) {
        // Its tables where they are, 20 bytes on.
        let mut moved = font.clone();
        for record in moved[12..12 + 16 * 3].as_chunks_mut::<16>().0 {
            let at = u32_at(record, 8).unwrap() + 20;
            record[8..12].copy_from_slice(&at.to_be_bytes());
        }
        [&b"ttcf\0\x01\0\0\0\0\0\x02\0\0\0\x14\0\0\0\x14"[..], &moved].concat()
    } else {
        font
    };
    let bytes = broken_bytes(&tc, &whole);
    let faces = Face::all(&bytes);
    let size: usize = faces.iter().map(Face::size).sum();
    assert!(size <= KEPT * bytes.len());
    for face in faces {
        let names = face.names();
        assert!(
            names
                .iter()
                .all(|(id, name)| NAMES.contains(id) && !name.is_empty())
        );
        assert_eq!(face.family().is_some(), {
            names
                .iter()
                .any(|(id, _)| [FAMILY, TYPOGRAPHIC].contains(id))
        });
        let Some(renamed) = face.renamed("p-") else {
            continue;
        };
        let [again] = &Face::all(&renamed)[..] else {
            panic!("a face, renamed, is one");
        };
        assert_eq!(again.tables().count(), face.tables().count());
        assert!(again.names().iter().all(|(_, name)| name.starts_with("p-")));
    }
}
