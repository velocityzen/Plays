//! Reads the boxes that an MP4 file consists of (ISO/IEC 14496-12).
//!
//! A box has a type of four bytes, a size and its contents, which can be more
//! boxes.

use std::io::{Read, Seek, SeekFrom};

/// The header `bytes` start with: its box's type, how long the header is,
/// and how long its box is, header and all, of 32 or 64 bits; `None`
/// where it runs to the end of what holds it. None where `bytes` cut it
/// short, or it's shorter than its own header.
pub(crate) fn header(bytes: &[u8]) -> Option<([u8; 4], u8, Option<u64>)> {
    let (size, rest) = bytes.split_first_chunk::<4>()?;
    let (kind, rest) = rest.split_first_chunk::<4>()?;
    match u32::from_be_bytes(*size) {
        0 => Some((*kind, 8, None)),
        1 => {
            let size = u64::from_be_bytes(*rest.first_chunk::<8>()?);
            (size >= 16).then_some((*kind, 16, Some(size)))
        }
        size => (size >= 8).then_some((*kind, 8, Some(u64::from(size)))),
    }
}

/// Returns the boxes in `bytes`, each with its type and its contents.
///
/// The boxes end at the first one that is incomplete or not valid.
pub fn boxes(mut rest: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let (kind, length, size) = header(rest)?;
        // A header's 8 or 16 bytes, which it's read from.
        let after = &rest[usize::from(length)..];
        let (content, next) = match size {
            None => (after, &[][..]),
            Some(size) => {
                after.split_at_checked(usize::try_from(size - u64::from(length)).ok()?)?
            }
        };
        rest = next;
        Some((kind, content))
    })
}

/// Reads a span of a file into `buffer` and returns the bytes.
///
/// The span is a start and an end, in bytes. If it is longer than `buffer`,
/// only its first part is read. Returns `None` if the file cannot be read.
pub fn read_span<'a, F: Read + Seek>(
    file: &mut F,
    (start, end): (u64, u64),
    buffer: &'a mut [u8],
) -> Option<&'a [u8]> {
    let length =
        usize::try_from(end.saturating_sub(start)).map_or(buffer.len(), |l| l.min(buffer.len()));
    file.seek(SeekFrom::Start(start)).ok()?;
    let buffer = &mut buffer[..length];
    file.read_exact(buffer).ok()?;
    Some(buffer)
}

/// Calls `each` for every box in a span of a file.
///
/// `each` gets the file, the type of the box, and the start and end of its
/// contents in the file. The function stops at the first box that is
/// incomplete or not valid.
pub fn each_box<F: Read + Seek>(
    file: &mut F,
    (mut at, end): (u64, u64),
    each: &mut impl FnMut(&mut F, [u8; 4], (u64, u64)),
) {
    while at.checked_add(8).is_some_and(|after| after <= end) {
        let mut bytes = [0; 16];
        let Some(bytes) = read_span(file, (at, end), &mut bytes) else {
            return;
        };
        let Some((kind, length, size)) = header(bytes) else {
            return;
        };
        let content = at + u64::from(length);
        let next = size.map_or(Some(end), |size| at.checked_add(size));
        let Some(next) = next.filter(|next| *next <= end) else {
            return;
        };
        each(file, kind, (content, next));
        at = next;
    }
}

#[cfg(test)]
#[path = "tests/mp4.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/mp4_properties.rs"]
mod properties;
