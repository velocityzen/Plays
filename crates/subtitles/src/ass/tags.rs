//! The override tags of ASS lines, such as `{\c&H0000FF&}` and
//! `{\an7\pos(20,30)}`.
//!
//! A line is read once into its words and the actions of its tags. If the line
//! moves, fades or changes while it shows, both are kept, and its look is
//! calculated for each moment.

use std::iter::Peekable;
use std::slice;
use std::sync::Arc;

use super::dialogue::Dialogue;
use super::drawing::Drawing;
use super::script::{CANVAS, Script, Style, from_legacy, scale};
use crate::cue::{
    Align, Blank, BorderStyle, Clip, DRAWN, Drawn, Fonts, Karaoke, KaraokeEffect, Look, Placement,
    Scroll, ShapeClip, Span, Styled, Syllable, Text, TextBuilder, Turn, Wrap, merge_spans,
};
use crate::ycbcr::YCbCr;

/// The fill of a line without a script, as 0xRRGGBB: libass's default
/// style's.
const WHITE: u32 = 0x00ff_ffff;

/// The override tags known, longest first, so each is told from those it
/// starts with (`\bord` from `\b`). Those not read here are skipped.
const TAGS: &[&str] = &[
    "iclip", "alpha", "xbord", "ybord", "xshad", "yshad", "fscx", "fscy", "bord", "shad", "blur",
    "clip", "fade", "move", "pos", "org", "fsc", "fsp", "frx", "fry", "frz", "fad", "pbo", "an",
    "fn", "fs", "fr", "fe", "fax", "fay", "be", "kf", "ko", "kt", "1c", "2c", "3c", "4c", "1a",
    "2a", "3a", "4a", "b", "i", "u", "s", "c", "a", "k", "K", "q", "r", "t", "p",
];

/// `k` of the way from `from` to `to`.
fn toward(from: f32, to: f32, k: f32) -> f32 {
    from * (1.0 - k) + to * k
}

/// The most a line's outline is wide, or its shadow is off it, on
/// `canvas`: as wide as the canvas, which a wider one covers, or a further
/// one leaves, all the same.
fn reach(canvas: (f32, f32)) -> f32 {
    canvas.0.max(canvas.1)
}

/// A byte `k` of the way from `from` to `to`, as libass rounds it: down.
fn toward_byte(from: u8, to: u8, k: f32) -> u8 {
    toward(f32::from(from), f32::from(to), k) as u8
}

/// A number as libass reads a tag's: a sign, digits, a fraction and an
/// exponent, as far as they go, 0 without any, no further than an `f32`
/// goes.
fn float(arg: &str) -> f32 {
    double(arg).clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
}

/// A point's number, as libass reads a tag's, no further than an i32
/// goes, as libass reads a rectangle's and a drawing's: a point further
/// is off any picture all the same, and one near the most an f32 holds
/// would be past it once scaled to the picture.
fn coordinate(arg: &str) -> f32 {
    double(arg).clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as f32
}

/// A number as libass reads a tag's, as a double.
fn double(arg: &str) -> f64 {
    let arg = arg.trim_start();
    arg[..double_len(arg)].parse::<f64>().unwrap_or(0.0)
}

/// How long the number `arg` starts with is, as libass reads one: a
/// sign, digits, a fraction and an exponent, as far as they go.
pub(super) fn double_len(arg: &str) -> usize {
    let bytes = arg.as_bytes();
    let digits = |from: usize| {
        from + bytes.get(from..).map_or(0, |rest| {
            rest.iter().take_while(|b| b.is_ascii_digit()).count()
        })
    };
    let mut end = digits(usize::from(matches!(bytes.first(), Some(b'+' | b'-'))));
    if bytes.get(end) == Some(&b'.') {
        end = digits(end + 1);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let signed = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let exponent = digits(signed);
        if exponent > signed {
            end = exponent;
        }
    }
    end
}

/// A whole number of `value`, as libass makes one: towards 0, and the
/// least there is if it's past what an `i32` holds.
pub(super) fn dtoi32(value: f64) -> i32 {
    if value <= f64::from(i32::MIN) || value >= f64::from(i32::MAX) + 1.0 {
        i32::MIN
    } else {
        value as i32
    }
}

/// A whole number as libass reads a tag's: a sign and digits as far as
/// they go, no further than an `i32` goes; none without digits.
fn int(arg: &str) -> Option<i32> {
    let arg = arg.trim_start();
    let (negative, digits) = match arg.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, arg.strip_prefix('+').unwrap_or(arg)),
    };
    let digits = digits.bytes().take_while(u8::is_ascii_digit);
    let (count, magnitude) = digits.fold((0, 0_i64), |(count, n), digit| {
        let n = n.saturating_mul(10).saturating_add(i64::from(digit - b'0'));
        (count + 1, n)
    });
    let n = if negative { -magnitude } else { magnitude };
    (count > 0).then(|| n.clamp(i32::MIN.into(), i32::MAX.into()) as i32)
}

/// A whole number a tag gives, a time in milliseconds say: 0 if it
/// isn't one.
fn whole(arg: &str) -> i64 {
    i64::from(int(arg).unwrap_or(0))
}

/// A color or alpha as libass reads a tag's: past any `&`s and capital
/// `H`s, hex digits as far as they go, no further than an `i32` goes, 0
/// without any.
fn hex(arg: &str) -> u32 {
    let arg = arg.trim_start_matches(['&', 'H']).trim_start();
    let (negative, digits) = match arg.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, arg.strip_prefix('+').unwrap_or(arg)),
    };
    let digits = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
        .unwrap_or(digits);
    let magnitude = digits
        .chars()
        .map_while(|c| c.to_digit(16))
        .fold(0_i64, |n, digit| {
            n.saturating_mul(16).saturating_add(i64::from(digit))
        });
    let n = if negative { -magnitude } else { magnitude };
    n.clamp(i32::MIN.into(), i32::MAX.into()) as i32 as u32
}

/// A color a tag gives, `&HBBGGRR&`, as 0xRRGGBB00.
fn rgb(arg: &str) -> u32 {
    let [red, green, blue, _] = hex(arg).to_le_bytes();
    u32::from_be_bytes([red, green, blue, 0])
}

/// An alpha a tag gives, `&HAA&`, as ASS writes it: 0 for opaque.
fn alpha(arg: &str) -> u8 {
    hex(arg).to_le_bytes()[0]
}

/// `color` faded by `fade`, as ASS writes alphas: 0 not at all, 255 out
/// of sight.
fn faded(color: u32, fade: u8) -> u32 {
    let alpha = 255 - (color & 0xff);
    let fade = u32::from(fade);
    let alpha = alpha + fade - (alpha * fade + 0x7f) / 0xff;
    (color & 0xffff_ff00) | (255 - alpha.min(255))
}

/// How the line reads so far: what the next character looks like.
#[derive(Clone, Debug, PartialEq)]
struct State {
    italic: bool,
    bold: bool,
    look: Look,
    font: Arc<str>,
    size: f32,
    /// `\fscx` and `\fscy`, 1 for 100%, a thousand at most.
    scale: [f32; 2],
    /// `\fsp`, before `\fscx`, as far as a point goes.
    spacing: f32,
    /// `\frx`, `\fry` and `\frz`, in degrees.
    angles: [f32; 3],
    /// `\fax` and `\fay`.
    slant: [f32; 2],
}

impl State {
    /// How a letter looks in it, in a karaoke `syllable` if it's in one:
    /// set apart by its spacing times `\fscx`, turned and slanted, stretched
    /// by its scales, a thousand times at most either way, and, as libass
    /// skips it, not drawn if either scale is none: as wide as nothing then
    /// if it's `\fscx`, and as that makes it if it's `\fscy`.
    fn letter(&self, syllable: Option<Syllable>) -> Look {
        let [across, _] = self.scale;
        let stretch = (across / line_scale(self)).clamp(1e-3, 1e3);
        let mut look = Look {
            karaoke: syllable.map(Karaoke::Due),
            spacing: self.spacing * across,
            turn: Turn {
                angles: self.angles,
                slant: self.slant,
                stretch,
            },
            size: self.size * line_scale(self),
            ..self.look
        };
        if self.scale.contains(&0.0) {
            for color in [
                &mut look.fill,
                &mut look.secondary,
                &mut look.outline,
                &mut look.shadow,
            ] {
                *color &= 0xffff_ff00;
            }
        }
        look
    }

    /// As `style` has it, its outline and shadow reaching no further
    /// than `canvas` lets them.
    fn of_on(style: &Style, canvas: (f32, f32)) -> Self {
        let mut state = Self::of(style);
        let most = reach(canvas);
        let look = &mut state.look;
        look.outline_width = look.outline_width.map(|width| width.clamp(0.0, most));
        look.shadow_offset = look.shadow_offset.map(|offset| offset.clamp(-most, most));
        state
    }

    fn of(style: &Style) -> Self {
        Self {
            italic: style.italic,
            bold: style.bold,
            look: Look {
                fill: style.fill,
                secondary: style.secondary,
                outline: style.outline_color,
                shadow: style.shadow_color,
                underline: style.underline,
                strikeout: style.strikeout,
                karaoke: None,
                outline_width: [style.outline; 2],
                shadow_offset: [style.shadow; 2],
                spacing: 0.0,
                turn: Turn::NONE,
                blur: 0.0,
                be: 0,
                size: style.size,
            },
            font: style.font.clone(),
            size: style.size,
            scale: style.scale,
            spacing: style.spacing,
            angles: [0.0, 0.0, style.angle],
            slant: [0.0; 2],
        }
    }
}

/// A moment in the time that a line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// Time since the start of the line, in milliseconds.
    pub since: i64,
    /// Time that the line shows in total, in milliseconds.
    pub duration: i64,
}

impl Moment {
    /// The start of a line that shows for an unknown time.
    pub const START: Self = Self {
        since: 0,
        duration: i32::MAX as i64,
    };

    /// Creates a moment from times in seconds.
    ///
    /// `since` is the time since the start of the line. `duration` is the time
    /// that the line shows, or `None` if it is not known.
    pub fn new(since: f64, duration: Option<f64>) -> Self {
        let milliseconds =
            |seconds: f64| (seconds * 1000.0).floor().clamp(0.0, f64::from(i32::MAX)) as i64;
        Self {
            since: milliseconds(since),
            duration: duration.map_or(Self::START.duration, milliseconds),
        }
    }
}

/// One of a line's four colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Fill,
    Secondary,
    Outline,
    Shadow,
}

impl Slot {
    const ALL: [Self; 4] = [Self::Fill, Self::Secondary, Self::Outline, Self::Shadow];

    fn of(self, look: &Look) -> u32 {
        match self {
            Self::Fill => look.fill,
            Self::Secondary => look.secondary,
            Self::Outline => look.outline,
            Self::Shadow => look.shadow,
        }
    }

    fn of_mut(self, look: &mut Look) -> &mut u32 {
        match self {
            Self::Fill => &mut look.fill,
            Self::Secondary => &mut look.secondary,
            Self::Outline => &mut look.outline,
            Self::Shadow => &mut look.shadow,
        }
    }
}

/// Which ways a width or an offset goes: `\bord` and `\shad` set both,
/// `\xbord` and `\xshad` across, `\ybord` and `\yshad` down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axes {
    Both,
    Across,
    Down,
}

impl Axes {
    /// Where they are in a pair: across, then down.
    fn at(self) -> std::ops::Range<usize> {
        match self {
            Self::Both => 0..2,
            Self::Across => 0..1,
            Self::Down => 1..2,
        }
    }
}

/// A tag that can change as the line shows, `\t` taking it there over
/// time: what it sets, or none for back as the line's style has it.
#[derive(Clone, Debug, PartialEq)]
enum Change {
    Size(Option<f32>),
    /// `\fs+n` and `\fs-n`: the size by `n` tenths more or less.
    Grow(f32),
    Outline(Axes, Option<f32>),
    Shadow(Axes, Option<f32>),
    /// `\fscx` and `\fscy` as fractions; `\fsc` both back as the style has
    /// them.
    Scale(Axes, Option<f32>),
    Spacing(Option<f32>),
    /// `\frx`, `\fry` or `\frz`: around which axis, 0 to 2, in degrees.
    Turn(usize, Option<f32>),
    /// `\fax` or `\fay`: across, 0, or down, 1.
    Slant(usize, Option<f32>),
    /// `\blur` and `\be`, as written.
    Blur(Option<f32>),
    Be(Option<f32>),
    /// A color's red, green and blue, as 0xRRGGBB00.
    Color(Slot, Option<u32>),
    /// A color's alpha, or all four's, as ASS writes it: 0 for opaque.
    Alpha(Option<Slot>, Option<u8>),
    /// Its rectangle as written, corners in either order.
    Clip(Clip),
}

/// A tag that changes how what follows looks and can't change as the line
/// shows.
#[derive(Clone, Debug, PartialEq)]
enum Set {
    Italic(bool),
    Bold(bool),
    Underline(bool),
    Strikeout(bool),
    Font(Arc<str>),
    /// `\k`, `\kf`, `\K` or `\ko`: a karaoke syllable starts, so many
    /// milliseconds long.
    Sing(KaraokeEffect, i32),
    /// `\kt`: the next starts so many milliseconds into the line.
    SingFrom(i32),
}

/// What a line's words and tags do, in order.
#[derive(Clone, Debug, PartialEq)]
enum Op {
    /// The words up to here, a byte offset into the line's, look as the
    /// line does now.
    Words(usize),
    /// `\r`: back to the line's style, or to the one in its script named.
    Reset(Option<Box<State>>),
    Set(Set),
    Change(Change),
    /// `\t`: its changes, from how the line was before toward how they set
    /// it, from its first time to its second (to its end if 0), faster or
    /// slower as `accel` says.
    Transition {
        times: (i64, i64),
        accel: f32,
        changes: Box<[Change]>,
    },
}

/// Where `\pos` or `\move` puts the line.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Position {
    At((f32, f32)),
    /// At the first point till the first time, at the second from the
    /// second, and on the way between them in between; all the while it
    /// shows if neither time is after its start.
    Moving {
        from: (f32, f32),
        to: (f32, f32),
        times: (i64, i64),
    },
}

impl Position {
    fn at(self, moment: Moment) -> (f32, f32) {
        let (from, to, (t1, t2)) = match self {
            Self::At(point) => return point,
            Self::Moving { from, to, times } => (from, to, times),
        };
        let (t1, t2) = if t1 <= 0 && t2 <= 0 {
            (0, moment.duration)
        } else {
            (t1, t2)
        };
        let since = moment.since;
        let k = if since <= t1 {
            0.0
        } else if since >= t2 {
            1.0
        } else {
            (since - t1) as f32 / (t2 - t1) as f32
        };
        (toward(from.0, to.0, k), toward(from.1, to.1, k))
    }
}

/// `\fad(in,out)` or `\fade(a1,a2,a3,t1,t2,t3,t4)`: `a1` till `t1`, `a2`
/// from `t2` till `t3`, `a3` from `t4`, and on the way between them in
/// between, as ASS writes alphas. `\fad` fades in from the start, over
/// `in`, and out to the end, over `out`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    alphas: [i64; 3],
    times: [i64; 4],
}

impl Fade {
    fn read(args: Args) -> Option<Self> {
        let (alphas, times) = match args.all() {
            (2, [fade_in, fade_out, ..]) => {
                ([255, 0, 255], [-1, whole(fade_in), whole(fade_out), -1])
            }
            (7, [a1, a2, a3, t1, t2, t3, t4, ..]) => {
                ([a1, a2, a3].map(whole), [t1, t2, t3, t4].map(whole))
            }
            _ => return None,
        };
        Some(Self { alphas, times })
    }

    /// How faded it has the line at `moment`.
    fn at(self, moment: Moment) -> u8 {
        let [a1, a2, a3] = self.alphas;
        let [t1, t2, t3, t4] = self.times;
        // Times of -1 at both ends are the line's: the third then counts
        // back from its end.
        let (t1, t3, t4) = if t1 == -1 && t4 == -1 {
            let end = moment.duration;
            (0, end - t3, end)
        } else {
            (t1, t3, t4)
        };
        let between = |from: i64, to: i64, start: i64, end: i64| {
            let k = (moment.since - start) as f32 / (end - start) as f32;
            toward(from as f32, to as f32, k) as i64
        };
        let since = moment.since;
        let alpha = if since < t1 {
            a1
        } else if since < t2 {
            between(a1, a2, t1, t2)
        } else if since < t3 {
            a2
        } else if since < t4 {
            between(a2, a3, t3, t4)
        } else {
            a3
        };
        alpha.clamp(0, 255) as u8
    }
}

/// A line read: its words, with `\N`, `\n` and `\h` as what they are and
/// a no-break space for each of its drawings, which are left out without
/// a script, what its tags do as it goes, the first of its `\an` or `\a`,
/// of its `\pos` or `\move`, and of its fades, which are the whole line's,
/// and how it wraps and which way it goes, as its last `\q` and `\fe` say.
#[derive(Debug, PartialEq)]
struct Tagged {
    words: String,
    ops: Vec<Op>,
    /// Its drawings, each where its space is in `words`.
    drawings: Vec<Drawn>,
    alignment: Option<u8>,
    position: Option<Position>,
    fade: Option<Fade>,
    /// A WrapStyle, as its script's is or its `\q` sets it so far.
    wrap: i32,
    /// An Encoding, as its style's is or its `\fe` or `\r` sets it so far.
    encoding: i32,
    /// A `\t` or `\org` keeps it where it is from others on its layer.
    fixed: bool,
    /// Where its first `\org` turns it around.
    origin: Option<(f32, f32)>,
    /// Its first vector `\clip` or `\iclip`.
    shape_clip: Option<ShapeClip>,
}

/// How a line's text is read so far: as drawings at a `scale` past 0, as
/// `\p` sets it, lowered as `\pbo` says, in whole 64ths of a unit.
#[derive(Clone, Copy, Debug, Default)]
struct Pen {
    scale: i32,
    lowered: f32,
}

/// `clip`, for a line of `base` that scrolls up or down, only where it
/// does, as libass clips one: within its canvas if it has none.
fn scrolled(clip: Option<Clip>, base: &Base) -> Option<Clip> {
    let Some(scroll) = base.scroll.filter(|scroll| !scroll.direction.is_across()) else {
        return clip;
    };
    let [top, bottom] = scroll.between;
    let [left, above, right, below] =
        clip.map_or([0.0, 0.0, base.canvas.0, base.canvas.1], |clip| clip.rect);
    let top = above.max(top);
    Some(Clip {
        rect: [left, top, right, below.min(bottom).max(top)],
        inverse: clip.is_some_and(|clip| clip.inverse),
    })
}

/// How a WrapStyle wraps, as libass has it: rows evened but for 1, 2 and
/// those past 3.
fn wrapping(style: i32) -> Wrap {
    match style {
        0 => Wrap::Even,
        2 => Wrap::Never,
        3 => Wrap::EvenBelow,
        _ => Wrap::Full,
    }
}

/// What a line's tags are worked out against: its style, and its script's
/// canvas.
#[derive(Debug, PartialEq)]
struct Base {
    state: State,
    alignment: u8,
    border_style: BorderStyle,
    canvas: (f32, f32),
    /// As the line has them, else its style; none if it isn't a script's.
    margins: Option<[f32; 3]>,
    borders: Option<(f32, f32)>,
    blurs: Option<(f32, f32)>,
    kerning: bool,
    ycbcr: Option<YCbCr>,
    fonts: Option<Arc<Fonts>>,
    layer: i32,
    read_order: Option<i32>,
    /// How its Banner or Scroll effect moves it, from its start.
    scroll: Option<Scroll>,
    /// Most of its style's lines are placed, so it's drawn at its
    /// script's size, as they are.
    mostly_placed: bool,
}

/// The source of a line that moves, fades or changes while it shows.
///
/// [`at`] calculates its text for a moment.
#[derive(Debug, PartialEq)]
pub struct Timed {
    line: Tagged,
    base: Base,
}

/// Returns the text of a changing line at `moment`.
///
/// Returns `None` if the line has nothing to show.
pub fn at(timed: &Timed, moment: Moment) -> Option<Text> {
    timed.line.at(&timed.base, moment)
}

/// Reads the text of an ASS line, as it looks when the line starts.
///
/// With `script`, the result also has the exact layout from the script, the
/// drawings and the source of any movement. Without it, the result has only
/// the words, the line breaks, the basic styles and the placement.
///
/// `\N` breaks the line, and `\h` is a no-break space. `\n` is a space, except
/// in a line that wraps only at its line breaks. Returns `None` if only spaces
/// are left.
pub fn parse(source: &str, script: Option<(&Script, &Dialogue)>) -> Option<Text> {
    let style = script.map_or_else(Style::default, |(script, line)| script.style(line.style));
    parse_in(source, script, &style, false)
}

/// The style in which the lines of a track start, for formats other than ASS
/// and SSA.
///
/// FFmpeg puts this style in the header that it writes for the track, for
/// example for MicroDVD. The `Default` value is the standard style of libass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Defaults(Style);

impl Defaults {
    /// Reads the style named `Default` from the header of a track.
    pub fn of(header: &str) -> Self {
        Self(Script::parse(header).style("Default"))
    }
}

/// Reads the text of an ASS line without a script, starting in the style of
/// `defaults`.
///
/// The italics, the weight, the underline, the strikeout, the color and the
/// alignment come from `defaults`. Returns `None` if only spaces are left.
pub fn parse_defaulted(source: &str, defaults: &Defaults) -> Option<Text> {
    parse_in(source, None, &defaults.0, false)
}

/// Reads one event of a text track, as FFmpeg gives it.
///
/// For an ASS or SSA track, pass its `script`. For a track in any other
/// format, pass `None`, and the text starts in the style of `defaults`.
///
/// The script also counts how many lines of each style have a fixed position.
/// If most of them do, all further lines of the style keep the size from the
/// script. The reason is that karaoke scripts calculate positions for that
/// size.
///
/// Returns `None` if only spaces are left.
pub fn parse_event(event: &str, script: Option<&mut Script>, defaults: &Defaults) -> Option<Text> {
    match script {
        Some(script) => {
            let line = Dialogue::parse_with_script(event, script);
            let at = script.found(line.style);
            let style = script.style_at(at);
            let mostly_placed = script.mostly_placed(at);
            let text = parse_in(line.text, Some((script, &line)), &style, mostly_placed)?;
            let placed = text
                .styled
                .as_ref()
                .is_some_and(|styled| styled.position.is_some());
            script.count(at, placed);
            Some(text)
        }
        None => parse_defaulted(Dialogue::parse(event).text, defaults),
    }
}

/// A line in `style`, of `script` if it has one, most of whose lines in
/// it are placed, if so.
fn parse_in(
    source: &str,
    script: Option<(&Script, &Dialogue)>,
    style: &Style,
    mostly_placed: bool,
) -> Option<Text> {
    let scroll = script.and_then(|(script, line)| line.scroll(script));
    let banner = scroll.is_some_and(|scroll| scroll.direction.is_across());
    let mut line = Tagged::read(source, script.map(|(script, _)| script), style, banner);
    let canvas = script.map_or(CANVAS, |(script, _)| script.canvas);
    let base = Base {
        state: State::of_on(style, canvas),
        alignment: style.alignment,
        border_style: style.border_style,
        canvas,
        margins: script.map(|(_, line)| {
            std::array::from_fn(|at| line.margins[at].unwrap_or(style.margins[at]))
        }),
        borders: script.and_then(|(script, _)| script.borders),
        blurs: script.and_then(|(script, _)| script.layout),
        kerning: script.is_some_and(|(script, _)| script.kerning),
        ycbcr: script.and_then(|(script, _)| script.ycbcr),
        fonts: script.and_then(|(script, _)| script.fonts.clone()),
        layer: script.map_or(0, |(_, line)| line.layer),
        read_order: script.and_then(|(_, line)| line.read_order),
        scroll,
        mostly_placed,
    };
    let mut text = line.at(&base, Moment::START)?;
    if script.is_some() && (line.is_timed() || base.scroll.is_some()) {
        line.words.shrink_to_fit();
        line.ops.shrink_to_fit();
        text.timed = Some(Arc::new(Timed { line, base }));
    }
    Some(text)
}

/// Reads the text of an ASS line without a script.
///
/// The result has the words, the line breaks, the basic styles and the
/// placement. Drawings are skipped. Returns `None` if only spaces are left.
pub fn parse_ass(source: &str) -> Option<Text> {
    parse(source, None)
}

#[cfg(test)]
thread_local! {
    /// How many bytes lines have been looked through for the `}` that
    /// closes a brace.
    pub(crate) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Tagged {
    /// `source`, a line of `script` if it has one, in `style`; a banner
    /// wraps only at line breaks, unless its `\q` says otherwise.
    fn read(source: &str, script: Option<&Script>, style: &Style, banner: bool) -> Self {
        let mut line = Self {
            words: String::with_capacity(source.len()),
            ops: Vec::new(),
            drawings: Vec::new(),
            alignment: None,
            position: None,
            fade: None,
            wrap: if banner {
                2
            } else {
                script.map_or(0, |script| script.wrap)
            },
            encoding: style.encoding,
            fixed: false,
            origin: None,
            shape_clip: None,
        };
        let mut pen = Pen::default();
        let mut rest = source;
        // Once no brace is left to close one, none is for any after it:
        // not looked for again, for each, to the end.
        let mut closes = true;
        while let Some(c) = rest.chars().next() {
            if c == '{' && closes {
                let close = rest.find('}');
                #[cfg(test)]
                LOOKED.with(|looked| looked.set(looked.get() + close.unwrap_or(rest.len())));
                if let Some(close) = close {
                    for (name, value) in tags(&rest[1..close]) {
                        line.tag(script, style, &mut pen, (name, value));
                    }
                    rest = &rest[close + 1..];
                    continue;
                }
                closes = false;
            }
            if pen.scale > 0 {
                // A drawing, as far as the next brace: past this one, if
                // it's a brace that isn't closed, as libass reads it.
                let len = rest[c.len_utf8()..]
                    .find('{')
                    .map_or(rest.len(), |at| at + c.len_utf8());
                if script.is_some() {
                    line.drawings.push(Drawn {
                        at: line.words.len(),
                        drawing: Arc::new(Drawing::parse(&rest[..len], pen.scale)),
                        lowered: pen.lowered * Drawing::unit(pen.scale),
                    });
                    line.push_word(DRAWN);
                }
                rest = &rest[len..];
                continue;
            }
            let (c, len) = match rest.as_bytes() {
                // Passed over, as FFmpeg has it.
                [b'\r', ..] => {
                    rest = &rest[1..];
                    continue;
                }
                [b'\\', b'N', ..] => ('\n', 2),
                // A space, but where lines wrap only at line breaks.
                [b'\\', b'n', ..] => (if line.wrap == 2 { '\n' } else { ' ' }, 2),
                [b'\\', b'h', ..] => ('\u{a0}', 2),
                [b'\\', brace @ (b'{' | b'}'), ..] => (char::from(*brace), 2),
                [b'\t', ..] => (' ', 1),
                _ => (c, c.len_utf8()),
            };
            line.push_word(c);
            rest = &rest[len..];
        }
        line
    }

    /// `c`, next in its words.
    fn push_word(&mut self, c: char) {
        self.words.push(c);
        let end = self.words.len();
        match self.ops.last_mut() {
            Some(Op::Words(words)) => *words = end,
            _ => self.ops.push(Op::Words(end)),
        }
    }

    /// Read a tag of the line.
    fn tag(
        &mut self,
        script: Option<&Script>,
        style: &Style,
        pen: &mut Pen,
        (name, args): (&str, Args),
    ) {
        match name {
            // Not `\r`'s, which leaves them as they are.
            "p" => pen.scale = args.first().and_then(int).unwrap_or(0).max(0),
            "pbo" => {
                let lowered = args.first().map_or(0.0, double);
                pen.lowered = dtoi32(64.0 * lowered) as f32 / 64.0;
            }
            "q" => {
                self.wrap = args
                    .first()
                    .and_then(int)
                    .filter(|style| (0..=3).contains(style))
                    .unwrap_or_else(|| script.map_or(0, |script| script.wrap));
            }
            "r" => {
                let named = args
                    .first()
                    .and_then(|name| script.and_then(|script| script.named(name)));
                self.encoding = named
                    .as_ref()
                    .map_or(style.encoding, |named| named.encoding);
                let state = named.map(|named| Box::new(State::of(&named)));
                self.ops.push(Op::Reset(state));
            }
            "fe" => self.encoding = args.first().and_then(int).unwrap_or(style.encoding),
            "an" | "a" if self.alignment.is_none() => {
                self.alignment = Some(aligned(style, name, args.first()));
            }
            "pos" if self.position.is_none() => self.position = point(args).map(Position::At),
            "move" if self.position.is_none() => self.position = moving(args),
            "fad" | "fade" if self.fade.is_none() => self.fade = Fade::read(args),
            // Turned around the first, and kept where it is, as libass
            // keeps it.
            "org" => {
                if let Some(at) = point(args) {
                    self.fixed = true;
                    self.origin.get_or_insert(at);
                }
            }
            // A drawing, the first of them, at a scale if it's given, a
            // whole number; a rectangle is a change, which `\t` takes it
            // toward, and a drawing within one is the line's.
            "clip" | "iclip" if matches!(args.all().0, 1 | 2) => {
                if self.shape_clip.is_none() {
                    let (count, [first, second, ..]) = args.all();
                    let (scale, drawing) = if count == 2 {
                        (int(first).unwrap_or(0), second)
                    } else {
                        (1, first)
                    };
                    self.shape_clip = Some(ShapeClip {
                        drawing: Arc::new(Drawing::parse(drawing, scale)),
                        inverse: name == "iclip",
                    });
                }
            }
            "t" => {
                self.fixed = true;
                let Some((times, accel, inner)) = transition(args) else {
                    return;
                };
                // What doesn't change as the line shows takes effect at
                // once, in turn with what does; a `\t` within isn't read.
                let mut changes = Vec::new();
                for (name, args) in tags(inner).filter(|(name, _)| *name != "t") {
                    if let Some(change) = change(name, args) {
                        changes.push(change);
                    } else {
                        self.push_transition(times, accel, &mut changes);
                        self.tag(script, style, pen, (name, args));
                    }
                }
                self.push_transition(times, accel, &mut changes);
            }
            _ => {
                let op = change(name, args)
                    .map(Op::Change)
                    .or_else(|| set(style, name, args).map(Op::Set));
                self.ops.extend(op);
            }
        }
    }

    /// `changes` so far, as a `\t` of `times` and `accel`.
    fn push_transition(&mut self, times: (i64, i64), accel: f32, changes: &mut Vec<Change>) {
        if !changes.is_empty() {
            self.ops.push(Op::Transition {
                times,
                accel,
                changes: std::mem::take(changes).into(),
            });
        }
    }

    /// Whether it moves, fades or changes as it shows.
    fn is_timed(&self) -> bool {
        matches!(self.position, Some(Position::Moving { .. }))
            || self.fade.is_some()
            || self
                .ops
                .iter()
                .any(|op| matches!(op, Op::Transition { .. }))
    }

    /// The line, against `base`, as it shows at `moment`.
    fn at(&self, base: &Base, moment: Moment) -> Option<Text> {
        let mut read = Reading::of(self, base);
        for op in &self.ops {
            read.op(op, &self.words, base, moment);
        }
        let Reading {
            state,
            first,
            clip,
            builder,
            drawings,
            blanks,
            ..
        } = read;
        let alignment = self.alignment.unwrap_or(base.alignment);
        let start = self.position.map(|position| position.at(Moment::START));
        let placement = (
            placement(start, alignment, base.canvas.1),
            column(start, alignment, base.canvas.0),
        );
        let first = first.unwrap_or(state);
        let size = sized(&first, base);
        let styled = self.styled(base, moment, alignment, first, clip, (drawings, blanks));
        let mut text = builder.finish(placement, styled)?;
        text.size = size;
        if let Some(fade) = self.fade {
            fade_text(&mut text, fade.at(moment));
        }
        Some(text)
    }

    /// How its script draws the line, against `base`, as it shows at
    /// `moment`: lined up as `alignment` says, as its first letter looks
    /// (`first`), within `clip`, with `drawings` and `blanks`; none without
    /// a script.
    fn styled(
        &self,
        base: &Base,
        moment: Moment,
        alignment: u8,
        first: State,
        clip: Option<Clip>,
        (drawings, blanks): (Vec<Drawn>, Vec<Blank>),
    ) -> Option<Styled> {
        let position = self.position.map(|position| position.at(moment));
        base.margins.map(|margins| {
            let scale = line_scale(&first);
            Styled {
                canvas: base.canvas,
                alignment,
                margins,
                position,
                origin: self.origin,
                font: first.font,
                size: first.size * scale,
                scale,
                borders: base.borders,
                blurs: base.blurs,
                kerning: base.kerning,
                ycbcr: base.ycbcr,
                fonts: base.fonts.clone(),
                border_style: base.border_style,
                wrap: wrapping(self.wrap),
                layer: base.layer,
                read_order: base.read_order,
                collides: !self.fixed && self.position.is_none() && base.scroll.is_none(),
                script_sized: self.position.is_some() || base.mostly_placed,
                clip: scrolled(clip.map(Clip::ordered), base),
                shape_clip: self.shape_clip.clone(),
                drawings,
                blanks,
                one_paragraph: self.encoding == -1,
                scroll: base.scroll.map(|scroll| {
                    Box::new(Scroll {
                        since: moment.since,
                        ..scroll
                    })
                }),
            }
        })
    }
}

/// A line's ops read so far, as it shows at a moment.
struct Reading<'a> {
    /// How what's read next looks.
    state: State,
    /// How its first letter or drawing looked.
    first: Option<State>,
    singer: Singer,
    /// How the last letter looked, for karaoke's runs.
    last: Option<State>,
    clip: Option<Clip>,
    builder: TextBuilder,
    /// Its drawings, each where its space is in the text built.
    drawings: Vec<Drawn>,
    /// What's in its rows without letters, as far as they're read, which
    /// row this one is, and whether it has any.
    blanks: Vec<Blank>,
    part: usize,
    lettered: bool,
    /// The line's drawings not yet read.
    next: Peekable<slice::Iter<'a, Drawn>>,
    /// The last read of the line is a drawing.
    drew: bool,
    /// Where the line's words not yet read start, in bytes.
    start: usize,
}

impl<'a> Reading<'a> {
    /// `line`, none of its ops read yet, against `base`.
    fn of(line: &'a Tagged, base: &Base) -> Self {
        Self {
            state: base.state.clone(),
            first: None,
            singer: Singer::new(),
            last: None,
            clip: None,
            builder: TextBuilder::with_capacity(line.words.len()),
            drawings: Vec::with_capacity(line.drawings.len()),
            blanks: Vec::new(),
            part: 0,
            lettered: false,
            next: line.drawings.iter().peekable(),
            drew: false,
            start: 0,
        }
    }

    /// `op`, the next of a line's whose words are `words`, read against
    /// `base` as it shows at `moment`.
    fn op(&mut self, op: &Op, words: &str, base: &Base, moment: Moment) {
        match op {
            Op::Words(end) => self.words(words, *end, base),
            Op::Reset(named) => self.state = named.as_deref().unwrap_or(&base.state).clone(),
            Op::Set(set) => set.apply(&mut self.state, &mut self.singer),
            Op::Change(change) => change.apply(&mut self.state, &mut self.clip, base, 1.0),
            Op::Transition {
                times,
                accel,
                changes,
            } => {
                let k = transition_at(*times, *accel, moment);
                for change in changes {
                    change.apply(&mut self.state, &mut self.clip, base, k);
                }
            }
        }
    }

    /// A line's `words`, from those not yet read to `end`, read against
    /// `base`.
    fn words(&mut self, words: &str, end: usize, base: &Base) {
        let mut restyled = self.last.as_ref().is_some_and(|last| *last != self.state);
        // Under a script, its own font; without one, its own
        // where its tags change it.
        let font = match base.margins {
            None if self.state.font == base.state.font => 0,
            _ => self.builder.font(&self.state.font),
        };
        for (at, c) in words[self.start..end].char_indices() {
            let drawn = self.next.next_if(|drawn| drawn.at == self.start + at);
            if (drawn.is_some() || !c.is_whitespace()) && self.first.is_none() {
                self.first = Some(self.state.clone());
            }
            // A drawing's sung apart from what's before and after it.
            restyled |= std::mem::replace(&mut self.drew, drawn.is_some()) || drawn.is_some();
            let karaoke = self.singer.glyph(c, std::mem::take(&mut restyled));
            let style = char_style(&self.state, base, karaoke, font);
            self.blank(c, &style);
            self.builder.push(c, style);
            if let Some(drawn) = drawn {
                self.drawings.push(Drawn {
                    at: self.builder.end() - c.len_utf8(),
                    ..drawn.clone()
                });
            }
        }
        self.last = Some(self.state.clone());
        self.start = end;
    }

    /// `c`, next in the line, styled as `style` says, kept while its row has
    /// nothing but spaces: what they and its line break are sized by, as
    /// libass has it.
    fn blank(&mut self, c: char, style: &Span) {
        if !matches!(c, ' ' | '\n') {
            if !self.lettered {
                self.lettered = true;
                let row = self.part;
                self.blanks.retain(|blank| blank.part != row);
            }
            return;
        }
        if let Some(look) = style.look.as_ref().filter(|_| !self.lettered) {
            let blank = Blank {
                part: self.part,
                space: c == ' ',
                font: style.font,
                size: look.size,
                outline_width: look.outline_width,
            };
            if self.blanks.last() != Some(&blank) {
                self.blanks.push(blank);
            }
        }
        if c == '\n' {
            self.part += 1;
            self.lettered = false;
        }
    }
}

/// `text`'s colors faded by `fade`, as ASS writes alphas.
fn fade_text(text: &mut Text, fade: u8) {
    if fade == 0 {
        return;
    }
    for look in text.spans.iter_mut().filter_map(|span| span.look.as_mut()) {
        for color in [
            &mut look.fill,
            &mut look.secondary,
            &mut look.outline,
            &mut look.shadow,
        ] {
            *color = faded(*color, fade);
        }
    }
    // Faded all the way, looks once apart can be one.
    merge_spans(&mut text.spans);
}

/// Where a line goes without its script: placed by `\pos` or `\move`, as
/// FFmpeg writes CEA-608's rows, SRT's coordinates and MicroDVD's `{o:}`
/// too, in the third of a canvas `height` tall its point `start`s in, as
/// the cast has it; else by its `alignment`.
fn placement(start: Option<(f32, f32)>, alignment: u8, height: f32) -> Placement {
    match start {
        Some((_, y)) => {
            let third = (y / height.max(1.0) * 3.0).floor().clamp(0.0, 2.0);
            [Placement::Top, Placement::Middle, Placement::Bottom][third as usize]
        }
        None => match alignment {
            7..=9 => Placement::Top,
            4..=6 => Placement::Middle,
            _ => Placement::Bottom,
        },
    }
}

/// How tall letters in `state` are to their font, as their `\fscy`
/// makes them, or, where that's none and so they aren't drawn, as their
/// font is; a line's, as its first letter's.
fn line_scale(state: &State) -> f32 {
    match state.scale[1] {
        down if down > 0.0 => down,
        _ => 1.0,
    }
}

/// The size of a line without a script whose first letter is as `first`:
/// as that is to its style's, in `base`. A script's lines are sized by
/// their tags alone.
fn sized(first: &State, base: &Base) -> f32 {
    let size = first.size / base.state.size;
    if base.margins.is_none() && size.is_finite() && size > 0.0 {
        size
    } else {
        1.0
    }
}

/// How a letter in `state` looks: under a script, as `karaoke` has it;
/// without one, in its fill where that isn't white, and in `font`.
fn char_style(state: &State, base: &Base, karaoke: Option<Syllable>, font: u8) -> Span {
    let fill = state.look.fill >> 8;
    Span {
        italic: state.italic,
        bold: state.bold,
        underline: state.look.underline,
        strikeout: state.look.strikeout,
        color: (base.margins.is_none() && fill != WHITE).then_some(fill),
        look: base.margins.map(|_| state.letter(karaoke)),
        font,
        ..Span::default()
    }
}

/// How a line's rows line up across without its script: by the third of
/// a canvas `width` wide its point `start`s in, if it's placed, as the cast
/// has it; else by the column of its `alignment`.
fn column(start: Option<(f32, f32)>, alignment: u8, width: f32) -> Align {
    match start {
        Some((x, _)) => {
            let third = (x / width.max(1.0) * 3.0).floor().clamp(0.0, 2.0);
            [Align::Left, Align::Center, Align::Right][third as usize]
        }
        None => match alignment % 3 {
            1 => Align::Left,
            0 => Align::Right,
            _ => Align::Center,
        },
    }
}

/// A tag's arguments, as libass splits them: those in its parentheses, at
/// commas until a backslash, from which the rest is one (a `\t`'s tags),
/// then what follows its name; each trimmed, empty ones dropped.
#[derive(Clone, Copy, Debug)]
struct Args<'a> {
    parens: Option<&'a str>,
    bare: &'a str,
}

impl<'a> Args<'a> {
    fn iter(self) -> impl Iterator<Item = &'a str> {
        let (mut parens, mut bare) = (self.parens, Some(self.bare));
        std::iter::from_fn(move || {
            loop {
                let arg = match parens {
                    Some(rest) => match rest.find([',', '\\']) {
                        Some(comma) if rest.as_bytes()[comma] == b',' => {
                            parens = Some(&rest[comma + 1..]);
                            &rest[..comma]
                        }
                        _ => parens.take().unwrap_or(rest),
                    },
                    None => bare.take()?,
                };
                let arg = arg.trim();
                if !arg.is_empty() {
                    return Some(arg);
                }
            }
        })
    }

    fn first(self) -> Option<&'a str> {
        self.iter().next()
    }

    /// How many there are, no more than 8 as libass counts them, and
    /// each.
    fn all(self) -> (usize, [&'a str; 8]) {
        let mut all = [""; 8];
        let mut count = 0;
        for (slot, arg) in all.iter_mut().zip(self.iter()) {
            *slot = arg;
            count += 1;
        }
        (count, all)
    }
}

/// The override tags in a block as libass reads them, each its name (one
/// of `TAGS`) and arguments: past spaces after its backslash, its name
/// runs to a `(`, a `\` or the block's end, and its parentheses to the
/// first `)`, or the end.
fn tags(block: &str) -> impl Iterator<Item = (&'static str, Args<'_>)> {
    let mut rest = block;
    std::iter::from_fn(move || {
        loop {
            rest = rest[rest.find('\\')? + 1..].trim_start_matches([' ', '\t']);
            let (run, after) = rest.split_at(rest.find(['(', '\\']).unwrap_or(rest.len()));
            let parens = match after.strip_prefix('(') {
                Some(inner) => {
                    let close = inner.find(')').unwrap_or(inner.len());
                    rest = inner.get(close + 1..).unwrap_or("");
                    Some(&inner[..close])
                }
                None => {
                    rest = after;
                    None
                }
            };
            let Some(name) = TAGS.iter().find(|tag| run.starts_with(**tag)) else {
                continue;
            };
            let bare = &run[name.len()..];
            return Some((*name, Args { parens, bare }));
        }
    })
}

/// Where `\an` or `\a` puts the line: the style's if it isn't a place.
fn aligned(style: &Style, name: &str, arg: Option<&str>) -> u8 {
    match (name, arg.and_then(int)) {
        ("an", Some(n @ 1..=9)) => n as u8,
        // As VSFilter takes those SSA has no place for.
        ("a", Some(4 | 8)) => from_legacy(5),
        ("a", Some(n @ 1..=11)) => from_legacy(n as u8),
        _ => style.alignment,
    }
}

/// `(x,y)`.
fn point(args: Args) -> Option<(f32, f32)> {
    match args.all() {
        (2, [x, y, ..]) => Some((coordinate(x), coordinate(y))),
        _ => None,
    }
}

/// `\move(x1,y1,x2,y2[,t1,t2])`, its times in order.
fn moving(args: Args) -> Option<Position> {
    let (count, [x1, y1, x2, y2, t1, t2, ..]) = args.all();
    let times = match count {
        4 => (0, 0),
        6 => {
            let (t1, t2) = (whole(t1), whole(t2));
            (t1.min(t2), t1.max(t2))
        }
        _ => return None,
    };
    Some(Position::Moving {
        from: (coordinate(x1), coordinate(y1)),
        to: (coordinate(x2), coordinate(y2)),
        times,
    })
}

/// `\t([t1,t2,][accel,]tags)`: its times, its accel and its tags.
fn transition(args: Args<'_>) -> Option<((i64, i64), f32, &str)> {
    let (count, all) = args.all();
    let (tags, head) = all[..count].split_last()?;
    let (times, accel) = match *head {
        [] => ((0, 0), 1.0),
        [accel] => ((0, 0), float(accel)),
        [t1, t2] => ((whole(t1), whole(t2)), 1.0),
        [t1, t2, accel] => ((whole(t1), whole(t2)), float(accel)),
        _ => return None,
    };
    Some((times, accel, *tags))
}

/// How far a `\t` from `t1` to `t2` (to the line's end if 0) has taken the
/// line at `moment`.
fn transition_at((t1, t2): (i64, i64), accel: f32, moment: Moment) -> f32 {
    let t2 = if t2 == 0 { moment.duration } else { t2 };
    let since = moment.since;
    let k = if since < t1 {
        0.0
    } else if since >= t2 {
        1.0
    } else {
        ((since - t1) as f32 / (t2 - t1) as f32).powf(accel)
    };
    k.clamp(0.0, 1.0)
}

/// A tag that can change as the line shows, if `name` is one; with no
/// value, it's back as the line's style has it.
fn change(name: &str, args: Args) -> Option<Change> {
    let first = args.first();
    let number = first.map(float);
    let color = |slot| Change::Color(slot, first.map(rgb));
    let see_through = |slot| Change::Alpha(slot, first.map(alpha));
    Some(match name {
        "fs" => match first {
            Some(by) if by.starts_with(['+', '-']) => Change::Grow(float(by)),
            _ => Change::Size(number),
        },
        "bord" => Change::Outline(Axes::Both, number),
        "xbord" => Change::Outline(Axes::Across, number),
        "ybord" => Change::Outline(Axes::Down, number),
        "fscx" => Change::Scale(Axes::Across, number.map(scale)),
        "fscy" => Change::Scale(Axes::Down, number.map(scale)),
        // Whatever it's given.
        "fsc" => Change::Scale(Axes::Both, None),
        // As far as a point goes: letters set further apart are off any
        // picture all the same, and near the most an f32 holds, the row
        // they're in would be past it.
        "fsp" => Change::Spacing(first.map(coordinate)),
        "frx" => Change::Turn(0, number),
        "fry" => Change::Turn(1, number),
        "frz" | "fr" => Change::Turn(2, number),
        // A thousand at most either way, as a stretch is: slanted
        // further, a line is as flat.
        "fax" => Change::Slant(0, number.map(|slant| slant.clamp(-1e3, 1e3))),
        "fay" => Change::Slant(1, number.map(|slant| slant.clamp(-1e3, 1e3))),
        "shad" => Change::Shadow(Axes::Both, number),
        "xshad" => Change::Shadow(Axes::Across, number),
        "yshad" => Change::Shadow(Axes::Down, number),
        "blur" => Change::Blur(number),
        "be" => Change::Be(number),
        "c" | "1c" => color(Slot::Fill),
        "2c" => color(Slot::Secondary),
        "3c" => color(Slot::Outline),
        "4c" => color(Slot::Shadow),
        "alpha" => see_through(None),
        "1a" => see_through(Some(Slot::Fill)),
        "2a" => see_through(Some(Slot::Secondary)),
        "3a" => see_through(Some(Slot::Outline)),
        "4a" => see_through(Some(Slot::Shadow)),
        // A rectangle, in whole numbers; clips to drawings are read as
        // the line's.
        "clip" | "iclip" => match args.all() {
            (4, [x1, y1, x2, y2, ..]) => Change::Clip(Clip {
                rect: [x1, y1, x2, y2].map(|n| whole(n) as f32),
                inverse: name == "iclip",
            }),
            _ => return None,
        },
        _ => return None,
    })
}

impl Change {
    /// Take the line `k` of the way from how it is to how this sets it.
    fn apply(&self, state: &mut State, clip: &mut Option<Clip>, base: &Base, k: f32) {
        let style = &base.state;
        match *self {
            Self::Size(size) => {
                state.size = size
                    .map(|size| toward(state.size, size, k))
                    .filter(|size| *size > 0.0)
                    .unwrap_or(style.size);
            }
            Self::Grow(by) => {
                let size = (state.size * (1.0 + k * by / 10.0)).min(f32::MAX);
                state.size = if size > 0.0 { size } else { style.size };
            }
            // No further than the canvas, either.
            Self::Outline(axes, width) => {
                let most = reach(base.canvas);
                for at in axes.at() {
                    let now = state.look.outline_width[at];
                    state.look.outline_width[at] = width
                        .map_or(style.look.outline_width[at], |width| {
                            toward(now, width, k).clamp(0.0, most)
                        });
                }
            }
            Self::Shadow(axes, offset) => {
                let most = reach(base.canvas);
                for at in axes.at() {
                    // No less than 0 for `\shad`, as VSFilter has it, but
                    // either way for `\xshad` and `\yshad`.
                    let least = if axes == Axes::Both { 0.0 } else { -most };
                    let now = state.look.shadow_offset[at];
                    state.look.shadow_offset[at] = offset
                        .map_or(style.look.shadow_offset[at], |offset| {
                            toward(now, offset, k).clamp(least, most)
                        });
                }
            }
            Self::Scale(axes, scale) => {
                for at in axes.at() {
                    state.scale[at] = scale.map_or(style.scale[at], |scale| {
                        toward(state.scale[at], scale, k).max(0.0)
                    });
                }
            }
            Self::Spacing(spacing) => {
                state.spacing =
                    spacing.map_or(style.spacing, |spacing| toward(state.spacing, spacing, k));
            }
            Self::Turn(axis, angle) => {
                let now = state.angles[axis];
                state.angles[axis] =
                    angle.map_or(style.angles[axis], |angle| toward(now, angle, k));
            }
            Self::Slant(axis, slant) => {
                let now = state.slant[axis];
                state.slant[axis] = slant.map_or(style.slant[axis], |slant| toward(now, slant, k));
            }
            // None without a value, as libass has them, 100 and 127 at most;
            // `\be` rounded as VSFilter rounds it, even when it's less than
            // none.
            Self::Blur(blur) => {
                let now = state.look.blur;
                state.look.blur = blur.map_or(0.0, |blur| toward(now, blur, k).clamp(0.0, 100.0));
            }
            Self::Be(be) => {
                let now = f32::from(state.look.be);
                state.look.be = be.map_or(0, |be| {
                    ((toward(now, be, k) + 0.5) as i32).clamp(0, 127) as u8
                });
            }
            Self::Color(slot, rgb) => {
                let rgb = rgb.unwrap_or_else(|| slot.of(&style.look));
                let color = slot.of_mut(&mut state.look);
                let [red, green, blue, alpha] = color.to_be_bytes();
                let [to_red, to_green, to_blue, _] = rgb.to_be_bytes();
                *color = u32::from_be_bytes([
                    toward_byte(red, to_red, k),
                    toward_byte(green, to_green, k),
                    toward_byte(blue, to_blue, k),
                    alpha,
                ]);
            }
            Self::Alpha(slot, alpha) => {
                let slots = slot.as_ref().map_or(&Slot::ALL[..], std::slice::from_ref);
                for slot in slots {
                    let to = alpha.unwrap_or_else(|| 255 - (slot.of(&style.look) & 0xff) as u8);
                    let color = slot.of_mut(&mut state.look);
                    let from = 255 - (*color & 0xff) as u8;
                    let alpha = toward_byte(from, to, k);
                    *color = (*color & 0xffff_ff00) | u32::from(255 - alpha);
                }
            }
            Self::Clip(to) => {
                let from = clip.map_or([0.0, 0.0, base.canvas.0, base.canvas.1], |clip| clip.rect);
                *clip = Some(Clip {
                    rect: std::array::from_fn(|at| toward(from[at], to.rect[at], k)),
                    inverse: to.inverse,
                });
            }
        }
    }
}

/// A tag that changes how what follows looks and can't change as the line
/// shows, if `name` is one; with no value, or one it doesn't take, it's
/// back as `style` has it. Karaoke's are in hundredths of a second, 100
/// if they don't say.
fn set(style: &Style, name: &str, args: Args) -> Option<Set> {
    let first = args.first();
    let on = |default: bool| match first.and_then(int) {
        Some(0) => false,
        Some(1) => true,
        _ => default,
    };
    Some(match name {
        "i" => Set::Italic(on(style.italic)),
        "b" => Set::Bold(match first.and_then(int) {
            Some(0) => false,
            Some(1) => true,
            // A weight: bold from semibold up.
            Some(weight) if weight >= 100 => weight >= 600,
            _ => style.bold,
        }),
        "u" => Set::Underline(on(style.underline)),
        "s" => Set::Strikeout(on(style.strikeout)),
        "fn" => Set::Font(match first {
            None | Some("0") => style.font.clone(),
            // A leading `@` is vertical text, the font the rest.
            Some(font) => font.strip_prefix('@').unwrap_or(font).into(),
        }),
        "kt" => Set::SingFrom(dtoi32(first.map_or(0.0, double) * 10.0)),
        "k" | "K" | "kf" | "ko" => Set::Sing(
            match name {
                "K" | "kf" => KaraokeEffect::Sweep,
                "ko" => KaraokeEffect::Outline,
                _ => KaraokeEffect::Switch,
            },
            dtoi32(first.map_or(100.0, double) * 10.0),
        ),
        _ => return None,
    })
}

impl Set {
    fn apply(&self, state: &mut State, singer: &mut Singer) {
        match self {
            Self::Italic(on) => state.italic = *on,
            Self::Bold(on) => state.bold = *on,
            Self::Underline(on) => state.look.underline = *on,
            Self::Strikeout(on) => state.look.strikeout = *on,
            Self::Font(font) => state.font = font.clone(),
            Self::Sing(effect, length) => {
                singer.effect = Some(*effect);
                singer.skip = singer.skip.wrapping_add(singer.length);
                singer.length = *length;
            }
            Self::SingFrom(at) => {
                singer.skip = *at;
                singer.length = 0;
                singer.reset = true;
            }
        }
    }
}

/// A line's karaoke timed as libass times it, a glyph at a time, in runs
/// that karaoke tags, changes of style, drawings, what follows them and the
/// first letter of each line start.
struct Singer {
    /// What the tags since the last glyph say: an effect, a length, the
    /// lengths of those before it, and that `\kt` set the time.
    effect: Option<KaraokeEffect>,
    length: i32,
    skip: i32,
    reset: bool,
    /// The last effect a glyph was given, and runs since have.
    given: Option<KaraokeEffect>,
    effect_now: Option<KaraokeEffect>,
    /// When the next run starts, and what the glyphs in the last added.
    timing: i32,
    skipped: i32,
    has_reset: bool,
    /// The run so far, if it's timed: its end, and how it's sung.
    run: Option<(i64, Syllable)>,
    /// No glyph's been read, or none but spaces since a line break.
    line_start: bool,
    any: bool,
}

impl Singer {
    fn new() -> Self {
        Self {
            effect: None,
            length: 0,
            skip: 0,
            reset: false,
            given: None,
            effect_now: None,
            timing: 0,
            skipped: 0,
            has_reset: false,
            run: None,
            line_start: true,
            any: false,
        }
    }

    /// How `c`, the next glyph, is sung: in the run before it, or one it
    /// starts, as it does if it's `restyled` from the one before.
    fn glyph(&mut self, c: char, restyled: bool) -> Option<Syllable> {
        let effect = self.effect.take();
        let length = std::mem::take(&mut self.length);
        let skip = std::mem::take(&mut self.skip);
        let reset = std::mem::take(&mut self.reset);
        let blank = matches!(c, ' ' | '\n');
        let starts = !self.any
            || length != 0
            || effect.is_some_and(|effect| Some(effect) != self.given)
            || restyled
            || (self.line_start && !blank);
        self.any = true;
        if effect.is_some() {
            self.given = effect;
        }
        if c == '\n' {
            self.line_start = true;
        } else if !blank {
            self.line_start = false;
        }
        if !starts {
            if reset {
                self.has_reset = true;
                self.skipped = 0;
            }
            self.skipped = self.skipped.wrapping_add(skip);
            return self.run.map(|(_, karaoke)| karaoke);
        }
        if let Some((end, _)) = self.run.take() {
            let end = if self.has_reset { 0 } else { end };
            self.timing = (end + i64::from(self.skipped)) as i32;
            self.skipped = 0;
            self.has_reset = false;
        }
        if effect.is_some() {
            self.effect_now = effect;
        }
        let effect = self.effect_now?;
        if reset {
            self.timing = 0;
        }
        let start = i64::from(self.timing) + i64::from(skip);
        let karaoke = Syllable {
            at: start.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            length,
            effect,
        };
        self.run = Some((start + i64::from(length), karaoke));
        Some(karaoke)
    }
}

#[cfg(test)]
#[path = "tests/tags.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/tags_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/tags_fuzz.rs"]
mod fuzz;
