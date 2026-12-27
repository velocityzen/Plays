//! Reads the faces in TrueType and OpenType font files, and changes their
//! names.
//!
//! A face is one font in a file, and a collection has several of them. A
//! prefix on the names keeps the fonts of one subtitle track apart from all
//! other fonts.

use std::borrow::Cow;
use std::collections::HashSet;

/// The names a face is found by: its family, its full name, its
/// PostScript name, and its typographic and WWS families, which some
/// systems group faces by.
const FAMILY: u16 = 1;
const FULL: u16 = 4;
const POSTSCRIPT: u16 = 6;
const TYPOGRAPHIC: u16 = 16;
const WWS: u16 = 21;
const NAMES: [u16; 5] = [FAMILY, FULL, POSTSCRIPT, TYPOGRAPHIC, WWS];

/// Unicode, Macintosh and Windows: the platforms of the names read and
/// renamed.
const UNICODE: u16 = 0;
const MACINTOSH: u16 = 1;
const WINDOWS: u16 = 3;

/// The most tables a face is taken to have: an OpenType font has a few
/// dozen at most.
const MAX_TABLES: usize = 512;

/// How many times its file's size a file's faces are kept to, their
/// tables taken together: a collection's faces share tables, which each
/// face renamed holds a copy of. macOS's own come to 10 times at most.
const KEPT: usize = 16;

/// A face of a font file, which is a list of tables.
#[derive(Debug)]
pub struct Face<'a> {
    /// What its outlines are: TrueType's or CFF's.
    version: [u8; 4],
    tables: Vec<([u8; 4], &'a [u8])>,
}

impl<'a> Face<'a> {
    /// Returns the faces of a font file.
    ///
    /// Faces can share tables, so the total size of the faces can be larger
    /// than the file. The function keeps faces up to 16 times the size of the
    /// file. The result is empty if `bytes` is not a font file or is damaged.
    pub fn all(bytes: &'a [u8]) -> Vec<Self> {
        let faces: Vec<Self> = if bytes.get(..4) == Some(b"ttcf") {
            let count = u32_at(bytes, 8).unwrap_or(0) as usize;
            (0..count.min(MAX_TABLES))
                .map_while(|index| u32_at(bytes, 12 + 4 * index))
                .filter_map(|at| Self::at(bytes, at as usize))
                .collect()
        } else {
            Self::at(bytes, 0).into_iter().collect()
        };
        let mut kept = 0;
        faces
            .into_iter()
            .take_while(|face| {
                kept += face.size();
                kept <= KEPT * bytes.len()
            })
            .collect()
    }

    /// The face whose table directory is `at` into `bytes`; none if its
    /// tables, taken together, are longer than `bytes`, as only tables
    /// overlapping are.
    fn at(bytes: &'a [u8], at: usize) -> Option<Self> {
        let version: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        if !matches!(&version, [0, 1, 0, 0] | b"OTTO" | b"true") {
            return None;
        }
        let count = usize::from(u16_at(bytes, at + 4)?);
        if count > MAX_TABLES {
            return None;
        }
        let tables = (0..count)
            .map(|index| {
                let record = at + 12 + 16 * index;
                let tag = bytes.get(record..record + 4)?.try_into().ok()?;
                let from = u32_at(bytes, record + 8)? as usize;
                let length = u32_at(bytes, record + 12)? as usize;
                Some((tag, bytes.get(from..from.checked_add(length)?)?))
            })
            .collect::<Option<Vec<_>>>()?;
        let face = Self { version, tables };
        (face.size() <= bytes.len()).then_some(face)
    }

    /// The bytes of its tables, taken together.
    fn size(&self) -> usize {
        self.tables.iter().map(|(_, table)| table.len()).sum()
    }

    /// Its table `tag`, if it has one.
    fn table(&self, tag: &[u8; 4]) -> Option<&'a [u8]> {
        self.tables
            .iter()
            .find(|(has, _)| has == tag)
            .map(|(_, table)| *table)
    }

    /// Returns the names of the face, each with its name ID and without
    /// repeats.
    pub fn names(&self) -> Vec<(u16, String)> {
        let mut names: Vec<(u16, String)> = Vec::new();
        let mut known = HashSet::new();
        let records = self.table(b"name").and_then(records);
        for record in records.unwrap_or_default() {
            if !NAMES.contains(&record.id) {
                continue;
            }
            let Some(name) = record.text() else {
                continue;
            };
            if !name.is_empty() && known.insert(name.clone()) {
                names.push((record.id, name));
            }
        }
        names
    }

    /// Returns the name of the font family, or `None` if the face has none.
    ///
    /// The typographic family is used before the older family name.
    pub fn family(&self) -> Option<String> {
        let names = self.names();
        let of = |id| names.iter().find(|(has, _)| *has == id);
        of(TYPOGRAPHIC)
            .or_else(|| of(FAMILY))
            .map(|(_, name)| name.clone())
    }

    /// Returns the tag and the bytes of each table.
    pub fn tables(&self) -> impl Iterator<Item = (&[u8; 4], &'a [u8])> {
        self.tables.iter().map(|(tag, table)| (tag, *table))
    }

    /// Returns a font file with only this face, with `prefix` before each
    /// name.
    ///
    /// Returns `None` if the face has no names, or if the new names are too
    /// long for the format.
    pub fn renamed(&self, prefix: &str) -> Option<Vec<u8>> {
        let name = renamed(self.table(b"name")?, prefix)?;
        let tables: Vec<([u8; 4], Cow<[u8]>)> = self
            .tables
            .iter()
            .map(|(tag, table)| match tag {
                b"name" => (*tag, Cow::Borrowed(name.as_slice())),
                _ => (*tag, Cow::Borrowed(*table)),
            })
            .collect();
        Some(file(self.version, tables))
    }
}

/// A name in a name table: where it's for, which it is, and its bytes.
struct Record<'a> {
    platform: u16,
    encoding: u16,
    language: u16,
    id: u16,
    bytes: &'a [u8],
}

impl Record<'_> {
    /// It as text, if it's Unicode's or Windows', or Macintosh's in ASCII.
    fn text(&self) -> Option<String> {
        match self.platform {
            UNICODE | WINDOWS => {
                let units = self
                    .bytes
                    .as_chunks()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_be_bytes);
                char::decode_utf16(units).collect::<Result<_, _>>().ok()
            }
            MACINTOSH if self.encoding == 0 && self.bytes.is_ascii() => {
                Some(self.bytes.iter().map(|&byte| char::from(byte)).collect())
            }
            _ => None,
        }
    }
}

/// The names in the name table `table`; none if one runs past its end.
fn records(table: &[u8]) -> Option<Vec<Record<'_>>> {
    let (count, strings) = (u16_at(table, 2)?, u16_at(table, 4)?);
    (0..usize::from(count))
        .map(|index| {
            let at = 6 + 12 * index;
            let field = |nth: usize| u16_at(table, at + 2 * nth);
            let from = usize::from(strings) + usize::from(field(5)?);
            Some(Record {
                platform: field(0)?,
                encoding: field(1)?,
                language: field(2)?,
                id: field(3)?,
                bytes: table.get(from..from + usize::from(field(4)?))?,
            })
        })
        .collect()
}

/// The name table `table` with `prefix` before each name a face is found
/// by, as its platform encodes it; none if it won't hold them.
fn renamed(table: &[u8], prefix: &str) -> Option<Vec<u8>> {
    let format = u16_at(table, 0)?;
    let records = records(table)?;
    // Format 1's language tags, after its names.
    let tags_at = 6 + 12 * records.len();
    let tags: Vec<&[u8]> = if format == 1 {
        let strings = usize::from(u16_at(table, 4)?);
        (0..usize::from(u16_at(table, tags_at)?))
            .map(|index| {
                let at = tags_at + 2 + 4 * index;
                let from = strings + usize::from(u16_at(table, at + 2)?);
                table.get(from..from + usize::from(u16_at(table, at)?))
            })
            .collect::<Option<_>>()?
    } else {
        Vec::new()
    };
    let wide: Vec<u8> = prefix.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let strings_at = tags_at + if format == 1 { 2 + 4 * tags.len() } else { 0 };
    let mut head = Vec::with_capacity(strings_at);
    let mut strings = Vec::new();
    let mut add = |head: &mut Vec<u8>, parts: &[&[u8]]| -> Option<()> {
        let length: usize = parts.iter().map(|part| part.len()).sum();
        head.extend(u16::try_from(length).ok()?.to_be_bytes());
        head.extend(u16::try_from(strings.len()).ok()?.to_be_bytes());
        parts
            .iter()
            .for_each(|part| strings.extend_from_slice(part));
        Some(())
    };
    head.extend(format.to_be_bytes());
    head.extend(u16::try_from(records.len()).ok()?.to_be_bytes());
    head.extend(u16::try_from(strings_at).ok()?.to_be_bytes());
    for record in &records {
        for field in [record.platform, record.encoding, record.language, record.id] {
            head.extend(field.to_be_bytes());
        }
        let before: &[u8] = match record.platform {
            _ if !NAMES.contains(&record.id) => &[],
            UNICODE | WINDOWS => &wide,
            MACINTOSH => prefix.as_bytes(),
            _ => &[],
        };
        add(&mut head, &[before, record.bytes])?;
    }
    if format == 1 {
        head.extend(u16::try_from(tags.len()).ok()?.to_be_bytes());
        for tag in &tags {
            add(&mut head, &[tag])?;
        }
    }
    head.append(&mut strings);
    Some(head)
}

/// A font file of `tables`, its outlines `version`'s, each table's
/// checksum and the file's in its head table worked out again.
fn file(version: [u8; 4], mut tables: Vec<([u8; 4], Cow<[u8]>)>) -> Vec<u8> {
    tables.sort_by_key(|(tag, _)| *tag);
    let count = tables.len();
    // The greatest power of 2 no more than how many tables there are.
    let power = if count == 0 { 0 } else { count.ilog2() };
    let range = (1_usize << power) * 16;
    let mut bytes = Vec::with_capacity(
        12 + 16 * count + tables.iter().map(|(_, t)| t.len() + 3).sum::<usize>(),
    );
    bytes.extend(version);
    // At most MAX_TABLES of them: these fit.
    bytes.extend((count as u16).to_be_bytes());
    bytes.extend((range as u16).to_be_bytes());
    bytes.extend((power as u16).to_be_bytes());
    bytes.extend(((count * 16 - range.min(count * 16)) as u16).to_be_bytes());
    let mut at = 12 + 16 * count;
    let mut head = None;
    for (tag, table) in &tables {
        let mut table = table.to_vec();
        if tag == b"head" && table.len() >= 12 {
            table[8..12].fill(0);
        }
        bytes.extend(tag);
        bytes.extend(checksum(&table).to_be_bytes());
        bytes.extend((at as u32).to_be_bytes());
        bytes.extend((table.len() as u32).to_be_bytes());
        at += table.len().next_multiple_of(4);
    }
    for (tag, table) in &tables {
        if tag == b"head" && table.len() >= 12 {
            head = Some(bytes.len());
            bytes.extend_from_slice(&table[..8]);
            bytes.extend([0; 4]);
            bytes.extend_from_slice(&table[12..]);
        } else {
            bytes.extend_from_slice(table);
        }
        bytes.resize(bytes.len().next_multiple_of(4), 0);
    }
    if let Some(head) = head {
        let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(checksum(&bytes));
        bytes[head + 8..head + 12].copy_from_slice(&adjustment.to_be_bytes());
    }
    bytes
}

/// The sum of `bytes` as big-endian u32s, the last padded with zeros.
fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0, |sum: u32, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

#[cfg(test)]
#[path = "tests/sfnt.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/sfnt_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/sfnt_fuzz.rs"]
mod fuzz;
