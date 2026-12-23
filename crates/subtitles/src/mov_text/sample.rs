//! A timed text sample: its text, UTF-8, or UTF-16 after a byte order
//! mark, then the boxes that style (`styl`), highlight (`hlit`, `hclr`),
//! sing (`krok`), link (`href`) and blink (`blnk`) its characters,
//! counted from 0 at its first, line breaks too; its text box (`tbox`)
//! and scroll delay (`dlay`). Its wrapping (`twrp`) is passed over.

use std::borrow::Cow;

use super::entry::{CONTINUOUS_KARAOKE, Entry, Style, text_box_of};
use crate::Text;
use crate::cue::{Span, TextBuilder};
use crate::mp4::boxes;
use crate::utf16;

/// How long blinking text shows, then how long it doesn't, in seconds.
pub const BLINK: f64 = 0.5;
/// The color of linked text, which is underlined, 0xRRGGBB: blue, as
/// 3GPP suggests.
pub const LINK: u32 = 0x00_00FF;
/// How many times at most blinking text goes or comes back in a sample;
/// past them it shows.
const BLINKS: u32 = 240;
/// A color drawn as the settings' (`None`), 0xRRGGBB.
const WHITE: u32 = 0xFF_FFFF;
/// How many of a sample's karaoke events are sung at most: past them, the
/// rest isn't, as each is a moment its whole text shows anew.
const MOST_EVENTS: usize = 1024;
/// How many times a sample's own bytes what it shows is kept to, as each
/// moment holds its whole text anew: past that, the rest of it is one
/// moment, neither sung nor blinking.
const KEPT: usize = 16;
/// What a sample shows is kept to that, or to this many bytes, whichever
/// is more.
const KEPT_AT_LEAST: usize = 1 << 20;
/// How many links and how many blinking ranges a sample has at most: past
/// them, the rest aren't.
const MOST_RANGES: usize = 256;

/// A sample, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample<'a> {
    text: Cow<'a, str>,
    /// Its style records: the first character, the first past it, and
    /// the style.
    styles: &'a [[u8; 12]],
    /// Its characters highlighted, the first and the first past them.
    highlight: Option<(u16, u16)>,
    /// The highlight's color, 0xRRGGBBAA.
    highlight_color: Option<u32>,
    /// Its karaoke's start, in its track's ticks from its own, and its
    /// events (`event`).
    karaoke: Option<(u32, &'a [[u8; 8]])>,
    links: Vec<(u16, u16)>,
    blinks: Vec<(u16, u16)>,
    /// Its text box, over its entry's: top, left, bottom and right.
    text_box: Option<[i16; 4]>,
    /// How long it's held still while it scrolls, in its track's ticks.
    delay: u32,
    /// How many bytes it was read from.
    read: usize,
}

/// What shows of a sample from a moment on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    /// The characters its karaoke highlights.
    sung: Option<(u16, u16)>,
    /// Whether its blinking text is out.
    out: bool,
}

impl<'a> Sample<'a> {
    /// The sample `bytes` holds: none if they're too few for its text's
    /// length. Bytes that aren't UTF-8 or UTF-16 are replaced, and boxes
    /// too short for what they hold passed over.
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let (length, rest) = bytes.split_first_chunk::<2>()?;
        let (text, modifiers) =
            rest.split_at(usize::from(u16::from_be_bytes(*length)).min(rest.len()));
        let mut sample = Self {
            text: decoded(text),
            styles: &[],
            highlight: None,
            highlight_color: None,
            karaoke: None,
            links: Vec::new(),
            blinks: Vec::new(),
            text_box: None,
            delay: 0,
            read: bytes.len(),
        };
        for (kind, content) in boxes(modifiers) {
            match &kind {
                b"styl" => {
                    let Some((count, records)) = content.split_first_chunk::<2>() else {
                        continue;
                    };
                    let records = records.as_chunks::<12>().0;
                    let count = usize::from(u16::from_be_bytes(*count));
                    sample.styles = &records[..count.min(records.len())];
                }
                b"hlit" => sample.highlight = range(content).or(sample.highlight),
                b"hclr" => {
                    let color = content.first_chunk::<4>().copied().map(u32::from_be_bytes);
                    sample.highlight_color = color.or(sample.highlight_color);
                }
                b"krok" => {
                    let Some((start, rest)) = content.split_first_chunk::<4>() else {
                        continue;
                    };
                    let Some((count, events)) = rest.split_first_chunk::<2>() else {
                        continue;
                    };
                    let events = events.as_chunks::<8>().0;
                    let count = usize::from(u16::from_be_bytes(*count));
                    let events = &events[..count.min(events.len()).min(MOST_EVENTS)];
                    sample.karaoke = Some((u32::from_be_bytes(*start), events));
                }
                b"href" if sample.links.len() < MOST_RANGES => sample.links.extend(range(content)),
                b"blnk" if sample.blinks.len() < MOST_RANGES => {
                    sample.blinks.extend(range(content));
                }
                b"tbox" => {
                    let text_box = content.first_chunk::<8>().map(text_box_of);
                    sample.text_box = text_box.or(sample.text_box);
                }
                b"dlay" => {
                    let delay = content.first_chunk::<4>().copied();
                    sample.delay = delay.map_or(sample.delay, u32::from_be_bytes);
                }
                _ => {}
            }
        }
        Some(sample)
    }

    /// What it shows from `start` till `end` (seconds; `None` where it's
    /// open) in a track whose samples start from `entry` and whose ticks
    /// last `tick` seconds: `each` text, from when to when it shows, a
    /// moment at a time as its karaoke sings and its blinking text goes
    /// and comes back, those it shows nothing in left out. Blinking text
    /// shows throughout a sample that's open, and text scrolls only in
    /// one that isn't (`Entry::placed`). Past `KEPT` times what it was
    /// read from, its text shows to the end as it is.
    pub fn shows(
        &self,
        entry: &Entry,
        (start, end): (f64, Option<f64>),
        tick: f64,
        mut each: impl FnMut(f64, Option<f64>, Text),
    ) {
        let length = end.map(|end| end - start);
        let continuous = entry.flags & CONTINUOUS_KARAOKE != 0;
        // How many times its blinking text goes or comes back, as long as
        // it blinks; the last at its end, if it's then, passed over. The
        // most is how far `changes` may grow.
        let toggles = match length {
            Some(length) if !self.blinks.is_empty() => ((length / BLINK) as u32).min(BLINKS),
            _ => 0,
        };
        // When what it shows may change, in seconds from its start.
        let events = self.karaoke.map_or(0, |(_, events)| events.len() + 1);
        let mut changes = Vec::with_capacity(events + toggles as usize);
        if let Some((from, events)) = self.karaoke {
            changes.push(f64::from(from) * tick);
            changes.extend(events.iter().map(|sung| f64::from(event(sung).0) * tick));
        }
        changes.extend((1..=toggles).map(|toggle| f64::from(toggle) * BLINK));
        // Those it shows something from, before its end: a moment before
        // its length can start at its end, its start added.
        changes.retain(|&at| end.is_none_or(|end| start + at < end));
        changes.sort_by(f64::total_cmp);
        let marks = self.marks();
        let mut singing = Singing::new(self.karaoke, tick, continuous);
        let mut moment = |at: f64| {
            let blink = (at / BLINK) as u32;
            Moment {
                sung: singing.at(at),
                // Out every other time, as long as it blinks.
                out: blink % 2 == 1 && blink < BLINKS,
            }
        };
        let most = KEPT.saturating_mul(self.read).max(KEPT_AT_LEAST);
        let mut kept = 0_usize;
        let mut from = (0.0, moment(0.0));
        for at in changes.into_iter().map(Some).chain([None]) {
            let next = at.map(|at| (at, moment(at)));
            if next.is_some_and(|(_, next)| next == from.1) {
                continue;
            }
            let timing = (length, from.0, f64::from(self.delay) * tick);
            if kept > most {
                let plain = Moment {
                    sung: None,
                    out: false,
                };
                if let Some(text) = self.text(entry, &marks, plain, timing) {
                    each(start + from.0, end, text);
                }
                return;
            }
            if let Some(text) = self.text(entry, &marks, from.1, timing) {
                let till = next.map_or(end, |(at, _)| Some(start + at));
                kept += text.text.len() + text.spans.len() * size_of::<Span>();
                each(start + from.0, till, text);
            }
            if let Some(next) = next {
                from = next;
            }
        }
    }

    /// Whether each of its characters is linked (`LINKED`) and whether it
    /// blinks (`BLINKING`), by its number.
    fn marks(&self) -> Vec<u8> {
        let length = self.text.chars().count();
        // How many links and blinking ranges start at each character, and
        // end before it, then how many it's in.
        let mut starts = vec![[0_i32; 2]; length + 1];
        for (n, ranges) in [&self.links, &self.blinks].into_iter().enumerate() {
            for &(first, past) in ranges {
                let (first, past) = (usize::from(first), usize::from(past).min(length));
                if first < past {
                    starts[first][n] += 1;
                    starts[past][n] -= 1;
                }
            }
        }
        let mut within = [0; 2];
        starts[..length]
            .iter()
            .map(|start| {
                within = [within[0] + start[0], within[1] + start[1]];
                (u8::from(within[0] > 0) * LINKED) | (u8::from(within[1] > 0) * BLINKING)
            })
            .collect()
    }

    /// Its text as it shows at `moment`, starting from `entry`; none if
    /// it's nothing but spaces. Its size is its first letter's to the
    /// entry's, and its fonts those of the entry's other than its own.
    /// It's placed in its text box, scrolled through it as `timing` says
    /// (`Entry::placed`).
    fn text(
        &self,
        entry: &Entry,
        marks: &[u8],
        moment: Moment,
        timing: (Option<f64>, f64, f64),
    ) -> Option<Text> {
        let within = |range: Option<(u16, u16)>, at: usize| {
            range.is_some_and(|(first, past)| usize::from(first) <= at && at < usize::from(past))
        };
        let mut styles = self.styles.iter().map(record).peekable();
        let mut text = TextBuilder::with_capacity(self.text.len());
        let mut size = None;
        // The last font ID read, and its number in the text.
        let mut font = (entry.style.font, 0);
        for (at, c) in self.text.chars().enumerate() {
            while styles
                .peek()
                .is_some_and(|((_, past), _)| usize::from(*past) <= at)
            {
                styles.next();
            }
            let style = styles
                .peek()
                .filter(|(range, _)| within(Some(*range), at))
                .map_or(entry.style, |(_, style)| *style);
            let mark = marks.get(at).copied().unwrap_or(0);
            if c == '\r' || (moment.out && mark & BLINKING != 0) {
                continue;
            }
            if !c.is_whitespace() {
                size.get_or_insert(style.size);
            }
            if style.font != font.0 {
                let named = entry
                    .font(style.font)
                    .filter(|_| style.font != entry.style.font);
                font = (style.font, named.map_or(0, |name| text.font(name)));
            }
            let linked = mark & LINKED != 0;
            let color = if linked { LINK } else { style.color >> 8 };
            let mut looks = Span {
                italic: style.italic,
                bold: style.bold,
                underline: style.underline || linked,
                color: (color != WHITE).then_some(color),
                font: font.1,
                ..Span::default()
            };
            if within(self.highlight, at) || within(moment.sung, at) {
                // Its background in the highlight color; or, without one,
                // its color and its background's swapped.
                match self.highlight_color {
                    Some(highlight) => looks.background = Some(highlight),
                    None => {
                        looks.color = Some(entry.background >> 8);
                        looks.background = Some((color << 8) | 0xFF);
                    }
                }
            }
            text.push(c, looks);
        }
        let mut text = text.finish((entry.placement, entry.align), None)?;
        if let Some((cue_box, text_box)) =
            entry.placed(self.text_box.unwrap_or(entry.text_box), timing)
        {
            text.cue_box = Some(cue_box);
            text.text_box = Some(Box::new(text_box));
        }
        if let Some(size) = size.filter(|&size| size > 0 && entry.style.size > 0) {
            text.size = f32::from(size) / f32::from(entry.style.size);
        }
        Some(text)
    }
}

/// A character's mark: it's linked.
const LINKED: u8 = 1;
/// A character's mark: it blinks.
const BLINKING: u8 = 2;

/// A sample's karaoke, sung as time goes on: each moment asked of is no
/// earlier than the last, so its events are gone through once.
struct Singing<'a> {
    events: &'a [[u8; 8]],
    /// The next event, and when it starts, in seconds.
    next: usize,
    from: f64,
    /// What the events before it sang last.
    sung: Option<(u16, u16)>,
    tick: f64,
    continuous: bool,
}

impl<'a> Singing<'a> {
    fn new(karaoke: Option<(u32, &'a [[u8; 8]])>, tick: f64, continuous: bool) -> Self {
        let (from, events) = karaoke.unwrap_or((0, &[]));
        Self {
            events,
            next: 0,
            from: f64::from(from) * tick,
            sung: None,
            tick,
            continuous,
        }
    }

    /// The characters it highlights `at` seconds from its sample's start:
    /// those of the event then, or, where it's continuous, all from the
    /// first up to the last that's been sung or is.
    fn at(&mut self, at: f64) -> Option<(u16, u16)> {
        let continuous = self.continuous;
        while let Some(sung) = self.events.get(self.next) {
            let (end, (first, last)) = event(sung);
            let end = f64::from(end) * self.tick;
            if at < self.from {
                break;
            }
            // A pause where it sings nothing.
            let sings =
                (first < last).then_some(if continuous { (0, last) } else { (first, last) });
            if at < end {
                return sings.or(self.sung.filter(|_| continuous));
            }
            self.sung = sings.or(self.sung);
            self.from = end;
            self.next += 1;
        }
        self.sung.filter(|_| continuous)
    }
}

/// The text of `bytes`: UTF-16 after a byte order mark, else UTF-8.
fn decoded(bytes: &[u8]) -> Cow<'_, str> {
    utf16::marked(bytes).map_or_else(|| String::from_utf8_lossy(bytes), Cow::Owned)
}

/// A style record's characters, the first and the first past them, and
/// its style.
fn record(record: &[u8; 12]) -> ((u16, u16), Style) {
    let [a, b, c, d, style @ ..] = *record;
    let range = (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
    (range, Style::read(&style))
}

/// A karaoke event's end, in its track's ticks from its sample's start,
/// and the characters it sings, the first and the first past them.
fn event(event: &[u8; 8]) -> (u32, (u16, u16)) {
    let [a, b, c, d, e, f, g, h] = *event;
    let range = (u16::from_be_bytes([e, f]), u16::from_be_bytes([g, h]));
    (u32::from_be_bytes([a, b, c, d]), range)
}

/// The range of characters `bytes` start with: the first, and the first
/// past it.
fn range(bytes: &[u8]) -> Option<(u16, u16)> {
    let [a, b, c, d] = *bytes.first_chunk::<4>()?;
    Some((u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])))
}

#[cfg(test)]
#[path = "tests/sample.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/sample_properties.rs"]
mod properties;
