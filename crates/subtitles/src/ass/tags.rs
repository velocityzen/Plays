//! An ASS line's override tags (`{\c&H0000FF&}`, `{\an7\pos(20,30)}`,
//! `{\k20}`), which set how each part of it looks and where it goes. A
//! line is read once, into its words and what its tags do; one that moves,
//! fades or changes as it shows (`\move`, `\fad`, `\t`) keeps them, and
//! what it shows at each moment it's drawn at is worked out from them, as
//! libass draws it.

use std::sync::Arc;

use super::dialogue::Dialogue;
use super::script::{CANVAS, Script, Style, from_legacy, is_bold, number, parse_color};
use crate::cue::{CharStyle, Clip, Karaoke, Look, Placement, Styled, Text, build_text};

/// The override tags known, longest first, so each is told from those it
/// starts with (`\bord` from `\b`). Those not read here are skipped.
const TAGS: &[&str] = &[
    "iclip", "alpha", "xbord", "ybord", "xshad", "yshad", "fscx", "fscy", "bord", "shad", "blur",
    "clip", "fade", "move", "pos", "org", "fsp", "frx", "fry", "frz", "fad", "pbo", "an", "fn",
    "fs", "fr", "fe", "fax", "fay", "be", "kf", "ko", "1c", "2c", "3c", "4c", "1a", "2a", "3a",
    "4a", "b", "i", "u", "s", "c", "a", "k", "K", "q", "r", "t", "p",
];

/// `k` of the way from `from` to `to`.
fn toward(from: f32, to: f32, k: f32) -> f32 {
    from * (1.0 - k) + to * k
}

/// A byte `k` of the way from `from` to `to`, as libass rounds it: down.
fn toward_byte(from: u8, to: u8, k: f32) -> u8 {
    toward(f32::from(from), f32::from(to), k) as u8
}

/// A time a tag gives, in milliseconds, no further from a line's start
/// than any moment of it, so times can be taken from each other.
fn time(n: f32) -> i64 {
    let most = i64::from(i32::MAX);
    (n as i64).clamp(-most, most)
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
    outline: f32,
    shadow: f32,
}

impl State {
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
            },
            font: style.font.clone(),
            size: style.size,
            outline: style.outline,
            shadow: style.shadow,
        }
    }
}

/// When a line is drawn, in milliseconds: so long after it starts, of so
/// long as it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub since: i64,
    pub duration: i64,
}

impl Moment {
    /// A line's start, as long as it may show.
    pub const START: Self = Self {
        since: 0,
        duration: i32::MAX as i64,
    };

    /// `since` seconds into a line that shows for `duration` seconds, if
    /// that's known.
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

/// A tag that can change as the line shows, `\t` taking it there over
/// time: what it sets, or none for back as the line's style has it.
#[derive(Clone, Debug, PartialEq)]
enum Change {
    Size(Option<f32>),
    Outline(Option<f32>),
    Shadow(Option<f32>),
    /// A color's red, green and blue, as 0xRRGGBB00.
    Color(Slot, Option<u32>),
    /// A color's alpha, or all four's, as ASS writes it: 0 for opaque.
    Alpha(Option<Slot>, u8),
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
    /// A karaoke syllable starts.
    Sing(Karaoke),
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
    fn read(value: &str) -> Option<Self> {
        let (alphas, times) = match arguments(value)? {
            (2, [fade_in, fade_out, ..]) => {
                ([255, 0, 255], [-1, time(fade_in), time(fade_out), -1])
            }
            (7, [a1, a2, a3, t1, t2, t3, t4, ..]) => (
                [a1, a2, a3].map(|alpha| alpha as i64),
                [t1, t2, t3, t4].map(time),
            ),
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

/// A line read: its words, with `\N` and `\h` as what they are and its
/// drawings left out, what its tags do as it goes, and the first of its
/// `\an` or `\a`, of its `\pos` or `\move`, and of its fades, which are the
/// whole line's.
#[derive(Debug, PartialEq)]
struct Tagged {
    words: String,
    ops: Vec<Op>,
    alignment: Option<u8>,
    position: Option<Position>,
    fade: Option<Fade>,
}

/// What a line's tags are worked out against: its style, and its script's
/// canvas.
#[derive(Debug, PartialEq)]
struct Base {
    state: State,
    alignment: u8,
    boxed: bool,
    canvas: (f32, f32),
    /// As the line has them, else its style; none if it isn't a script's.
    margins: Option<[f32; 3]>,
}

/// A line that moves, fades or changes as it shows: what it shows at each
/// moment is worked out from.
#[derive(Debug, PartialEq)]
pub struct Timed {
    line: Tagged,
    base: Base,
}

/// The line `timed` is, as it shows at `moment`.
pub fn at(timed: &Timed, moment: Moment) -> Option<Text> {
    timed.line.at(&timed.base, moment)
}

/// ASS dialogue text: override blocks (`{\i1}`) set how what follows looks
/// and where the line goes, `\N` breaks lines, `\h` is a hard space, and
/// drawings are skipped. With the `script` it's a line of, and the line's
/// style and margins, it keeps how the script draws it too: as it starts,
/// and what it's worked out from if it moves, fades or changes as it shows.
pub fn parse(source: &str, script: Option<(&Script, &Dialogue)>) -> Option<Text> {
    let style = script.map_or_else(Style::default, |(script, line)| script.style(line.style));
    let mut line = Tagged::read(source, script.map(|(script, _)| script), &style);
    let base = Base {
        state: State::of(&style),
        alignment: style.alignment,
        boxed: style.boxed,
        canvas: script.map_or(CANVAS, |(script, _)| script.canvas),
        margins: script.map(|(_, line)| {
            std::array::from_fn(|at| line.margins[at].unwrap_or(style.margins[at]))
        }),
    };
    let mut text = line.at(&base, Moment::START)?;
    if script.is_some() && line.is_timed() {
        line.words.shrink_to_fit();
        line.ops.shrink_to_fit();
        text.timed = Some(Arc::new(Timed { line, base }));
    }
    Some(text)
}

/// ASS dialogue text, as any text track's reads: override blocks (`{\i1}`)
/// set the style and placement, `\N` breaks lines, `\h` is a hard space;
/// drawings are skipped.
pub fn parse_ass(source: &str) -> Option<Text> {
    parse(source, None)
}

impl Tagged {
    /// `source`, a line of `script` if it has one, in `style`.
    fn read(source: &str, script: Option<&Script>, style: &Style) -> Self {
        let mut line = Self {
            words: String::with_capacity(source.len()),
            ops: Vec::new(),
            alignment: None,
            position: None,
            fade: None,
        };
        let mut drawing = false;
        // When the next karaoke syllable starts, in hundredths of a second
        // into the line.
        let mut singing = 0.0;
        let mut rest = source;
        while let Some(c) = rest.chars().next() {
            if c == '{'
                && let Some(close) = rest.find('}')
            {
                for (name, value) in tags(&rest[1..close]) {
                    line.tag(script, style, &mut singing, &mut drawing, (name, value));
                }
                rest = &rest[close + 1..];
                continue;
            }
            let (c, len) = match rest.as_bytes() {
                [b'\\', b'N' | b'n', ..] => ('\n', 2),
                [b'\\', b'h', ..] => ('\u{a0}', 2),
                _ => (c, c.len_utf8()),
            };
            if !drawing {
                line.words.push(c);
                let end = line.words.len();
                match line.ops.last_mut() {
                    Some(Op::Words(words)) => *words = end,
                    _ => line.ops.push(Op::Words(end)),
                }
            }
            rest = &rest[len..];
        }
        line
    }

    /// Read a tag of the line.
    fn tag(
        &mut self,
        script: Option<&Script>,
        style: &Style,
        singing: &mut f32,
        drawing: &mut bool,
        (name, value): (&str, &str),
    ) {
        match name {
            "p" => *drawing = number(value).is_some_and(|n| n != 0.0),
            "r" => {
                let named = script.and_then(|script| script.named(value));
                let state = named.map(|named| Box::new(State::of(&named)));
                self.ops.push(Op::Reset(state));
            }
            "an" | "a" if self.alignment.is_none() => self.alignment = aligned(style, name, value),
            "pos" if self.position.is_none() => self.position = point(value).map(Position::At),
            "move" if self.position.is_none() => self.position = moving(value),
            "fad" | "fade" if self.fade.is_none() => self.fade = Fade::read(value),
            "t" => self.ops.extend(transition(value)),
            _ => {
                let op = change(name, value)
                    .map(Op::Change)
                    .or_else(|| set(style, singing, name, value).map(Op::Set));
                self.ops.extend(op);
            }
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
        let mut state = base.state.clone();
        let mut first: Option<State> = None;
        let mut karaoke = None;
        let mut clip = None;
        let mut chars = Vec::with_capacity(self.words.len());
        let mut start = 0;
        for op in &self.ops {
            match op {
                Op::Words(end) => {
                    for c in self.words[start..*end].chars() {
                        if !c.is_whitespace() && first.is_none() {
                            first = Some(state.clone());
                        }
                        let look = base.margins.map(|_| Look {
                            karaoke,
                            ..state.look
                        });
                        let style = CharStyle {
                            italic: state.italic,
                            bold: state.bold,
                            look,
                        };
                        chars.push((c, style));
                    }
                    start = *end;
                }
                Op::Reset(named) => state = named.as_deref().unwrap_or(&base.state).clone(),
                Op::Set(set) => set.apply(&mut state, &mut karaoke),
                Op::Change(change) => change.apply(&mut state, &mut clip, base, 1.0),
                Op::Transition {
                    times,
                    accel,
                    changes,
                } => {
                    let k = transition_at(*times, *accel, moment);
                    for change in changes {
                        change.apply(&mut state, &mut clip, base, k);
                    }
                }
            }
        }
        if let Some(fade) = self
            .fade
            .map(|fade| fade.at(moment))
            .filter(|fade| *fade > 0)
        {
            for look in chars
                .iter_mut()
                .filter_map(|(_, style)| style.look.as_mut())
            {
                for color in [
                    &mut look.fill,
                    &mut look.secondary,
                    &mut look.outline,
                    &mut look.shadow,
                ] {
                    *color = faded(*color, fade);
                }
            }
        }
        let alignment = self.alignment.unwrap_or(base.alignment);
        let placement = match alignment {
            7..=9 => Placement::Top,
            4..=6 => Placement::Middle,
            _ => Placement::Bottom,
        };
        let styled = base.margins.map(|margins| {
            let first = first.unwrap_or(state);
            Styled {
                canvas: base.canvas,
                alignment,
                margins,
                position: self.position.map(|position| position.at(moment)),
                font: first.font,
                size: first.size,
                outline: first.outline,
                shadow: first.shadow,
                boxed: base.boxed,
                clip: clip.map(|clip: Clip| {
                    let [x1, y1, x2, y2] = clip.rect;
                    Clip {
                        rect: [x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)],
                        ..clip
                    }
                }),
            }
        });
        build_text(chars, placement, styled)
    }
}

/// The override tags in a block, each its name (one of `TAGS`) and value;
/// a value in parentheses, `\t(\c&HFF&)` say, is kept whole.
fn tags(block: &str) -> impl Iterator<Item = (&'static str, &str)> {
    let mut rest = block;
    std::iter::from_fn(move || {
        loop {
            rest = &rest[rest.find('\\')? + 1..];
            let Some(name) = TAGS.iter().find(|tag| rest.starts_with(**tag)) else {
                continue;
            };
            let after = &rest[name.len()..];
            let end = if after.trim_start().starts_with('(') {
                let mut depth = 0;
                after
                    .char_indices()
                    .find_map(|(at, c)| {
                        match c {
                            '(' => depth += 1,
                            ')' => depth -= 1,
                            _ => return None,
                        }
                        (depth == 0).then_some(at + 1)
                    })
                    .unwrap_or(after.len())
            } else {
                after.find('\\').unwrap_or(after.len())
            };
            rest = &after[end..];
            return Some((*name, &after[..end]));
        }
    })
}

/// Where `\an` or `\a` puts the line, if its value is a number.
fn aligned(style: &Style, name: &str, value: &str) -> Option<u8> {
    let n = number(value)? as u8;
    Some(match (name, n) {
        ("an", 1..=9) => n,
        ("an", _) => style.alignment,
        // As VSFilter takes those SSA has no place for.
        (_, n) if n & 3 == 0 => from_legacy(5),
        (_, n) => from_legacy(n),
    })
}

/// `(x,y)`, or the first two of more numbers.
fn point(value: &str) -> Option<(f32, f32)> {
    let inner = value.trim().strip_prefix('(')?.strip_suffix(')')?;
    let mut numbers = inner.split(',').map(number);
    Some((numbers.next()??, numbers.next()??))
}

/// The numbers in parentheses a tag takes, if each is one: how many, and
/// the first eight.
fn arguments(value: &str) -> Option<(usize, [f32; 8])> {
    let inner = value.trim().strip_prefix('(')?.strip_suffix(')')?;
    let mut numbers = [0.0; 8];
    let mut count = 0;
    for n in inner.split(',') {
        let n = number(n)?;
        if let Some(slot) = numbers.get_mut(count) {
            *slot = n;
        }
        count += 1;
    }
    Some((count, numbers))
}

/// `\move(x1,y1,x2,y2[,t1,t2])`, its times in order.
fn moving(value: &str) -> Option<Position> {
    let (from, to, times) = match arguments(value)? {
        (4, [x1, y1, x2, y2, ..]) => ((x1, y1), (x2, y2), (0, 0)),
        (6, [x1, y1, x2, y2, t1, t2, ..]) => {
            let (t1, t2) = (time(t1), time(t2));
            ((x1, y1), (x2, y2), (t1.min(t2), t1.max(t2)))
        }
        _ => return None,
    };
    Some(Position::Moving { from, to, times })
}

/// `\t([t1,t2,][accel,]tags)`, if it changes anything that can change as
/// the line shows.
fn transition(value: &str) -> Option<Op> {
    let inner = value.trim().strip_prefix('(')?;
    let inner = inner.strip_suffix(')').unwrap_or(inner);
    let (head, changes) = inner.split_at(inner.find('\\')?);
    // Numbers before the tags, each followed by a comma.
    let mut numbers = [0.0; 3];
    let mut count = 0;
    if let Some((head, _)) = head.rsplit_once(',') {
        for n in head.split(',') {
            *numbers.get_mut(count)? = number(n).unwrap_or(0.0);
            count += 1;
        }
    }
    let (times, accel) = match (count, numbers) {
        (0, _) => ((0, 0), 1.0),
        (1, [accel, ..]) => ((0, 0), accel),
        (2, [t1, t2, _]) => ((time(t1), time(t2)), 1.0),
        (_, [t1, t2, accel]) => ((time(t1), time(t2)), accel),
    };
    let changes: Box<[Change]> = tags(changes)
        .filter_map(|(name, value)| change(name, value))
        .collect();
    (!changes.is_empty()).then_some(Op::Transition {
        times,
        accel,
        changes,
    })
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

/// A tag that can change as the line shows, if `name` is one and its value
/// is read.
fn change(name: &str, value: &str) -> Option<Change> {
    let number = number(value);
    let rgb = || {
        if value.trim().is_empty() {
            Some(None)
        } else {
            parse_color(value).map(Some)
        }
    };
    let alpha = || {
        let value = value.trim().trim_end_matches('&');
        let hex = value
            .strip_prefix("&H")
            .or_else(|| value.strip_prefix("&h"))
            .unwrap_or(value);
        u32::from_str_radix(hex, 16)
            .ok()
            .map(|alpha| (alpha & 0xff) as u8)
    };
    Some(match name {
        // Sizes relative to the one before (`\fs+2`) aren't read.
        "fs" if !value.trim_start().starts_with(['+', '-']) => Change::Size(number),
        "bord" => Change::Outline(number),
        "shad" => Change::Shadow(number),
        "c" | "1c" => Change::Color(Slot::Fill, rgb()?),
        "2c" => Change::Color(Slot::Secondary, rgb()?),
        "3c" => Change::Color(Slot::Outline, rgb()?),
        "4c" => Change::Color(Slot::Shadow, rgb()?),
        "alpha" => Change::Alpha(None, alpha()?),
        "1a" => Change::Alpha(Some(Slot::Fill), alpha()?),
        "2a" => Change::Alpha(Some(Slot::Secondary), alpha()?),
        "3a" => Change::Alpha(Some(Slot::Outline), alpha()?),
        "4a" => Change::Alpha(Some(Slot::Shadow), alpha()?),
        // A rectangle; clips to other shapes aren't read.
        "clip" | "iclip" => match arguments(value)? {
            (4, [x1, y1, x2, y2, ..]) => Change::Clip(Clip {
                rect: [x1, y1, x2, y2],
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
            Self::Outline(width) => {
                state.outline = width.map_or(style.outline, |width| {
                    toward(state.outline, width, k).max(0.0)
                });
            }
            Self::Shadow(offset) => {
                state.shadow = offset.map_or(style.shadow, |offset| {
                    toward(state.shadow, offset, k).max(0.0)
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
                    let color = slot.of_mut(&mut state.look);
                    let from = 255 - (*color & 0xff) as u8;
                    let alpha = toward_byte(from, alpha, k);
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
/// shows, if `name` is one; with no value, it's back as `style` has it.
/// Karaoke's take their place after those before them, `singing` keeping
/// when the next starts.
fn set(style: &Style, singing: &mut f32, name: &str, value: &str) -> Option<Set> {
    let number = number(value);
    let on = |default: bool| number.map_or(default, |n| n != 0.0);
    Some(match name {
        "i" => Set::Italic(on(style.italic)),
        "b" => Set::Bold(number.map_or(style.bold, is_bold)),
        "u" => Set::Underline(on(style.underline)),
        "s" => Set::Strikeout(on(style.strikeout)),
        "fn" => {
            let font = value.trim();
            Set::Font(if font.is_empty() {
                style.font.clone()
            } else {
                font.into()
            })
        }
        "k" | "K" | "kf" | "ko" => {
            let length = number.unwrap_or(0.0).max(0.0);
            // A sweep is taken to be sung halfway through.
            let sung = match name {
                "K" | "kf" => *singing + length / 2.0,
                _ => *singing,
            };
            *singing += length;
            Set::Sing(Karaoke {
                at: (sung * 10.0).round() as u32,
                outlined: name != "ko",
            })
        }
        _ => return None,
    })
}

impl Set {
    fn apply(&self, state: &mut State, karaoke: &mut Option<Karaoke>) {
        match self {
            Self::Italic(on) => state.italic = *on,
            Self::Bold(on) => state.bold = *on,
            Self::Underline(on) => state.look.underline = *on,
            Self::Strikeout(on) => state.look.strikeout = *on,
            Self::Font(font) => state.font = font.clone(),
            Self::Sing(syllable) => *karaoke = Some(*syllable),
        }
    }
}

#[cfg(test)]
#[path = "tests/tags.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/tags_properties.rs"]
mod properties;
