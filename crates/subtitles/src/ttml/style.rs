//! TTML's styles: what an element's `tts:` attributes, and the styles it
//! refers to, say of its text and of the region it's in.

use std::sync::Arc;

use super::xml::{Attributes, Namespace};
use crate::Align;
use crate::cue::font_number;
use crate::srt::named_color;
use crate::webvtt::Anchor;

/// What a style says, each where it says it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    /// Its text's colour, 0xRRGGBB.
    pub color: Option<u32>,
    /// What's behind its text, 0xRRGGBBAA, none where transparent.
    pub background: Option<Option<u32>>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strikeout: Option<bool>,
    /// How a paragraph's rows line up across, start as left.
    pub text_align: Option<Align>,
    /// Whether it's hidden (`tts:visibility`), its place kept.
    pub hidden: Option<bool>,
    /// Whether it isn't shown at all (`tts:display`), nor what's in it.
    pub display_none: bool,
    /// Where a region's text sits in it, top to bottom.
    pub display_align: Option<Anchor>,
    /// A region's top left and its size, across and down.
    pub origin: Option<[Length; 2]>,
    pub extent: Option<[Length; 2]>,
    pub font_size: Option<FontSize>,
    /// Its font, of its sheet's (`Sheet::fonts`), else none for a generic
    /// family: the settings'.
    pub font: Option<Option<u8>>,
}

/// How tall text's letters are: so many times what it's in, or a length
/// down the root container, its default one cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontSize {
    Times(f32),
    Is(Length),
}

impl FontSize {
    /// The last of one or two sizes (across, then down), more than none.
    fn read(value: &str) -> Option<Self> {
        let mut sizes = value.split_ascii_whitespace();
        let first = sizes.next()?;
        let last = match (sizes.next(), sizes.next()) {
            (None, _) => first,
            (Some(down), None) => down,
            _ => return None,
        };
        let times = last
            .strip_suffix('%')
            .map(|share| (share, 100.0))
            .or_else(|| last.strip_suffix("em").map(|em| (em, 1.0)));
        let size = match times {
            Some((number, per)) => Self::Times(number.parse::<f32>().ok()? / per),
            None => Self::Is(Length::read(last)?),
        };
        let number = match size {
            Self::Times(number)
            | Self::Is(Length::Share(number) | Length::Pixels(number) | Length::Cells(number)) => {
                number
            }
        };
        (number.is_finite() && number > 0.0).then_some(size)
    }

    /// `times` as big.
    fn scaled(self, times: f32) -> Self {
        match self {
            Self::Times(size) => Self::Times(size * times),
            Self::Is(length) => Self::Is(match length {
                Length::Share(share) => Length::Share(share * times),
                Length::Pixels(pixels) => Length::Pixels(pixels * times),
                Length::Cells(count) => Length::Cells(count * times),
            }),
        }
    }

    /// How many cells tall it is, on a root container `height` pixels
    /// tall, if that's known, of `rows`.
    pub fn cells(self, height: Option<f32>, rows: f32) -> Option<f32> {
        match self {
            Self::Times(size) => Some(size),
            Self::Is(length) => length.share(height, rows).map(|share| share * rows),
        }
    }
}

/// A length on the root container: a share of it, pixels of its extent,
/// or cells of its grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    Share(f32),
    Pixels(f32),
    Cells(f32),
}

impl Length {
    fn read(value: &str) -> Option<Self> {
        let (number, unit): (&str, fn(f32) -> Self) = match value.strip_suffix('%') {
            Some(share) => (share, |share| Self::Share(share / 100.0)),
            None => match value.strip_suffix("px") {
                Some(pixels) => (pixels, Self::Pixels),
                None => (value.strip_suffix('c')?, Self::Cells),
            },
        };
        let number: f32 = number.parse().ok()?;
        number.is_finite().then(|| unit(number))
    }

    /// Two lengths, across and down.
    fn pair(value: &str) -> Option<[Self; 2]> {
        let mut parts = value.split_ascii_whitespace();
        let pair = [Self::read(parts.next()?)?, Self::read(parts.next()?)?];
        parts.next().is_none().then_some(pair)
    }

    /// As a share of the root container's `size`, `cells` of which its
    /// grid has, along the axis it's on; none in pixels where its size
    /// isn't known.
    pub fn share(self, size: Option<f32>, cells: f32) -> Option<f32> {
        match self {
            Self::Share(share) => Some(share),
            Self::Pixels(pixels) => size.filter(|size| *size > 0.0).map(|size| pixels / size),
            Self::Cells(count) => Some(count / cells),
        }
    }
}

impl Style {
    /// What an element's `tts:` attributes say, the fonts they name added
    /// to `fonts`.
    pub fn read(attributes: &Attributes<'_, '_>, fonts: &mut Vec<Arc<str>>) -> Self {
        let mut style = Self::default();
        for (name, value) in attributes.iter() {
            if name.namespace == Namespace::Styling {
                style.set(name.local, value.trim(), fonts);
            }
        }
        style
    }

    /// What `tts:{property}="{value}"` says.
    fn set(&mut self, property: &str, value: &str, fonts: &mut Vec<Arc<str>>) {
        match property {
            "fontSize" => self.font_size = FontSize::read(value).or(self.font_size),
            "fontFamily" => {
                let font =
                    family(value).map(|named| named.and_then(|name| font_number(name, fonts)));
                self.font = font.or(self.font);
            }
            "color" => self.color = color(value).map(|rgba| rgba >> 8).or(self.color),
            "backgroundColor" => {
                self.background = color(value)
                    .map(|rgba| (rgba & 0xFF != 0).then_some(rgba))
                    .or(self.background);
            }
            "fontWeight" => {
                self.bold = match value {
                    "bold" => Some(true),
                    "normal" => Some(false),
                    _ => self.bold,
                };
            }
            "fontStyle" => {
                self.italic = match value {
                    "italic" | "oblique" | "reverseOblique" => Some(true),
                    "normal" => Some(false),
                    _ => self.italic,
                };
            }
            "textDecoration" => {
                for word in value.split_ascii_whitespace() {
                    match word {
                        "none" => (self.underline, self.strikeout) = (Some(false), Some(false)),
                        "underline" => self.underline = Some(true),
                        "noUnderline" => self.underline = Some(false),
                        "lineThrough" => self.strikeout = Some(true),
                        "noLineThrough" => self.strikeout = Some(false),
                        _ => {}
                    }
                }
            }
            "textAlign" => {
                self.text_align = match value {
                    "left" | "start" | "justify" => Some(Align::Left),
                    "center" => Some(Align::Center),
                    "right" | "end" => Some(Align::Right),
                    _ => self.text_align,
                };
            }
            "displayAlign" => {
                self.display_align = match value {
                    "before" | "justify" => Some(Anchor::Start),
                    "center" => Some(Anchor::Center),
                    "after" => Some(Anchor::End),
                    _ => self.display_align,
                };
            }
            "visibility" => {
                self.hidden = match value {
                    "hidden" => Some(true),
                    "visible" => Some(false),
                    _ => self.hidden,
                };
            }
            "display" => self.display_none = value == "none",
            "origin" => {
                self.origin = match value {
                    "auto" => None,
                    value => Length::pair(value).or(self.origin),
                };
            }
            "extent" => {
                self.extent = match value {
                    "auto" | "contain" | "cover" => None,
                    value => Length::pair(value).or(self.extent),
                };
            }
            _ => {}
        }
    }

    /// `self`, with what `over` says over it.
    #[must_use]
    pub fn and(mut self, over: &Self) -> Self {
        self.color = over.color.or(self.color);
        self.background = over.background.or(self.background);
        self.bold = over.bold.or(self.bold);
        self.italic = over.italic.or(self.italic);
        self.underline = over.underline.or(self.underline);
        self.strikeout = over.strikeout.or(self.strikeout);
        self.text_align = over.text_align.or(self.text_align);
        self.hidden = over.hidden.or(self.hidden);
        self.display_none |= over.display_none;
        self.display_align = over.display_align.or(self.display_align);
        self.origin = over.origin.or(self.origin);
        self.extent = over.extent.or(self.extent);
        self.font_size = match (self.font_size, over.font_size) {
            (Some(under), Some(FontSize::Times(times))) => Some(under.scaled(times)),
            (under, over) => over.or(under),
        };
        self.font = over.font.or(self.font);
        self
    }

    /// What of it what's inside it takes: its text's look, but not what's
    /// behind it, nor a region's place.
    #[must_use]
    pub fn inherited(&self) -> Self {
        Self {
            background: None,
            display_none: false,
            display_align: None,
            origin: None,
            extent: None,
            ..*self
        }
    }
}

/// The styles a head's styling sets out, by id, each with those it
/// refers to applied.
#[derive(Debug, Default)]
pub struct Sheet {
    styles: Vec<(Box<str>, Style, Box<str>)>,
    resolved: Vec<Style>,
    /// The fonts its document's styles name, each once.
    pub fonts: Vec<Arc<str>>,
}

/// How deep styles that refer to others are followed.
const MAX_CHAIN: usize = 64;

/// How far a style's been worked out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Visit {
    Not,
    Going,
    Done,
}

impl Sheet {
    /// A style element's: its id, what it says, and the styles it refers
    /// to.
    pub fn add(&mut self, attributes: &Attributes<'_, '_>) {
        let Some(id) = attributes.get(Namespace::Xml, "id") else {
            return;
        };
        let refers = attributes.get(Namespace::None, "style").unwrap_or_default();
        let style = Style::read(attributes, &mut self.fonts);
        self.styles.push((id.into(), style, refers.into()));
    }

    /// Each style's references followed, once they're all set out: those
    /// it refers to, in order, then its own; one it's referred back to
    /// from is passed over.
    pub fn resolve(&mut self) {
        let count = self.styles.len();
        self.resolved = vec![Style::default(); count];
        let mut visits = vec![Visit::Not; count];
        for at in 0..count {
            self.visit(at, &mut visits, MAX_CHAIN);
        }
    }

    fn visit(&mut self, at: usize, visits: &mut [Visit], depth: usize) {
        if visits[at] != Visit::Not {
            return;
        }
        visits[at] = Visit::Going;
        let mut style = Style::default();
        let mut from = 0;
        while let Some(depth) = depth.checked_sub(1)
            && let Some((id, rest)) = next_id(&self.styles[at].2[from..])
        {
            from = self.styles[at].2.len() - rest.len();
            let Some(other) = self.position(id) else {
                continue;
            };
            // One being worked out says nothing yet.
            self.visit(other, visits, depth);
            style = style.and(&self.resolved[other]);
        }
        self.resolved[at] = style.and(&self.styles[at].1);
        visits[at] = Visit::Done;
    }

    fn position(&self, id: &str) -> Option<usize> {
        // The last of an id, as one set out again wins.
        self.styles.iter().rposition(|(known, _, _)| &**known == id)
    }

    /// The styles `ids` refer to (an element's `style`), in order, the
    /// latter over the former.
    pub fn referred(&self, ids: &str) -> Style {
        ids.split_ascii_whitespace()
            .filter_map(|id| self.resolved.get(self.position(id)?))
            .fold(Style::default(), |style, referred| style.and(referred))
    }

    /// What an element says of its style: those it refers to, then its own
    /// attributes.
    pub fn of(&mut self, attributes: &Attributes<'_, '_>) -> Style {
        let referred = attributes
            .get(Namespace::None, "style")
            .map(|ids| self.referred(&ids))
            .unwrap_or_default();
        referred.and(&Style::read(attributes, &mut self.fonts))
    }
}

/// The first family `tts:fontFamily="value"` names, quoted or not, where
/// it's read; none for a generic one.
fn family(value: &str) -> Option<Option<&str>> {
    const GENERIC: [&str; 8] = [
        "default",
        "monospace",
        "sansSerif",
        "serif",
        "monospaceSansSerif",
        "monospaceSerif",
        "proportionalSansSerif",
        "proportionalSerif",
    ];
    let first = value.split(',').next()?.trim();
    let name = match first.as_bytes() {
        [quote @ (b'"' | b'\''), .., end] if end == quote => &first[1..first.len() - 1],
        _ if GENERIC.contains(&first) => return Some(None),
        _ => first,
    };
    (!name.is_empty()).then_some(Some(name))
}

/// The first of `ids`, and what's after it.
fn next_id(ids: &str) -> Option<(&str, &str)> {
    let ids = ids.trim_start();
    let end = ids
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(ids.len());
    (end > 0).then(|| ids.split_at(end))
}

/// A TTML colour, 0xRRGGBBAA: `#rrggbb`, `#rrggbbaa`, `rgb(r,g,b)`,
/// `rgba(r,g,b,a)` in 0 to 255, or a name.
pub fn color(value: &str) -> Option<u32> {
    if let Some(hex) = value.strip_prefix('#') {
        if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let number = u32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            6 => Some(number << 8 | 0xFF),
            8 => Some(number),
            _ => None,
        };
    }
    if let Some(args) = value
        .strip_prefix("rgba(")
        .or_else(|| value.strip_prefix("rgb("))
        .and_then(|args| args.strip_suffix(')'))
    {
        let mut channels = args.split(',').map(|channel| channel.trim().parse::<u8>());
        let mut rgba = [0xFF; 4];
        let count = if value.starts_with("rgba(") { 4 } else { 3 };
        for channel in &mut rgba[..count] {
            *channel = channels.next()?.ok()?;
        }
        return channels.next().is_none().then(|| u32::from_be_bytes(rgba));
    }
    match value {
        "transparent" => Some(0),
        name => named_color(name).map(|rgb| rgb << 8 | 0xFF),
    }
}

#[cfg(test)]
#[path = "tests/style.rs"]
mod tests;
