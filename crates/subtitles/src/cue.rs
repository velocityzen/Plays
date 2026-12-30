//! Cues: what a subtitle shows, and when it shows.
//!
//! Every format is read into the types of this module, so the code that draws
//! subtitles does not parse anything. A [`Cue`] has times and a
//! [`CueContent`], and a [`CueQueue`] keeps the cues around the playhead.
//!
//! The content of a cue has two kinds of items:
//!
//! - [`Text`]: rows of text with their styles, their alignment and their place
//!   on the picture.
//! - [`Bitmap`]: an image with its place on the picture.
//!
//! Some formats give a text more details:
//!
//! - `cue_box`: the box from the settings of a WebVTT cue, a TTML region, a
//!   CEA-708 window or MP4 timed text.
//! - `text_box`: the box that clips MP4 timed text, and its scrolling.
//! - `styled` and `Span::look`: the layout, colors and karaoke of an ASS or
//!   SSA script.
//! - `timed`: the source of a line that moves, fades or changes while it
//!   shows.
//!
//! `FEATURES.md` lists what is kept of each format.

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

/// The content of a cue: its texts and its images.
#[derive(Default)]
pub struct CueContent {
    /// Texts to draw, in the order of the source.
    pub texts: Vec<Text>,
    /// Images to draw, for bitmap subtitles.
    pub bitmaps: Vec<Bitmap>,
}

impl CueContent {
    /// Returns `true` if there are no texts and no images.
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

/// One block of subtitle text, with its styles and its place on the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    /// Words of the text, with `\n` between the rows.
    pub text: String,
    /// Styles of the parts of `text`, in order.
    ///
    /// Together, the spans cover the whole of `text`.
    pub spans: Vec<Span>,
    /// Vertical place of the text, if there is no `cue_box` and no `styled`.
    pub placement: Placement,
    /// Horizontal alignment of the rows, from the tags or the cue settings.
    pub align: Align,
    /// Box that places the text on the picture.
    ///
    /// It comes from the settings of a WebVTT cue, a TTML region, a CEA-708
    /// window or the box of MP4 timed text. If it is set, it replaces
    /// `placement`.
    pub cue_box: Option<CueBox>,
    /// Box that clips MP4 timed text, and in which the text can scroll.
    pub text_box: Option<Box<TextBox>>,
    /// Position, size and layout from an ASS or SSA script.
    ///
    /// `None` for text without a script.
    pub styled: Option<Styled>,
    /// Source of the text at each moment, if it moves, fades or changes.
    ///
    /// `None` if the text looks the same for as long as it shows.
    pub timed: Option<Arc<Timed>>,
    /// Factor on the text size from the settings, if file styles are on.
    ///
    /// It comes from the size of the first letter. The value is 1.0 unless the
    /// tags of the format change the size. ASS and SSA text does not use it,
    /// because the script gives the size.
    pub size: f32,
    /// Names of the fonts that [`Span::font`] refers to.
    ///
    /// They are drawn only if file styles are on.
    pub fonts: Vec<Arc<str>>,
}

impl Text {
    /// Returns the text without its drawings, for use as plain text.
    ///
    /// It also removes the spaces in place of the drawings, and the spaces at
    /// the start and end of the rows that had them. Returns `None` if only
    /// spaces are left.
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

    /// Returns how the text scrolls through its box.
    ///
    /// Returns `None` if it is not MP4 timed text that scrolls.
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

/// A part of a text in which all letters have the same style.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Span {
    /// Length of the part, in UTF-8 bytes.
    pub len: usize,
    /// Whether the letters are italic.
    pub italic: bool,
    /// Whether the letters are bold.
    pub bold: bool,
    /// Whether the letters are underlined.
    pub underline: bool,
    /// Whether the letters are struck out.
    pub strikeout: bool,
    /// Text color from the tags of a text without a script, as `0xRRGGBB`.
    ///
    /// It is drawn only if file styles are on. `None` means the color from the
    /// settings.
    pub color: Option<u32>,
    /// Background color from the classes and styles of the file, as
    /// `0xRRGGBBAA`.
    ///
    /// It is drawn only if file styles are on. `None` means no background from
    /// the file.
    pub background: Option<u32>,
    /// Colors, outline and other details from an ASS or SSA script.
    ///
    /// `None` for text without a script.
    pub look: Option<Look>,
    /// Number of the font in [`Text::fonts`], counted from 1.
    ///
    /// 0 means the font from the settings, or the font of the line if the text
    /// has a script. A text can name at most 255 fonts, and the parts in any
    /// further font also have 0.
    pub font: u8,
}

/// The look of a part of a line, as an ASS or SSA script gives it.
///
/// All colors are `0xRRGGBBAA`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Color of the letters.
    pub fill: u32,
    /// Color of the letters of a karaoke syllable before it is sung.
    pub secondary: u32,
    /// Color of the outline, or of the box for BorderStyle 3.
    pub outline: u32,
    /// Color of the shadow, or of the box behind the line for BorderStyle 4.
    pub shadow: u32,
    /// Whether the letters are underlined.
    pub underline: bool,
    /// Whether the letters are struck out.
    pub strikeout: bool,
    /// State of the karaoke syllable that this part belongs to.
    ///
    /// `None` if the part is not in a syllable, or if the syllable is already
    /// sung.
    pub karaoke: Option<Karaoke>,
    /// Width of the outline, across and down, in the units of
    /// [`Styled::borders`].
    ///
    /// For a box, it is how far the box extends around the letters.
    pub outline_width: [f32; 2],
    /// Distance of the shadow, across and down, in the units of
    /// [`Styled::borders`].
    pub shadow_offset: [f32; 2],
    /// Extra space after each letter, in script units.
    ///
    /// It is the `Spacing` of the style or the value of `\fsp`, multiplied by
    /// `\fscx`.
    pub spacing: f32,
    /// Rotation, slant and stretch of the letters.
    pub turn: Turn,
    /// Strength of the Gaussian blur (`\blur`), from 0 to 100, in the units of
    /// [`Styled::blurs`].
    ///
    /// The standard deviation of the blur is about 0.85 times this value. The
    /// blur applies to the outline and the shadow, or to the letters if there
    /// is no outline.
    pub blur: f32,
    /// Number of passes of the 3x3 blur (`\be`), at most 127.
    ///
    /// These passes run after `blur`, on the same parts.
    pub be: u8,
    /// Height of the letters, in script units.
    ///
    /// It is the value of `\fs` multiplied by `\fscy`. The height is the sum
    /// of the Windows ascent and descent of the font.
    pub size: f32,
}

/// Rotation, slant and stretch of a part of a line.
///
/// The part turns around the `\org` point of its line. Without one, it turns
/// around the alignment point of the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Rotation around the x, y and z axes, in degrees.
    ///
    /// The values come from `\frx`, `\fry` and `\frz`. The default for z is
    /// the `Angle` of the style.
    pub angles: [f32; 3],
    /// Slant of the letters, across and down.
    ///
    /// The first value is the shift across for each pixel down (`\fax`). The
    /// second value is the shift down for each pixel across (`\fay`).
    pub slant: [f32; 2],
    /// Factor on the width of the letters, relative to their height.
    ///
    /// It is `\fscx` divided by `\fscy`.
    pub stretch: f32,
}

impl Turn {
    /// No rotation, no slant and no stretch.
    pub const NONE: Self = Self {
        angles: [0.0; 3],
        slant: [0.0; 2],
        stretch: 1.0,
    };
}

/// What is drawn around the letters of a line, from the `BorderStyle` of its
/// style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BorderStyle {
    /// An outline and a shadow, for 1 and for all values other than 3 and 4.
    #[default]
    Outline,
    /// A box in the outline color behind each run of letters, and the shadow
    /// of the box, for 3.
    Box,
    /// An outline, and one box in the shadow color behind the whole line, for
    /// 4.
    ///
    /// The box extends around the line by the shadow distance. There is no
    /// shadow.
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

/// The state of a karaoke syllable that is not completely sung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Karaoke {
    /// A syllable that is not started yet.
    Due(Syllable),
    /// A syllable that is partly sung at the moment that is drawn.
    Singing(Singing),
}

/// A karaoke syllable, or a part of one, with its times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Syllable {
    /// Start of the syllable, in milliseconds from the start of the cue.
    pub at: i32,
    /// Duration of the syllable, in milliseconds.
    ///
    /// If it is negative, the syllable is sung at once.
    pub length: i32,
    /// How the syllable changes when it is sung.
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

/// How a karaoke syllable changes when it is sung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KaraokeEffect {
    /// The whole syllable changes color when it starts (`\k`).
    Switch,
    /// The new color fills the syllable from the left while it is sung (`\kf`
    /// and `\K`).
    Sweep,
    /// The whole syllable changes color when it starts, and only then gets its
    /// outline (`\ko`).
    Outline,
}

/// How much of a karaoke syllable is sung at the moment that is drawn.
///
/// The sung part has the fill color. The rest has the secondary color until
/// the syllable ends, and so do the parts of the syllable on later rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Singing {
    /// Part of the first row that is sung, from the left, in the range 0 to 1.
    pub part: f32,
    /// Whether the part that is not sung yet has its outline.
    pub outlined: bool,
}

/// The position, size and layout of a line, as an ASS or SSA script gives
/// them.
///
/// Positions and sizes are in the units of the script, on its `canvas`.
#[derive(Clone, Debug, PartialEq)]
pub struct Styled {
    /// Width and height of the canvas of the script, in script units.
    ///
    /// The canvas covers the whole picture.
    pub canvas: (f32, f32),
    /// Alignment, numbered as on a numeric keypad: from 1 for bottom left to 9
    /// for top right.
    pub alignment: u8,
    /// Left, right and vertical margins, in script units.
    pub margins: [f32; 3],
    /// Position of the alignment point, from `\pos` or `\move`.
    ///
    /// `None` if the alignment and the margins place the line.
    pub position: Option<(f32, f32)>,
    /// Point that the line turns around, from the first `\org`.
    ///
    /// `None` for the alignment point of the line.
    pub origin: Option<(f32, f32)>,
    /// Name of the font of the first letter.
    pub font: Arc<str>,
    /// Height of the letters, in script units.
    pub size: f32,
    /// Size of the picture in the units of the outlines and shadows.
    ///
    /// It is the canvas if the script scales the outlines with it. `None`
    /// means that the units are pixels of the video.
    pub borders: Option<(f32, f32)>,
    /// Size of the picture in the units of the blurs, from `LayoutResX` and
    /// `LayoutResY`.
    ///
    /// `None` means that the units are pixels of the video.
    pub blurs: Option<(f32, f32)>,
    /// What is drawn around the letters.
    pub border_style: BorderStyle,
    /// Whether the font adjusts the space between pairs of letters (kerning).
    pub kerning: bool,
    /// Color encoding that the colors of the script were chosen for, from its
    /// `YCbCr Matrix`.
    ///
    /// `None` means that the colors are drawn as written.
    pub ycbcr: Option<YCbCr>,
    /// Fonts that come with the script or with its file, if there are any.
    pub fonts: Option<Arc<Fonts>>,
    /// Factor on the height from `\fscy` of the first letter, at most 1000.
    ///
    /// `size` already includes it. The drawings are scaled by it, and the
    /// boxes of BorderStyle 3 are scaled by it a second time, as in VSFilter.
    pub scale: f32,
    /// Rectangle that clips the line, if there is one.
    pub clip: Option<Clip>,
    /// Drawing that clips the line, from its first `\clip` or `\iclip` with a
    /// drawing.
    ///
    /// It applies in addition to `clip`.
    pub shape_clip: Option<ShapeClip>,
    /// Drawings in the text, in order.
    pub drawings: Vec<Drawn>,
    /// Sizes of the spaces and line breaks in rows without letters, row by
    /// row.
    pub blanks: Vec<Blank>,
    /// Whether the line is laid out as one paragraph, in the direction of its
    /// first letter.
    ///
    /// It is `true` if the encoding of the style or `\fe` is -1. If it is
    /// `false`, each run of letters with one look is laid out on its own, and
    /// the runs go from left to right.
    pub one_paragraph: bool,
    /// How the line wraps into rows.
    pub wrap: Wrap,
    /// Layer of the line.
    ///
    /// It is drawn over the lines on lower layers. Only lines on the same
    /// layer are moved out of the way of each other.
    pub layer: i32,
    /// Number of the line in its track (`ReadOrder`).
    ///
    /// The lines on one layer are drawn in this order.
    pub read_order: Option<i32>,
    /// Whether the line is moved if it overlaps other lines on its layer.
    ///
    /// A moved line keeps its place while it shows. The value is `false` for a
    /// line with `\pos`, `\move`, `\t` or `\org`, and for a line that scrolls.
    pub collides: bool,
    /// Whether the line keeps the size from the script and ignores the size
    /// from the settings.
    ///
    /// It is `true` for a line that `\pos` or `\move` places, because another
    /// size does not fit its place. It is also `true` if most lines of its
    /// style are placed in this way, as in karaoke.
    pub script_sized: bool,
    /// Movement from a `Banner` or `Scroll` effect, if the line has one.
    pub scroll: Option<Box<Scroll>>,
}

/// The fonts that a subtitle track brings.
///
/// They come from the `[Fonts]` section of the script and from the attachments
/// of the file. The names of the fonts get a prefix, so that only the text of
/// this track finds them. [`Fonts::named`] gives the name with the prefix.
///
/// A renderer calls [`Fonts::take`] to add the fonts to its text system. At
/// most 256 MiB of fonts are kept, and the rest are left out.
pub struct Fonts {
    pending: Mutex<Vec<Vec<u8>>>,
    /// The names its faces are found by, in lower case, and the names
    /// they're found by instead.
    names: HashMap<String, String>,
    /// Its file's, which the file's other tracks share.
    then: Option<Arc<Fonts>>,
}

impl Fonts {
    /// Creates a set from the contents of font files, followed by the fonts of
    /// `then`.
    ///
    /// Returns `then` if `fonts` is empty. A file that is not a font is kept
    /// unchanged, so that the text system can report it.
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

    /// Takes the font files that nobody took before, first its own and then
    /// those that follow.
    ///
    /// Each font is returned only once, so a second call returns an empty
    /// list.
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

    /// Returns these fonts, followed by the fonts of `file`.
    ///
    /// The new set gets the fonts of this set that nobody took yet. A later
    /// call to [`Fonts::take`] on this set does not return them.
    pub fn chain(&self, file: Option<Arc<Self>>) -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(self.take_own()),
            names: self.names.clone(),
            then: match &self.then {
                Some(then) => Some(then.chain(file)),
                None => file,
            },
        })
    }

    /// Returns the prefixed name of the font `name`, to use in place of
    /// `name`.
    ///
    /// The search ignores the case of ASCII letters. It looks in these fonts
    /// first, and then in the fonts that follow. Returns `None` if no font has
    /// the name.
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
const MAX_FONTS: usize = 256 << 20;

/// The faces of the font files `fonts`, each with its names prefixed for
/// its family's faces among them, and what names they're found by
/// instead: the same faces of a family are named the same, however often
/// and with whichever others they're brought, to be added once. A file
/// that holds no font is as it was, for the text system to say it won't
/// load; a face whose names won't fit with a prefix is left out, and so
/// is what would take them past `MAX_FONTS`.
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
        let fits = kept + bytes.len() <= MAX_FONTS;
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

/// The movement of a line with a `Banner` or `Scroll` effect.
///
/// The line moves by one script unit in each `delay`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    /// Direction of the movement.
    pub direction: ScrollDirection,
    /// Top and bottom of the area in which a line that moves up or down shows,
    /// in script units.
    ///
    /// Both are 0 for a banner.
    pub between: [f32; 2],
    /// Time for one script unit, in milliseconds.
    pub delay: i32,
    /// Size of the picture along the movement, in layout pixels.
    ///
    /// It is `LayoutResX` for a banner and `LayoutResY` for a scroll. `None`
    /// means the size of the video.
    pub layout: Option<f32>,
    /// Time since the movement started, in milliseconds.
    pub since: i64,
}

/// The box of MP4 timed text, which clips the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox {
    /// Left, top, right and bottom of the box, as fractions of the picture
    /// size.
    pub rect: [f32; 4],
    /// How the text scrolls through the box, or `None` if it does not move.
    pub marquee: Option<Marquee>,
}

/// The scrolling of MP4 timed text through its box.
///
/// The text moves in from outside the box, stays at its place for `delay`, and
/// moves out. All of it happens at an even speed while the sample shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marquee {
    /// Direction of the movement.
    ///
    /// Text that moves up enters from the bottom, and text that moves left
    /// enters from the right.
    pub direction: ScrollDirection,
    /// Whether the text scrolls in, and whether it scrolls out.
    pub scrolls: (bool, bool),
    /// Time that the text stays still, as a fraction of the time of the
    /// sample.
    pub delay: f32,
    /// Time that the sample shows, in seconds.
    pub length: f32,
    /// Start of the cue in its sample, as a fraction of the time of the
    /// sample.
    pub from: f32,
    /// Moment that is drawn, as a fraction of the time of the sample.
    pub at: f32,
}

impl Marquee {
    /// Returns a copy for the moment `since` milliseconds after the start of
    /// the cue.
    #[must_use]
    pub fn at(self, since: i64) -> Self {
        let at = self.from + since as f32 / 1000.0 / self.length;
        Self {
            at: at.clamp(0.0, 1.0),
            ..self
        }
    }

    /// Returns the distance of the text from its place, in the direction of
    /// the movement.
    ///
    /// `into` is the distance from the start to the place, and `out_of` is the
    /// distance from the place to the end. Both have the same unit as the
    /// result.
    ///
    /// The result goes from `-into` to 0 while the text scrolls in. It is 0
    /// while the text stays still, and it goes from 0 to `out_of` while the
    /// text scrolls out.
    pub fn offset(&self, (into, out_of): (f32, f32)) -> f32 {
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

/// The direction in which text scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollDirection {
    /// To the left, from the right side.
    Left,
    /// To the right, from the left side.
    Right,
    /// Up, from the bottom.
    Up,
    /// Down, from the top.
    Down,
}

impl ScrollDirection {
    /// Returns `true` if the text scrolls left or right.
    pub fn is_across(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

impl Scroll {
    /// Returns how far the line has moved, in script units.
    ///
    /// `canvas` is the size of the script canvas along the movement. `video`
    /// is the size of the video in the same direction, in pixels. The function
    /// uses `video` only if the script has no layout size, and uses `canvas`
    /// if `video` is `None`.
    pub fn shift(&self, canvas: f32, video: Option<f32>) -> f32 {
        let layout = self.layout.or(video).unwrap_or(canvas);
        let scale = f64::from(layout) / f64::from(canvas);
        let pixels = (f64::from(self.delay) / scale).max(1.0) as i32;
        let delay = f64::from(pixels) * scale;
        (self.since as f64 / delay) as f32
    }
}

/// How a line that is too long for its margins wraps into rows.
///
/// The value comes from `WrapStyle` or `\q`. A line wraps at spaces, and a
/// word that is too long gets a row of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Wrap {
    /// Rows of similar width, with the wider rows above (0).
    #[default]
    Even,
    /// As many words in each row as fit (1).
    Full,
    /// No wrapping, only the line breaks of the text (2).
    Never,
    /// Rows of similar width, with the wider rows below (3).
    EvenBelow,
}

/// A rectangle on the script canvas that clips a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    /// Left, top, right and bottom, in script units.
    pub rect: [f32; 4],
    /// Whether the line shows only outside the rectangle.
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

/// A drawing that clips a line.
///
/// The drawing is in script units on the canvas. The position, rotation and
/// size of the line do not change it.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeClip {
    /// Shape that clips the line.
    pub drawing: Arc<Drawing>,
    /// Whether the line shows only outside the shape.
    pub inverse: bool,
}

/// A drawing in the text of a line, which is laid out as one letter.
///
/// The letter is as wide as the drawing, and it stands on the baseline. The
/// text has a no-break space in its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// Position of the no-break space in the text, in bytes.
    pub at: usize,
    /// Shape to draw.
    pub drawing: Arc<Drawing>,
    /// Distance of the bottom of the drawing below the baseline (`\pbo`), in
    /// script units.
    pub lowered: f32,
}

/// A space or a line break in a row that has no letters.
///
/// It gives the height of the row. The text itself has only the line break of
/// such a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blank {
    /// Number of the row between the line breaks of the text, counted from 0.
    pub part: usize,
    /// Whether this is a space and not a line break.
    ///
    /// A row without spaces is half as tall as a row with them.
    pub space: bool,
    /// Number of the font, as in [`Span::font`].
    pub font: u8,
    /// Height of the letters, as in [`Look::size`].
    pub size: f32,
    /// Width of the outline, as in [`Look::outline_width`].
    pub outline_width: [f32; 2],
}

/// The space a drawing has in its line's text.
pub(crate) const DRAWN: char = '\u{a0}';

/// Horizontal alignment of the rows of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    /// Rows start at the same left edge.
    Left,
    /// Rows are centered, which is the default.
    #[default]
    Center,
    /// Rows end at the same right edge.
    Right,
}

/// Vertical place of a text on the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Placement {
    /// At the bottom, which is the default.
    #[default]
    Bottom,
    /// In the middle.
    Middle,
    /// At the top.
    Top,
}

/// An image with its place on the picture.
#[derive(Clone)]
pub struct Bitmap {
    /// Pixels of the image.
    pub image: Image,
    /// Left, top, width and height, as fractions of the size of the picture.
    ///
    /// If `fitted` is set, they are fractions of the size of the canvas.
    pub rect: [f32; 4],
    /// Width of the canvas divided by its height, if the canvas keeps its
    /// shape.
    ///
    /// Such a canvas is as tall as the picture and is centered across it.
    /// `None` means that the canvas is stretched over the whole picture.
    pub fitted: Option<f32>,
}

impl Bitmap {
    /// Returns the left, top, width and height of the image, as fractions of
    /// the picture size.
    ///
    /// `aspect` is the width of the picture divided by its height, as decoded
    /// and before any rotation. If the canvas is wider than the picture, the
    /// result can go outside the range 0 to 1.
    pub fn rect_on(&self, aspect: f32) -> [f32; 4] {
        let Some(canvas) = self.fitted else {
            return self.rect;
        };
        let [left, width] = fit::across(canvas, aspect);
        let [x, y, w, h] = self.rect;
        [left + x * width, y, w * width, h]
    }
}

/// A subtitle and the time at which it shows.
///
/// All times are in seconds on the timeline of the media.
pub struct Cue {
    /// Start time, in seconds.
    pub start: f64,
    /// End time, in seconds.
    ///
    /// `None` means that the cue shows until the next one starts. Bitmap
    /// subtitles often end in this way.
    pub end: Option<f64>,
    /// What the cue shows, or `None` for a cue that only clears the screen.
    pub content: Option<Arc<CueContent>>,
    /// What it showed last, and when.
    shown: Option<(When, Arc<CueContent>)>,
}

/// When a cue shows as it does: so many milliseconds in, if it has lines
/// that move, fade or change, and with so many karaoke syllables sung, if
/// it has any.
type When = (Option<i64>, Option<usize>);

impl Cue {
    /// Creates a cue that shows `content` from `start` to `end`, in seconds.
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

/// The contents of all cues that show at one moment, with the oldest first.
pub type Showing = Arc<[Arc<CueContent>]>;

/// Returns `true` if both lists have the same cues, so that a picture of the
/// one is also a picture of the other.
///
/// This compares the pointers and not the contents. A cue that shows for some
/// time keeps its pointer.
pub fn same_cues(some: &[Arc<CueContent>], others: &[Arc<CueContent>]) -> bool {
    some.len() == others.len() && some.iter().zip(others).all(|(a, b)| Arc::ptr_eq(a, b))
}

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

/// How the times of the cues of a track relate to the time of the playhead.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CueTiming {
    /// Delay of the subtitles, in seconds.
    ///
    /// A negative value shows them earlier. The delay applies after the speed.
    pub delay: f64,
    /// What cues' times are multiplied by to show: other than 1 for those
    /// timed for a video of another frame rate. More than 0.
    speed: f64,
}

impl Default for CueTiming {
    fn default() -> Self {
        Self {
            delay: 0.0,
            speed: 1.0,
        }
    }
}

impl CueTiming {
    /// Sets the factor that the times of the cues are multiplied by.
    ///
    /// Use it for subtitles that were timed for a video with another frame
    /// rate. If `speed` is not a finite number above 0, the factor becomes 1.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = if speed > 0.0 && speed.is_finite() {
            speed
        } else {
            1.0
        };
    }

    /// Converts a time of the playhead to a time on the timeline of the cues,
    /// in seconds.
    ///
    /// It takes the delay and the speed into account.
    pub fn cue_time(&self, time: f64) -> f64 {
        (time - self.delay) / self.speed
    }
}

/// The cues of one subtitle track around the playhead.
///
/// Add cues with [`CueQueue::queue`] or [`CueQueue::push`] while the media is
/// decoded. Then call [`CueQueue::showing`] for each frame.
///
/// The queue keeps the cues up to 60 seconds before and after the playhead,
/// and at most 20,000 cues. A seek does not remove them, because the decoder
/// does not always read them again.
pub struct CueQueue {
    /// When the cues show, for the time of the playhead.
    pub timing: CueTiming,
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
            timing: CueTiming::default(),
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
    /// Removes all cues, for example when another track is selected.
    pub fn clear(&mut self) {
        self.cues.clear();
        self.orders.clear();
        self.open = 0;
    }

    /// Tells the queue that the playhead moved from `from` to `to`, in
    /// seconds.
    ///
    /// After a seek forward, the queue does not know when a cue without an end
    /// stops. Such a cue then ends at `from`, or at its own start if that is
    /// later.
    pub fn seeked(&mut self, from: f64, to: f64) {
        let (from, to) = (self.timing.cue_time(from), self.timing.cue_time(to));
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

    /// Adds cues that were decoded while the playhead was at `time`, in
    /// seconds.
    ///
    /// It also removes the cues that are too far from the playhead, as
    /// [`CueQueue::prune`] does.
    pub fn queue(&mut self, time: f64, cues: impl IntoIterator<Item = Cue>) {
        self.prune(time);
        for cue in cues {
            self.push(cue);
        }
        self.keep_most(self.timing.cue_time(time));
    }

    /// Adds one cue.
    ///
    /// Earlier cues without an end now end at the start of this cue. If the
    /// cue is already in the queue, for example after a seek back, only its
    /// end is updated. Script lines with a `ReadOrder` that is already in the
    /// queue are ignored.
    ///
    /// A cue without content ends the earlier cues and is not kept.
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

    /// Removes the cues that are too far from the playhead at `time`, in
    /// seconds.
    ///
    /// It removes the cues that ended more than 60 seconds ago and those that
    /// start more than 60 seconds ahead. If more than 20,000 cues are left, it
    /// removes the ones that ended first, and then the ones that start last.
    pub fn prune(&mut self, time: f64) {
        let time = self.timing.cue_time(time);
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

    /// Returns what shows when the playhead is at `time`, in seconds, with the
    /// oldest first.
    ///
    /// While nothing changes, it returns the same `Arc`, so a caller can
    /// compare pointers to see if it must draw again. It also removes the cues
    /// that are too far from the playhead.
    pub fn showing(&mut self, time: f64) -> Showing {
        self.prune(time);
        let time = self.timing.cue_time(time);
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
