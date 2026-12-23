//! XML as TTML is written: its tags, their attributes and the text
//! between, read in order, with the names of each resolved to the
//! namespace their prefix is bound to. Comments, processing instructions
//! and a document type pass by; character data and references are read.

use std::borrow::Cow;

/// The namespaces of TTML's elements, styles and parameters, as TTML 1
/// and 2 and the drafts before them (DFXP's `ttaf1`) name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Namespace {
    /// Its elements' (`tt`, `p`, `span`).
    Ttml,
    /// Its styles' (`tts:color`).
    Styling,
    /// Its parameters' (`ttp:frameRate`).
    Parameter,
    /// `xml:`'s (`xml:id`, `xml:lang`, `xml:space`).
    Xml,
    /// None: an attribute without a prefix.
    None,
    /// Another's: metadata, an extension, a profile's own.
    Other,
}

impl Namespace {
    /// The namespace named `uri`.
    fn of(uri: &str) -> Self {
        let (base, fragment) = uri.split_once('#').unwrap_or((uri, ""));
        let ttml = base == "http://www.w3.org/ns/ttml" || base.ends_with("/ttaf1");
        match fragment {
            "" if ttml => Self::Ttml,
            "styling" | "style" if ttml => Self::Styling,
            "parameter" if ttml => Self::Parameter,
            _ => Self::Other,
        }
    }

    /// The namespace a prefix no declaration binds is taken to be, as a
    /// file written without them has it.
    fn unbound(prefix: &str) -> Self {
        match prefix {
            "" => Self::Ttml,
            "tts" => Self::Styling,
            "ttp" => Self::Parameter,
            _ => Self::Other,
        }
    }
}

/// What's read next.
#[derive(Debug, PartialEq)]
pub enum Token<'r, 'a> {
    /// A tag opening an element, with its attributes; `empty` if it ends
    /// it too (`<br/>`).
    Start {
        name: Name<'a>,
        attributes: Attributes<'r, 'a>,
        empty: bool,
    },
    /// A tag ending one.
    End(Name<'a>),
    /// Text, its references read.
    Text(Cow<'a, str>),
}

/// An element's or attribute's name: its namespace and local part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name<'a> {
    pub namespace: Namespace,
    pub local: &'a str,
}

impl Name<'_> {
    /// Whether it's TTML's element `local`.
    pub fn is(&self, local: &str) -> bool {
        self.namespace == Namespace::Ttml && self.local == local
    }
}

/// A start tag's attributes, read as they're asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attributes<'r, 'a> {
    source: &'a str,
    /// The prefixes bound where the tag is, its own declarations last.
    bound: &'r [Bound<'a>],
}

impl<'a> Attributes<'_, 'a> {
    /// Each attribute's name and value, but the namespace declarations.
    pub fn iter(&self) -> impl Iterator<Item = (Name<'a>, Cow<'a, str>)> + '_ {
        pairs(self.source)
            .filter(|(name, _)| !is_declaration(name))
            .map(|(name, value)| {
                let (prefix, local) = name.split_once(':').unwrap_or(("", name));
                let namespace = if prefix.is_empty() {
                    Namespace::None
                } else {
                    resolve(self.bound, prefix)
                };
                (Name { namespace, local }, unescape(value))
            })
    }

    /// The value of the attribute in `namespace` named `local`.
    pub fn get(&self, namespace: Namespace, local: &str) -> Option<Cow<'a, str>> {
        self.iter()
            .find(|(name, _)| name.namespace == namespace && name.local == local)
            .map(|(_, value)| value)
    }
}

/// A prefix bound to a namespace, and how deep in elements it was.
type Bound<'a> = (&'a str, Namespace, usize);

/// Whether an attribute named `name` declares a namespace.
fn is_declaration(name: &str) -> bool {
    name == "xmlns" || name.starts_with("xmlns:")
}

/// The namespace `prefix` is bound to in `bound`, the latest binding
/// first.
fn resolve(bound: &[Bound<'_>], prefix: &str) -> Namespace {
    if prefix == "xml" {
        return Namespace::Xml;
    }
    bound
        .iter()
        .rev()
        .find(|(bound, _, _)| *bound == prefix)
        .map_or_else(
            || Namespace::unbound(prefix),
            |(_, namespace, _)| *namespace,
        )
}

/// A tag's attributes, each its name and its value as written.
fn pairs(mut rest: &str) -> impl Iterator<Item = (&str, &str)> {
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        let equals = rest.find('=')?;
        let name = rest[..equals].trim_end();
        if name.is_empty() || name.contains(|c: char| c.is_ascii_whitespace()) {
            return None;
        }
        let after = rest[equals + 1..].trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let value_and_rest = &after[1..];
        let end = value_and_rest.find(quote)?;
        rest = &value_and_rest[end + 1..];
        Some((name, &value_and_rest[..end]))
    })
}

/// `text` with its character and entity references read: XML's five,
/// and characters by number; others are left as written.
pub fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // As far as the next, as none has one inside it.
        let end = rest[1..].find([';', '&']).map(|end| end + 1);
        #[cfg(test)]
        LOOKED.with(|looked| looked.set(looked.get() + end.unwrap_or(rest.len())));
        let read = end.filter(|&end| rest[end..].starts_with(';'));
        let read = read.and_then(|end| {
            let character = match &rest[1..end] {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                reference => {
                    let number = reference.strip_prefix('#')?;
                    // Digits alone: a number's parse takes a sign too.
                    let (digits, radix) = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => (hex, 16),
                        None => (number, 10),
                    };
                    if !digits.chars().all(|c| c.is_digit(radix)) {
                        return None;
                    }
                    char::from_u32(u32::from_str_radix(digits, radix).ok()?)?
                }
            };
            Some((character, end + 1))
        });
        match read {
            Some((character, length)) => {
                out.push(character);
                rest = &rest[length..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

#[cfg(test)]
thread_local! {
    /// How many bytes `&`s have looked through for the `;` that ends
    /// their references.
    pub(crate) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A document's tokens, in order.
pub struct Reader<'a> {
    rest: &'a str,
    /// The prefixes bound, each with how deep in elements it was.
    bound: Vec<Bound<'a>>,
    depth: usize,
    /// An element just opened and closed (`<br/>`), whose end's next.
    ended: Option<Name<'a>>,
}

impl<'a> Reader<'a> {
    pub fn new(document: &'a str) -> Self {
        Self {
            rest: document.strip_prefix('\u{FEFF}').unwrap_or(document),
            bound: Vec::new(),
            depth: 0,
            ended: None,
        }
    }

    /// The next token, if there's one.
    pub fn next(&mut self) -> Option<Token<'_, 'a>> {
        if let Some(name) = self.ended.take() {
            self.close();
            return Some(Token::End(name));
        }
        loop {
            let rest = self.rest;
            if rest.is_empty() {
                return None;
            }
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                self.rest = &rest[end..];
                return Some(Token::Text(unescape(&rest[..end])));
            }
            if let Some(data) = rest.strip_prefix("<![CDATA[") {
                let (data, after) = data.split_once("]]>").unwrap_or((data, ""));
                self.rest = after;
                return Some(Token::Text(Cow::Borrowed(data)));
            }
            let skipped = [("<!--", "-->"), ("<?", "?>")]
                .into_iter()
                .find_map(|(open, close)| {
                    let after = rest.strip_prefix(open)?;
                    Some(after.split_once(close).map_or("", |(_, after)| after))
                });
            self.rest = match skipped {
                Some(after) => after,
                None if rest.starts_with("<!") => &rest[declaration_length(rest)..],
                None => return Some(self.tag()),
            };
        }
    }

    /// The tag `rest` starts with.
    fn tag(&mut self) -> Token<'_, 'a> {
        let (tag, after) = match tag_end(self.rest) {
            Some(end) => (&self.rest[1..end], &self.rest[end + 1..]),
            None => (&self.rest[1..], ""),
        };
        self.rest = after;
        if let Some(name) = tag.strip_prefix('/') {
            let name = self.name(name.trim());
            self.close();
            return Token::End(name);
        }
        let (tag, empty) = match tag.strip_suffix('/') {
            Some(tag) => (tag, true),
            None => (tag, false),
        };
        let split = tag
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(tag.len());
        let (name, attributes) = tag.split_at(split);
        self.depth += 1;
        for (declared, uri) in pairs(attributes).filter(|(name, _)| is_declaration(name)) {
            let prefix = declared.strip_prefix("xmlns").unwrap_or_default();
            let prefix = prefix.strip_prefix(':').unwrap_or(prefix);
            self.bound.push((prefix, Namespace::of(uri), self.depth));
        }
        let name = self.name(name);
        if empty {
            self.ended = Some(name);
        }
        Token::Start {
            name,
            attributes: Attributes {
                source: attributes,
                bound: &self.bound,
            },
            empty,
        }
    }

    /// Leaving an element: the prefixes it bound go.
    fn close(&mut self) {
        let depth = self.depth;
        while self.bound.last().is_some_and(|(_, _, at)| *at >= depth) {
            self.bound.pop();
        }
        self.depth = depth.saturating_sub(1);
    }

    /// An element's `name` as it's bound where it is.
    fn name(&self, name: &'a str) -> Name<'a> {
        let (prefix, local) = name.split_once(':').unwrap_or(("", name));
        Name {
            namespace: resolve(&self.bound, prefix),
            local,
        }
    }
}

/// Where the `>` ending the tag `rest` starts with is, but not one inside
/// quotes.
fn tag_end(rest: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in rest.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            (None, '>') => return Some(at),
            _ => {}
        }
    }
    None
}

/// How long the declaration `rest` starts with (`<!DOCTYPE …>`) is, its
/// bracketed subset and all.
fn declaration_length(rest: &str) -> usize {
    let mut depth = 0_usize;
    for (at, c) in rest.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            '>' if depth == 0 => return at + 1,
            _ => {}
        }
    }
    rest.len()
}

#[cfg(test)]
#[path = "tests/xml.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/xml_properties.rs"]
mod properties;
