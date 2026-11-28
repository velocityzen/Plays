//! A WebVTT cue's text, read as the spec's cue text parsing rules read it,
//! not as FFmpeg decodes it: FFmpeg keeps `<b>`, `<i>` and `<u>` and drops
//! every other tag with its classes, so the default colour classes don't
//! show, and runs a ruby's text on from its base.

use std::sync::Arc;

use super::Sheet;
use crate::cue::{Align, Placement, Span, Text, TextBuilder};
use crate::srt::char_of;

/// How deep elements nest, kept: as SubRip's fonts.
const DEPTH: usize = 16;

/// The colours of the spec's default classes, 0xRRGGBB, in the order its
/// style sheet has them, so a later one wins; `bg_` before one sets what's
/// behind the text.
const COLORS: [(&str, u32); 8] = [
    ("white", 0xFF_FF_FF),
    ("lime", 0x00_FF_00),
    ("cyan", 0x00_FF_FF),
    ("red", 0xFF_00_00),
    ("yellow", 0xFF_FF_00),
    ("magenta", 0xFF_00_FF),
    ("blue", 0x00_00_FF),
    ("black", 0x00_00_00),
];

/// What ends a start tag's name or class, and starts its annotation.
const SPACES: [char; 5] = [' ', '\t', '\n', '\x0C', '\r'];

/// The text of a cue identified as `id`: `<b>`, `<i>` and `<u>`, the
/// default colour classes on any element (under file styles), then what
/// the rules of its file's `sheet` say of it and its elements, a ruby's
/// text in parentheses after its base, `<v>` and `<lang>` by their words
/// alone, timestamps passed over, character references read; spaces run
/// together as CSS's `pre-line` has them, and line breaks at its ends
/// dropped; sized as its first letter is. None if it's nothing but spaces.
pub fn parse(source: &str, sheet: &Sheet, id: Option<&str>) -> Option<Text> {
    let source = source.trim_matches(SPACES);
    let mut text = Kept {
        text: TextBuilder::with_capacity(source.len()),
        spaced: false,
        fonts: &sheet.fonts,
        font: (None, 0),
        size: None,
    };
    let mut open = Open::default();
    sheet.cue(id, &mut open.cue);
    let mut at = 0;
    while let Some(c) = source[at..].chars().next() {
        at += c.len_utf8();
        let style = open.style();
        match c {
            '<' => at = tag(source, at, (&mut open, sheet), &mut text),
            '&' => {
                let (c, next) = reference(source, at);
                text.put(c, style);
                at = next;
            }
            '\r' => {
                at += usize::from(source[at..].starts_with('\n'));
                text.put('\n', style);
            }
            '\0' => {}
            c => text.put(c, style),
        }
    }
    while open.close(&mut text) {}
    let size = text.size;
    let mut text = text.text.finish((Placement::Bottom, Align::Center), None)?;
    if let Some(size) = size.filter(|size| size.is_finite() && *size > 0.0) {
        text.size = size;
    }
    Some(text)
}

/// The text so far.
struct Kept<'a> {
    text: TextBuilder,
    /// Whether the last kept is a space, which more run into.
    spaced: bool,
    /// Its sheet's fonts, the last of them kept, and its number in the
    /// text.
    fonts: &'a [Arc<str>],
    font: (Option<u8>, u8),
    /// Its first letter's size.
    size: Option<f32>,
}

impl Kept<'_> {
    /// `c`, styled as `style` says; a tab as a space.
    fn put(&mut self, c: char, style: Style) {
        let c = if c == '\t' { ' ' } else { c };
        if c == ' ' && self.spaced {
            return;
        }
        self.spaced = c == ' ';
        if !c.is_whitespace() {
            self.size.get_or_insert(style.size.unwrap_or(1.0));
        }
        if style.font != self.font.0 {
            let named = style.font.and_then(|at| self.fonts.get(usize::from(at)));
            self.font = (style.font, named.map_or(0, |name| self.text.font(name)));
        }
        self.text.push(c, style.of_char(self.font.1));
    }
}

/// The tag whose `<` comes just before `at` in `source`, up to its `>` or
/// the end: an element opened, styled as `sheet` says, or closed, as the
/// spec's rules have it, and a timestamp or an unknown tag passed over.
/// Where what follows starts.
fn tag(source: &str, at: usize, (open, sheet): (&mut Open, &Sheet), text: &mut Kept) -> usize {
    let rest = &source[at..];
    let (inside, next) = match rest.find('>') {
        Some(end) => (&rest[..end], at + end + 1),
        None => (rest, source.len()),
    };
    if let Some(name) = inside.strip_prefix('/') {
        open.end(name, text);
        return next;
    }
    let end = inside
        .find(|c: char| c == '.' || SPACES.contains(&c))
        .unwrap_or(inside.len());
    let (name, rest) = inside.split_at(end);
    let Some(element) = Element::named(name) else {
        return next;
    };
    if element == Element::RubyText && open.current() != Some(Element::Ruby) {
        return next;
    }
    let (classes, annotation) = match rest.strip_prefix('.') {
        Some(rest) => rest.split_once(SPACES).unwrap_or((rest, "")),
        None => ("", rest),
    };
    let mut style = open.style().with_classes(classes);
    match element {
        Element::Italic => style.italic = true,
        Element::Bold => style.bold = true,
        Element::Underline => style.underline = true,
        _ => {}
    }
    sheet.element(
        element,
        (classes, annotation.trim_matches(SPACES)),
        &mut style,
    );
    if open.push(element, style) && element == Element::RubyText {
        text.put('(', style);
    }
    next
}

/// The character reference after the `&` just before `at` in `source`,
/// read, else the `&` itself; and where what follows starts.
fn reference(source: &str, at: usize) -> (char, usize) {
    let rest = &source[at..];
    rest.bytes()
        // A name ten bytes long at most.
        .take(11)
        .position(|byte| byte == b';')
        .and_then(|end| {
            let c = match &rest[..end] {
                "lrm" => '\u{200E}',
                "rlm" => '\u{200F}',
                name => char_of(name)?,
            };
            Some((c, at + end + 1))
        })
        .unwrap_or(('&', at))
}

/// The spec's elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Element {
    Class,
    Italic,
    Bold,
    Underline,
    Ruby,
    RubyText,
    Voice,
    Language,
}

impl Element {
    const NAMES: [(&'static str, Self); 8] = [
        ("c", Self::Class),
        ("i", Self::Italic),
        ("b", Self::Bold),
        ("u", Self::Underline),
        ("ruby", Self::Ruby),
        ("rt", Self::RubyText),
        ("v", Self::Voice),
        ("lang", Self::Language),
    ];

    pub(super) fn named(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find_map(|&(known, element)| (known == name).then_some(element))
    }

    fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find_map(|&(name, element)| (element == self).then_some(name))
            .unwrap_or_default()
    }
}

/// How a part of a cue looks, as the elements it's in say: its colour
/// 0xRRGGBB, what's behind it 0xRRGGBBAA, its size as a share of the
/// cue's own and its font of the file's sheet's (none for the settings').
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Style {
    pub italic: bool,
    pub bold: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub color: Option<u32>,
    pub background: Option<u32>,
    pub size: Option<f32>,
    pub font: Option<u8>,
}

impl Style {
    /// With the default classes among `classes` (each after a `.`), the
    /// latest of their colours and of their backgrounds in the spec's
    /// style sheet.
    fn with_classes(mut self, classes: &str) -> Self {
        let (mut color, mut background) = (None, None);
        for class in classes.split('.') {
            let (name, latest) = match class.strip_prefix("bg_") {
                Some(name) => (name, &mut background),
                None => (class, &mut color),
            };
            if let Some(at) = COLORS.iter().position(|(known, _)| *known == name) {
                *latest = (*latest).max(Some(at));
            }
        }
        if let Some(at) = color {
            self.color = Some(COLORS[at].1);
        }
        if let Some(at) = background {
            self.background = Some(COLORS[at].1 << 8 | 0xFF);
        }
        self
    }

    /// How a character looks in it, in the text's font `font`.
    fn of_char(self, font: u8) -> Span {
        Span {
            italic: self.italic,
            bold: self.bold,
            underline: self.underline,
            strikeout: self.strikeout,
            color: self.color,
            background: self.background,
            font,
            ..Span::default()
        }
    }
}

/// The elements open, innermost last, each with how what's in it looks,
/// in a cue that looks as `cue` says.
#[derive(Default)]
struct Open {
    elements: [(Option<Element>, Style); DEPTH],
    len: usize,
    cue: Style,
}

impl Open {
    fn current(&self) -> Option<Element> {
        self.len.checked_sub(1).and_then(|at| self.elements[at].0)
    }

    /// How what's inside the innermost looks.
    fn style(&self) -> Style {
        self.len
            .checked_sub(1)
            .map_or(self.cue, |at| self.elements[at].1)
    }

    /// `element` opened, if there's room; whether it is.
    fn push(&mut self, element: Element, style: Style) -> bool {
        let Some(room) = self.elements.get_mut(self.len) else {
            return false;
        };
        *room = (Some(element), style);
        self.len += 1;
        true
    }

    /// An end tag named `name`: the innermost closed if it's of that
    /// name, or a ruby's text and its ruby by the ruby's.
    fn end(&mut self, name: &str, text: &mut Kept) {
        match self.current() {
            Some(element) if element.name() == name => {
                self.close(text);
            }
            Some(Element::RubyText) if name == Element::Ruby.name() => {
                self.close(text);
                self.close(text);
            }
            _ => {}
        }
    }

    /// The innermost closed, a ruby's text with its parenthesis; whether
    /// one was open.
    fn close(&mut self, text: &mut Kept) -> bool {
        let Some(at) = self.len.checked_sub(1) else {
            return false;
        };
        self.len = at;
        if let (Some(Element::RubyText), style) = self.elements[at] {
            text.put(')', style);
        }
        true
    }
}

#[cfg(test)]
#[path = "tests/text.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/text_properties.rs"]
mod properties;
