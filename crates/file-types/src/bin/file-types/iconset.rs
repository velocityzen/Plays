//! Writes an icon as an iconset for macOS.
//!
//! An iconset is a folder with PNG files. It contains the icon in each size
//! that Finder uses, for normal and for Retina displays.

use std::fs;
use std::path::Path;

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg;

use crate::{Result, at};

/// The names of the PNG files in an iconset, with their width and height in
/// pixels.
pub const PNGS: [(&str, u32); 10] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
];

/// The largest size in pixels at which an icon has no label, because the label
/// is not readable.
pub const SMALL: u32 = 32;

/// Writes an iconset to `folder`.
///
/// `svg` is the icon with a label. `small` is the icon for all sizes up to
/// [`SMALL`].
pub fn write(folder: &Path, svg: &str, small: &str) -> Result<()> {
    let (svg, small) = (tree(svg)?, tree(small)?);
    fs::create_dir_all(folder).map_err(at(folder))?;
    for (name, size) in PNGS {
        let tree = if size <= SMALL { &small } else { &svg };
        let path = folder.join(name);
        fs::write(&path, png(tree, size)?).map_err(at(&path))?;
    }
    Ok(())
}

fn tree(svg: &str) -> Result<usvg::Tree> {
    usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .map_err(|e| e.to_string())
}

/// Draws an SVG with a width and a height of `size` pixels, and returns it as
/// PNG.
pub fn png(tree: &usvg::Tree, size: u32) -> Result<Vec<u8>> {
    let mut pixmap = Pixmap::new(size, size).ok_or("an icon with no pixels")?;
    let scale = size as f32 / tree.size().width();
    resvg::render(
        tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "tests/iconset.rs"]
mod tests;
