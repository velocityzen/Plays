//! A WebVTT cue's settings, which FFmpeg leaves beside its words: where
//! its box goes, as the WebVTT spec lays boxes out for text running left
//! to right, and the region it's in. `vertical` is passed over, as text
//! is laid out across only, but for taking a cue out of its region.

use std::fmt;

use super::{Region, Regions};
use crate::cue::Align;

/// How tall a row of a region is, as a share of the picture's height, as
/// the spec has it for a cast's cues, which a receiver lays out.
const ROW: f32 = 0.06;

/// Where a WebVTT cue's box goes, as its settings place it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CueBox {
    /// Its line; `None` for `auto`, at the bottom with cues of none.
    pub line: Option<Line>,
    /// Its left and width, as shares of the picture's width, where its
    /// position or size or region says; else as wide as text is, in the
    /// middle.
    pub across: Option<(f32, f32)>,
    /// How its text lines up in it.
    pub align: Align,
    /// The region it stacks up in, from the bottom; where it has one, it
    /// has no line, and its position and size are of the region's width.
    pub region: Option<Region>,
}

/// Where a cue box's line is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    /// So many rows down from the top, or, below none, up from the
    /// bottom: -1 is the last.
    Rows(i32),
    /// Its `anchor` a share of the way down.
    Share { at: f32, anchor: Anchor },
}

/// Which part of a box a line or position is at: its top or left, its
/// middle, its bottom or right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Start,
    Center,
    End,
}

impl Anchor {
    /// How far into a box it is, as a share of the box.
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
    /// The box a cue's `settings` place it in, in a file of no regions.
    pub fn of(settings: &str) -> Option<Self> {
        Self::of_in(settings, &Regions::default())
    }

    /// The box a cue's `settings` place it in, in a file of `regions`;
    /// `None` where they set none of its line, position, size, alignment
    /// or region that reads. As the spec has it, a region is left for a
    /// vertical cue, a line but `auto` or a size but 100%, if they come
    /// after it.
    pub fn of_in(settings: &str, regions: &Regions) -> Option<Self> {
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
