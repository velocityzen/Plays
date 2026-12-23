//! A WebVTT file read whole, as browsers read it, rather than as FFmpeg
//! demuxes it: FFmpeg ends a block only at a blank line, so a file whose
//! cues follow one another without one is all header to it, and drops
//! its STYLE and REGION blocks.

use std::mem;

use super::Header;
use super::header::{Reading, lines};
use crate::Text;

/// How many cues room is made for at most before a file is read: more
/// than a film's most often has, as a file of arrows has none.
const ROOM: usize = 4096;

/// The spaces around a cue's timings, as the spec has them.
const SPACES: [char; 3] = [' ', '\t', '\x0C'];

/// A WebVTT file read whole.
#[derive(Debug, Default, PartialEq)]
pub struct File {
    /// What its STYLE and REGION blocks before its first cue say.
    pub header: Header,
    /// What its cues show, by when they start, those starting together
    /// by when they end, the last first, and those ending together too in
    /// the order its file has them: those that show nothing, or end by
    /// their start, left out.
    pub cues: Vec<Shown>,
}

/// What a cue shows from `start` till `end`, in seconds.
#[derive(Debug, PartialEq)]
pub struct Shown {
    pub start: f64,
    pub end: f64,
    pub text: Text,
}

/// A cue's timings, settings and identifier, as its file has them.
struct Timing<'a> {
    start: f64,
    end: f64,
    settings: &'a str,
    identifier: Option<&'a str>,
}

/// Where a file's being read: the block its last line was in.
enum State<'a> {
    /// Its header: its first cue's not yet started.
    Header {
        reading: Reading,
        /// The last line, if it starts a block: its identifier, if it's
        /// a cue's.
        first: Option<&'a str>,
        /// Whether the last line was empty.
        empty: bool,
    },
    /// Between blocks.
    Between,
    /// A block's first line read: a cue's identifier, if the next line
    /// has its timings.
    First(&'a str),
    /// A cue's text, its lines kept as they're read.
    Cue(Timing<'a>),
    /// A block that isn't a cue, till it ends.
    Other,
}

/// A file being read a line at a time.
struct Reader<'a> {
    state: State<'a>,
    header: Header,
    /// The text of the cue being read.
    text: String,
    cues: Vec<Shown>,
}

impl File {
    /// The WebVTT file `text` is, if it starts as one, `WEBVTT` its first
    /// line's first word, as the spec's parser reads it, but for what
    /// starts a STYLE or REGION block (`Reading::line`): a block ends at
    /// an empty line or one with an arrow, `-->`, which starts a cue; a
    /// cue's identifier its block's first line, if the next has its
    /// timings; a NOTE, or a block that isn't a cue, passed over.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let after = text.strip_prefix("WEBVTT")?;
        if !matches!(after.chars().next(), None | Some(' ' | '\t' | '\n' | '\r')) {
            return None;
        }
        let mut reader = Reader {
            state: State::Header {
                reading: Reading::default(),
                first: None,
                empty: false,
            },
            header: Header::default(),
            text: String::new(),
            // Each cue starts at a line with an arrow.
            cues: Vec::with_capacity(after.matches("-->").take(ROOM).count()),
        };
        for line in lines(after) {
            reader.line(line);
        }
        Some(reader.end())
    }
}

impl<'a> Reader<'a> {
    fn line(&mut self, line: &'a str) {
        let arrow = line.contains("-->");
        self.state = match mem::replace(&mut self.state, State::Other) {
            State::Header { reading, first, .. } if arrow => {
                self.header = reading.header();
                self.cue(line, first)
            }
            State::Header {
                mut reading, empty, ..
            } => {
                reading.line(line);
                State::Header {
                    reading,
                    first: (empty && !line.is_empty()).then_some(line),
                    empty: line.is_empty(),
                }
            }
            State::Cue(cue) if line.is_empty() || arrow => {
                self.add(&cue);
                if arrow {
                    self.cue(line, None)
                } else {
                    State::Between
                }
            }
            State::Cue(cue) => {
                if !self.text.is_empty() {
                    self.text.push('\n');
                }
                self.text.push_str(line);
                State::Cue(cue)
            }
            State::First(identifier) if arrow => self.cue(line, Some(identifier)),
            _ if line.is_empty() => State::Between,
            _ if arrow => self.cue(line, None),
            State::Between => State::First(line),
            State::First(_) | State::Other => State::Other,
        };
    }

    /// The cue whose timings `line` has, identified as `identifier`, its
    /// text to come; a block that isn't a cue if `line` has none.
    fn cue(&mut self, line: &'a str, identifier: Option<&'a str>) -> State<'a> {
        self.text.clear();
        match timings(line) {
            Some((start, end, settings)) => State::Cue(Timing {
                start,
                end,
                settings,
                identifier,
            }),
            None => State::Other,
        }
    }

    /// `cue`, its text read, among the file's, if it shows anything.
    fn add(&mut self, cue: &Timing<'_>) {
        if cue.end <= cue.start {
            return;
        }
        let settings = Some(cue.settings).filter(|settings| !settings.is_empty());
        if let Some(text) = self.header.text(&self.text, cue.identifier, settings) {
            self.cues.push(Shown {
                start: cue.start,
                end: cue.end,
                text,
            });
        }
    }

    /// The file read, its last block ended where it does.
    fn end(mut self) -> File {
        match mem::replace(&mut self.state, State::Other) {
            State::Header { reading, .. } => self.header = reading.header(),
            State::Cue(cue) => self.add(&cue),
            _ => {}
        }
        // The spec's order: by start, then the one ending last first, which
        // goes lowest; stable, so those ending together stay in their
        // file's order.
        let order =
            |a: &Shown, b: &Shown| a.start.total_cmp(&b.start).then(b.end.total_cmp(&a.end));
        if !self.cues.is_sorted_by(|a, b| order(a, b).is_le()) {
            self.cues.sort_by(order);
        }
        File {
            header: self.header,
            cues: self.cues,
        }
    }
}

/// A cue's start and end, in seconds, and its settings, as a line of its
/// timings has them; none if `line` isn't one.
fn timings(line: &str) -> Option<(f64, f64, &str)> {
    let (start, rest) = timestamp(line.trim_start_matches(SPACES))?;
    let rest = rest.trim_start_matches(SPACES).strip_prefix("-->")?;
    let (end, rest) = timestamp(rest.trim_start_matches(SPACES))?;
    Some((start, end, rest.trim_matches(SPACES)))
}

/// The time `text` starts with, in seconds, as a WebVTT timestamp has it,
/// `mm:ss.ttt` or `h…:mm:ss.ttt`, its minutes and seconds under 60, and
/// what's after it; none if it starts with none.
fn timestamp(text: &str) -> Option<(f64, &str)> {
    let (first, length, rest) = digits(text);
    if length == 0 {
        return None;
    }
    let (second, 2, rest) = digits(rest.strip_prefix(':')?) else {
        return None;
    };
    // The spec's hours where it's not two digits, or over 59, which as
    // minutes would be read as none.
    let (hours, minutes, seconds, rest) = if length != 2 || rest.starts_with(':') {
        let (third, 2, rest) = digits(rest.strip_prefix(':')?) else {
            return None;
        };
        (first, second, third, rest)
    } else {
        (0.0, first, second, rest)
    };
    let (thousandths, 3, rest) = digits(rest.strip_prefix('.')?) else {
        return None;
    };
    if minutes > 59.0 || seconds > 59.0 {
        return None;
    }
    let time = hours * 3600.0 + minutes * 60.0 + seconds + thousandths / 1000.0;
    Some((time, rest))
}

/// The number the digits `text` starts with make, how many there are,
/// and what's after them.
fn digits(text: &str) -> (f64, usize, &str) {
    let length = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let value = text.as_bytes()[..length]
        .iter()
        .fold(0.0, |value, digit| value * 10.0 + f64::from(digit - b'0'));
    (value, length, &text[length..])
}

#[cfg(test)]
#[path = "tests/file.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/file_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/file_fuzz.rs"]
mod fuzz;
