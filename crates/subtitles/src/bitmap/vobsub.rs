//! Reads the header of a VobSub index, and finds the palette file of a DVD.
//!
//! A VobSub index is an `.idx` file. FFmpeg ignores some lines of its header,
//! and this module reads them.

use std::path::{Path, PathBuf};

/// The display settings in the header of a VobSub index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Index {
    /// Whether only the images that are marked as forced show (`forced subs:
    /// ON`).
    pub forced_only: bool,
    /// Distance by which each image moves, across and down (`org: x, y`).
    ///
    /// The unit is the pixel of the size that the index gives.
    pub origin: (i32, i32),
    /// The four colors that replace the palette of each image, as `0xAARRGGBB`
    /// (`custom colors: ON`).
    ///
    /// `None` means that each image keeps its own colors.
    pub colors: Option<[u32; 4]>,
}

impl Index {
    /// Reads the header of an index, which is the part before the first `id:`
    /// line.
    ///
    /// Lines that are not valid are ignored.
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

    /// Returns `true` if an image shows.
    ///
    /// `forced` says whether the image is marked as forced.
    pub fn shows(&self, forced: bool) -> bool {
        forced || !self.forced_only
    }

    /// Returns the colors to draw an image with.
    ///
    /// They are the colors of the index if it has any, and otherwise `own`,
    /// the colors of the image.
    pub fn palette<'a>(&'a self, own: &'a [u32]) -> &'a [u32] {
        self.colors.as_ref().map_or(own, |colors| colors)
    }

    /// Returns the position of an image after it is moved by the origin.
    pub fn place(&self, (x, y): (i32, i32)) -> (i32, i32) {
        (
            x.saturating_add(self.origin.0),
            y.saturating_add(self.origin.1),
        )
    }
}

/// Returns the path of the file that has the palette for a DVD video file.
///
/// For `VTS_01_1.VOB`, it is `VTS_01_0.IFO` in the same folder, or the backup
/// `VTS_01_0.BUP`. Returns `None` if `vob` has another kind of name, or if
/// neither file exists.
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
