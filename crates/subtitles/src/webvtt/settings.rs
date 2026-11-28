//! A WebVTT cue's settings, which FFmpeg leaves beside its words: where
//! its box goes, as the WebVTT spec lays boxes out for text running left
//! to right. `vertical` is passed over, as text is laid out across only,
//! and `region`, as no regions are read.

use std::fmt;

/// Where a WebVTT cue's box goes, as its settings place it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CueBox {
    /// Its line; `None` for `auto`, at the bottom with cues of none.
    pub line: Option<Line>,
    /// Its left and width, as shares of the picture's width, where its
    /// position or size says; else as wide as text is, in the middle.
    pub across: Option<(f32, f32)>,
    /// How its text lines up in it.
    pub align: Align,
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

/// How a cue's text lines up in its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

impl CueBox {
    /// The box a cue's `settings` place it in; `None` where they set none
    /// of its line, position, size or alignment that reads.
    pub fn of(settings: &str) -> Option<Self> {
        let mut said = false;
        let mut line = None;
        let mut position = None;
        let mut size = None;
        let mut align = Align::Center;
        // The side a position's alignment takes from `align`'s.
        let mut side = Anchor::Center;
        for (name, value) in settings
            .split_whitespace()
            .filter_map(|setting| setting.split_once(':'))
        {
            let read = match name {
                "line" => line_of(value).map(|read| line = read),
                "position" => position_of(value).map(|read| position = Some(read)),
                "size" => percent(value).map(|read| size = Some(read)),
                "align" => align_of(value).map(|read| (align, side) = read),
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
        Some(Self {
            line,
            across,
            align,
        })
    }
}

/// The cue settings that place a cue here, each after a space.
impl fmt::Display for CueBox {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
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
fn percent(value: &str) -> Option<f32> {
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
