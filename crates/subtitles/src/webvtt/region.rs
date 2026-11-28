//! A WebVTT file's regions: parts of the picture whose cues stack up from
//! their bottom, as many rows of them showing as each says. FFmpeg drops
//! a file's REGION blocks, so they're read from it (see `Header`).

use super::settings::percent;

/// A region, as its REGION block's settings say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    /// Its width, as a share of the picture's.
    pub width: f32,
    /// How many rows of cues it shows.
    pub lines: u32,
    /// The point of it at `viewport`, as shares of its width and height.
    pub anchor: (f32, f32),
    /// Where that point is, as shares of the picture's width and height.
    pub viewport: (f32, f32),
}

/// As the spec has a region whose settings say nothing: the picture's
/// width, three rows, its bottom left at the picture's.
impl Default for Region {
    fn default() -> Self {
        Self {
            width: 1.0,
            lines: 3,
            anchor: (0.0, 1.0),
            viewport: (0.0, 1.0),
        }
    }
}

impl Region {
    /// Its left and width, as shares of the picture's width.
    pub fn across(self) -> (f32, f32) {
        (self.viewport.0 - self.anchor.0 * self.width, self.width)
    }

    /// Its top and height, as shares of the picture's height, where a row
    /// is `row` of it.
    pub fn down(self, row: f32) -> (f32, f32) {
        let height = self.lines as f32 * row;
        (self.viewport.1 - self.anchor.1 * height, height)
    }
}

/// A file's regions, each with its identifier.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Regions(Vec<(Box<str>, Region)>);

impl Regions {
    /// The region a REGION block's `settings` say, kept if they give it an
    /// identifier; each setting that doesn't read passed over.
    pub(super) fn add(&mut self, settings: &str) {
        let mut id = "";
        let mut region = Region::default();
        for (name, value) in settings
            .split_ascii_whitespace()
            .filter_map(|setting| setting.split_once(':'))
        {
            match name {
                "id" => id = value,
                "width" => {
                    if let Some(width) = percent(value) {
                        region.width = width / 100.0;
                    }
                }
                "lines" => {
                    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
                        region.lines = value.parse().unwrap_or(u32::MAX);
                    }
                }
                "regionanchor" => {
                    if let Some(point) = point(value) {
                        region.anchor = point;
                    }
                }
                "viewportanchor" => {
                    if let Some(point) = point(value) {
                        region.viewport = point;
                    }
                }
                _ => {}
            }
        }
        if !id.is_empty() {
            self.0.push((id.into(), region));
        }
    }

    /// The last region identified as `id`.
    pub(super) fn named(&self, id: &str) -> Option<Region> {
        self.0
            .iter()
            .rev()
            .find_map(|(known, region)| (**known == *id).then_some(*region))
    }
}

/// An anchor's two percentages, a comma between them, as shares.
fn point(value: &str) -> Option<(f32, f32)> {
    let (x, y) = value.split_once(',')?;
    Some((percent(x)? / 100.0, percent(y)? / 100.0))
}

#[cfg(test)]
#[path = "tests/region.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/region_properties.rs"]
mod properties;
