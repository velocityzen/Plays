use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A name table's format, the platform, encoding, language and ID of each
/// of its names, their strings, and its language tags.
type NameTable = (u16, Vec<[u16; 4]>, Vec<Vec<u8>>, Vec<Vec<u8>>);

/// A name table: of format 0 or 1, the latter with language tags, its
/// names of the platforms renamed and others, the IDs of the names faces
/// are found by and others, their strings of any bytes.
#[hegel::composite]
fn name_table(tc: &TestCase) -> NameTable {
    let format = tc.draw(gs::sampled_from(vec![0_u16, 1]));
    let field = |among: Vec<u16>| {
        hegel::one_of!(gs::sampled_from(among), gs::integers::<u16>().max_value(40),)
    };
    let count = tc.draw(gs::integers::<usize>().max_value(12));
    let mut fields = Vec::with_capacity(count);
    let mut strings = Vec::with_capacity(count);
    for _ in 0..count {
        let platform = tc.draw(field(vec![UNICODE, MACINTOSH, WINDOWS]));
        let id = tc.draw(field(NAMES.to_vec()));
        let (encoding, language) = (tc.draw(field(vec![0, 1])), tc.draw(gs::integers()));
        fields.push([platform, encoding, language, id]);
        strings.push(tc.draw(gs::binary().max_size(40)));
    }
    let tags = if format == 1 {
        tc.draw(gs::vecs(gs::binary().max_size(12)).max_size(3))
    } else {
        Vec::new()
    };
    (format, fields, strings, tags)
}

/// The name table of `format` with names `fields` and their `strings`,
/// and language `tags`, each string in its own place.
fn table_of(format: u16, fields: &[[u16; 4]], strings: &[Vec<u8>], tags: &[Vec<u8>]) -> Vec<u8> {
    let at = 6 + 12 * fields.len() + if format == 1 { 2 + 4 * tags.len() } else { 0 };
    let mut table: Vec<u8> = [format, fields.len() as u16, at as u16]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    let mut storage = Vec::new();
    let mut place = |table: &mut Vec<u8>, string: &[u8]| {
        table.extend((string.len() as u16).to_be_bytes());
        table.extend((storage.len() as u16).to_be_bytes());
        storage.extend_from_slice(string);
    };
    for (fields, string) in fields.iter().zip(strings) {
        table.extend(fields.iter().flat_map(|field| field.to_be_bytes()));
        place(&mut table, string);
    }
    if format == 1 {
        table.extend((tags.len() as u16).to_be_bytes());
        for tag in tags {
            place(&mut table, tag);
        }
    }
    table.append(&mut storage);
    table
}

#[hegel::test]
fn a_name_table_renamed_has_each_name_faces_are_found_by_prefixed_the_rest_as_they_were(
    tc: TestCase,
) {
    let (format, fields, strings, tags) = tc.draw(name_table());
    let table = table_of(format, &fields, &strings, &tags);
    let prefix = tc.draw(gs::from_regex(r"[0-9a-f]{0,16}-?").fullmatch(true));
    let renamed = renamed(&table, &prefix).expect("fits");
    assert_eq!(u16_at(&renamed, 0), Some(format));
    let names = records(&renamed).expect("readable");
    assert_eq!(names.len(), fields.len());
    let wide: Vec<u8> = prefix.encode_utf16().flat_map(u16::to_be_bytes).collect();
    for ((name, fields), string) in names.iter().zip(&fields).zip(&strings) {
        assert_eq!(
            [name.platform, name.encoding, name.language, name.id],
            *fields
        );
        let before: &[u8] = match (name.platform, NAMES.contains(&name.id)) {
            (UNICODE | WINDOWS, true) => &wide,
            (MACINTOSH, true) => prefix.as_bytes(),
            _ => &[],
        };
        assert_eq!(name.bytes, [before, string].concat());
    }
    if format == 1 {
        let at = 6 + 12 * names.len();
        assert_eq!(u16_at(&renamed, at), Some(tags.len() as u16));
        let strings = usize::from(u16_at(&renamed, 4).unwrap());
        for (index, tag) in tags.iter().enumerate() {
            let length = usize::from(u16_at(&renamed, at + 2 + 4 * index).unwrap());
            let from = strings + usize::from(u16_at(&renamed, at + 4 + 4 * index).unwrap());
            assert_eq!(&renamed[from..from + length], tag.as_slice());
        }
    }
}

#[hegel::test]
fn a_font_file_of_tables_is_read_back_as_them(tc: TestCase) {
    let version = tc.draw(gs::sampled_from(vec![[0, 1, 0, 0], *b"OTTO", *b"true"]));
    let tag = || gs::sampled_from(vec![*b"head", *b"name", *b"glyf", *b"CFF ", *b"OS/2"]);
    let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(5)) {
        let tag = tc.draw(tag());
        if tables.iter().all(|(has, _)| *has != tag) {
            tables.push((tag, tc.draw(gs::binary().max_size(30))));
        }
    }
    let bytes = file(
        version,
        tables
            .iter()
            .map(|(tag, table)| (*tag, Cow::Borrowed(table.as_slice())))
            .collect(),
    );
    let faces = Face::all(&bytes);
    let [face] = faces.as_slice() else {
        panic!("{} faces", faces.len());
    };
    assert_eq!(face.version, version);
    tables.sort_by_key(|(tag, _)| *tag);
    assert_eq!(face.tables.len(), tables.len());
    for ((tag, table), (has, read)) in tables.iter().zip(face.tables()) {
        assert_eq!(tag, has);
        if tag == b"head" && table.len() >= 12 {
            // Its checksum adjustment worked out again, the file summing
            // to what it should.
            assert_eq!([&table[..8], &table[12..]], [&read[..8], &read[12..]]);
            assert_eq!(checksum(&bytes), 0xB1B0_AFBA);
        } else {
            assert_eq!(table.as_slice(), read);
        }
    }
}

#[hegel::test]
fn any_bytes_are_read_as_faces_or_none(tc: TestCase) {
    let start = tc.draw(gs::sampled_from(vec![
        Vec::new(),
        vec![0, 1, 0, 0],
        b"OTTO".to_vec(),
        b"ttcf".to_vec(),
    ]));
    let bytes = [start, tc.draw(gs::binary().max_size(300))].concat();
    for face in Face::all(&bytes) {
        let _ = (face.names(), face.family());
        if let Some(renamed) = face.renamed("p-") {
            assert_eq!(Face::all(&renamed).len(), 1);
        }
    }
}

/// A collection of faces, each a table directory of tables anywhere in
/// it: overlapping, of the whole of it, or nothing.
#[hegel::composite]
fn collection(tc: &TestCase) -> Vec<u8> {
    let faces = tc.draw(gs::integers::<usize>().min_value(1).max_value(40));
    let tables = tc.draw(gs::integers::<usize>().max_value(24));
    let directories = 12 + 4 * faces;
    let directory = 12 + 16 * tables;
    let length = directories + faces * directory + tc.draw(gs::integers::<usize>().max_value(4000));
    let mut bytes = vec![0; length];
    let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
    put(0, b"ttcf\0\x01\0\0");
    put(8, &(faces as u32).to_be_bytes());
    for face in 0..faces {
        let at = directories + face * directory;
        put(12 + 4 * face, &(at as u32).to_be_bytes());
        put(at, &[0, 1, 0, 0]);
        put(at + 4, &(tables as u16).to_be_bytes());
        for table in 0..tables {
            let record = at + 12 + 16 * table;
            let from = tc.draw(gs::integers::<usize>().max_value(length));
            let long = tc.draw(gs::integers::<usize>().max_value(length - from));
            put(record, &(table as u32).to_be_bytes());
            put(record + 8, &(from as u32).to_be_bytes());
            put(record + 12, &(long as u32).to_be_bytes());
        }
    }
    bytes
}

#[hegel::test]
fn a_font_files_faces_come_to_no_more_than_a_multiple_of_it(tc: TestCase) {
    let bytes = tc.draw(collection());
    let faces = Face::all(&bytes);
    let size = |face: &Face| -> usize { face.tables().map(|(_, table)| table.len()).sum() };
    let kept: usize = faces.iter().map(size).sum();
    assert!(kept <= KEPT * bytes.len(), "{kept} of {}", bytes.len());
    for face in &faces {
        assert!(size(face) <= bytes.len());
        // Its tables, a directory of them, each padded, and a name table
        // as long again as names' offsets can say.
        let most = 12 + 19 * face.tables.len() + size(face) + 2 * usize::from(u16::MAX);
        if let Some(renamed) = face.renamed("p-") {
            assert!(renamed.len() <= most, "{} of {most}", renamed.len());
        }
    }
}
