//! Reads TTML subtitles, in files and in MP4.
//!
//! TTML is an XML format with several profiles, such as IMSC, EBU-TT-D and
//! DFXP. FFmpeg cannot read it. [`Document::read`] reads a whole document and
//! returns what shows at each time. Each region of the document becomes one
//! text at the position of the region. The [`mp4`] module reads the samples of
//! an MP4 file, each of which is a document.

pub mod mp4;
mod style;
mod time;
mod xml;

use std::borrow::Cow;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use self::style::{Length, Sheet, Style};
use self::time::Rates;
use self::xml::{Attributes, Name, Namespace, Reader, Token};
use crate::utf16;
use crate::webvtt::{Anchor, CueBox, Line};
use crate::{Align, Placement, Span, Text};

/// File name extensions of TTML files, without the dot.
pub const EXTENSIONS: [&str; 2] = ["ttml", "dfxp"];

/// Returns `true` if the extension of `path` is one of [`EXTENSIONS`].
///
/// The case of the letters does not matter.
pub fn is_named(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

/// How many times what's read, its text and its runs, what shows is kept
/// to, in bytes: each moment holds what shows then, of every paragraph
/// showing. What shows past that isn't kept.
const KEPT: usize = 16;

/// What shows is kept to that, or to this many bytes, whichever is more.
const MIN_KEPT: usize = 1 << 20;

/// The contents of a TTML document.
#[derive(Debug, Default, PartialEq)]
pub struct Document {
    /// Language of the document, from its `xml:lang` attribute.
    ///
    /// `None` if the document does not give one.
    pub language: Option<String>,
    /// Cues of the document, in the order of their times. They do not overlap.
    pub cues: Vec<Shown>,
}

/// The texts that show from one time to another.
///
/// There is one text for each region that has something to show.
#[derive(Debug, PartialEq)]
pub struct Shown {
    /// Start time, in seconds.
    pub start: f64,
    /// End time, in seconds.
    ///
    /// `None` means that the texts show until the end of the media.
    pub end: Option<f64>,
    /// Texts to show, one for each region.
    pub texts: Vec<Text>,
}

impl Document {
    /// Reads a TTML document.
    ///
    /// Returns `None` if `bytes` is not TTML, which means that its root
    /// element is not `tt`.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (language, builder) = build(bytes)?;
        Some(Self {
            language,
            cues: builder.shown(),
        })
    }

    /// Returns the language of a TTML document without reading all of it.
    ///
    /// The first `Option` is `None` if `bytes` is not TTML. The second one is
    /// `None` if the document does not give a language. The start of a file is
    /// enough, see [`file::start`](crate::file::start).
    pub fn language(bytes: &[u8]) -> Option<Option<String>> {
        let document = decode(bytes);
        root(&mut Reader::new(&document), &mut Builder::default())
    }
}

/// The document `bytes` hold read, if they're TTML: its language, and
/// its paragraphs.
fn build(bytes: &[u8]) -> Option<(Option<String>, Builder)> {
    let document = decode(bytes);
    let mut reader = Reader::new(&document);
    let mut builder = Builder::default();
    let language = root(&mut reader, &mut builder)?;
    while let Some(token) = reader.next() {
        match token {
            Token::Start {
                name, attributes, ..
            } => builder.start(name, &attributes),
            Token::End(_) => builder.end(),
            Token::Text(text) => builder.text(&text),
        }
    }
    Some((language, builder))
}

/// The document's root read, if it's a `tt`: its language.
fn root(reader: &mut Reader<'_>, builder: &mut Builder) -> Option<Option<String>> {
    loop {
        match reader.next()? {
            Token::Start {
                name, attributes, ..
            } if name.is("tt") => return Some(builder.root(&attributes)),
            Token::Text(_) => {}
            _ => return None,
        }
    }
}

/// `bytes` as text: UTF-16 where its mark or its first `<` says, else
/// UTF-8, else Latin-1.
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    if let Some(text) = utf16::marked(bytes) {
        return Cow::Owned(text);
    }
    match bytes {
        [b'<', 0, ..] => Cow::Owned(utf16::decode(bytes, u16::from_le_bytes)),
        [0, b'<', ..] => Cow::Owned(utf16::decode(bytes, u16::from_be_bytes)),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => Cow::Borrowed(text),
            Err(_) => Cow::Owned(bytes.iter().map(|&byte| char::from(byte)).collect()),
        },
    }
}

/// The elements read, as where they are allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Element {
    Head,
    Styling,
    Layout,
    Region,
    Body,
    Div,
    P,
    Span,
    Br,
    /// One whose content's passed over, but its own attributes read.
    Read,
}

/// A region set out in the layout.
#[derive(Debug)]
struct Region {
    id: Box<str>,
    /// The styles it refers to, and those it holds and its own
    /// attributes say, the latter over the former.
    refers: String,
    nested: Style,
    inline: Style,
    /// Those applied, once the styles are all set out.
    style: Style,
    /// Where its text goes, if it can be placed.
    placed: Option<Placed>,
}

/// Where a region's text goes: its line, its left and width, and which
/// third of the picture that's in.
#[derive(Clone, Copy, Debug)]
struct Placed {
    line: Line,
    across: (f32, f32),
    placement: Placement,
}

/// An element of the body's, as it's timed and styled.
#[derive(Clone, Debug)]
struct Frame {
    begin: f64,
    end: f64,
    /// Whether its children follow one another, and where the next one
    /// begins if they do.
    sequence: bool,
    next: f64,
    style: Style,
    region: Option<usize>,
    /// Whether its spaces and line feeds are kept (`xml:space`).
    preserve: bool,
}

impl Frame {
    /// When it shows, to the nanosecond. Its times add up as they're
    /// read, in seconds, and what's compared and shown of them is
    /// rounded, so that times written alike are alike, however they're
    /// written: `9ms`, and `8ms` after `1ms`.
    fn shown(&self) -> (f64, f64) {
        (to_the_nanosecond(self.begin), to_the_nanosecond(self.end))
    }
}

/// `seconds` to the nearest nanosecond.
fn to_the_nanosecond(seconds: f64) -> f64 {
    (seconds * 1e9).round() / 1e9
}

/// A paragraph read: when it shows, where, how its rows line up, and its
/// runs of text.
#[derive(Debug)]
struct Paragraph {
    begin: f64,
    end: f64,
    region: Option<usize>,
    align: Option<Align>,
    runs: Range<usize>,
}

/// Text of a paragraph's, styled and timed alike: where it is in what's
/// read, how it looks and how long it is, and when it shows.
#[derive(Debug)]
struct Run {
    at: usize,
    span: Span,
    /// How many cells tall its letters are.
    size: f32,
    begin: f64,
    end: f64,
    /// Whether its spaces are kept (`xml:space`).
    preserve: bool,
}

#[derive(Default)]
struct Builder {
    rates: Rates,
    /// The root container's size in pixels, across and down, where it
    /// says, and its grid's columns and rows.
    size: [Option<f32>; 2],
    cells: [f32; 2],
    preserve: bool,
    sheet: Sheet,
    regions: Vec<Region>,
    /// The elements open below the root, and those of the body's content
    /// as they're timed and styled.
    open: Vec<Element>,
    frames: Vec<Frame>,
    /// How deep in elements passed over it is.
    skipping: usize,
    paragraphs: Vec<Paragraph>,
    runs: Vec<Run>,
    text: String,
    /// Where the paragraph open's runs and text begin.
    paragraph: Option<(usize, usize)>,
}

/// A grid's columns and rows where its document doesn't say.
const CELLS: [f32; 2] = [32.0, 15.0];

impl Builder {
    /// What the root element says of the document; its language.
    fn root(&mut self, attributes: &Attributes<'_, '_>) -> Option<String> {
        self.rates = Rates::of(attributes);
        self.cells = attributes
            .get(Namespace::Parameter, "cellResolution")
            .and_then(|value| {
                let mut parts = value.split_ascii_whitespace().map(str::parse::<f32>);
                let cells = [parts.next()?.ok()?, parts.next()?.ok()?];
                cells.iter().all(|count| *count >= 1.0).then_some(cells)
            })
            .unwrap_or(CELLS);
        if let Some(extent) = attributes.get(Namespace::Styling, "extent") {
            let mut parts = extent.split_ascii_whitespace().map(|part| {
                part.strip_suffix("px")
                    .and_then(|pixels| pixels.parse::<f32>().ok())
            });
            self.size = [parts.next().flatten(), parts.next().flatten()];
        }
        self.preserve = attributes.get(Namespace::Xml, "space").as_deref() == Some("preserve");
        attributes
            .get(Namespace::Xml, "lang")
            .map(|language| language.trim().to_owned())
            .filter(|language| !language.is_empty())
    }

    fn start(&mut self, name: Name<'_>, attributes: &Attributes<'_, '_>) {
        if self.skipping > 0 {
            self.skipping += 1;
            return;
        }
        let parent = self.open.last().copied();
        let element = match (parent, name.namespace, name.local) {
            (_, namespace, _) if namespace != Namespace::Ttml => None,
            (None, _, "head") => Some(Element::Head),
            (Some(Element::Head), _, "styling") => Some(Element::Styling),
            (Some(Element::Head), _, "layout") => Some(Element::Layout),
            (Some(Element::Styling), _, "style") => {
                self.sheet.add(attributes);
                Some(Element::Read)
            }
            (Some(Element::Layout), _, "region") => self.region(attributes),
            (Some(Element::Region), _, "style") => {
                if let Some(region) = self.regions.last_mut() {
                    let nested = Style::read(attributes, &mut self.sheet.fonts);
                    region.nested = region.nested.and(&nested);
                    if let Some(refers) = attributes.get(Namespace::None, "style") {
                        region.refers.push(' ');
                        region.refers.push_str(&refers);
                    }
                }
                Some(Element::Read)
            }
            (None, _, "body") => {
                self.resolve();
                Some(Element::Body)
            }
            (Some(Element::Body | Element::Div), _, "div") => Some(Element::Div),
            (Some(Element::Body | Element::Div), _, "p") => Some(Element::P),
            (Some(Element::P | Element::Span), _, "span") => Some(Element::Span),
            (Some(Element::P | Element::Span), _, "br") => Some(Element::Br),
            _ => None,
        };
        let Some(element) = element else {
            self.skipping = 1;
            return;
        };
        if matches!(
            element,
            Element::Body | Element::Div | Element::P | Element::Span
        ) {
            let Some(frame) = self.frame(element, attributes) else {
                self.skipping = 1;
                return;
            };
            if element == Element::P {
                self.paragraph = Some((self.runs.len(), self.text.len()));
            }
            self.frames.push(frame);
        }
        if element == Element::Br {
            self.trim();
            if let Some(frame) = self.frames.last() {
                let (style, shown, preserve) = (frame.style, frame.shown(), frame.preserve);
                let at = self.text.len();
                self.text.push('\n');
                self.run(at, &style, shown, preserve);
            }
        }
        self.open.push(element);
    }

    /// A region of the layout's, if it has an id to be named by.
    fn region(&mut self, attributes: &Attributes<'_, '_>) -> Option<Element> {
        let id = attributes.get(Namespace::Xml, "id")?;
        self.regions.push(Region {
            id: id.into(),
            refers: attributes
                .get(Namespace::None, "style")
                .unwrap_or_default()
                .into_owned(),
            nested: Style::default(),
            inline: Style::read(attributes, &mut self.sheet.fonts),
            style: Style::default(),
            placed: None,
        });
        Some(Element::Region)
    }

    /// The styles, and the regions' styles and places, worked out, once
    /// the head's set them out.
    fn resolve(&mut self) {
        self.sheet.resolve();
        for region in &mut self.regions {
            region.style = self
                .sheet
                .referred(&region.refers)
                .and(&region.nested)
                .and(&region.inline);
        }
        let (size, cells) = (self.size, self.cells);
        for region in &mut self.regions {
            region.placed = placed(&region.style, size, cells);
        }
    }

    /// How a content element is timed and styled, within its parent; none
    /// where it isn't shown (`tts:display="none"`).
    fn frame(&mut self, element: Element, attributes: &Attributes<'_, '_>) -> Option<Frame> {
        let own = self.sheet.of(attributes);
        let parent = self.frames.last();
        // Its times are offsets, never before its parent's begin.
        let (till, reference) = match parent {
            Some(parent) if parent.sequence => (parent.end, parent.next),
            Some(parent) => (parent.end, parent.begin),
            None => (f64::INFINITY, 0.0),
        };
        let time = |name| {
            attributes
                .get(Namespace::None, name)
                .and_then(|value| self.rates.seconds(&value))
        };
        let begin = reference + time("begin").unwrap_or(0.0);
        let mut end = time("end").map_or(f64::INFINITY, |end| reference + end);
        if let Some(duration) = time("dur") {
            end = end.min(begin + duration);
        }
        if own.display_none {
            return None;
        }
        let region = match attributes.get(Namespace::None, "region") {
            Some(id) => self.regions.iter().rposition(|region| *region.id == *id),
            None => parent.and_then(|parent| parent.region),
        };
        let mut style = match parent {
            // A span's what's behind its paragraph's text too.
            Some(parent) if element == Element::Span => parent.style.and(&own),
            Some(parent) => parent.style.inherited().and(&own),
            None => own,
        };
        if element == Element::P
            && let Some(region) = region.and_then(|region| self.regions.get(region))
        {
            style = region.style.inherited().and(&style);
        }
        Some(Frame {
            begin,
            end: end.min(till),
            sequence: attributes.get(Namespace::None, "timeContainer").as_deref() == Some("seq"),
            next: begin,
            style,
            region,
            preserve: match attributes.get(Namespace::Xml, "space").as_deref() {
                Some("preserve") => true,
                Some("default") => false,
                _ => parent.map_or(self.preserve, |parent| parent.preserve),
            },
        })
    }

    fn end(&mut self) {
        if self.skipping > 0 {
            self.skipping -= 1;
            return;
        }
        let Some(element) = self.open.pop() else {
            return;
        };
        if !matches!(
            element,
            Element::Body | Element::Div | Element::P | Element::Span
        ) {
            return;
        }
        if element == Element::P {
            self.paragraph_end();
        }
        let Some(frame) = self.frames.pop() else {
            return;
        };
        // In a sequence, the next begins as this ends.
        if let Some(parent) = self.frames.last_mut() {
            parent.next = frame.end;
        }
    }

    /// The paragraph open ends: its runs are one, if it shows.
    fn paragraph_end(&mut self) {
        self.trim();
        let (Some((first, _)), Some(frame)) = (self.paragraph.take(), self.frames.last()) else {
            return;
        };
        let (begin, end) = frame.shown();
        if first < self.runs.len() && begin < end {
            self.paragraphs.push(Paragraph {
                begin,
                end,
                region: frame.region,
                align: frame.style.text_align,
                runs: first..self.runs.len(),
            });
        }
    }

    /// Text of the paragraph open's, its spaces run together as XML's
    /// default has them, where they aren't kept.
    fn text(&mut self, text: &str) {
        let Some((_, start)) = self.paragraph.filter(|_| self.skipping == 0) else {
            return;
        };
        let Some(frame) = self.frames.last() else {
            return;
        };
        let (begin, end) = frame.shown();
        if frame.style.hidden == Some(true) || begin >= end {
            return;
        }
        let (style, preserve) = (frame.style, frame.preserve);
        let at = self.text.len();
        for c in text.chars() {
            match c {
                '\r' if preserve => {}
                '\n' if preserve => self.text.push('\n'),
                ' ' | '\t' | '\n' | '\r' => {
                    let before = self.text[start..].chars().next_back();
                    if preserve || !matches!(before, None | Some(' ' | '\n')) {
                        self.text.push(' ');
                    }
                }
                c => self.text.push(c),
            }
        }
        self.run(at, &style, (begin, end), preserve);
    }

    /// The paragraph open's text from `at` on as a run, or as more of the
    /// last if it's styled and timed alike.
    fn run(&mut self, at: usize, style: &Style, (begin, end): (f64, f64), preserve: bool) {
        let len = self.text.len() - at;
        if len == 0 {
            return;
        }
        let span = Span {
            len,
            italic: style.italic.unwrap_or(false),
            bold: style.bold.unwrap_or(false),
            underline: style.underline.unwrap_or(false),
            strikeout: style.strikeout.unwrap_or(false),
            color: style.color,
            background: style.background.flatten(),
            look: None,
            // Its sheet's, counted from 1 as a text's are.
            font: style.font.flatten().map_or(0, |at| at.saturating_add(1)),
        };
        let size = style
            .font_size
            .and_then(|size| size.cells(self.size[1], self.cells[1]))
            .filter(|size| size.is_finite() && *size > 0.0)
            .unwrap_or(1.0);
        let first = self.paragraph.map_or(0, |(first, _)| first);
        if let Some(last) = self.runs[first..].last_mut()
            && same_look(&last.span, &span)
            && last.size.to_bits() == size.to_bits()
            && (last.begin, last.end, last.preserve) == (begin, end, preserve)
        {
            last.span.len += len;
            return;
        }
        self.runs.push(Run {
            at,
            span,
            size,
            begin,
            end,
            preserve,
        });
    }

    /// A space ending the paragraph open's line goes, where spaces aren't
    /// kept.
    fn trim(&mut self) {
        let Some((first, start)) = self.paragraph else {
            return;
        };
        if self.frames.last().is_some_and(|frame| frame.preserve)
            || self.text.len() <= start
            || !self.text.ends_with(' ')
        {
            return;
        }
        self.text.pop();
        if let Some(run) = self.runs[first..].last_mut() {
            run.span.len -= 1;
            if run.span.len == 0 {
                self.runs.pop();
            }
        }
    }

    /// What shows from each moment a paragraph or a run begins or ends to
    /// the next, those alike one after another as one, as far as it comes
    /// to `KEPT` times what's read.
    fn shown(self) -> Vec<Shown> {
        let read = self.text.len() + self.runs.len() * size_of::<Span>();
        let most = KEPT.saturating_mul(read).max(MIN_KEPT);
        let mut kept = 0_usize;
        let mut moments = Vec::with_capacity(2 * (self.paragraphs.len() + self.runs.len()));
        moments.extend(
            self.paragraphs
                .iter()
                .flat_map(|paragraph| [paragraph.begin, paragraph.end])
                .chain(self.runs.iter().flat_map(|run| [run.begin, run.end])),
        );
        moments.sort_by(f64::total_cmp);
        moments.dedup();
        let mut order: Vec<usize> = (0..self.paragraphs.len()).collect();
        order.sort_by(|a, b| {
            self.paragraphs[*a]
                .begin
                .total_cmp(&self.paragraphs[*b].begin)
        });
        let mut next = 0;
        let mut showing: Vec<usize> = Vec::new();
        // Each moment's texts, a region's each, made in the same buffers,
        // and copied out at their size where they're new.
        let mut regions: Vec<Option<usize>> = Vec::new();
        let mut made: Vec<Text> = Vec::new();
        // Most often one a paragraph.
        let mut cues: Vec<Shown> = Vec::with_capacity(self.paragraphs.len());
        for pair in moments.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            while let Some(&at) = order.get(next)
                && self.paragraphs[at].begin <= start
            {
                showing.push(at);
                next += 1;
            }
            showing.retain(|&at| self.paragraphs[at].end > start);
            showing.sort_unstable();
            regions.clear();
            for paragraph in showing.iter().map(|&at| &self.paragraphs[at]) {
                let runs = self.runs[paragraph.runs.clone()]
                    .iter()
                    .filter(|run| run.begin <= start && end <= run.end);
                let region = paragraph
                    .region
                    .filter(|&region| self.regions[region].placed.is_some());
                let at = match regions.iter().position(|known| *known == region) {
                    Some(at) => at,
                    None => {
                        regions.push(region);
                        let at = regions.len() - 1;
                        match made.get_mut(at) {
                            Some(text) => self.place(text, region, paragraph.align),
                            None => made.push(self.text_in(region, paragraph.align)),
                        }
                        at
                    }
                };
                append(&mut made[at], runs, (&self.text, &self.sheet.fonts));
            }
            let texts = || {
                made[..regions.len()]
                    .iter()
                    .filter(|text| !text.text.trim().is_empty())
            };
            let end = end.is_finite().then_some(end);
            match cues.last_mut() {
                Some(last) if last.end == Some(start) && last.texts.iter().eq(texts()) => {
                    last.end = end;
                }
                _ if texts().next().is_none() => {}
                _ => {
                    kept += texts()
                        .map(|text| text.text.len() + text.spans.len() * size_of::<Span>())
                        .sum::<usize>();
                    if kept > most {
                        break;
                    }
                    let mut copied = Vec::with_capacity(texts().count());
                    copied.extend(texts().cloned());
                    cues.push(Shown {
                        start,
                        end,
                        texts: copied,
                    });
                }
            }
        }
        cues
    }

    /// `text` emptied, and placed where `region` is, its rows lined up as
    /// `align` says (`text_in`).
    fn place(&self, text: &mut Text, region: Option<usize>, align: Option<Align>) {
        let placed = self.text_in(region, align);
        text.text.clear();
        text.spans.clear();
        text.fonts.clear();
        text.placement = placed.placement;
        text.align = placed.align;
        text.cue_box = placed.cue_box;
    }

    /// An empty text, placed where `region` is, its rows lined up as
    /// `align` says, else from the start in a region and in the middle
    /// without one.
    fn text_in(&self, region: Option<usize>, align: Option<Align>) -> Text {
        let placed = region.and_then(|region| self.regions[region].placed);
        let align = align.unwrap_or(match placed {
            Some(_) => Align::Left,
            None => Align::Center,
        });
        Text {
            text: String::new(),
            spans: Vec::new(),
            placement: placed.map_or(Placement::Bottom, |placed| placed.placement),
            align,
            cue_box: placed.map(|placed| CueBox {
                line: Some(placed.line),
                across: Some(placed.across),
                align,
                region: None,
            }),
            text_box: None,
            styled: None,
            timed: None,
            size: 1.0,
            fonts: Vec::new(),
        }
    }
}

/// Where the text of a region `style` sets out goes, on a root container
/// of `size` pixels, if given, and `cells` columns and rows.
fn placed(style: &Style, size: [Option<f32>; 2], cells: [f32; 2]) -> Option<Placed> {
    let origin = style.origin.unwrap_or([Length::Share(0.0); 2]);
    let extent = style.extent.unwrap_or([Length::Share(1.0); 2]);
    let share = |length: Length, axis: usize| length.share(size[axis], cells[axis]);
    let (left, top) = (share(origin[0], 0)?, share(origin[1], 1)?);
    let (width, height) = (share(extent[0], 0)?, share(extent[1], 1)?);
    let anchor = style.display_align.unwrap_or(Anchor::Start);
    Some(Placed {
        line: Line::Share {
            at: top + height * anchor.share(),
            anchor,
        },
        across: (left, width),
        placement: match anchor {
            Anchor::Start => Placement::Top,
            Anchor::Center => Placement::Middle,
            Anchor::End => Placement::Bottom,
        },
    })
}

/// A paragraph's `runs` of what's `read` added to `text`, on a line of
/// their own after what's there; a space starting or ending its line, or
/// following another, passed over where spaces aren't kept, as where a
/// span between two doesn't show then. The text is as big as its first
/// letter, and in its document's `fonts` where a span is.
fn append<'a>(
    text: &mut Text,
    runs: impl Iterator<Item = &'a Run>,
    (read, fonts): (&str, &[Arc<str>]),
) {
    let mut started = false;
    let mut kept = false;
    let mut sized = !text.text.trim().is_empty();
    for run in runs {
        let mut piece = &read[run.at..run.at + run.span.len];
        let line_start = !started || text.text.ends_with([' ', '\n']);
        if !run.preserve && line_start {
            piece = piece.strip_prefix(' ').unwrap_or(piece);
        }
        if piece.is_empty() {
            continue;
        }
        if !started {
            if !text.text.is_empty() {
                text.text.push('\n');
                if let Some(last) = text.spans.last_mut() {
                    last.len += 1;
                }
            }
            started = true;
        }
        text.text.push_str(piece);
        if !sized && !piece.trim().is_empty() {
            text.size = run.size;
            sized = true;
        }
        if run.span.font > 0 && text.fonts.is_empty() {
            text.fonts = fonts.to_vec();
        }
        let span = Span {
            len: piece.len(),
            ..run.span
        };
        match text.spans.last_mut() {
            Some(last) if same_look(last, &span) => last.len += span.len,
            _ => text.spans.push(span),
        }
        kept = run.preserve;
    }
    if started && !kept && text.text.ends_with(' ') {
        text.text.pop();
        if let Some(last) = text.spans.last_mut() {
            last.len -= 1;
            if last.len == 0 {
                text.spans.pop();
            }
        }
    }
}

/// Whether two spans look alike, however long.
fn same_look(a: &Span, b: &Span) -> bool {
    Span { len: 0, ..*a } == Span { len: 0, ..*b }
}

#[cfg(test)]
#[path = "tests/ttml.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/ttml_samples.rs"]
mod samples;

#[cfg(test)]
#[path = "tests/ttml_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/ttml_fuzz.rs"]
mod fuzz;
