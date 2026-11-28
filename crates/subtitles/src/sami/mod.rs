//! SAMI: a SYNC's paragraphs, each of a class, as an ASS line, and the
//! classes its header's STYLE sets out, each a language's.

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
