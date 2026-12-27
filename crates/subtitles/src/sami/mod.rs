//! Reads SAMI subtitles.
//!
//! A SAMI file can have the subtitles of several languages. Its header has a
//! class for each of them, and [`classes`] lists these. A `SYNC` element has
//! the paragraphs that start at one time. A [`Reader`] converts the paragraphs
//! of one class to an ASS line, which [`parse_ass`](crate::ass::parse_ass)
//! reads.

mod header;
mod sync;

pub use header::{Class, classes};
pub use sync::{Reader, Synced};

/// Where `needle`, ASCII, is in `text`, in any case.
fn find(text: &str, needle: &str) -> Option<usize> {
    text.as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}
