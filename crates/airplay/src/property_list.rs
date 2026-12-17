//! Property lists a device sends, read only within limits. plist reads a
//! binary list's array or dictionary again each time it's named, so 200
//! bytes whose arrays each name the next twice expand to 2⁴⁰ values; and a
//! list nested a million deep is built without recursion but dropped with
//! it.

use std::io::Cursor;

use plist::{Dictionary, Value};

/// The longest property list read.
pub(crate) const MOST_BYTES: usize = 64 * 1024;
/// The most values in one, keys included, a binary list's shared ones
/// counted each time they're named.
pub(crate) const MOST_VALUES: usize = 10_000;
/// How deep arrays and dictionaries nest in one at most.
pub(crate) const MOST_DEPTH: usize = 32;
/// How many bytes plist reads first to tell a list's format: it reads a
/// shorter one, which only OpenStep's text can be, with spaces after it.
const FORMAT_BYTES: usize = 8;

/// `bytes` as a property list dictionary, if they're one within the
/// limits.
pub(crate) fn dictionary(bytes: &[u8]) -> Option<Dictionary> {
    read(bytes)?.into_dictionary()
}

/// `bytes` as a property list, if they're one within the limits.
pub(crate) fn read(bytes: &[u8]) -> Option<Value> {
    if bytes.len() > MOST_BYTES || bytes.starts_with(b"bplist00") && !Binary::fits(bytes) {
        return None;
    }
    let padded;
    let bytes = if bytes.len() < FORMAT_BYTES {
        padded = [bytes, &[b' '; FORMAT_BYTES]].concat();
        &padded[..]
    } else {
        bytes
    };
    let value = Value::from_reader(Cursor::new(bytes)).ok()?;
    if fits(&value) {
        Some(value)
    } else {
        dismantle(value);
        None
    }
}

/// `value` on one line, for logs: data as its length alone. Recursive, so
/// for a list read within the limits, which nests no deeper than
/// `MOST_DEPTH`.
pub(crate) fn brief(value: &Value) -> String {
    match value {
        Value::Dictionary(dictionary) => brief_dictionary(dictionary),
        Value::Array(array) => {
            let values: Vec<String> = array.iter().map(brief).collect();
            format!("[{}]", values.join(", "))
        }
        Value::String(text) => format!("{text:?}"),
        Value::Boolean(flag) => flag.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Real(number) => number.to_string(),
        Value::Data(bytes) => format!("<{} bytes>", bytes.len()),
        Value::Date(date) => date.to_xml_format(),
        Value::Uid(uid) => format!("uid {}", uid.get()),
        _ => "?".to_owned(),
    }
}

/// `dictionary` on one line, as `brief` has it.
pub(crate) fn brief_dictionary(dictionary: &Dictionary) -> String {
    let pairs: Vec<String> = dictionary
        .iter()
        .map(|(key, value)| format!("{key}: {}", brief(value)))
        .collect();
    format!("{{{}}}", pairs.join(", "))
}

/// Whether `value` is within the limits. Each value is counted as it's
/// put on the stack, so those still waiting there count too.
fn fits(value: &Value) -> bool {
    let mut values = 1;
    let mut stack = vec![(value, 0)];
    while let Some((value, depth)) = stack.pop() {
        let children: Vec<&Value> = match value {
            Value::Array(array) => array.iter().collect(),
            Value::Dictionary(dictionary) => {
                values += dictionary.len();
                dictionary.values().collect()
            }
            _ => continue,
        };
        values += children.len();
        if depth >= MOST_DEPTH || values > MOST_VALUES {
            return false;
        }
        stack.extend(children.into_iter().map(|child| (child, depth + 1)));
    }
    true
}

/// Drops `value` without recursing, however deep it nests.
fn dismantle(value: Value) {
    let mut stack = vec![value];
    while let Some(value) = stack.pop() {
        match value {
            Value::Array(array) => stack.extend(array),
            Value::Dictionary(dictionary) => stack.extend(dictionary.into_iter().map(|(_, v)| v)),
            _ => {}
        }
    }
}

/// A binary property list's object table, as plist reads it.
struct Binary<'a> {
    bytes: &'a [u8],
    /// Where the trailer starts: objects are before it.
    end: usize,
    objects: usize,
    offset_size: usize,
    ref_size: usize,
    /// Where the object offsets start.
    table: usize,
}

impl Binary<'_> {
    /// Whether a binary property list is within the limits once each array
    /// and dictionary is read as often as it's named. One that can't be
    /// followed isn't; one plist can't read may be.
    fn fits(bytes: &[u8]) -> bool {
        let Some(end) = bytes.len().checked_sub(32) else {
            return false;
        };
        let trailer = &bytes[end..];
        let number = |at: usize| {
            let mut field = [0; 8];
            field.copy_from_slice(&trailer[at..at + 8]);
            usize::try_from(u64::from_be_bytes(field)).ok()
        };
        let (offset_size, ref_size) = (usize::from(trailer[6]), usize::from(trailer[7]));
        let sizes = [1, 2, 3, 4, 8];
        let (Some(objects), Some(root), Some(table)) = (number(8), number(16), number(24)) else {
            return false;
        };
        if !sizes.contains(&offset_size) || !sizes.contains(&ref_size) {
            return false;
        }
        let list = Binary {
            bytes,
            end,
            objects,
            offset_size,
            ref_size,
            table,
        };
        list.measure(root, 0).is_some()
    }

    /// How many values object `index` expands to, `depth` collections
    /// down; `None` past the limits, or if it can't be read. Each object is
    /// measured again wherever it's named, as plist reads it, which takes
    /// no longer than [`MOST_VALUES`] objects do, as each is a value; and
    /// it recurses no deeper than [`MOST_DEPTH`], so one named inside
    /// itself, which plist refuses too, is past it.
    fn measure(&self, index: usize, depth: usize) -> Option<usize> {
        if index >= self.objects {
            return None;
        }
        let Some((at, count)) = self.collection(index)? else {
            return Some(1);
        };
        if depth >= MOST_DEPTH {
            return None;
        }
        let mut values = 1;
        for n in 0..count {
            let child = self.int(at + n * self.ref_size, self.ref_size)?;
            values += self.measure(child, depth + 1)?;
            if values > MOST_VALUES {
                return None;
            }
        }
        Some(values)
    }

    /// Where object `index`'s references start and how many it has, if
    /// it's an array or a dictionary; `None` if it can't be read.
    fn collection(&self, index: usize) -> Option<Option<(usize, usize)>> {
        let entry = self
            .table
            .checked_add(index.checked_mul(self.offset_size)?)?;
        let offset = self.int(entry, self.offset_size)?;
        let token = *self.bytes[..self.end].get(offset)?;
        let kind = token >> 4;
        if kind != 0xa && kind != 0xd {
            return Some(None);
        }
        let (mut at, mut len) = (offset + 1, usize::from(token & 0x0f));
        if len == 0x0f {
            let size = 1 << (self.bytes.get(at)? & 0x03);
            len = self.int(at + 1, size)?;
            at += 1 + size;
        }
        // A dictionary names its keys, then its values.
        let count = if kind == 0xd {
            len.checked_mul(2)?
        } else {
            len
        };
        Some(Some((at, count)))
    }

    /// The big-endian number of `size` bytes at `at`.
    fn int(&self, at: usize, size: usize) -> Option<usize> {
        let field = self.bytes.get(at..at.checked_add(size)?)?;
        let number = field
            .iter()
            .fold(0u64, |number, &byte| number << 8 | u64::from(byte));
        usize::try_from(number).ok()
    }
}

#[cfg(test)]
#[path = "tests/property_list_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/property_list.rs"]
mod tests;
