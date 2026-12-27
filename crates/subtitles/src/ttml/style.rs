//! The styles of TTML: the `tts:` attributes of an element and the styles that
//! it refers to.

use std::sync::Arc;

use super::xml::{Attributes, Namespace};
use crate::Align;
use crate::css;
use crate::cue::font_number;
use crate::webvtt::Anchor;

/// The style of an element.
///
/// A field is `None` if the element does not set the value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    /// Text color, as `0xRRGGBB`.
    pub color: Option<u32>,
    /// Background color, as `0xRRGGBBAA`. The inner `None` means transparent.
    pub background: Option<Option<u32>>,
    /// Whether the text is bold.
    pub bold: Option<bool>,
    /// Whether the text is italic.
    pub italic: Option<bool>,
    /// Whether the text is underlined.
    pub underline: Option<bool>,
    /// Whether the text is struck out.
    pub strikeout: Option<bool>,
    /// Horizontal alignment of the rows of a paragraph.
    pub text_align: Option<Align>,
    /// Whether the text is hidden but keeps its space (`tts:visibility`).
    pub hidden: Option<bool>,
    /// Whether the element and its contents are not shown at all
    /// (`tts:display`).
    pub display_none: bool,
    /// Vertical place of the text in its region.
    pub display_align: Option<Anchor>,
    /// Left and top of a region.
    pub origin: Option<[Length; 2]>,
    /// Width and height of a region.
    pub extent: Option<[Length; 2]>,
    /// Font size of the text.
    pub font_size: Option<FontSize>,
    /// Number of the font in [`Sheet::fonts`], counted from 1.
    ///
    /// The inner `None` means a generic font family, for which the font from
    /// the settings is used.
    pub font: Option<Option<u8>>,
}

/// A font size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontSize {
    /// A factor on the font size of the parent element, which is one cell by
    /// default.
    Times(f32),
    /// A fixed height.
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

    /// Returns the font size in cells of the document grid.
    ///
    /// `height` is the height of the root container in pixels, if it is known,
    /// and `rows` is the number of rows of the grid. Returns `None` if the
    /// size is in pixels and `height` is not known.
    pub fn cells(self, height: Option<f32>, rows: f32) -> Option<f32> {
        match self {
            Self::Times(size) => Some(size),
            Self::Is(length) => length.share(height, rows).map(|share| share * rows),
        }
    }
}

/// A length on the root container, which is the area of the whole document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    /// A fraction of the size of the container.
    Share(f32),
    /// A number of pixels.
    Pixels(f32),
    /// A number of cells of the grid.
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

    /// Returns the length as a fraction of the size of the container.
    ///
    /// `size` is the size of the container in pixels, if it is known, and
    /// `cells` is the number of cells in the same direction. Returns `None` if
    /// the length is in pixels and `size` is not known.
    pub fn share(self, size: Option<f32>, cells: f32) -> Option<f32> {
        match self {
            Self::Share(share) => Some(share),
            Self::Pixels(pixels) => size.filter(|size| *size > 0.0).map(|size| pixels / size),
            Self::Cells(count) => Some(count / cells),
        }
    }
}

impl Style {
    /// Reads the `tts:` attributes of an element.
    ///
    /// The names of new fonts are added to `fonts`.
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

    /// Returns this style with the values of `over` on top of it.
    ///
    /// If the font size of `over` is a factor, it multiplies the font size of
    /// this style.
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

    /// Returns the part of the style that child elements inherit.
    ///
    /// The background and the position of a region are not inherited.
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

/// The named styles in the head of a document.
///
/// Add all styles with [`Sheet::add`], and then call [`Sheet::resolve`] once.
#[derive(Debug, Default)]
pub struct Sheet {
    styles: Vec<(Box<str>, Style, Box<str>)>,
    resolved: Vec<Style>,
    /// Names of the fonts in the document, without repeats.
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
    /// Adds a `style` element. An element without an `xml:id` is ignored.
    pub fn add(&mut self, attributes: &Attributes<'_, '_>) {
        let Some(id) = attributes.get(Namespace::Xml, "id") else {
            return;
        };
        let refers = attributes.get(Namespace::None, "style").unwrap_or_default();
        let style = Style::read(attributes, &mut self.fonts);
        self.styles.push((id.into(), style, refers.into()));
    }

    /// Applies the references between the styles.
    ///
    /// The styles that a style refers to apply first, in order, and then its
    /// own values. References that form a loop are ignored.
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

    /// Returns the combination of the styles whose IDs are in `ids`, separated
    /// by spaces.
    ///
    /// A later style replaces the values of an earlier one.
    pub fn referred(&self, ids: &str) -> Style {
        ids.split_ascii_whitespace()
            .filter_map(|id| self.resolved.get(self.position(id)?))
            .fold(Style::default(), |style, referred| style.and(referred))
    }

    /// Returns the style of an element.
    ///
    /// It starts with the styles that the element refers to, and then its own
    /// attributes apply.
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
    css::family(value, &GENERIC)
}

/// The first of `ids`, and what's after it.
fn next_id(ids: &str) -> Option<(&str, &str)> {
    let ids = ids.trim_start();
    let end = ids
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(ids.len());
    (end > 0).then(|| ids.split_at(end))
}

/// Reads a TTML color and returns it as `0xRRGGBBAA`.
///
/// The forms are `#rrggbb`, `#rrggbbaa`, `rgb(r,g,b)`, `rgba(r,g,b,a)` and a
/// name. The components are in the range 0 to 255. Returns `None` if the value
/// is not a color.
pub fn color(value: &str) -> Option<u32> {
    if let Some(digits) = value.strip_prefix('#') {
        let (rgb, alpha) = css::hex(digits).filter(|_| matches!(digits.len(), 6 | 8))?;
        return Some(rgb << 8 | u32::from(alpha));
    }
    let function = css::arguments(value, "rgba")
        .map(|args| (args, 4))
        .or_else(|| Some((css::arguments(value, "rgb")?, 3)));
    if let Some((args, count)) = function {
        let mut channels = args.split(',').map(|channel| channel.trim().parse::<u8>());
        let mut rgba = [0xFF; 4];
        for channel in &mut rgba[..count] {
            *channel = channels.next()?.ok()?;
        }
        return channels.next().is_none().then(|| u32::from_be_bytes(rgba));
    }
    match value {
        "transparent" => Some(0),
        name => css::named(name).map(|rgb| rgb << 8 | 0xFF),
    }
}

#[cfg(test)]
#[path = "tests/style.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/style_properties.rs"]
mod properties;
