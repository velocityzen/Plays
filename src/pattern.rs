//! Patterns for a line of text about a file.
//!
//! A pattern is text with tags in braces, such as `{artist} – {title}`. Each
//! [`Tag`] stands for a value of the file. If the file does not have a value,
//! the line leaves out the tag and the text before it. If the tag is in
//! parentheses or square brackets, the line leaves out the whole part.

use media::{Source, Tags};

/// The largest number of characters in a pattern.
pub const MAX_PATTERN_CHARS: usize = 200;

/// The most characters shown of what a tag says.
const MAX_SHOWN: usize = 300;

/// A value of a file that a pattern can contain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    /// The title, or the name of the file if there is no title.
    Title,
    /// The artist, or the artist of the album if there is no artist.
    Artist,
    Album,
    AlbumArtist,
    Disc,
    /// The track number, with at least two digits, such as `03`.
    Track,
    Year,
    /// The name of the file.
    File,
}

impl Tag {
    /// All tags, with their names in a pattern.
    pub const ALL: [(Tag, &str); 8] = [
        (Tag::Title, "title"),
        (Tag::Artist, "artist"),
        (Tag::Album, "album"),
        (Tag::AlbumArtist, "album_artist"),
        (Tag::Disc, "disc"),
        (Tag::Track, "track"),
        (Tag::Year, "year"),
        (Tag::File, "file"),
    ];

    /// Whether it names the file, where the others say more of it.
    fn names(self) -> bool {
        matches!(self, Self::Title | Self::File)
    }

    /// What the file called `name` says for it, in `tags`.
    fn said(self, tags: &Tags, name: &str) -> Option<String> {
        let text = |text: &Option<String>| text.as_deref().and_then(shown);
        match self {
            Self::Title => text(&tags.title).or_else(|| shown(name)),
            Self::Artist => tags.artist_or_album_artist().and_then(shown),
            Self::Album => text(&tags.album),
            Self::AlbumArtist => text(&tags.album_artist),
            Self::Disc => tags.disc.map(|disc| disc.to_string()),
            Self::Track => tags.track.map(|track| format!("{track:02}")),
            Self::Year => tags.year.map(|year| year.to_string()),
            Self::File => shown(name),
        }
    }
}

/// `text` as it shows in one line: its line breaks as spaces, without what
/// `network::shown_name` leaves out, and `MAX_SHOWN` characters at most.
fn shown(text: &str) -> Option<String> {
    let line: Vec<&str> = text.split_whitespace().collect();
    let line = network::shown_name(&line.join(" "));
    let line: String = line.chars().take(MAX_SHOWN).collect();
    (!line.is_empty()).then_some(line)
}

/// Converts `text` into a valid pattern. This removes control characters, and
/// everything after the first [`MAX_PATTERN_CHARS`] characters.
pub fn fitted(text: &str) -> String {
    let kept = text.chars().filter(|c| !c.is_control());
    kept.take(MAX_PATTERN_CHARS).collect()
}

/// Returns a list of all tags as text for the user, such as "{title}, … and
/// {file}".
pub fn tags() -> String {
    let named: Vec<String> = Tag::ALL
        .iter()
        .map(|(_, name)| format!("{{{name}}}"))
        .collect();
    let (last, others) = named.split_last().expect("some");
    format!("{} and {last}", others.join(", "))
}

/// A part of a pattern.
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    Tag(Tag),
    /// Tags in brackets, with what's between them.
    Bracketed(char, Vec<Part>, char),
}

/// A pattern that is ready to use.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern(Vec<Part>);

/// A part of a line. `names` tells whether the part is the name of the file,
/// or other information about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub names: bool,
}

impl Pattern {
    /// Reads a pattern.
    ///
    /// Every text is valid. Unknown tags, brackets without a partner, and
    /// brackets without a tag inside are normal text.
    pub fn new(text: &str) -> Self {
        let text = fitted(text);
        let mut rest = text.as_str();
        // What's read so far, and in each bracket still open.
        let mut parts = Vec::new();
        let mut open: Vec<(char, Vec<Part>)> = Vec::new();
        while let Some(c) = rest.chars().next() {
            if let Some((tag, after)) = tag_at(rest) {
                innermost(&mut parts, &mut open).push(Part::Tag(tag));
                rest = after;
                continue;
            }
            rest = &rest[c.len_utf8()..];
            if matches!(c, '(' | '[') {
                open.push((c, Vec::new()));
            } else if let Some((opening, inside)) = open.pop_if(|(opening, _)| closes(*opening, c))
            {
                close(innermost(&mut parts, &mut open), opening, inside, c);
            } else {
                add_text(innermost(&mut parts, &mut open), c);
            }
        }
        // Those never closed are text.
        while let Some((opening, inside)) = open.pop() {
            let here = innermost(&mut parts, &mut open);
            add_text(here, opening);
            add_all(here, inside);
        }
        Self(parts)
    }

    /// Returns `true` if the pattern contains a tag other than `{file}`. The
    /// caller must then read the tags of the file.
    pub fn reads_tags(&self) -> bool {
        fn any(parts: &[Part]) -> bool {
            parts.iter().any(|part| match part {
                Part::Text(_) => false,
                Part::Tag(tag) => *tag != Tag::File,
                Part::Bracketed(_, inside, _) => any(inside),
            })
        }
        any(&self.0)
    }

    /// Returns the line for the file `source` with these `tags`. If the line
    /// is empty, it contains the name of the file.
    pub fn line(&self, source: &Source, tags: &Tags) -> Vec<Run> {
        let name = source.name();
        let mut line = filled(&self.0, tags, &name);
        let ends = |text: &str| text.trim().is_empty();
        // No space around it.
        while line.last().is_some_and(|run| ends(&run.text)) {
            line.pop();
        }
        if let Some(last) = line.last_mut() {
            last.text.truncate(last.text.trim_end().len());
        }
        line.drain(..line.iter().take_while(|run| ends(&run.text)).count());
        if let Some(first) = line.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        if line.is_empty() {
            line.push(Run {
                text: name,
                names: true,
            });
        }
        // With no name in it, all of it stands for one.
        if !line.iter().any(|run| run.names) {
            line.iter_mut().for_each(|run| run.names = true);
        }
        line
    }
}

/// Joins the parts of a line into one text.
pub fn text(line: &[Run]) -> String {
    line.iter().map(|run| run.text.as_str()).collect()
}

/// The tag that `text` starts with, `{title}`, and what follows it.
fn tag_at(text: &str) -> Option<(Tag, &str)> {
    let (name, after) = text.strip_prefix('{')?.split_once('}')?;
    let (tag, _) = Tag::ALL.iter().find(|(_, known)| *known == name)?;
    Some((*tag, after))
}

/// Where what's read next goes: in the last bracket of those `open`, else
/// in `parts`.
fn innermost<'a>(parts: &'a mut Vec<Part>, open: &'a mut [(char, Vec<Part>)]) -> &'a mut Vec<Part> {
    open.last_mut().map_or(parts, |(_, inside)| inside)
}

fn closes(opening: char, closing: char) -> bool {
    matches!((opening, closing), ('(', ')') | ('[', ']'))
}

/// Add `inside`, between the brackets `opening` and `closing`, to `parts`:
/// as text, where it has no tag.
fn close(parts: &mut Vec<Part>, opening: char, inside: Vec<Part>, closing: char) {
    if inside.iter().any(|part| !matches!(part, Part::Text(_))) {
        parts.push(Part::Bracketed(opening, inside, closing));
        return;
    }
    add_text(parts, opening);
    add_all(parts, inside);
    add_text(parts, closing);
}

/// Add `more` to `parts`, text going on from text.
fn add_all(parts: &mut Vec<Part>, more: Vec<Part>) {
    for part in more {
        match part {
            Part::Text(text) => text.chars().for_each(|c| add_text(parts, c)),
            part => parts.push(part),
        }
    }
}

/// Add `c` to the text that `parts` ends with, or as text of its own.
fn add_text(parts: &mut Vec<Part>, c: char) {
    match parts.last_mut() {
        Some(Part::Text(text)) => text.push(c),
        _ => parts.push(Part::Text(c.into())),
    }
}

/// What `parts` have the file called `name` say, in `tags`; nothing, where
/// it says none of their tags. The text before a tag shows with it: where
/// something shows before that, or the pattern starts with it. The text
/// after the last tag shows with that one.
fn filled(parts: &[Part], tags: &Tags, name: &str) -> Vec<Run> {
    let mut line: Vec<Run> = Vec::new();
    let mut before: Option<&str> = None;
    // Whether what's before the text shows, so far: a start does.
    let mut starts = true;
    let mut last_shows = false;
    for part in parts {
        let said = match part {
            Part::Text(text) => {
                before = Some(text);
                continue;
            }
            Part::Tag(tag) => (tag.said(tags, name)).map(|text| {
                vec![Run {
                    text,
                    names: tag.names(),
                }]
            }),
            Part::Bracketed(opening, inside, closing) => {
                let mut inside = filled(inside, tags, name);
                (!inside.is_empty()).then(|| {
                    inside.insert(0, more(*opening));
                    inside.push(more(*closing));
                    inside
                })
            }
        };
        let text = before.take();
        last_shows = said.is_some();
        if let Some(said) = said {
            let text = text.filter(|_| starts || !line.is_empty());
            line.extend(text.map(more));
            line.extend(said);
        }
        starts = false;
    }
    if last_shows {
        line.extend(before.map(more));
    }
    line
}

/// `text` as what a line says beside the file's name.
fn more(text: impl Into<String>) -> Run {
    Run {
        text: text.into(),
        names: false,
    }
}

#[cfg(test)]
#[path = "tests/pattern.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/pattern_properties.rs"]
mod properties;
