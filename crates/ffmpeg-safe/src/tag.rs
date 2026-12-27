//! The metadata tags of media, as text.
//!
//! `ffmpeg-next` reads each value as UTF-8 without a check. The value comes
//! directly from the file, so it can have any encoding.

use std::borrow::Cow;
use std::ffi::{CStr, c_int};
use std::ptr;

use ffmpeg_next::{DictionaryRef, ffi};

/// Returns the value of the tag `key`, without the white space around it.
///
/// A value that is not UTF-8 is read in the encoding that it seems to have.
/// Returns `None` if there is no such tag, or if its value is blank.
pub fn tag(metadata: &DictionaryRef<'_>, key: &CStr) -> Option<String> {
    // SAFETY: the dictionary is borrowed, so open; FFmpeg takes a null one
    // as empty, and an entry's value is a nul-terminated string it keeps.
    let value = unsafe {
        let entry = ffi::av_dict_get(metadata.as_ptr(), key.as_ptr(), ptr::null(), 0);
        if entry.is_null() {
            return None;
        }
        CStr::from_ptr((*entry).value).to_bytes()
    };
    let text = text(value);
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Returns the names and values of all tags, in their original order.
///
/// Values are read in the same way as in [`tag()`]. Tags with a blank value
/// are left out.
pub fn tags(metadata: &DictionaryRef<'_>) -> Vec<(String, String)> {
    let mut tags = Vec::new();
    let mut entry = ptr::null();
    loop {
        // SAFETY: as for `tag`; an empty key with IGNORE_SUFFIX matches
        // every entry, each after the one before it.
        let (key, value) = unsafe {
            entry = ffi::av_dict_get(
                metadata.as_ptr(),
                c"".as_ptr(),
                entry,
                ffi::AV_DICT_IGNORE_SUFFIX as c_int,
            );
            if entry.is_null() {
                break;
            }
            (
                CStr::from_ptr((*entry).key).to_bytes(),
                CStr::from_ptr((*entry).value).to_bytes(),
            )
        };
        let value = text(value);
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            tags.push((text(key).into_owned(), trimmed.to_owned()));
        }
    }
    tags
}

/// `bytes` as UTF-8 if they are, or else decoded as what they look like.
fn text(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Cow::Borrowed(text);
    }
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(bytes, true);
    detector
        .guess(None, false)
        .decode_without_bom_handling(bytes)
        .0
}

#[cfg(test)]
#[path = "tests/tag.rs"]
mod tests;
