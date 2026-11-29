//! What a WebVTT header has before its first cue that FFmpeg drops: its
//! STYLE blocks' rules and its REGION blocks' regions, read a line at a
//! time (`Reading`), as a file read whole is (`File`) and as MP4 and
//! Matroska keep a track's.

use super::{CueBox, Regions, Sheet, parse};
use crate::Text;

/// What a header's STYLE and REGION blocks say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    pub sheet: Sheet,
    pub regions: Regions,
}

/// The kind of block a line's in.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Block {
    Style,
    Region,
    #[default]
    Other,
}

/// A header being read a line at a time: its STYLE blocks' CSS, its
/// REGION blocks' regions, and the block its last line was in.
#[derive(Default)]
pub(super) struct Reading {
    css: String,
    regions: Regions,
    /// The settings of the REGION block a line's in.
    settings: String,
    block: Block,
}

impl Header {
    /// The STYLE and REGION blocks a WebVTT header's `bytes` have before
    /// their first cue. Bytes that aren't UTF-8 are replaced.
    pub fn read(bytes: &[u8]) -> Self {
        let text = String::from_utf8_lossy(bytes);
        let mut reading = Reading::default();
        for line in lines(&text).take_while(|line| !line.contains("-->")) {
            reading.line(line);
        }
        reading.header()
    }

    /// The text of a cue of this file's identified as `identifier`, as
    /// its rules have it look, in the box its `settings` set among its
    /// regions, where they set one; none if it's nothing but spaces.
    pub fn text(
        &self,
        payload: &str,
        identifier: Option<&str>,
        settings: Option<&str>,
    ) -> Option<Text> {
        let mut text = parse(payload, &self.sheet, identifier)?;
        text.cue_box = settings.and_then(|settings| CueBox::of_in(settings, &self.regions));
        Some(text)
    }
}

impl Reading {
    /// Take `line` of a header, which has no arrow: as browsers read
    /// one, a line of `STYLE` or `REGION` outside another block starts
    /// one, as the spec has it at a block's start, wherever it is (after
    /// a NOTE's lines, with no blank line between), and an empty line
    /// ends it.
    pub(super) fn line(&mut self, line: &str) {
        let kept = match self.block {
            _ if line.is_empty() => return self.end_block(),
            Block::Style => &mut self.css,
            Block::Region => &mut self.settings,
            Block::Other => {
                if named(line, "STYLE") {
                    self.block = Block::Style;
                } else if named(line, "REGION") {
                    self.block = Block::Region;
                }
                return;
            }
        };
        kept.push_str(line);
        kept.push('\n');
    }

    /// The header read, its last block ended where its cues start.
    pub(super) fn header(mut self) -> Header {
        self.end_block();
        Header {
            sheet: Sheet::parse(&self.css),
            regions: self.regions,
        }
    }

    fn end_block(&mut self) {
        if self.block == Block::Region {
            self.regions.add(&self.settings);
            self.settings.clear();
        }
        self.block = Block::Other;
    }
}

/// The lines of `text`, each ended by a CR, an LF or both, as the spec
/// splits them.
pub(super) fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let Some(at) = text.find(['\r', '\n']) else {
            rest = None;
            return Some(text);
        };
        let ending = if text[at..].starts_with("\r\n") { 2 } else { 1 };
        rest = Some(&text[at + ending..]);
        Some(&text[..at])
    })
}

/// Whether a block's first line is `name`, perhaps with spaces or tabs
/// after it.
fn named(line: &str, name: &str) -> bool {
    line.strip_prefix(name)
        .is_some_and(|rest| rest.trim_start_matches([' ', '\t']).is_empty())
}

#[cfg(test)]
#[path = "tests/header.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/header_properties.rs"]
mod properties;
