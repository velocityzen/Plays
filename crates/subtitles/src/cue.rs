//! Cues: what a subtitle shows and when, kept around the playhead.
//!
//! Every format is read into them; what draws them parses nothing. What a
//! cue shows ([`CueContent`]):
//!
//! - [`Text`]: its lines, its spans' bold, italics, underline, strike
//!   out, color, background and font, how its rows line up, and whether
//!   it goes at the top, middle or bottom; where a format has them:
//!   - a box placing it (`cue_box`): a WebVTT cue's settings, a TTML
//!     region, a CEA-708 window, MP4 timed text's box
//!   - the box MP4 timed text goes in, and its marquee (`text_box`)
//!   - an ASS or SSA script's layout (`styled`), its spans' colors,
//!     outlines and karaoke (`Span::look`), and what moves, fades or
//!     changes as it shows (`timed`)
//! - [`Bitmap`]: an image placed on the picture as fractions of its size,
//!   or fitted to its height (PGS's)
//!
//! What each format keeps and leaves out: `FEATURES.md`.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::ass::{self, Drawing, Moment, Timed};
use crate::bitmap::{Image, fit};
use crate::sfnt::Face;
use crate::webvtt::CueBox;
use crate::ycbcr::YCbCr;

/// What a cue shows.
#[derive(Default)]
pub struct CueContent {
    pub texts: Vec<Text>,
    pub bitmaps: Vec<Bitmap>,
}

impl CueContent {
    /// Nothing to show: no words, no images.
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty() && self.bitmaps.is_empty()
    }

    /// The same words or images in the same places, as when a cue is
    /// decoded again.
    fn same_as(&self, other: &Self) -> bool {
        self.texts == other.texts
            && self.bitmaps.len() == other.bitmaps.len()
            && self.bitmaps.iter().zip(&other.bitmaps).all(|(a, b)| {
                a.rect == b.rect && a.fitted == b.fitted && a.image.size() == b.image.size()
            })
    }

    /// Its karaoke syllables.
    fn syllables(&self) -> impl Iterator<Item = Syllable> {
        self.texts
            .iter()
            .flat_map(|text| &text.spans)
            .filter_map(|span| span.look?.syllable())
    }

    /// The karaoke syllables in it, if any, and how many times one has
    /// started or ended `since` seconds after it starts.
    fn sung(&self, since: f64) -> Option<usize> {
        let mut syllables = self.syllables().peekable();
        syllables.peek()?;
        let ms = since * 1000.0;
        Some(
            syllables
                .map(|karaoke| {
                    let (start, end) = karaoke.times();
                    usize::from(start <= ms) + usize::from(end <= ms)
                })
                .sum(),
        )
    }

    /// A `\kf` or `\K` syllable is part way through its sweep `since`
    /// seconds after it starts.
    fn sweeps(&self, since: f64) -> bool {
        let ms = since * 1000.0;
        self.syllables().any(|karaoke| {
            let (start, end) = karaoke.times();
            karaoke.effect == KaraokeEffect::Sweep && start < ms && ms < end
        })
    }

    /// It's only lines of a script, each with a ReadOrder of `orders`, those
    /// of lines kept: lines it has, as libass has them, shown once.
    fn repeats(&self, orders: &HashMap<i32, usize>) -> bool {
        !self.texts.is_empty()
            && self
                .texts
                .iter()
                .all(|text| read_order(text).is_some_and(|order| orders.contains_key(&order)))
    }

    /// The ReadOrders of its lines that have one.
    fn read_orders(&self) -> impl Iterator<Item = i32> {
        self.texts.iter().filter_map(read_order)
    }

    /// It has lines that move, fade or change as they show, or scroll.
    fn is_timed(&self) -> bool {
        self.texts
            .iter()
            .any(|text| text.timed.is_some() || text.marquee().is_some())
    }

    /// As it shows at `moment`: its lines that move, fade or change as
    /// they show worked out for then.
    fn at(&self, moment: Moment) -> Self {
        let texts = self
            .texts
            .iter()
            .filter_map(|text| match &text.timed {
                Some(timed) => ass::at(timed, moment),
                None => Some(text.scrolled(moment.since)),
            })
            .collect();
        Self {
            texts,
            bitmaps: self.bitmaps.clone(),
        }
    }

    /// Sung as it is `since` seconds after it starts: what isn't sung yet
    /// in its secondary color, and without its outline if it's to have
    /// none till then; what's part way through, so.
    pub(crate) fn sing(&mut self, since: f64) {
        let ms = since * 1000.0;
        for look in self
            .texts
            .iter_mut()
            .flat_map(|text| &mut text.spans)
            .filter_map(|span| span.look.as_mut())
        {
            let Some(karaoke) = look.syllable() else {
                continue;
            };
            look.karaoke = None;
            let (start, end) = karaoke.times();
            let outlined = karaoke.effect != KaraokeEffect::Outline;
            if ms < start {
                look.fill = look.secondary;
                if !outlined {
                    look.outline &= 0xffff_ff00;
                }
            } else if ms < end {
                let part = match karaoke.effect {
                    KaraokeEffect::Sweep => ((ms - start) / (end - start)) as f32,
                    _ => 1.0,
                };
                look.karaoke = Some(Karaoke::Singing(Singing { part, outlined }));
            }
        }
    }
}

/// Lines of text, with `\n` between them.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub text: String,
    /// How each part of `text` is styled, in order, covering all of it.
    pub spans: Vec<Span>,
    pub placement: Placement,
    /// How its rows line up across, as its tags or a WebVTT cue's
    /// settings say.
    pub align: Align,
    /// Where a WebVTT cue's settings put its box, over `placement`.
    pub cue_box: Option<CueBox>,
    /// The box MP4 timed text is clipped to and scrolls in, where its
    /// file places its track.
    pub text_box: Option<Box<TextBox>>,
    /// Where and how big an ASS or SSA track's script draws it.
    pub styled: Option<Styled>,
    /// What it's worked out from as it shows, if it moves, fades or
    /// changes.
    pub timed: Option<Arc<Timed>>,
    /// How many times the settings' size it's drawn at under file styles,
    /// as its first letter's size is to its track's: 1 but where a text
    /// format's tags size it. An ASS or SSA track's is its script's.
    pub size: f32,
    /// The fonts its spans are in under file styles (`Span::font`).
    pub fonts: Vec<Arc<str>>,
}

impl Text {
    /// It without its drawings, as text that's read without its script
    /// is: their spaces left out, and the spaces they kept at the starts
    /// and ends of rows; none if that leaves nothing but spaces.
    pub fn without_drawings(mut self) -> Option<Self> {
        let Some(styled) = self.styled.as_mut() else {
            return Some(self);
        };
        if styled.drawings.is_empty() {
            return Some(self);
        }
        let drawings = std::mem::take(&mut styled.drawings);
        let mut next = drawings.iter().map(|drawn| drawn.at).peekable();
        // Built again as it was, but for them.
        let mut builder = TextBuilder::with_capacity(self.text.len());
        let mut at = 0;
        for span in &self.spans {
            for (offset, c) in self.text[at..at + span.len].char_indices() {
                if c != DRAWN || next.next_if_eq(&(at + offset)).is_none() {
                    builder.push(c, *span);
                }
            }
            at += span.len;
        }
        let built = builder.finish((self.placement, self.align), None)?;
        self.text = built.text;
        self.spans = built.spans;
        Some(self)
    }

    /// How it scrolls through its box, where it's MP4 timed text that
    /// does.
    pub fn marquee(&self) -> Option<&Marquee> {
        self.text_box.as_ref()?.marquee.as_ref()
    }

    /// It `since` milliseconds into its cue: as far as its marquee has
    /// scrolled it then.
    fn scrolled(&self, since: i64) -> Self {
        let mut text = self.clone();
        let marquee = text
            .text_box
            .as_mut()
            .and_then(|text_box| text_box.marquee.as_mut());
        if let Some(marquee) = marquee {
            *marquee = marquee.at(since);
        }
        text
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Span {
    /// In UTF-8 bytes.
    pub len: usize,
    pub italic: bool,
    pub bold: bool,
    /// Underlined and struck out, as its tags say, with a script or
    /// without.
    pub underline: bool,
    pub strikeout: bool,
    /// Its fill, 0xRRGGBB, where tags set one on a line without a script:
    /// drawn under file styles.
    pub color: Option<u32>,
    /// What's behind it, 0xRRGGBBAA, where a WebVTT cue's classes or its
    /// file's STYLE blocks set it: drawn under file styles.
    pub background: Option<u32>,
    /// Its colors and lines, as an ASS or SSA track's script has them.
    pub look: Option<Look>,
    /// Which of its text's `fonts` it's in under file styles, from 1:
    /// under a script, its own, and without one, where its tags change
    /// it; 0 for the settings' font, or, past 255 of them, its line's.
    pub font: u8,
}

/// How a part of a line looks, as its script has it. Colors are
/// 0xRRGGBBAA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub fill: u32,
    /// The fill of a karaoke syllable until it's sung.
    pub secondary: u32,
    /// The outline's, or the boxes' of BorderStyle 3.
    pub outline: u32,
    /// The shadow's, or the box's behind a line of BorderStyle 4.
    pub shadow: u32,
    pub underline: bool,
    pub strikeout: bool,
    /// Its karaoke: the syllable it's in till it's sung, or as it shows,
    /// part way through it.
    pub karaoke: Option<Karaoke>,
    /// How wide its outline is, or how far its box reaches out, and how far
    /// its shadow is from it, across and down, in its line's `borders`.
    pub outline_width: [f32; 2],
    pub shadow_offset: [f32; 2],
    /// How much further apart than its font sets them its letters are,
    /// each after the one before, in its script's units: its Spacing or
    /// `\fsp`, times its `\fscx`.
    pub spacing: f32,
    /// How it's turned, slanted and stretched.
    pub turn: Turn,
    /// How far its outline, or its fill if it has none, and so its shadow,
    /// is blurred (`\blur`), 0 to 100, in its line's `blurs`: a Gaussian's
    /// standard deviation about 0.85 times as far.
    pub blur: f32,
    /// How many times they're blurred by VSFilter's 3×3 kernel after
    /// that (`\be`), 127 at most.
    pub be: u8,
    /// How tall its letters are, in its script's units: its `\fs` times
    /// its `\fscy`, as libass sizes its font, each by its own win ascent
    /// and descent.
    pub size: f32,
}

/// How a part of a line is turned, slanted and stretched, as libass draws
/// it: around its line's `\org`, else its alignment's point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Around the x, y and z axes, in degrees: `\frx`, `\fry`, and `\frz`
    /// or `\fr`, else its style's Angle.
    pub angles: [f32; 3],
    /// How far across it leans for each pixel down (`\fax`), and down for
    /// each across (`\fay`).
    pub slant: [f32; 2],
    /// How many times wider than tall its letters are drawn: its `\fscx`
    /// over its `\fscy`.
    pub stretch: f32,
}

impl Turn {
    /// Drawn as it's laid out.
    pub const NONE: Self = Self {
        angles: [0.0; 3],
        slant: [0.0; 2],
        stretch: 1.0,
    };
}

/// What's drawn around a line's letters, as its style's BorderStyle says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BorderStyle {
    /// An outline and a shadow: 1, and any but 3 and 4.
    #[default]
    Outline,
    /// A box behind each run of letters in its outline color, and its
    /// shadow: 3.
    Box,
    /// An outline, and one box behind the whole line in its shadow color,
    /// as far out as its shadow is, and no shadow: 4.
    Back,
}

impl Look {
    /// The karaoke syllable it's in, till it's sung.
    pub(crate) fn syllable(&self) -> Option<Syllable> {
        match self.karaoke {
            Some(Karaoke::Due(syllable)) => Some(syllable),
            _ => None,
        }
    }

    /// How far through its karaoke syllable it is, as it shows: for
    /// drawing it.
    #[cfg(any(test, feature = "gpui"))]
    pub(crate) fn singing(&self) -> Option<Singing> {
        match self.karaoke {
            Some(Karaoke::Singing(singing)) => Some(singing),
            _ => None,
        }
    }
}

/// A part of a line's karaoke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Karaoke {
    /// To be sung.
    Due(Syllable),
    /// Part way through, as it shows.
    Singing(Singing),
}

/// A karaoke syllable, or a run of one, as libass times them: when it's
/// sung, in milliseconds since its cue started, for how long, and how.
/// What of it a row starts is sung at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Syllable {
    pub at: i32,
    pub length: i32,
    pub effect: KaraokeEffect,
}

impl Syllable {
    /// When it starts and ends, in milliseconds; a length less than none
    /// ends it before it starts, sung all at once.
    fn times(self) -> (f64, f64) {
        let start = f64::from(self.at);
        (start, start + f64::from(self.length))
    }
}

/// How a karaoke syllable is sung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KaraokeEffect {
    /// `\k`: all at once as it starts.
    Switch,
    /// `\kf` and `\K`: filled from the left as it goes.
    Sweep,
    /// `\ko`: all at once as it starts, and outlined only then.
    Outline,
}

/// A part of a line part way through its karaoke syllable: how much of its
/// first row is sung, from the left, in its fill; the rest, and what of it
/// other rows start, in its secondary color till the syllable's over,
/// outlined or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Singing {
    pub part: f32,
    pub outlined: bool,
}

/// Where and how big a line is drawn, as its script has it; positions and
/// sizes are on its canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Styled {
    /// The script's width and height.
    pub canvas: (f32, f32),
    /// As a numeric keypad lays it out: 1 bottom left to 9 top right.
    pub alignment: u8,
    /// Left, right, and above or below.
    pub margins: [f32; 3],
    /// Where its alignment's point is, from `\pos`.
    pub position: Option<(f32, f32)>,
    /// Where it's turned around, from its first `\org`.
    pub origin: Option<(f32, f32)>,
    pub font: Arc<str>,
    /// How tall its letters are.
    pub size: f32,
    /// How wide its outline is, across and down, and how far its shadow
    /// is from it, which may be up or to the left.
    pub outline: [f32; 2],
    pub shadow: [f32; 2],
    /// The size outlines and shadows are in: the canvas, if they're
    /// scaled with it, or another; none for the video's own pixels.
    pub borders: Option<(f32, f32)>,
    /// The size its blurs are in: its script's LayoutResX and LayoutResY,
    /// if it has both; none for the video's own pixels.
    pub blurs: Option<(f32, f32)>,
    /// What's drawn around its letters, as its style's BorderStyle says.
    pub border_style: BorderStyle,
    /// Its letters are kerned, as its script's Kerning says.
    pub kerning: bool,
    /// The encoding its script's colors were chosen for, as its YCbCr
    /// Matrix names it; none to draw them as written.
    pub ycbcr: Option<YCbCr>,
    /// The fonts its script and its file bring, if they bring any.
    pub fonts: Option<Arc<Fonts>>,
    /// How many times taller its first letter's `\fscy` makes it, which
    /// `size` is already, and its drawings, a thousand at most: VSFilter's
    /// boxes are that much bigger again, and as much wider again as its
    /// letters are stretched.
    pub scale: f32,
    pub clip: Option<Clip>,
    /// Its first vector `\clip` or `\iclip`, which it's clipped to as well
    /// as `clip`.
    pub shape_clip: Option<ShapeClip>,
    /// The drawings in its text, in order.
    pub drawings: Vec<Drawn>,
    /// How what's in its rows without letters is sized, row by row.
    pub blanks: Vec<Blank>,
    /// It's laid out as one paragraph, going the way its first letter does,
    /// as Encoding or `\fe` −1 has it; else each run of a look is one of its
    /// own, going from left to right, as VSFilter lays them out.
    pub one_paragraph: bool,
    pub wrap: Wrap,
    /// Drawn over lines on lower layers, and kept out of the way of only
    /// those on its own.
    pub layer: i32,
    /// Which of its track's lines it is; those on a layer are drawn in
    /// this order.
    pub read_order: Option<i32>,
    /// Moved out of the way of others on its layer where it would overlap
    /// them, and kept where it is while it shows: not if `\pos`, `\move`,
    /// `\t` or `\org` place or change it, or it scrolls.
    pub collides: bool,
    /// Drawn at its script's size, whatever size the settings ask for:
    /// it's placed by `\pos` or `\move`, as a sign or a karaoke effect is,
    /// or most of its style's lines are, as a karaoke template's are.
    pub script_sized: bool,
    /// How its Banner or Scroll effect moves it, if it has one.
    pub scroll: Option<Box<Scroll>>,
}

/// How a Banner or Scroll effect moves a line, as libass moves it: a unit
/// of its script each `delay` milliseconds, as VSFilter has it, in whole
/// pixels of its layout.
/// Fonts a track brings, in its script's `[Fonts]` or its file's
/// attachments: each face of them, a collection's each on its own, its
/// names prefixed for the fonts it came with, so it's found for their
/// track's subtitles alone, till they're taken to be drawn with: each is
/// taken once, then are only the text system's. Those past `MOST_FONTS`
/// of them are left out.
pub struct Fonts {
    pending: Mutex<Vec<Vec<u8>>>,
    /// The names its faces are found by, in lower case, and the names
    /// they're found by instead.
    names: HashMap<String, String>,
    /// Its file's, which the file's other tracks share.
    then: Option<Arc<Fonts>>,
}

impl Fonts {
    /// `fonts`, then those `then` brings; just those if `fonts` is none.
    /// Files that hold no fonts are left out.
    pub fn new(fonts: Vec<Vec<u8>>, then: Option<Arc<Self>>) -> Option<Arc<Self>> {
        if fonts.is_empty() {
            return then;
        }
        let (pending, names) = scoped(&fonts);
        Some(Arc::new(Self {
            pending: Mutex::new(pending),
            names,
            then,
        }))
    }

    /// The fonts not yet taken, its own and then its file's: none once
    /// they are.
    pub fn take(&self) -> Vec<Vec<u8>> {
        let mut fonts = self.take_own();
        if let Some(then) = &self.then {
            fonts.append(&mut then.take());
        }
        fonts
    }

    fn take_own(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.pending.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// These fonts, followed by `file`'s instead of those they were.
    pub fn followed_by(&self, file: Option<Arc<Self>>) -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(self.take_own()),
            names: self.names.clone(),
            then: match &self.then {
                Some(then) => Some(then.followed_by(file)),
                None => file,
            },
        })
    }

    /// The name a font these bring is found by in place of `name`, one of
    /// its own in any case: its own first, then its file's.
    pub fn named(&self, name: &str) -> Option<&str> {
        self.names
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
            .or_else(|| self.then.as_ref()?.named(name))
    }
}

/// How many bytes of fonts a track keeps, renamed, at most: a font file
/// may be any size, and a collection's faces, sharing tables, renamed to
/// 16 times it.
const MOST_FONTS: usize = 256 << 20;

/// The faces of the font files `fonts`, each with its names prefixed for
/// its family's faces among them, and what names they're found by
/// instead: the same faces of a family are named the same, however often
/// and with whichever others they're brought, to be added once. A file
/// that holds no font is as it was, for the text system to say it won't
/// load; a face whose names won't fit with a prefix is left out, and so
/// is what would take them past `MOST_FONTS`.
fn scoped(fonts: &[Vec<u8>]) -> (Vec<Vec<u8>>, HashMap<String, String>) {
    static KEY: OnceLock<RandomState> = OnceLock::new();
    let key = KEY.get_or_init(RandomState::new);
    let files: Vec<Vec<Face>> = fonts.iter().map(|font| Face::all(font)).collect();
    let faces: Vec<&Face> = files.iter().flatten().collect();
    let families: Vec<String> = faces
        .iter()
        .map(|face| face.family().unwrap_or_default().to_ascii_lowercase())
        .collect();
    let hashes: Vec<u64> = faces
        .iter()
        .map(|face| key.hash_one(face.tables().collect::<Vec<_>>()))
        .collect();
    let mut prefixes: HashMap<&str, String> = HashMap::new();
    for family in &families {
        prefixes.entry(family).or_insert_with(|| {
            let mut of: Vec<u64> = (0..faces.len())
                .filter(|&at| families[at] == *family)
                .map(|at| hashes[at])
                .collect();
            of.sort_unstable();
            format!("{:016x}-", key.hash_one((family, of)))
        });
    }
    let mut names = HashMap::new();
    let mut scoped = Vec::with_capacity(faces.len());
    let mut kept = 0;
    let mut fits = |bytes: &[u8]| {
        let fits = kept + bytes.len() <= MOST_FONTS;
        kept += if fits { bytes.len() } else { 0 };
        fits
    };
    let mut faces = faces.into_iter().zip(&families);
    for (font, file) in fonts.iter().zip(&files) {
        if file.is_empty() && fits(font) {
            scoped.push(font.clone());
        }
        for (face, family) in faces.by_ref().take(file.len()) {
            let prefix = &prefixes[family.as_str()];
            let Some(bytes) = face.renamed(prefix).filter(|bytes| fits(bytes)) else {
                continue;
            };
            scoped.push(bytes);
            for (_, name) in face.names() {
                names
                    .entry(name.to_ascii_lowercase())
                    .or_insert_with(|| format!("{prefix}{name}"));
            }
        }
    }
    (scoped, names)
}

impl fmt::Debug for Fonts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        f.debug_struct("Fonts")
            .field("pending", &pending)
            .field("then", &self.then)
            .finish()
    }
}

/// The same fonts: the same track's.
impl PartialEq for Fonts {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    pub direction: ScrollDirection,
    /// Up or down: the top and bottom of where it shows, in its script.
    pub between: [f32; 2],
    pub delay: i32,
    /// LayoutResX for a banner, LayoutResY for a scroll, if its script has
    /// them; else its delay's in the video's own pixels.
    pub layout: Option<f32>,
    /// How long it's moved for, in milliseconds.
    pub since: i64,
}

/// The box MP4 timed text is drawn in on the picture, and how it scrolls
/// through it, clipped to it as it does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox {
    /// Its left, top, right and bottom, as shares of the picture's width
    /// and height.
    pub rect: [f32; 4],
    pub marquee: Option<Marquee>,
}

/// How text scrolls through its box over its sample, as 3GPP's marquee
/// moves it: in from just outside it to where it would be still, held
/// there a while, then out till it's just outside again, at an even
/// speed, all in its sample's time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marquee {
    /// The way it moves: up, in from the bottom; left, in from the right.
    pub direction: ScrollDirection,
    /// Whether it comes in, and whether it goes out.
    pub scrolls: (bool, bool),
    /// How long it's held still, as a share of its sample's time.
    pub delay: f32,
    /// How long its sample shows, in seconds.
    pub length: f32,
    /// How far into its sample its cue starts, and how far it is now, as
    /// shares of its time.
    pub from: f32,
    pub at: f32,
}

impl Marquee {
    /// It `since` milliseconds into its cue.
    #[must_use]
    pub fn at(self, since: i64) -> Self {
        let at = self.from + since as f32 / 1000.0 / self.length;
        Self {
            at: at.clamp(0.0, 1.0),
            ..self
        }
    }

    /// How far it's moved its text its way, now, from where it would be
    /// still: `into` short of there where it starts, if it comes in, and
    /// `out_of` past there where it ends, if it goes out.
    pub fn moved(&self, (into, out_of): (f32, f32)) -> f32 {
        let into = if self.scrolls.0 { into.max(0.0) } else { 0.0 };
        let out_of = if self.scrolls.1 { out_of.max(0.0) } else { 0.0 };
        let way = into + out_of;
        if way <= 0.0 {
            return 0.0;
        }
        // Its time but its delay, shared as its way is.
        let moving = (1.0 - self.delay).max(0.0);
        let coming = moving * into / way;
        if self.at < coming {
            return (self.at / coming - 1.0) * into;
        }
        let held = coming + self.delay;
        let going = moving * out_of / way;
        if self.at <= held {
            return 0.0;
        }
        ((self.at - held) / going).min(1.0) * out_of
    }
}

/// Which way a line scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollDirection {
    /// A banner, in from the right.
    Left,
    /// A banner, in from the left.
    Right,
    /// In from the bottom of where it shows.
    Up,
    /// In from the top.
    Down,
}

impl ScrollDirection {
    /// Whether it's across, a banner's, or up or down.
    pub fn is_across(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

impl Scroll {
    /// How far it's moved its line, in units of a script `canvas` long
    /// its way, its layout else `video` pixels (else the canvas) long:
    /// its delay in whole pixels of that, a millisecond at least.
    pub fn shift(&self, canvas: f32, video: Option<f32>) -> f32 {
        let layout = self.layout.or(video).unwrap_or(canvas);
        let scale = f64::from(layout) / f64::from(canvas);
        let pixels = (f64::from(self.delay) / scale).max(1.0) as i32;
        let delay = f64::from(pixels) * scale;
        (self.since as f64 / delay) as f32
    }
}

/// How a line wraps into rows where it's wider than its margins, as its
/// script's WrapStyle or its `\q` says: at spaces, a word wider than them
/// a row of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Wrap {
    /// Rows as even as they go, those above wider (0).
    #[default]
    Even,
    /// As many words to a row as fit (1).
    Full,
    /// Only at line breaks (2).
    Never,
    /// Rows as even as they go, those below wider (3).
    EvenBelow,
}

/// Where on its canvas a line shows: within a rectangle, or only outside
/// it (`inverse`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    /// Left, top, right and bottom.
    pub rect: [f32; 4],
    pub inverse: bool,
}

impl Clip {
    /// Its rectangle's corners, the top left first, whichever it was given.
    pub(crate) fn ordered(self) -> Self {
        let [x1, y1, x2, y2] = self.rect;
        Self {
            rect: [x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)],
            ..self
        }
    }
}

/// A drawing a line shows only within, or (`inverse`) only outside, in
/// its script's units on its canvas, wherever the line is placed, turned
/// or scaled.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeClip {
    pub drawing: Arc<Drawing>,
    pub inverse: bool,
}

/// A drawing in a line, drawn as libass draws one: as a glyph of it, as
/// wide as the drawing, as tall as it above the baseline, lowered by
/// `\pbo`, in its script's units; where it is, its text has a no-break
/// space.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// Where its space is in its line's text, in bytes.
    pub at: usize,
    pub drawing: Arc<Drawing>,
    /// How far below the baseline its bottom is.
    pub lowered: f32,
}

/// A space or the line break of a row of a line that has nothing else in
/// it, which its text has only the break of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blank {
    /// Which of the line's parts between line breaks the row is, from 0.
    pub part: usize,
    /// A space: a row without any is half as tall as its line break.
    pub space: bool,
    /// Its font, size and outline, as a `Span` and its `Look` have them.
    pub font: u8,
    pub size: f32,
    pub outline_width: [f32; 2],
}

/// The space a drawing has in its line's text.
pub(crate) const DRAWN: char = '\u{a0}';

/// How a line's rows line up across.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Placement {
    #[default]
    Bottom,
    Middle,
    Top,
}

#[derive(Clone)]
pub struct Bitmap {
    pub image: Image,
    /// Left, top, width and height, as fractions of the picture's size,
    /// or of the canvas's where it's `fitted`.
    pub rect: [f32; 4],
    /// The canvas's width over height, where it's fitted to the picture's
    /// height without stretching, centred across, as mpv fits PGS's;
    /// `None` where it's stretched over the picture.
    pub fitted: Option<f32>,
}

impl Bitmap {
    /// Where it shows on a picture that shows `aspect` wide for each unit
    /// tall (as decoded, before it's turned), in fractions of it: past 0
    /// to 1 where its canvas is the wider.
    pub fn rect_on(&self, aspect: f32) -> [f32; 4] {
        let Some(canvas) = self.fitted else {
            return self.rect;
        };
        let [left, width] = fit::across(canvas, aspect);
        let [x, y, w, h] = self.rect;
        [left + x * width, y, w * width, h]
    }
}

/// A decoded subtitle and when it shows, in seconds of the media's timeline.
pub struct Cue {
    pub start: f64,
    /// `None` until the next cue starts, which is how bitmap subtitles end.
    pub end: Option<f64>,
    /// `None` for a cue that only clears the screen.
    pub content: Option<Arc<CueContent>>,
    /// What it showed last, and when.
    shown: Option<(When, Arc<CueContent>)>,
}

/// When a cue shows as it does: so many milliseconds in, if it has lines
/// that move, fade or change, and with so many karaoke syllables sung, if
/// it has any.
type When = (Option<i64>, Option<usize>);

impl Cue {
    pub fn new(start: f64, end: Option<f64>, content: Option<Arc<CueContent>>) -> Self {
        Self {
            start,
            end,
            content,
            shown: None,
        }
    }

    /// What it shows `since` seconds after it starts: the same, till a
    /// line of it moves, fades or changes, or another karaoke syllable is
    /// sung.
    fn shows(&mut self, since: f64) -> Option<Arc<CueContent>> {
        let content = self.content.as_ref()?;
        let moment = Moment::new(since, self.end.map(|end| end - self.start));
        let when = (
            (content.is_timed() || content.sweeps(since)).then_some(moment.since),
            content.sung(since),
        );
        if when == (None, None) {
            return Some(content.clone());
        }
        if let Some((shown, showing)) = &self.shown
            && *shown == when
        {
            return Some(showing.clone());
        }
        let mut showing = content.at(moment);
        showing.sing(since);
        // A line that's done moving shows as it did.
        let showing = match self.shown.take() {
            Some((_, shown)) if shown.texts == showing.texts => shown,
            _ => Arc::new(showing),
        };
        self.shown = Some((when, showing.clone()));
        Some(showing)
    }
}

/// Cues are kept this long after they end, and from this far ahead, so
/// going back (a frame, or a few seconds) shows the ones just over without
/// waiting for them to be read again, and moving subtitles later brings them
/// back. A seek may go back to a keyframe after a cue started, which then
/// isn't read again at all.
const KEEP: f64 = 60.0;
/// The most cues kept, however many are within `KEEP` of the playhead.
const KEPT: usize = 20_000;
/// Cues starting this close together, with the same content, are one cue
/// decoded twice, in seconds.
const SAME_START: f64 = 0.001;

/// What shows at once, oldest first.
pub type Showing = Arc<[Arc<CueContent>]>;

#[cfg(test)]
thread_local! {
    /// How many cues a queue has looked at, ending those open before one
    /// and forgetting those over.
    pub(crate) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The ReadOrder of a line of a script, if it has one.
fn read_order(text: &Text) -> Option<i32> {
    text.styled.as_ref()?.read_order
}

/// Count `cue`'s lines in `orders`, as it's kept.
fn remember(orders: &mut HashMap<i32, usize>, cue: &Cue) {
    for order in cue.content.iter().flat_map(|content| content.read_orders()) {
        *orders.entry(order).or_default() += 1;
    }
}

/// Count `cue`'s lines out of `orders`, as it's forgotten: a ReadOrder no
/// line kept has is read again.
fn forget(orders: &mut HashMap<i32, usize>, cue: &Cue) {
    for order in cue.content.iter().flat_map(|content| content.read_orders()) {
        if let Entry::Occupied(mut count) = orders.entry(order) {
            *count.get_mut() -= 1;
            if *count.get() == 0 {
                count.remove();
            }
        }
    }
}

/// Cues decoded around the playhead, for the subtitle track playing. Seeks
/// keep them.
pub struct CueQueue {
    /// How much later than their times cues show, in seconds (negative:
    /// earlier), once `speed` has moved them.
    pub delay: f64,
    /// What cues' times are multiplied by to show: other than 1 for those
    /// timed for a video of another frame rate. More than 0.
    speed: f64,
    /// In start order.
    cues: Vec<Cue>,
    /// How many of them wait for an end, none starting before `open_from`:
    /// a cue ends the open ones before it without looking at the rest.
    open: usize,
    open_from: f64,
    /// How many of their lines have each ReadOrder, to tell a repeat
    /// without looking through them all: a script with thousands of lines a
    /// minute has as many kept.
    orders: HashMap<i32, usize>,
    /// What showed last, handed out again while the same cues show.
    shown: Showing,
    /// What shows now, gathered before it's shared.
    gathered: Vec<Arc<CueContent>>,
}

impl Default for CueQueue {
    fn default() -> Self {
        Self {
            delay: 0.0,
            speed: 1.0,
            cues: Vec::new(),
            open: 0,
            open_from: 0.0,
            orders: HashMap::new(),
            shown: Showing::default(),
            gathered: Vec::new(),
        }
    }
}

impl CueQueue {
    /// What cues' times are multiplied by to show.
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Multiply cues' times by `speed` to show them, one that isn't more
    /// than 0, or isn't a number, taken as 1.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = if speed > 0.0 && speed.is_finite() {
            speed
        } else {
            1.0
        };
    }

    /// Forget every cue, for another track.
    pub fn clear(&mut self) {
        self.cues.clear();
        self.orders.clear();
        self.open = 0;
    }

    /// The playhead jumped from `from` to `to`. A cue still waiting for an
    /// end is only known to go on as far as the playhead has been with it,
    /// so it ends there if `to` is further.
    pub fn seeked(&mut self, from: f64, to: f64) {
        let (from, to) = (self.cue_time(from), self.cue_time(to));
        for cue in &mut self.cues {
            let known = cue.start.max(from);
            if cue.end.is_none() && to > known {
                cue.end = Some(known);
            }
        }
        self.count_open();
    }

    /// Count the cues waiting for an end, and where the first starts.
    fn count_open(&mut self) {
        let mut open = self.cues.iter().filter(|cue| cue.end.is_none());
        self.open_from = open.next().map_or(f64::INFINITY, |cue| cue.start);
        self.open = open.count() + usize::from(self.open_from < f64::INFINITY);
    }

    /// End where `at` is the cues waiting for an end that start before it.
    fn end_open(&mut self, at: f64) {
        if self.open == 0 || at <= self.open_from {
            return;
        }
        let from = self.cues.partition_point(|cue| cue.start < self.open_from);
        let to = self.cues.partition_point(|cue| cue.start < at);
        for cue in &mut self.cues[from..to] {
            #[cfg(test)]
            LOOKED.with(|looked| looked.set(looked.get() + 1));
            if cue.end.is_none() {
                cue.end = Some(at);
                self.open -= 1;
            }
        }
        // Those left start at `at` or later.
        self.open_from = match self.open {
            0 => f64::INFINITY,
            _ => self.cues[to..]
                .iter()
                .find(|cue| cue.end.is_none())
                .map_or(f64::INFINITY, |cue| cue.start),
        };
    }

    /// Note that a cue starting at `start` waits for an end now, or no
    /// longer.
    fn opened(&mut self, start: f64, open: bool) {
        if open {
            self.open_from = if self.open == 0 {
                start
            } else {
                self.open_from.min(start)
            };
            self.open += 1;
        } else {
            // `open_from` stays at or before the first that does.
            self.open -= 1;
        }
    }

    /// Add `cues` decoded with the playhead at `time`, forgetting first
    /// those that have been over a while, or are a long way ahead of it,
    /// and then the most past `KEPT`.
    pub fn queue(&mut self, time: f64, cues: impl IntoIterator<Item = Cue>) {
        self.prune(time);
        for cue in cues {
            self.push(cue);
        }
        self.keep_most(self.cue_time(time));
    }

    /// Add a cue. Cues still waiting for an end end where it starts. One
    /// decoded again (after a seek back) is kept once, with the end it has
    /// now, and one of lines with the ReadOrders of lines kept isn't.
    pub fn push(&mut self, cue: Cue) {
        self.end_open(cue.start);
        let Some(content) = &cue.content else {
            return;
        };
        // In start order, those starting with it are found at once.
        let near = self
            .cues
            .partition_point(|known| cue.start - known.start >= SAME_START);
        let same = self.cues[near..]
            .iter()
            .take_while(|known| known.start - cue.start < SAME_START)
            .position(|known| known.content.as_ref().is_some_and(|c| c.same_as(content)));
        match same {
            Some(known) => {
                let known = &mut self.cues[near + known];
                let (start, was) = (known.start, known.end.is_none());
                known.end = cue.end;
                if was != cue.end.is_none() {
                    self.opened(start, !was);
                }
            }
            None if content.repeats(&self.orders) => {}
            None => {
                remember(&mut self.orders, &cue);
                if cue.end.is_none() {
                    self.opened(cue.start, true);
                }
                let at = self.cues.partition_point(|c| c.start <= cue.start);
                self.cues.insert(at, cue);
            }
        }
    }

    /// The time on the cues' own timeline when the playhead is at `time`.
    pub fn cue_time(&self, time: f64) -> f64 {
        (time - self.delay) / self.speed
    }

    /// Forget cues that have been over for a while with the playhead at
    /// `time`, or that are a long way ahead of it, and the most past
    /// `KEPT`.
    pub fn prune(&mut self, time: f64) {
        let time = self.cue_time(time);
        let orders = &mut self.orders;
        let (mut open, mut open_from) = (0, f64::INFINITY);
        self.cues.retain(|cue| {
            #[cfg(test)]
            LOOKED.with(|looked| looked.set(looked.get() + 1));
            let kept = cue.end.is_none_or(|end| end > time - KEEP) && cue.start < time + KEEP;
            if !kept {
                forget(orders, cue);
            } else if cue.end.is_none() {
                open += 1;
                open_from = open_from.min(cue.start);
            }
            kept
        });
        (self.open, self.open_from) = (open, open_from);
        self.keep_most(time);
    }

    /// Keep `KEPT` cues at the most, with the playhead at `time` on their
    /// timeline: forgetting first those over longest, then those starting
    /// furthest ahead. Those forgotten ahead aren't read again but after
    /// a seek: past `KEPT` within a few seconds, a track can't all show.
    fn keep_most(&mut self, time: f64) {
        let Some(over) = self.cues.len().checked_sub(KEPT).filter(|&over| over > 0) else {
            return;
        };
        let mut ended: Vec<(f64, usize)> = (self.cues.iter().enumerate())
            .filter_map(|(at, cue)| Some((cue.end.filter(|&end| end <= time)?, at)))
            .collect();
        ended.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut forgotten = vec![false; self.cues.len()];
        for &(_, at) in ended.iter().take(over) {
            forgotten[at] = true;
        }
        let ahead = over.saturating_sub(ended.len());
        for at in (0..self.cues.len())
            .rev()
            .filter(|&at| !forgotten[at])
            .take(ahead)
            .collect::<Vec<_>>()
        {
            forgotten[at] = true;
        }
        let orders = &mut self.orders;
        let mut at = 0;
        self.cues.retain(|cue| {
            let gone = forgotten[at];
            at += 1;
            if gone {
                forget(orders, cue);
            }
            !gone
        });
        self.count_open();
    }

    /// The cues showing with the playhead at `time`, oldest first: the
    /// same as before, while they're the same.
    pub fn showing(&mut self, time: f64) -> Showing {
        self.prune(time);
        let time = self.cue_time(time);
        let mut showing = self
            .cues
            .iter_mut()
            .take_while(|cue| cue.start <= time)
            .filter(|cue| cue.end.is_none_or(|end| end > time))
            .filter_map(|cue| cue.shows(time - cue.start));
        // How many show as before, and the first that doesn't.
        let mut same = 0;
        let other = loop {
            match showing.next() {
                Some(cue)
                    if self
                        .shown
                        .get(same)
                        .is_some_and(|shown| Arc::ptr_eq(shown, &cue)) =>
                {
                    same += 1;
                }
                other => break other,
            }
        };
        if other.is_some() || same < self.shown.len() {
            let before = self.shown[..same].iter().cloned();
            self.gathered.extend(before.chain(other).chain(showing));
            self.shown = Arc::from(&self.gathered[..]);
            self.gathered.clear();
        }
        self.shown.clone()
    }
}

/// The number of font `name` among `fonts`, from 0, it added if it's new;
/// none past 255 of them, as a span counts its text's from 1.
pub(crate) fn font_number(name: &str, fonts: &mut Vec<Arc<str>>) -> Option<u8> {
    let at = match fonts.iter().position(|font| &**font == name) {
        Some(at) => at,
        None if fonts.len() < usize::from(u8::MAX) => {
            fonts.push(name.into());
            fonts.len() - 1
        }
        None => return None,
    };
    u8::try_from(at).ok()
}

/// `spans` with neighbours of one style merged, after their looks changed.
pub(crate) fn merge_spans(spans: &mut Vec<Span>) {
    spans.dedup_by(|span, kept| {
        let same = Span {
            len: kept.len,
            ..*span
        } == *kept;
        if same {
            kept.len += span.len;
        }
        same
    });
}

/// A line built a character at a time, as libass lays it out: its lines
/// each without the spaces at their ends, empty ones kept, and runs of one
/// style merged; none if there's nothing but spaces.
pub(crate) struct TextBuilder {
    text: String,
    spans: Vec<Span>,
    /// How the last letter kept looks, or the first character, if none is
    /// yet.
    last: Option<Span>,
    /// Whether the line so far has more than spaces, and any line has.
    started: bool,
    any: bool,
    /// A line break is to go before what comes next.
    broken: bool,
    /// How long the text, its spans and the last span were before the
    /// spaces at the end of the line so far.
    before_spaces: Option<(usize, usize, usize)>,
    fonts: Vec<Arc<str>>,
}

impl TextBuilder {
    /// For text of about `bytes`.
    pub(crate) fn with_capacity(bytes: usize) -> Self {
        Self {
            text: String::with_capacity(bytes),
            spans: Vec::new(),
            last: None,
            started: false,
            any: false,
            broken: false,
            before_spaces: None,
            fonts: Vec::new(),
        }
    }

    /// The number of `font` among the line's, from 1, for a character's
    /// style; 0, the settings' font, past 255 of them.
    pub(crate) fn font(&mut self, font: &Arc<str>) -> u8 {
        if let Some(at) = self.fonts.iter().position(|known| known == font) {
            return u8::try_from(at + 1).unwrap_or(0);
        }
        let Ok(number) = u8::try_from(self.fonts.len() + 1) else {
            return 0;
        };
        self.fonts.push(font.clone());
        number
    }

    /// Where what's pushed next goes in its text, in bytes, so far.
    pub(crate) fn end(&self) -> usize {
        self.text.len()
    }

    /// `c`, styled as `style` says, its length aside.
    pub(crate) fn push(&mut self, c: char, style: Span) {
        self.last.get_or_insert(style);
        match c {
            '\n' => {
                self.end_line();
                self.broken = true;
            }
            ' ' if !self.started => {}
            _ => {
                if c == ' ' {
                    self.before_spaces.get_or_insert((
                        self.text.len(),
                        self.spans.len(),
                        self.spans.last().map_or(0, |span| span.len),
                    ));
                } else {
                    self.before_spaces = None;
                    if self.broken {
                        // Styled like the line after, so it doesn't split
                        // a run.
                        self.add('\n', style);
                        self.broken = false;
                    }
                    self.started = true;
                    self.any = true;
                    self.last = Some(style);
                }
                self.add(c, style);
            }
        }
    }

    /// The line so far without the spaces at its end, and its line break
    /// before it if it's empty, styled like the one before.
    fn end_line(&mut self) {
        if let Some((text, spans, len)) = self.before_spaces.take() {
            self.text.truncate(text);
            self.spans.truncate(spans);
            if let Some(span) = self.spans.last_mut() {
                span.len = len;
            }
        }
        if self.broken {
            self.add('\n', self.last.unwrap_or_default());
        }
        self.started = false;
    }

    fn add(&mut self, c: char, style: Span) {
        self.text.push(c);
        let span = Span {
            len: c.len_utf8(),
            ..style
        };
        match self.spans.last_mut() {
            Some(last)
                if Span {
                    len: last.len,
                    ..span
                } == *last =>
            {
                last.len += span.len;
            }
            _ => self.spans.push(span),
        }
    }

    /// The line, placed, lined up and styled so; none if it's nothing but
    /// spaces.
    pub(crate) fn finish(
        mut self,
        (placement, align): (Placement, Align),
        styled: Option<Styled>,
    ) -> Option<Text> {
        self.end_line();
        self.any.then_some(Text {
            text: self.text,
            spans: self.spans,
            placement,
            align,
            cue_box: None,
            text_box: None,
            styled,
            timed: None,
            size: 1.0,
            fonts: self.fonts,
        })
    }
}

#[cfg(test)]
#[path = "tests/cue.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/cue_properties.rs"]
pub(crate) mod properties;
