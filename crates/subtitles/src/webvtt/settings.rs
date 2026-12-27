//! The settings of a WebVTT cue, which place its box on the picture.
//!
//! Only horizontal text is laid out. The only effect of the `vertical` setting
//! is that it takes a cue out of its region.

use std::fmt;

use super::{Region, Regions};
use crate::cue::Align;

/// How tall a row of a region is, as a share of the picture's height, as
/// the spec has it for a cast's cues, which a receiver lays out.
const ROW: f32 = 0.06;

/// The box in which the text of a cue goes.
///
/// `Display` writes the box as cue settings, with a space before each one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CueBox {
    /// Vertical position of the box.
    ///
    /// `None` means automatic: the box goes at the bottom, together with the
    /// other boxes without a position.
    pub line: Option<Line>,
    /// Left and width of the box, as fractions of the width of the picture.
    ///
    /// `None` means that the box is centered and has the normal width of text.
    pub across: Option<(f32, f32)>,
    /// Alignment of the text in the box.
    pub align: Align,
    /// Region in which the box is stacked, from the bottom.
    ///
    /// If it is set, `line` is `None`.
    pub region: Option<Region>,
}

/// The vertical position of a cue box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    /// A row number.
    ///
    /// It counts from 0 at the top. A negative number counts from the bottom,
    /// where -1 is the last row.
    Rows(i32),
    /// A position as a fraction of the height of the picture.
    ///
    /// `at` is the fraction, counted from the top. `anchor` is the part of the
    /// box that is at this position.
    Share { at: f32, anchor: Anchor },
}

/// The part of a box that is at a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// The top or the left of the box.
    Start,
    /// The middle of the box.
    Center,
    /// The bottom or the right of the box.
    End,
}

impl Anchor {
    /// Returns the distance of the anchor from the start of the box, as a
    /// fraction of its size.
    ///
    /// It is 0, 0.5 or 1.
    pub fn share(self) -> f32 {
        match self {
            Self::Start => 0.0,
            Self::Center => 0.5,
            Self::End => 1.0,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
        }
    }
}

impl CueBox {
    /// Reads the settings of a cue in a file without regions.
    ///
    /// Returns `None` if no setting that places the cue is valid.
    pub fn parse(settings: &str) -> Option<Self> {
        Self::parse_with_regions(settings, &Regions::default())
    }

    /// Reads the settings of a cue in a file with `regions`.
    ///
    /// The settings are the text after the times of the cue, for example
    /// `line:0 align:left`. A setting for the line, the size or vertical text
    /// takes the cue out of its region if it comes after the region.
    ///
    /// Returns `None` if no setting that places the cue is valid.
    pub fn parse_with_regions(settings: &str, regions: &Regions) -> Option<Self> {
        let mut said = false;
        let mut line = None;
        let mut position = None;
        let mut size = None;
        let mut align = Align::Center;
        // The side a position's alignment takes from `align`'s.
        let mut side = Anchor::Center;
        let mut region = None;
        for (name, value) in settings
            .split_whitespace()
            .filter_map(|setting| setting.split_once(':'))
        {
            let read = match name {
                "line" => line_of(value).map(|read| {
                    if read.is_some() {
                        region = None;
                    }
                    line = read;
                }),
                "position" => position_of(value).map(|read| position = Some(read)),
                "size" => percent(value).map(|read| {
                    if read != 100.0 {
                        region = None;
                    }
                    size = Some(read);
                }),
                "align" => align_of(value).map(|read| (align, side) = read),
                "region" => {
                    region = regions.named(value);
                    region.map(drop)
                }
                "vertical" => {
                    if matches!(value, "rl" | "lr") {
                        region = None;
                    }
                    None
                }
                _ => None,
            };
            said |= read.is_some();
        }
        if !said {
            return None;
        }
        let across = (position.is_some() || size.is_some()).then(|| {
            let (at, anchor) = position.unwrap_or((None, None));
            let at = at.unwrap_or(side.share() * 100.0);
            let anchor = anchor.unwrap_or(side);
            // As wide as it fits from where it's put.
            let most = match anchor {
                Anchor::Start => 100.0 - at,
                Anchor::Center => at.min(100.0 - at) * 2.0,
                Anchor::End => at,
            };
            let width = size.unwrap_or(100.0).min(most);
            ((at - width * anchor.share()) / 100.0, width / 100.0)
        });
        let Some(inside) = region else {
            return Some(Self {
                line,
                across,
                align,
                region,
            });
        };
        // Of the region's width, as much as is on the picture.
        let (left, width) = inside.across();
        let (at, share) = across.unwrap_or((0.0, 1.0));
        let start = (left + at * width).clamp(0.0, 1.0);
        let end = (left + (at + share) * width).clamp(0.0, 1.0);
        Some(Self {
            line: None,
            across: Some((start, end - start)),
            align,
            region,
        })
    }
}

/// The cue settings that place a cue here, each after a space: one in a
/// region at the region's bottom, as its rows are as the spec has them.
impl fmt::Display for CueBox {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let line = self.region.map_or(self.line, |region| {
            let (top, height) = region.down(ROW);
            Some(Line::Share {
                at: (top + height).clamp(0.0, 1.0),
                anchor: Anchor::End,
            })
        });
        match line {
            Some(Line::Rows(rows)) => write!(out, " line:{rows}")?,
            Some(Line::Share { at, anchor }) => {
                write!(out, " line:{}%,{}", hundredths(at), anchor.name())?;
            }
            None => {}
        }
        if let Some((left, width)) = self.across {
            write!(
                out,
                " position:{}%,line-left size:{}%",
                hundredths(left),
                hundredths(width)
            )?;
        }
        out.write_str(match self.align {
            Align::Left => " align:left",
            Align::Center => "",
            Align::Right => " align:right",
        })
    }
}

/// A share as a percentage, to a thousandth of one.
fn hundredths(share: f32) -> f32 {
    (share * 100_000.0).round() / 1000.0
}

/// A line setting's value: `auto`, a percentage, or a number of rows,
/// with how the box lines up on it after a comma.
fn line_of(value: &str) -> Option<Option<Line>> {
    let (at, anchor) = match value.split_once(',') {
        Some((at, anchor)) => (at, Some(anchor_of(anchor)?)),
        None => (value, None),
    };
    if at == "auto" {
        return Some(None);
    }
    if at.ends_with('%') {
        let at = percent(at)? / 100.0;
        let anchor = anchor.unwrap_or(Anchor::Start);
        return Some(Some(Line::Share { at, anchor }));
    }
    if !decimal(at.strip_prefix('-').unwrap_or(at)) {
        return None;
    }
    let rows: f64 = at.parse().ok()?;
    Some(Some(Line::Rows((rows + 0.5).floor() as i32)))
}

/// A position setting's value: a percentage, or `auto`, with which side
/// of the box is at it after a comma.
fn position_of(value: &str) -> Option<(Option<f32>, Option<Anchor>)> {
    let (at, anchor) = match value.split_once(',') {
        Some((at, anchor)) => {
            let anchor = match anchor {
                "line-left" => Anchor::Start,
                "center" => Anchor::Center,
                "line-right" => Anchor::End,
                _ => return None,
            };
            (at, Some(anchor))
        }
        None => (value, None),
    };
    let at = if at == "auto" {
        None
    } else {
        Some(percent(at)?)
    };
    Some((at, anchor))
}

/// An align setting's value: how text lines up, and the side of the box
/// a position is at by default.
fn align_of(value: &str) -> Option<(Align, Anchor)> {
    Some(match value {
        "start" | "left" => (Align::Left, Anchor::Start),
        "center" => (Align::Center, Anchor::Center),
        "end" | "right" => (Align::Right, Anchor::End),
        _ => return None,
    })
}

fn anchor_of(value: &str) -> Option<Anchor> {
    Some(match value {
        "start" => Anchor::Start,
        "center" => Anchor::Center,
        "end" => Anchor::End,
        _ => return None,
    })
}

/// A WebVTT percentage, 0 to 100, then `%`.
pub(super) fn percent(value: &str) -> Option<f32> {
    let number = value.strip_suffix('%').filter(|number| decimal(number))?;
    let percent: f32 = number.parse().ok()?;
    (percent <= 100.0).then_some(percent)
}

/// Whether `number` is digits, perhaps a point and more digits.
fn decimal(number: &str) -> bool {
    let (whole, part) = number.split_once('.').unwrap_or((number, "0"));
    [whole, part]
        .iter()
        .all(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

#[cfg(test)]
#[path = "tests/settings.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/settings_properties.rs"]
mod properties;
