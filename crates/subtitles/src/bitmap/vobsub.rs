//! A VobSub index's header (`.idx`, up to its first `id:`), as VSFilter
//! reads the lines FFmpeg passes over: whether forced subpictures show
//! alone, how far every subpicture moves, and the colors drawn instead
//! of its palette's. And the IFO beside a DVD's VOB, which holds the
//! palette its subpictures are drawn in.

use std::path::{Path, PathBuf};

/// What a VobSub index's header says of how its subpictures show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Index {
    /// `forced subs: ON`: only those marked forced show.
    pub forced_only: bool,
    /// `org: x, y`: how far every subpicture moves, in the pixels of the
    /// index's `size:`.
    pub origin: (i32, i32),
    /// `custom colors: ON, tridx: …, colors: …`: the colors of a pixel's
    /// four values, as 0xAARRGGBB, instead of its subpicture's.
    pub colors: Option<[u32; 4]>,
}

impl Index {
    /// What `header` says, as VSFilter reads it: a line it can't read
    /// says nothing.
    pub fn of(header: &[u8]) -> Self {
        let mut index = Self::default();
        let lines = header
            .split(|byte| *byte == b'\n')
            .filter_map(|line| std::str::from_utf8(line).ok());
        for line in lines {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            if key.eq_ignore_ascii_case("forced subs") {
                index.forced_only = on(value);
            } else if key.eq_ignore_ascii_case("org") {
                index.origin = origin(value).unwrap_or(index.origin);
            } else if key.eq_ignore_ascii_case("custom colors") {
                index.colors = on(value).then(|| colors(value)).flatten();
            }
        }
        index
    }

    /// Whether a subpicture, `forced` or not, shows.
    pub fn shows(&self, forced: bool) -> bool {
        forced || !self.forced_only
    }

    /// The colors of a subpicture whose own are `own`: the index's, if it
    /// has its own.
    pub fn palette<'a>(&'a self, own: &'a [u32]) -> &'a [u32] {
        self.colors.as_ref().map_or(own, |colors| colors)
    }

    /// Where a subpicture at `(x, y)` goes: moved by the origin.
    pub fn place(&self, (x, y): (i32, i32)) -> (i32, i32) {
        (
            x.saturating_add(self.origin.0),
            y.saturating_add(self.origin.1),
        )
    }
}

/// The IFO, or its backup, beside a title set's VOB (`VTS_01_1.VOB` and
/// the like): `VTS_01_0.IFO`, which FFmpeg reads its palette from. None
/// for other files, or where there's none.
pub fn ifo_beside(vob: &Path) -> Option<PathBuf> {
    let name = vob.file_name()?.to_str()?;
    // Bytes, as a name of other letters may be as long; it's sliced once
    // it's all ASCII.
    let bytes = name.as_bytes();
    let title_set = bytes.len() == 12
        && bytes[..4].eq_ignore_ascii_case(b"VTS_")
        && bytes[4..6].iter().all(u8::is_ascii_digit)
        && bytes[6] == b'_'
        && bytes[7].is_ascii_digit()
        && bytes[8..].eq_ignore_ascii_case(b".VOB");
    if !title_set {
        return None;
    }
    // Named in the VOB's case.
    let ends = if name[8..] == *".vob" {
        [".ifo", ".bup"]
    } else {
        [".IFO", ".BUP"]
    };
    ends.into_iter()
        .map(|end| vob.with_file_name(format!("{}0{end}", &name[..7])))
        .find(|path| path.is_file())
}

/// Whether a value turns its line on: it starts `ON` or `1`.
fn on(value: &str) -> bool {
    value
        .get(..2)
        .is_some_and(|start| start.eq_ignore_ascii_case("on"))
        || value.starts_with('1')
}

/// `x, y`.
fn origin(value: &str) -> Option<(i32, i32)> {
    let (x, y) = value.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// The four colors of `ON, tridx: 1000, colors: 000000, ffffff, …`, each
/// opaque unless its digit of `tridx` is 1, the first digit the first
/// color's: then none.
fn colors(value: &str) -> Option<[u32; 4]> {
    let after = |name: &str| {
        let at = value
            .as_bytes()
            .windows(name.len())
            .position(|window| window.eq_ignore_ascii_case(name.as_bytes()))?;
        Some(value[at + name.len()..].trim_start())
    };
    let transparent = after("tridx:").map_or(0, hex);
    let mut listed = after("colors:")?.split(',');
    let mut colors = [0; 4];
    for (at, color) in colors.iter_mut().enumerate() {
        let rgb = hex(listed.next()?.trim_start());
        // tridx's digits, read as hex, first to last.
        let clear = (transparent >> (12 - 4 * at)) & 1 == 1;
        *color = if clear { 0 } else { 0xFF_00_00_00 | rgb };
    }
    Some(colors)
}

/// The hex digits `text` starts with, as a number; 0 for none, or too
/// many.
fn hex(text: &str) -> u32 {
    let digits = text.bytes().take_while(u8::is_ascii_hexdigit).count();
    u32::from_str_radix(&text[..digits], 16).unwrap_or(0)
}

#[cfg(test)]
#[path = "tests/vobsub.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/vobsub_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/vobsub_fuzz.rs"]
mod fuzz;
