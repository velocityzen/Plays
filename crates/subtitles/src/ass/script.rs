//! An ASS or SSA track's header: the size its script is drawn on, and its
//! styles, as libass reads them.

use std::sync::Arc;

use super::dialogue::Fields;

/// What a script is drawn on when its header doesn't say (libass's).
pub(super) const CANVAS: (f32, f32) = (384.0, 288.0);
/// The sizes a script can say it's drawn on.
const SIZES: std::ops::RangeInclusive<i32> = 1..=65_536;
/// The sections a header has, as libass knows them by how they start.
const SECTIONS: [&str; 5] = [
    "[script info]",
    "[v4 styles]",
    "[v4+ styles]",
    "[events]",
    "[fonts]",
];
/// The fields of an ASS style line when the header doesn't list them.
const FORMAT: &str = "Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
                      BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, \
                      Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, \
                      Encoding";
/// An SSA style line's.
const SSA_FORMAT: &str = "Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, \
                          TertiaryColour, BackColour, Bold, Italic, BorderStyle, Outline, Shadow, \
                          Alignment, MarginL, MarginR, MarginV, AlphaLevel, Encoding";
/// The alpha SSA's shadows take, half see-through, as VSFilter has it.
const SSA_SHADOW_ALPHA: u32 = 0x7f;

/// A track's header: the size its positions and sizes are in, and its
/// styles.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    pub canvas: (f32, f32),
    styles: Arc<[Style]>,
    /// Where its events' fields are, as its `[Events]` Format line lists
    /// them.
    pub(super) events: Fields,
}

/// A style a script names, as its lines start out.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Style {
    pub(super) name: String,
    pub(super) font: Arc<str>,
    pub(super) size: f32,
    /// Colors, 0xRRGGBBAA: the fill, the fill until sung, the outline (or
    /// box), and the shadow.
    pub(super) fill: u32,
    pub(super) secondary: u32,
    pub(super) outline_color: u32,
    pub(super) shadow_color: u32,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) underline: bool,
    pub(super) strikeout: bool,
    /// A box behind each row rather than an outline.
    pub(super) boxed: bool,
    pub(super) outline: f32,
    pub(super) shadow: f32,
    /// As a numeric keypad lays it out.
    pub(super) alignment: u8,
    pub(super) margins: [f32; 3],
}

impl Default for Style {
    /// libass's, for a line whose style the script doesn't have.
    fn default() -> Self {
        Self {
            name: "Default".to_owned(),
            font: "Arial".into(),
            size: 18.0,
            fill: 0xffff_ffff,
            secondary: 0x00ff_ffff,
            outline_color: 0x0000_00ff,
            shadow_color: 0x0000_007f,
            bold: false,
            italic: false,
            underline: false,
            strikeout: false,
            boxed: false,
            outline: 2.0,
            shadow: 3.0,
            alignment: 2,
            margins: [20.0; 3],
        }
    }
}

impl Script {
    /// The `[Script Info]`, `[V4+ Styles]` (or SSA's `[V4 Styles]`) and
    /// `[Events]` Format line of `header`; what they leave out, as libass
    /// takes it.
    pub fn parse(header: &str) -> Self {
        let (mut width, mut height) = (None, None);
        let mut styles = Vec::new();
        let mut events = Fields::FFMPEG;
        let mut section = "";
        // What the section's Format line lists, else its own format's.
        let mut format = None;
        let lines = header
            .split(['\r', '\n'])
            .map(|line| line.trim().trim_start_matches('\u{feff}').trim_start());
        for line in lines {
            if line.starts_with('[') {
                // Others aren't sections: what follows is the one before's.
                if let Some(known) = SECTIONS.into_iter().find(|known| starts(line, known)) {
                    section = known;
                    format = None;
                }
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
            match (section, key.as_str()) {
                ("[script info]", "playresx") => width = Some(integer(value)),
                ("[script info]", "playresy") => height = Some(integer(value)),
                ("[v4+ styles]" | "[v4 styles]", "format") => format = Some(fields(value)),
                ("[v4+ styles]" | "[v4 styles]", "style") => {
                    let legacy = section == "[v4 styles]";
                    let format = format
                        .get_or_insert_with(|| fields(if legacy { SSA_FORMAT } else { FORMAT }));
                    styles.push(style(format, value, legacy));
                }
                ("[events]", "format") => events = Fields::of(value),
                _ => {}
            }
        }
        let (width, height) = (
            width.filter(|width| SIZES.contains(width)),
            height.filter(|height| SIZES.contains(height)),
        );
        let canvas = match (width, height) {
            (Some(width), Some(height)) => Some((width, height)),
            (Some(1280), None) | (None, Some(1024)) => Some((1280, 1024)),
            // In whole numbers, as libass works them out.
            (Some(width), None) => Some((width, (width * 3 / 4).max(1))),
            (None, Some(height)) => Some((height * 4 / 3, height)),
            (None, None) => None,
        };
        Self {
            canvas: canvas.map_or(CANVAS, |(width, height)| (width as f32, height as f32)),
            styles: styles.into(),
            events,
        }
    }

    /// The style a line names, as libass finds it: leading `*`s aside and
    /// Default in any case, the last of that name, else the script's last
    /// Default, else libass's.
    pub(super) fn style(&self, name: &str) -> Style {
        let name = name.trim().trim_start_matches('*');
        let name = if name.eq_ignore_ascii_case("Default") {
            "Default"
        } else {
            name
        };
        self.last(name)
            .or_else(|| self.last("Default"))
            .cloned()
            .unwrap_or_default()
    }

    /// The style `\r` names: the last of that name, just as it's written.
    pub(super) fn named(&self, name: &str) -> Option<Style> {
        self.last(name.trim()).cloned()
    }

    fn last(&self, name: &str) -> Option<&Style> {
        self.styles.iter().rev().find(|style| style.name == name)
    }
}

/// Whether `line` starts with `start`, in any case.
fn starts(line: &str, start: &str) -> bool {
    line.get(..start.len())
        .is_some_and(|line| line.eq_ignore_ascii_case(start))
}

/// The names of the fields a `Format:` line lists, lower case.
fn fields(format: &str) -> Vec<String> {
    format
        .split(',')
        .map(|field| field.trim().to_ascii_lowercase())
        .collect()
}

/// A `Style:` line's values, in `format`'s fields, as libass reads them:
/// whole numbers as `integer` does, sizes as they're written. SSA's
/// (`legacy`) numbers its alignments its own way and has colors of its
/// own.
fn style(format: &[String], values: &str, legacy: bool) -> Style {
    let mut style = Style::default();
    let mut alpha_level = None;
    for (field, value) in format.iter().zip(values.splitn(format.len(), ',')) {
        let value = value.trim();
        let on = || integer(value) != 0;
        match field.as_str() {
            "name" => {
                let name = value.trim_start_matches('*');
                let name = if name.is_empty() { "Default" } else { name };
                name.clone_into(&mut style.name);
            }
            "fontname" => style.font = value.into(),
            "fontsize" => style.size = number(value).unwrap_or(style.size),
            "primarycolour" => style.fill = header_color(value),
            "secondarycolour" => style.secondary = header_color(value),
            "outlinecolour" | "tertiarycolour" => style.outline_color = header_color(value),
            "backcolour" => style.shadow_color = header_color(value),
            "bold" => style.bold = on(),
            "italic" => style.italic = on(),
            "underline" => style.underline = on(),
            "strikeout" => style.strikeout = on(),
            "borderstyle" => style.boxed = matches!(integer(value), 3 | 4),
            "outline" => style.outline = number(value).map_or(style.outline, |n| n.max(0.0)),
            "shadow" => style.shadow = number(value).map_or(style.shadow, |n| n.max(0.0)),
            "alignment" => {
                style.alignment = match (legacy, integer(value)) {
                    // As VSFilter takes those SSA has no place for.
                    (true, 8) => from_legacy(3),
                    (true, 4) => from_legacy(11),
                    // Its bits are its place.
                    (true, alignment) => from_legacy(alignment as u8),
                    (false, alignment) => numpad(alignment),
                };
            }
            "marginl" => style.margins[0] = integer(value) as f32,
            "marginr" => style.margins[1] = integer(value) as f32,
            "marginv" => style.margins[2] = integer(value) as f32,
            "alphalevel" => alpha_level = Some(integer(value).clamp(0, 255) as u8),
            _ => {}
        }
    }
    if legacy {
        ssa_colors(&mut style, alpha_level);
    }
    style
}

/// SSA's colors as VSFilter and libass take them: the back color for
/// the outline and the shadow, the others (the outline's too) as
/// see-through as AlphaLevel says, and the shadow half see-through.
fn ssa_colors(style: &mut Style, alpha_level: Option<u8>) {
    style.outline_color = style.shadow_color;
    if let Some(level) = alpha_level {
        let alpha = u32::from(255 - level);
        for color in [
            &mut style.fill,
            &mut style.secondary,
            &mut style.outline_color,
        ] {
            *color = (*color & !0xff) | alpha;
        }
    }
    style.shadow_color = (style.shadow_color & !0xff) | SSA_SHADOW_ALPHA;
}

/// An ASS alignment as libass takes one: outside 1 to 9, its absolute
/// value's column, along the bottom to 3, the middle to 6 and the top
/// above.
fn numpad(alignment: i32) -> u8 {
    let alignment = alignment.unsigned_abs();
    if alignment == 0 || alignment > i32::MAX as u32 {
        return 2;
    }
    let across = (alignment - 1) % 3 + 1;
    let up = match alignment {
        ..=3 => 0,
        4..=6 => 3,
        _ => 6,
    };
    (across + up) as u8
}

/// A whole number as libass reads a header's: `&H` or `0x` for hex, a
/// sign, the digits there are, wrapping past 32 bits; 0 without any.
pub(super) fn integer(value: &str) -> i32 {
    let value = value.trim_start();
    let (digits, radix) = match value.get(..2) {
        Some(hex) if hex.eq_ignore_ascii_case("&h") || hex.eq_ignore_ascii_case("0x") => {
            (&value[2..], 16)
        }
        _ => (value, 10),
    };
    let (negative, digits) = match digits.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, digits.strip_prefix('+').unwrap_or(digits)),
    };
    let magnitude = digits
        .chars()
        .map_while(|c| c.to_digit(radix))
        .fold(0_u32, |n, digit| n.wrapping_mul(radix).wrapping_add(digit));
    let wrapped = if negative {
        magnitude.wrapping_neg()
    } else {
        magnitude
    };
    wrapped as i32
}

pub(super) fn number(value: &str) -> Option<f32> {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|number| number.is_finite())
}

/// Bold, as `-1` and `1` say, or a weight of 600 or more.
pub(super) fn is_bold(value: f32) -> bool {
    value == -1.0 || value == 1.0 || value >= 600.0
}

/// SSA's alignments, 1 to 3 along the bottom, 5 to 7 the top and 9 to 11
/// the middle, as a numeric keypad lays them out.
pub(super) fn from_legacy(alignment: u8) -> u8 {
    let across = match alignment & 3 {
        0 => 2,
        across => across,
    };
    let up = if alignment & 4 != 0 {
        6
    } else if alignment & 8 != 0 {
        3
    } else {
        0
    };
    across + up
}

/// A color as ASS writes it, `&HAABBGGRR&` (its alpha 0 for opaque) or a
/// decimal number, as 0xRRGGBBAA.
pub(super) fn parse_color(value: &str) -> Option<u32> {
    let value = value.trim().trim_end_matches('&');
    let code = match value
        .strip_prefix("&H")
        .or_else(|| value.strip_prefix("&h"))
    {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => value.parse::<i64>().ok()? as u32,
    };
    Some(rgba(code))
}

/// A style's color, a whole number as `integer` reads it.
fn header_color(value: &str) -> u32 {
    rgba(integer(value) as u32)
}

/// `0xAABBGGRR`, its alpha 0 for opaque, as 0xRRGGBBAA.
fn rgba(code: u32) -> u32 {
    let [red, green, blue, alpha] = code.to_le_bytes();
    u32::from_be_bytes([red, green, blue, 255 - alpha])
}

#[cfg(test)]
#[path = "tests/script.rs"]
mod tests;
