//! What a WebVTT file's header has before its first cue that FFmpeg
//! drops: its STYLE blocks' rules and its REGION blocks' regions.

use std::io::{self, BufRead};

use super::{CueBox, Regions, Sheet, parse};
use crate::Text;

/// What a file's STYLE and REGION blocks say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    pub sheet: Sheet,
    pub regions: Regions,
}

/// The kind of block a line's in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Style,
    Region,
    Other,
}

impl Header {
    /// The STYLE and REGION blocks a WebVTT `file` has before its first
    /// cue, read. Bytes that aren't UTF-8 are replaced.
    ///
    /// # Errors
    ///
    /// Where `file` can't be read.
    pub fn read(mut file: impl BufRead) -> io::Result<Self> {
        let mut css = String::new();
        let mut regions = Regions::default();
        // The settings of the REGION block a line's in.
        let mut settings = String::new();
        let mut line = Vec::new();
        // Whether the next line starts a block, and the kind it's in.
        let (mut starting, mut block) = (true, Block::Other);
        loop {
            line.clear();
            let ended = file.read_until(b'\n', &mut line)? == 0;
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end_matches(['\n', '\r']);
            let cue = text.contains("-->");
            if ended || cue || text.is_empty() {
                if block == Block::Region {
                    regions.add(&settings);
                    settings.clear();
                }
                if ended || cue {
                    break;
                }
                starting = true;
            } else if starting {
                starting = false;
                block = if named(text, "STYLE") {
                    Block::Style
                } else if named(text, "REGION") {
                    Block::Region
                } else {
                    Block::Other
                };
            } else {
                let kept = match block {
                    Block::Style => &mut css,
                    Block::Region => &mut settings,
                    Block::Other => continue,
                };
                kept.push_str(text);
                kept.push('\n');
            }
        }
        Ok(Self {
            sheet: Sheet::parse(&css),
            regions,
        })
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
