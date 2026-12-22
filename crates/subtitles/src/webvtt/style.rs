//! A WebVTT file's STYLE blocks: the CSS rules of `::cue` and `::cue()`,
//! where what's before it matches a cue's originating element, that say
//! how its cues' text looks: colour, background, weight, slant, lines,
//! size and font. FFmpeg drops these blocks, so they're read from the
//! file (see `Header`).

use std::sync::Arc;

use super::text::{Element, Style};
use crate::css;
use crate::cue::font_number;

/// The rules of a file's STYLE blocks, in the order they apply: by
/// specificity, then as they're written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    rules: Vec<Rule>,
    /// The fonts its rules name, each once.
    pub(super) fonts: Vec<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Rule {
    target: Target,
    declared: Declared,
    /// Its selector's ids, its classes, attributes and pseudo-classes,
    /// and its element names, as CSS counts them.
    specificity: Specificity,
}

/// A selector's ids, its classes, attributes and pseudo-classes, and its
/// element names, as CSS counts them.
type Specificity = (usize, usize, usize);

/// What a rule's selector matches, as far as it's read.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// A cue, as `::cue` is, or one of an identifier, `::cue(#id)`.
    Cue(Option<Box<str>>),
    /// A cue's elements, of a name if it says one, with each of its
    /// classes and attributes.
    Elements {
        element: Option<Element>,
        classes: Box<[Box<str>]>,
        attributes: Box<[Matched]>,
    },
}

/// An attribute an element has, and the value it has, if one's given.
type Matched = (Attribute, Option<Box<str>>);

/// The attributes a cue's elements have: a voice's name, a language's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attribute {
    Voice,
    Lang,
}

/// What a rule sets, where it sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Declared {
    size: Option<Size>,
    /// Its sheet's font it names, if any, else none for a generic family:
    /// the settings' font.
    font: Option<Option<u8>>,
    color: Option<u32>,
    /// None for transparent.
    background: Option<Option<u32>>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strikeout: Option<bool>,
}

impl Sheet {
    /// The rules of the STYLE blocks whose lines are `css`.
    pub(super) fn parse(css: &str) -> Self {
        let css = uncommented(css);
        let mut rules = Vec::new();
        let mut fonts = Vec::new();
        let mut rest = css.as_str();
        while let Some(open) = rest.find('{') {
            // Past an at-rule's statement; an at-rule's block is no rule's.
            let prelude = rest[..open]
                .rsplit_once(';')
                .map_or(&rest[..open], |(_, prelude)| prelude)
                .trim();
            let (block, after) = block(&rest[open + 1..]);
            rest = after;
            let declared = Declared::parse(block, &mut fonts);
            rules.extend(
                selectors(prelude)
                    .filter_map(|selector| Target::parse(selector.trim()))
                    .map(|(target, specificity)| Rule {
                        target,
                        declared,
                        specificity,
                    }),
            );
        }
        rules.sort_by_key(|rule| rule.specificity);
        Self { rules, fonts }
    }

    /// How a cue identified as `id` looks as its rules say.
    pub(super) fn cue(&self, id: Option<&str>, style: &mut Style) {
        for rule in &self.rules {
            if let Target::Cue(of) = &rule.target
                && of.as_deref().is_none_or(|of| Some(of) == id)
            {
                rule.declared.apply(style);
            }
        }
    }

    /// How an `element` of `classes` (each after a `.`) and `annotation`
    /// looks as its rules say.
    pub(super) fn element(
        &self,
        element: Element,
        (classes, annotation): (&str, &str),
        style: &mut Style,
    ) {
        for rule in &self.rules {
            if rule.target.matches(element, classes, annotation) {
                rule.declared.apply(style);
            }
        }
    }
}

impl Target {
    /// A selector's target, if it's `::cue` or one compound selector in
    /// `::cue()`, of an originating element it matches (`originating`),
    /// and its specificity; none for another, or one that can't match as
    /// it's read: of a time (`:past`, `:future`), or of elements beside
    /// or in others.
    fn parse(selector: &str) -> Option<(Self, Specificity)> {
        let (origin, selector) = selector.split_at(selector.find("::cue")?);
        let (true, origin) = originating(origin, 0)? else {
            return None;
        };
        let target = Self::parse_cue(selector)?;
        let specificity = add(origin, target.specificity());
        Some((target, specificity))
    }

    /// The target of a selector of `::cue` or `::cue()`.
    fn parse_cue(selector: &str) -> Option<Self> {
        if selector == "::cue" {
            return Some(Self::Cue(None));
        }
        let inner = selector.strip_prefix("::cue(")?.strip_suffix(')')?.trim();
        let end = inner.find(['.', '#', '[', ':']).unwrap_or(inner.len());
        let (name, mut rest) = inner.split_at(end);
        let element = match name {
            "" | "*" => None,
            name => Some(Element::named(name)?),
        };
        let (mut id, mut classes, mut attributes) = (None, Vec::new(), Vec::new());
        while let Some(kind) = rest.chars().next() {
            rest = &rest[kind.len_utf8()..];
            match kind {
                '.' | '#' => {
                    let (name, after) = ident(rest)?;
                    rest = after;
                    if kind == '.' {
                        classes.push(name);
                    } else {
                        id = Some(name);
                    }
                }
                '[' => {
                    let (attribute, after) = attribute(rest)?;
                    attributes.push(attribute);
                    rest = after;
                }
                _ => return None,
            }
        }
        match id {
            Some(id) if element.is_none() && classes.is_empty() && attributes.is_empty() => {
                Some(Self::Cue(Some(id)))
            }
            Some(_) => None,
            None => Some(Self::Elements {
                element,
                classes: classes.into(),
                attributes: attributes.into(),
            }),
        }
    }

    /// Its ids, its classes and attributes, and its element names, as
    /// CSS counts them.
    fn specificity(&self) -> Specificity {
        match self {
            Self::Cue(id) => (usize::from(id.is_some()), 0, 0),
            Self::Elements {
                element,
                classes,
                attributes,
            } => (
                0,
                classes.len() + attributes.len(),
                usize::from(element.is_some()),
            ),
        }
    }

    fn matches(&self, of: Element, of_classes: &str, annotation: &str) -> bool {
        let Self::Elements {
            element,
            classes,
            attributes,
        } = self
        else {
            return false;
        };
        let has = |attribute| match (attribute, of) {
            (Attribute::Voice, Element::Voice) | (Attribute::Lang, Element::Language) => {
                Some(annotation)
            }
            _ => None,
        };
        element.is_none_or(|element| element == of)
            && classes
                .iter()
                .all(|class| of_classes.split('.').any(|of| of == &**class))
            && attributes.iter().all(|(attribute, value)| {
                has(*attribute)
                    .is_some_and(|given| value.as_deref().is_none_or(|value| value == given))
            })
    }
}

/// How many `:not()`s in each other are read. Each takes the stack a call
/// takes, and a file can have any number.
const NESTED: usize = 16;

/// Whether a compound selector, `selector`, matches a cue's originating
/// element, which the spec has be one of no name, namespace, attributes,
/// classes or IDs, with neither a parent nor siblings: `*`, `*|*`, `|*`
/// or none, and `:not()` of selectors that don't, do; and its
/// specificity. None if it can't be read, or is in more than `NESTED`
/// `:not()`s in each other: `depth` is how many it's in.
fn originating(selector: &str, depth: usize) -> Option<(bool, Specificity)> {
    if depth > NESTED {
        return None;
    }
    let (mut matches, mut specificity) = (true, (0, 0, 0));
    let mut rest = selector;
    // Its namespace, `ns|`, `*|` or `|`: the element's in none.
    if let Some(bar) = rest.find('|')
        && !rest[..bar].contains(['.', '#', '[', ':', '(', ' '])
    {
        match &rest[..bar] {
            "" | "*" => {}
            prefix => {
                let (_, "") = ident(prefix)? else {
                    return None;
                };
                matches = false;
            }
        }
        rest = &rest[bar + 1..];
        if !rest.starts_with('*') && ident(rest).is_none() {
            return None;
        }
    }
    // Its name, `*` or one: the element has none.
    if let Some(after) = rest.strip_prefix('*') {
        rest = after;
    } else if let Some((_, after)) = ident(rest) {
        rest = after;
        matches = false;
        specificity.2 += 1;
    }
    while let Some(kind) = rest.chars().next() {
        rest = &rest[kind.len_utf8()..];
        match kind {
            '.' | '#' => {
                rest = ident(rest)?.1;
                matches = false;
                if kind == '#' {
                    specificity.0 += 1;
                } else {
                    specificity.1 += 1;
                }
            }
            '[' => {
                rest = &rest[quoted_end(rest, ']')? + 1..];
                matches = false;
                specificity.1 += 1;
            }
            ':' => {
                let (name, after) = ident(rest)?;
                rest = after;
                let argument = match rest.strip_prefix('(') {
                    Some(after) => {
                        let end = closing(after)?;
                        rest = &after[end + 1..];
                        Some(&after[..end])
                    }
                    None => None,
                };
                match (&*name, argument) {
                    ("not", Some(argument)) => {
                        // As the most specific selector it has counts.
                        let (mut any, mut most) = (false, (0, 0, 0));
                        for selector in argument.split(',') {
                            let (one, of) = originating(selector.trim(), depth + 1)?;
                            any |= one;
                            most = most.max(of);
                        }
                        matches &= !any;
                        specificity = add(specificity, most);
                    }
                    // Another pseudo-class, which the element isn't of.
                    _ => {
                        matches = false;
                        specificity.1 += 1;
                    }
                }
            }
            // A combinator: the element has neither a parent nor siblings.
            _ => return Some((false, specificity)),
        }
    }
    Some((matches, specificity))
}

/// `a` and `b`'s counts together.
fn add(a: Specificity, b: Specificity) -> Specificity {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

/// A CSS identifier at the start of `rest`, its escapes read, and what
/// follows it.
fn ident(rest: &str) -> Option<(Box<str>, &str)> {
    let mut name = String::new();
    let mut chars = rest.char_indices().peekable();
    while let Some(&(at, c)) = chars.peek() {
        match c {
            '\\' => {
                chars.next();
                let digits: String = std::iter::from_fn(|| {
                    chars
                        .next_if(|(_, c)| c.is_ascii_hexdigit())
                        .map(|(_, c)| c)
                })
                .take(6)
                .collect();
                if digits.is_empty() {
                    name.push(chars.next()?.1);
                } else {
                    name.push(char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?);
                    chars.next_if(|(_, c)| c.is_ascii_whitespace());
                }
            }
            c if c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii() => {
                name.push(c);
                chars.next();
            }
            _ => return (!name.is_empty()).then(|| (name.into(), &rest[at..])),
        }
    }
    (!name.is_empty()).then(|| (name.into(), ""))
}

/// An attribute selector after its `[`: `voice` or `lang`, and the value
/// `=` gives, if it does; and what follows its `]`.
fn attribute(rest: &str) -> Option<(Matched, &str)> {
    let end = quoted_end(rest, ']')?;
    let inside = rest[..end].trim();
    let (name, value) = match inside.split_once('=') {
        Some((name, value)) => {
            let value = value.trim();
            let value = ["\"", "'"]
                .iter()
                .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote))
                .unwrap_or(value);
            (name.trim(), Some(value.into()))
        }
        None => (inside, None),
    };
    let attribute = match name {
        "voice" => Attribute::Voice,
        "lang" => Attribute::Lang,
        _ => return None,
    };
    Some(((attribute, value), &rest[end + 1..]))
}

/// The selectors of a rule's `prelude`, apart at its commas, but those in
/// parentheses, brackets or quotes.
fn selectors(prelude: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(prelude);
    std::iter::from_fn(move || {
        let selector = rest?;
        let mut depth = 0_usize;
        let mut at = 0;
        while let Some(c) = selector[at..].chars().next() {
            match c {
                '"' | '\'' => match selector[at + 1..].find(c) {
                    Some(end) => at += end + 1,
                    None => break,
                },
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    rest = Some(&selector[at + 1..]);
                    return Some(&selector[..at]);
                }
                _ => {}
            }
            at += c.len_utf8();
        }
        rest = None;
        Some(selector)
    })
}

/// Where the `)` closing a `(` before `rest` is, outside quotes and the
/// parentheses inside.
fn closing(rest: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut at = 0;
    while let Some(c) = rest[at..].chars().next() {
        match c {
            '"' | '\'' => at += rest[at + 1..].find(c)? + 1,
            '(' => depth += 1,
            ')' if depth == 0 => return Some(at),
            ')' => depth -= 1,
            _ => {}
        }
        at += c.len_utf8();
    }
    None
}

/// Where `close` is in `rest`, outside quotes.
fn quoted_end(rest: &str, close: char) -> Option<usize> {
    let mut quote = None;
    rest.char_indices().find_map(|(at, c)| {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == close => return Some(at),
            None => {}
        }
        None
    })
}

/// A block's contents up to its `}`, its own blocks inside, and what
/// follows it.
fn block(rest: &str) -> (&str, &str) {
    let mut depth = 0_usize;
    for (at, c) in rest.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return (&rest[..at], &rest[at + 1..]),
            '}' => depth -= 1,
            _ => {}
        }
    }
    (rest, "")
}

/// `css` without its comments.
fn uncommented(css: &str) -> String {
    let mut kept = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        kept.push_str(&rest[..start]);
        rest = rest[start + 2..]
            .find("*/")
            .map_or("", |end| &rest[start + 2 + end + 2..]);
    }
    kept.push_str(rest);
    kept
}

/// A font size: so many times what it's in, or the cue's own.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Size {
    Times(f32),
    Is(f32),
}

impl Declared {
    /// A block's declarations, as far as they're read; the last of each.
    /// The fonts it names are added to `fonts`, as many as can be told
    /// apart.
    fn parse(block: &str, fonts: &mut Vec<Arc<str>>) -> Self {
        let mut declared = Self::default();
        for declaration in block.split(';') {
            let Some((name, value)) = declaration.split_once(':') else {
                continue;
            };
            let value = value.trim();
            let value = value
                .len()
                .checked_sub("!important".len())
                .and_then(|at| value.split_at_checked(at))
                .filter(|(_, end)| end.eq_ignore_ascii_case("!important"))
                .map_or(value, |(value, _)| value.trim_end());
            match name.trim().to_ascii_lowercase().as_str() {
                "color" => {
                    if let Some((rgb, _)) = color(value) {
                        declared.color = Some(rgb);
                    }
                }
                "background-color" => {
                    if let Some(color) = color(value) {
                        declared.background = Some(opaque(color));
                    }
                }
                "background" => {
                    let found = words(value).find_map(color);
                    declared.background = Some(found.and_then(opaque));
                }
                "font-size" => declared.size = size(value).or(declared.size),
                "font-family" => {
                    let font =
                        family(value).map(|named| named.and_then(|name| font_number(name, fonts)));
                    declared.font = font.or(declared.font);
                }
                "font-weight" => declared.bold = bold(value).or(declared.bold),
                "font-style" => declared.italic = italic(value).or(declared.italic),
                "text-decoration" | "text-decoration-line" => {
                    declared.underline = Some(words(value).any(|word| word == "underline"));
                    declared.strikeout = Some(words(value).any(|word| word == "line-through"));
                }
                _ => {}
            }
        }
        declared
    }

    fn apply(&self, style: &mut Style) {
        match self.size {
            Some(Size::Times(times)) => style.size = Some(style.size.unwrap_or(1.0) * times),
            Some(Size::Is(size)) => style.size = Some(size),
            None => {}
        }
        style.font = self.font.unwrap_or(style.font);
        if let Some(color) = self.color {
            style.color = Some(color);
        }
        if let Some(background) = self.background {
            style.background = background;
        }
        style.bold = self.bold.unwrap_or(style.bold);
        style.italic = self.italic.unwrap_or(style.italic);
        style.underline = self.underline.unwrap_or(style.underline);
        style.strikeout = self.strikeout.unwrap_or(style.strikeout);
    }
}

/// A colour and its alpha as 0xRRGGBBAA; none where it's transparent.
fn opaque((rgb, alpha): (u32, u8)) -> Option<u32> {
    (alpha > 0).then_some(rgb << 8 | u32::from(alpha))
}

/// `value`'s words: between spaces, but not inside parentheses.
fn words(value: &str) -> impl Iterator<Item = &str> {
    let mut rest = value.trim();
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut depth = 0_usize;
        let end = rest
            .char_indices()
            .find(|&(_, c)| {
                match c {
                    '(' => depth += 1,
                    ')' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                depth == 0 && c.is_ascii_whitespace()
            })
            .map_or(rest.len(), |(at, _)| at);
        let word = &rest[..end];
        rest = rest[end..].trim_start();
        Some(word)
    })
}

/// A `font-size` unit, and the size a number of them is.
type Unit = (&'static str, fn(f32) -> Size);

/// `font-size: value`, where it's read: a share of what it's in, else
/// of the cue's own size, which is 5vh and `medium`.
fn size(value: &str) -> Option<Size> {
    const KEYWORDS: [(&str, f32); 8] = [
        ("xx-small", 3.0 / 5.0),
        ("x-small", 3.0 / 4.0),
        ("small", 8.0 / 9.0),
        ("medium", 1.0),
        ("large", 6.0 / 5.0),
        ("x-large", 3.0 / 2.0),
        ("xx-large", 2.0),
        ("xxx-large", 3.0),
    ];
    match value {
        "larger" => return Some(Size::Times(1.2)),
        "smaller" => return Some(Size::Times(1.0 / 1.2)),
        _ => {}
    }
    if let Some((_, size)) = KEYWORDS.iter().find(|(name, _)| *name == value) {
        return Some(Size::Is(*size));
    }
    // As CSS reads a number: its exponent too, `1e3em` a thousand ems.
    let units: [Unit; 4] = [
        ("%", |share| Size::Times(share / 100.0)),
        ("rem", Size::Is),
        ("em", Size::Times),
        ("vh", |height| Size::Is(height / 5.0)),
    ];
    let (number, unit) = units
        .iter()
        .find_map(|(unit, size)| Some((value.strip_suffix(unit)?, size)))?;
    let number = number
        .parse::<f32>()
        .ok()
        .filter(|number| number.is_finite() && *number > 0.0)?;
    Some(unit(number))
}

/// The first family `font-family: value` names, where it's read; none
/// for a generic one.
fn family(value: &str) -> Option<Option<&str>> {
    const GENERIC: [&str; 6] = [
        "serif",
        "sans-serif",
        "monospace",
        "cursive",
        "fantasy",
        "system-ui",
    ];
    css::family(value, &GENERIC)
}

/// Whether `font-weight: value` is bold, where it's read.
fn bold(value: &str) -> Option<bool> {
    match value {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        number => number.parse::<f32>().ok().map(|weight| weight >= 600.0),
    }
}

/// Whether `font-style: value` is italic, where it's read.
fn italic(value: &str) -> Option<bool> {
    match value {
        "italic" => Some(true),
        "normal" => Some(false),
        oblique if oblique.starts_with("oblique") => Some(true),
        _ => None,
    }
}

/// A CSS colour, 0xRRGGBB, and its alpha.
fn color(value: &str) -> Option<(u32, u8)> {
    if let Some(digits) = value.strip_prefix('#') {
        return css::hex(digits);
    }
    let function = css::arguments(value, "rgba").or_else(|| css::arguments(value, "rgb"));
    if let Some(args) = function {
        let mut parts = args
            .split([',', '/', ' ', '\t'])
            .map(str::trim)
            .filter(|part| !part.is_empty());
        let mut channel = || {
            let part = parts.next()?;
            let (number, scale) = match part.strip_suffix('%') {
                Some(share) => (share, 2.55),
                None => (part, 1.0),
            };
            Some(
                (number.parse::<f32>().ok()? * scale)
                    .round()
                    .clamp(0.0, 255.0) as u32,
            )
        };
        let rgb = channel()? << 16 | channel()? << 8 | channel()?;
        let alpha = match parts.next() {
            None => 0xFF,
            Some(part) => {
                let (number, scale) = match part.strip_suffix('%') {
                    Some(share) => (share, 2.55),
                    None => (part, 255.0),
                };
                (number.parse::<f32>().ok()? * scale)
                    .round()
                    .clamp(0.0, 255.0) as u8
            }
        };
        return Some((rgb, alpha));
    }
    if value.eq_ignore_ascii_case("transparent") {
        return Some((0, 0));
    }
    if value.eq_ignore_ascii_case("rebeccapurple") {
        return Some((0x66_33_99, 0xFF));
    }
    css::named(value)
        .or_else(|| {
            // Grey as gray, and gray as grey, as CSS knows both.
            let mut swapped = [0_u8; 24];
            let swapped = swapped.get_mut(..value.len())?;
            swapped.copy_from_slice(value.as_bytes());
            swapped.make_ascii_lowercase();
            let at = swapped
                .windows(4)
                .position(|word| word == b"grey" || word == b"gray")?;
            swapped[at + 2] ^= b'a' ^ b'e';
            css::named(std::str::from_utf8(swapped).ok()?)
        })
        .map(|rgb| (rgb, 0xFF))
}

#[cfg(test)]
#[path = "tests/style.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/style_properties.rs"]
mod properties;
