use super::*;

const SUPPLEMENTAL: &str = "/System/Library/Fonts/Supplemental";

/// The font file at `path`, macOS's, if this machine has it.
fn font(path: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok();
    if bytes.is_none() {
        test_skipped::skip(test_skipped::Need::Fonts, &format!("no {path} here"));
    }
    bytes
}

/// The font file `bytes` holds one face, its tables in order of their
/// tags, each where it says and as its checksum says, and the file as the
/// head table's says.
fn checked(bytes: &[u8]) {
    assert_eq!(&bytes[..4], &Face::all(bytes)[0].version);
    assert_eq!(checksum(bytes), 0xB1B0_AFBA, "the whole file");
    let count = usize::from(u16_at(bytes, 4).unwrap());
    // How to search its tables: by the most of them a power of 2 is.
    let most = 1 << count.ilog2();
    assert_eq!(u16_at(bytes, 6), Some(most as u16 * 16), "search range");
    assert_eq!(
        u16_at(bytes, 8),
        Some(count.ilog2() as u16),
        "entry selector"
    );
    assert_eq!(
        u16_at(bytes, 10),
        Some((count - most) as u16 * 16),
        "range shift"
    );
    let mut tags = Vec::new();
    for index in 0..count {
        let record = 12 + 16 * index;
        let tag: [u8; 4] = bytes[record..record + 4].try_into().unwrap();
        let from = u32_at(bytes, record + 8).unwrap() as usize;
        let length = u32_at(bytes, record + 12).unwrap() as usize;
        assert_eq!(from % 4, 0, "{tag:?} on a long boundary");
        let mut table = bytes[from..from + length].to_vec();
        if &tag == b"head" {
            table[8..12].fill(0);
        }
        assert_eq!(u32_at(bytes, record + 4), Some(checksum(&table)), "{tag:?}");
        tags.push(tag);
    }
    assert!(tags.is_sorted(), "{tags:?}");
}

/// The names in `face`'s name table, as they're stored.
fn stored<'a>(face: &Face<'a>) -> Vec<(u16, u16, u16, u16, &'a [u8])> {
    records(face.table(b"name").unwrap())
        .unwrap()
        .into_iter()
        .map(|name| {
            let Record {
                platform,
                encoding,
                language,
                id,
                bytes,
            } = name;
            (platform, encoding, language, id, bytes)
        })
        .collect()
}

#[test]
fn a_face_renamed_is_found_by_each_of_its_names_prefixed_and_is_otherwise_as_it_was() {
    let Some(bytes) = font(&format!("{SUPPLEMENTAL}/Arial Bold.ttf")) else {
        return;
    };
    let faces = Face::all(&bytes);
    let [face] = faces.as_slice() else {
        panic!("{} faces", faces.len());
    };
    let names = face.names();
    for name in [(1, "Arial"), (4, "Arial Bold"), (6, "Arial-BoldMT")] {
        assert!(names.contains(&(name.0, name.1.to_owned())), "{names:?}");
    }
    assert_eq!(face.family().as_deref(), Some("Arial"));
    let renamed = face.renamed("p-").unwrap();
    checked(&renamed);
    let again = &Face::all(&renamed)[0];
    let prefixed: Vec<_> = names
        .iter()
        .map(|(id, name)| (*id, format!("p-{name}")))
        .collect();
    assert_eq!(again.names(), prefixed);
    assert_eq!(again.family().as_deref(), Some("p-Arial"));
    assert_eq!(again.tables.len(), face.tables.len());
    for (tag, table) in face.tables() {
        let read = again.table(tag).unwrap();
        match tag {
            b"name" => {}
            // Its checksum adjustment worked out again.
            b"head" => assert_eq!([&table[..8], &table[12..]], [&read[..8], &read[12..]]),
            _ => assert_eq!(read, table, "{tag:?}"),
        }
    }
    // Each of its names in the same place, Macintosh's prefixed in ASCII,
    // the others as they were.
    let (before, after) = (stored(face), stored(again));
    assert_eq!(before.len(), after.len());
    let mut macintosh = 0;
    for (before, after) in before.iter().zip(&after) {
        assert_eq!(before.0..=before.3, after.0..=after.3);
        let prefix: &[u8] = match (before.0, NAMES.contains(&before.3)) {
            (MACINTOSH, true) => b"p-",
            (UNICODE | WINDOWS, true) => &[0, b'p', 0, b'-'],
            _ => &[],
        };
        macintosh += usize::from(before.0 == MACINTOSH && !prefix.is_empty());
        assert_eq!(after.4, [prefix, before.4].concat(), "{before:?}");
    }
    assert!(macintosh > 0, "Macintosh's names checked");
}

#[test]
fn each_face_of_a_collection_is_a_font_file_of_its_own() {
    let Some(bytes) = font("/System/Library/Fonts/Times.ttc") else {
        return;
    };
    let faces = Face::all(&bytes);
    assert_eq!(faces.len(), 4, "regular, bold, italic and both");
    let mut full = Vec::new();
    for face in &faces {
        let renamed = face.renamed("p-").unwrap();
        checked(&renamed);
        let again = &Face::all(&renamed)[0];
        assert_eq!(again.family().as_deref(), Some("p-Times"));
        full.extend(again.names().into_iter().filter(|(id, _)| *id == FULL));
    }
    // In each language it has them in.
    for name in [
        "p-Times Roman",
        "p-Times Bold",
        "p-Times Italic",
        "p-Times Bold Italic",
        "p-Times Gras italique",
    ] {
        assert!(full.contains(&(FULL, name.to_owned())), "{full:?}");
    }
    assert!(full.iter().all(|(_, name)| name.starts_with("p-Times ")));
}

#[test]
fn a_face_of_cff_outlines_is_renamed_too() {
    let Some(bytes) = font(&format!("{SUPPLEMENTAL}/STIXGeneral.otf")) else {
        return;
    };
    let face = &Face::all(&bytes)[0];
    assert_eq!(&face.version, b"OTTO");
    let renamed = face.renamed("p-").unwrap();
    checked(&renamed);
    assert_eq!(
        Face::all(&renamed)[0].family().as_deref(),
        Some("p-STIXGeneral")
    );
}

#[test]
fn what_holds_no_font_has_no_faces() {
    for bytes in [
        &b""[..],
        b"not a font",
        b"ttcf",
        b"ttcf\0\x01\0\0\0\0\0\x01\0\0\0\x10",
    ] {
        assert!(Face::all(bytes).is_empty(), "{bytes:?}");
    }
    let Some(bytes) = font(&format!("{SUPPLEMENTAL}/Arial Bold.ttf")) else {
        return;
    };
    // Cut short, its tables run past its end.
    assert!(Face::all(&bytes[..bytes.len() / 2]).is_empty());
    assert_eq!(Face::all(&bytes).len(), 1);
}

#[test]
fn a_face_without_names_is_not_renamed() {
    let Some(bytes) = font(&format!("{SUPPLEMENTAL}/Arial Bold.ttf")) else {
        return;
    };
    let mut face = Face::all(&bytes).remove(0);
    face.tables.retain(|(tag, _)| tag != b"name");
    assert!(face.names().is_empty());
    assert_eq!(face.family(), None);
    assert_eq!(face.renamed("p-"), None);
}

/// A collection of `faces` faces, each a table directory of `tables`
/// tables, each whole of the file, which is `length` bytes long at least.
fn spanning(faces: usize, tables: usize, length: usize) -> Vec<u8> {
    let directories = 12 + 4 * faces;
    let directory = 12 + 16 * tables;
    let mut bytes = vec![0; length.max(directories + faces * directory)];
    let length = u32::try_from(bytes.len()).unwrap();
    let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
    put(0, b"ttcf\0\x01\0\0");
    put(8, &u32::try_from(faces).unwrap().to_be_bytes());
    for face in 0..faces {
        let at = directories + face * directory;
        put(12 + 4 * face, &u32::try_from(at).unwrap().to_be_bytes());
        put(at, &[0, 1, 0, 0]);
        put(at + 4, &u16::try_from(tables).unwrap().to_be_bytes());
        for table in 0..tables {
            let record = at + 12 + 16 * table;
            put(record, &u32::try_from(table).unwrap().to_be_bytes());
            put(record + 12, &length.to_be_bytes());
        }
    }
    bytes
}

/// The bytes of `faces`' tables, taken together.
fn size(faces: &[Face]) -> usize {
    faces
        .iter()
        .flat_map(Face::tables)
        .map(|(_, table)| table.len())
        .sum()
}

#[test]
fn a_face_whose_tables_overlap_to_more_than_its_file_is_none() {
    // As many tables as a face may have, each of the whole file: copied,
    // as renaming it copies them, 512 times its size.
    assert!(Face::all(&spanning(1, MOST_TABLES, 100_000)).is_empty());
    assert!(Face::all(&spanning(1, 2, 100_000)).is_empty());
    assert_eq!(Face::all(&spanning(1, 1, 100_000)).len(), 1);
}

#[test]
fn a_collections_faces_are_kept_up_to_a_multiple_of_its_size() {
    // Each of the whole file, as a collection's faces may share tables.
    let bytes = spanning(MOST_TABLES, 1, 100_000);
    let faces = Face::all(&bytes);
    assert_eq!(faces.len(), KEPT);
    assert_eq!(size(&faces), KEPT * bytes.len());
    assert_eq!(Face::all(&spanning(KEPT, 1, 100_000)).len(), KEPT);
}
