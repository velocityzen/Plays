//! An ASS or SSA track's header: the size its script is drawn on, and its
//! styles, as libass reads them.

use std::sync::Arc;

/// What a script is drawn on when its header doesn't say (libass's).
pub(super) const CANVAS: (f32, f32) = (384.0, 288.0);
/// The sizes a script can say it's drawn on.
const SIZES: std::ops::RangeInclusive<f32> = 1.0..=65_536.0;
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
            shadow: 2.0,
            alignment: 2,
            margins: [20.0; 3],
        }
    }
}

impl Script {
    /// The `[Script Info]` and `[V4+ Styles]` (or SSA's `[V4 Styles]`) of
    /// `header`; what they leave out, as libass takes it.
    pub fn parse(header: &str) -> Self {
        let (mut width, mut height) = (None, None);
        let mut styles = Vec::new();
        let mut section = String::new();
        // What the section's Format line lists, else its own format's.
        let mut format = None;
        for line in header.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line.to_ascii_lowercase();
                format = None;
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
            match (section.as_str(), key.as_str()) {
                ("[script info]", "playresx") => {
                    width = number(value).filter(|w| SIZES.contains(w))
                }
                ("[script info]", "playresy") => {
                    height = number(value).filter(|h| SIZES.contains(h))
                }
                ("[v4+ styles]" | "[v4 styles]", "format") => format = Some(fields(value)),
                ("[v4+ styles]" | "[v4 styles]", "style") => {
                    let legacy = section == "[v4 styles]";
                    let format = format
                        .get_or_insert_with(|| fields(if legacy { SSA_FORMAT } else { FORMAT }));
                    styles.push(style(format, value, legacy));
                }
                _ => {}
            }
        }
        let canvas = match (width, height) {
            (Some(width), Some(height)) => (width, height),
            (Some(width), None) if width == 1280.0 => (width, 1024.0),
            (Some(width), None) => (width, width * 3.0 / 4.0),
            (None, Some(height)) if height == 1024.0 => (1280.0, height),
            (None, Some(height)) => (height * 4.0 / 3.0, height),
            (None, None) => CANVAS,
        };
        Self {
            canvas,
            styles: styles.into(),
        }
    }

    /// The style `name`d, as libass finds it: a leading `*` aside, in any
    /// case.
    pub(super) fn named(&self, name: &str) -> Option<Style> {
        let name = name.trim().trim_start_matches('*');
        self.styles
            .iter()
            .find(|style| style.name.eq_ignore_ascii_case(name))
            .cloned()
    }

    /// The style `name`d, else the script's Default, else libass's.
    pub(super) fn style(&self, name: &str) -> Style {
        self.named(name)
            .or_else(|| self.named("Default"))
            .unwrap_or_default()
    }
}

/// The names of the fields a `Format:` line lists, lower case.
fn fields(format: &str) -> Vec<String> {
    format
        .split(',')
        .map(|field| field.trim().to_ascii_lowercase())
        .collect()
}

/// A `Style:` line's values, in `format`'s fields. SSA's (`legacy`)
/// numbers its alignments its own way and has colors of its own.
fn style(format: &[String], values: &str, legacy: bool) -> Style {
    let mut style = Style::default();
    let mut alpha_level = None;
    for (field, value) in format.iter().zip(values.splitn(format.len(), ',')) {
        let value = value.trim();
        let number = number(value);
        match (field.as_str(), number) {
            ("name", _) => value.clone_into(&mut style.name),
            ("fontname", _) => style.font = value.into(),
            ("fontsize", Some(size)) if size > 0.0 => style.size = size,
            ("primarycolour", _) => set_color(&mut style.fill, value),
            ("secondarycolour", _) => set_color(&mut style.secondary, value),
            ("outlinecolour" | "tertiarycolour", _) => set_color(&mut style.outline_color, value),
            ("backcolour", _) => set_color(&mut style.shadow_color, value),
            ("bold", Some(bold)) => style.bold = is_bold(bold),
            ("italic", Some(on)) => style.italic = on != 0.0,
            ("underline", Some(on)) => style.underline = on != 0.0,
            ("strikeout", Some(on)) => style.strikeout = on != 0.0,
            ("borderstyle", Some(border)) => style.boxed = border == 3.0 || border == 4.0,
            ("outline", Some(width)) if width >= 0.0 => style.outline = width,
            ("shadow", Some(offset)) if offset >= 0.0 => style.shadow = offset,
            ("alignment", Some(alignment)) => {
                let alignment = alignment as u8;
                style.alignment = match (legacy, alignment) {
                    // As VSFilter takes those SSA has no place for.
                    (true, 8) => from_legacy(3),
                    (true, 4) => from_legacy(11),
                    (true, _) => from_legacy(alignment),
                    (false, 1..=9) => alignment,
                    (false, _) => 2,
                };
            }
            ("marginl", Some(margin)) => style.margins[0] = margin.max(0.0),
            ("marginr", Some(margin)) => style.margins[1] = margin.max(0.0),
            ("marginv", Some(margin)) => style.margins[2] = margin.max(0.0),
            // 0 to 255, as far as it goes.
            ("alphalevel", Some(level)) => alpha_level = Some(level as u8),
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
    let [red, green, blue, alpha] = code.to_le_bytes();
    Some(u32::from_be_bytes([red, green, blue, 255 - alpha]))
}

/// Set `color` to `value`, its alpha too.
fn set_color(color: &mut u32, value: &str) {
    if let Some(parsed) = parse_color(value) {
        *color = parsed;
    }
}

#[cfg(test)]
#[path = "tests/script.rs"]
mod tests;
