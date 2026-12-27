//! The command `plays actions --keyboard DIR`, which writes `docs/keyboard.md`
//! and its drawings.
//!
//! The page shows the default keys of the commands. There is one drawing of a
//! Mac keyboard for each combination of ⌘, ⌥ and ⌃. Each key says what it does
//! alone and with ⇧, and its color shows the topic. A list of the same keys
//! follows each drawing.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};

use gpui::Keystroke;

use super::{Done, Stop, reference};
use crate::api::Spec;
use crate::hotkeys;

/// The folder, beside the page, its drawings go in.
const DRAWINGS: &str = "keyboard";

/// How wide a key is, and how high a row, in points.
const UNIT: f32 = 64.0;
const ROW: f32 = 80.0;
/// The room between keys.
const GAP: f32 = 4.0;
/// The room around the keyboard.
const MARGIN: f32 = 12.0;
/// How big what a key does is written (`STYLE` has it too).
const LABEL_SIZE: f32 = 9.5;
const LINE: f32 = 10.5;
/// The most lines a key says what it does in.
const LINES: usize = 5;
/// How tall the key of colors under the keyboard is.
const COLORS_HEIGHT: f32 = 28.0;

/// A key on the keyboard drawn: the key gpui names it, as keystrokes have
/// it (or a modifier's name), what's written on it, its row from the top,
/// and where it starts along the row and how wide it is, in key widths.
struct Key {
    name: &'static str,
    legend: &'static str,
    row: u8,
    at: f32,
    width: f32,
}

const fn key(name: &'static str, legend: &'static str, row: u8, at: f32, width: f32) -> Key {
    Key {
        name,
        legend,
        row,
        at,
        width,
    }
}

/// A Mac's keyboard, with Home, End, Page Up and Page Down down its right.
const KEYS: &[Key] = &[
    key("escape", "esc", 0, 0.0, 1.0),
    key("f1", "F1", 0, 1.5, 1.0),
    key("f2", "F2", 0, 2.5, 1.0),
    key("f3", "F3", 0, 3.5, 1.0),
    key("f4", "F4", 0, 4.5, 1.0),
    key("f5", "F5", 0, 5.75, 1.0),
    key("f6", "F6", 0, 6.75, 1.0),
    key("f7", "F7", 0, 7.75, 1.0),
    key("f8", "F8", 0, 8.75, 1.0),
    key("f9", "F9", 0, 10.0, 1.0),
    key("f10", "F10", 0, 11.0, 1.0),
    key("f11", "F11", 0, 12.0, 1.0),
    key("f12", "F12", 0, 13.0, 1.0),
    key("`", "`", 1, 0.0, 1.0),
    key("1", "1", 1, 1.0, 1.0),
    key("2", "2", 1, 2.0, 1.0),
    key("3", "3", 1, 3.0, 1.0),
    key("4", "4", 1, 4.0, 1.0),
    key("5", "5", 1, 5.0, 1.0),
    key("6", "6", 1, 6.0, 1.0),
    key("7", "7", 1, 7.0, 1.0),
    key("8", "8", 1, 8.0, 1.0),
    key("9", "9", 1, 9.0, 1.0),
    key("0", "0", 1, 10.0, 1.0),
    key("-", "-", 1, 11.0, 1.0),
    key("=", "=", 1, 12.0, 1.0),
    key("backspace", "⌫", 1, 13.0, 2.0),
    key("home", "home", 1, 15.0, 1.0),
    key("tab", "⇥", 2, 0.0, 1.5),
    key("q", "Q", 2, 1.5, 1.0),
    key("w", "W", 2, 2.5, 1.0),
    key("e", "E", 2, 3.5, 1.0),
    key("r", "R", 2, 4.5, 1.0),
    key("t", "T", 2, 5.5, 1.0),
    key("y", "Y", 2, 6.5, 1.0),
    key("u", "U", 2, 7.5, 1.0),
    key("i", "I", 2, 8.5, 1.0),
    key("o", "O", 2, 9.5, 1.0),
    key("p", "P", 2, 10.5, 1.0),
    key("[", "[", 2, 11.5, 1.0),
    key("]", "]", 2, 12.5, 1.0),
    key("\\", "\\", 2, 13.5, 1.5),
    key("pageup", "pg up", 2, 15.0, 1.0),
    key("capslock", "⇪", 3, 0.0, 1.75),
    key("a", "A", 3, 1.75, 1.0),
    key("s", "S", 3, 2.75, 1.0),
    key("d", "D", 3, 3.75, 1.0),
    key("f", "F", 3, 4.75, 1.0),
    key("g", "G", 3, 5.75, 1.0),
    key("h", "H", 3, 6.75, 1.0),
    key("j", "J", 3, 7.75, 1.0),
    key("k", "K", 3, 8.75, 1.0),
    key("l", "L", 3, 9.75, 1.0),
    key(";", ";", 3, 10.75, 1.0),
    key("'", "'", 3, 11.75, 1.0),
    key("enter", "↩", 3, 12.75, 2.25),
    key("pagedown", "pg dn", 3, 15.0, 1.0),
    key("shift", "⇧", 4, 0.0, 2.25),
    key("z", "Z", 4, 2.25, 1.0),
    key("x", "X", 4, 3.25, 1.0),
    key("c", "C", 4, 4.25, 1.0),
    key("v", "V", 4, 5.25, 1.0),
    key("b", "B", 4, 6.25, 1.0),
    key("n", "N", 4, 7.25, 1.0),
    key("m", "M", 4, 8.25, 1.0),
    key(",", ",", 4, 9.25, 1.0),
    key(".", ".", 4, 10.25, 1.0),
    key("/", "/", 4, 11.25, 1.0),
    key("shift", "⇧", 4, 12.25, 1.75),
    key("up", "↑", 4, 14.0, 1.0),
    key("end", "end", 4, 15.0, 1.0),
    key("fn", "fn", 5, 0.0, 1.0),
    key("control", "⌃", 5, 1.0, 1.0),
    key("alt", "⌥", 5, 2.0, 1.25),
    key("platform", "⌘", 5, 3.25, 1.5),
    key("space", "", 5, 4.75, 5.25),
    key("platform", "⌘", 5, 10.0, 1.5),
    key("alt", "⌥", 5, 11.5, 1.5),
    key("left", "←", 5, 13.0, 1.0),
    key("down", "↓", 5, 14.0, 1.0),
    key("right", "→", 5, 15.0, 1.0),
];

/// The keys ⇧ types, by those they're on.
const SHIFTED: [(char, char); 21] = [
    ('~', '`'),
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
    ('_', '-'),
    ('+', '='),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    (':', ';'),
    ('"', '\''),
    ('<', ','),
    ('>', '.'),
    ('?', '/'),
];

/// The modifiers held with a key, but ⇧, which each drawing shows on its
/// keys: a drawing each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Held {
    /// How many, so fewer come first; then ⌘, ⌥ and ⌃, in that order.
    count: u8,
    not_platform: bool,
    not_alt: bool,
    not_control: bool,
}

impl Held {
    fn new(control: bool, alt: bool, platform: bool) -> Self {
        Self {
            count: u8::from(control) + u8::from(alt) + u8::from(platform),
            not_platform: !platform,
            not_alt: !alt,
            not_control: !control,
        }
    }

    fn holds(self, modifier: &str) -> bool {
        match modifier {
            "control" => !self.not_control,
            "alt" => !self.not_alt,
            "platform" => !self.not_platform,
            _ => false,
        }
    }

    /// As keys show them: ⌃⌥⌘.
    fn symbols(self) -> String {
        [("control", "⌃"), ("alt", "⌥"), ("platform", "⌘")]
            .into_iter()
            .filter(|(modifier, _)| self.holds(modifier))
            .map(|(_, symbol)| symbol)
            .collect()
    }

    /// The drawing's file name.
    fn file(self) -> String {
        let names: Vec<&str> = [
            ("control", "control"),
            ("alt", "option"),
            ("platform", "command"),
        ]
        .into_iter()
        .filter(|(modifier, _)| self.holds(modifier))
        .map(|(_, name)| name)
        .collect();
        let name = if names.is_empty() {
            "alone".to_owned()
        } else {
            names.join("-")
        };
        format!("{DRAWINGS}/{name}.svg")
    }

    /// Its heading.
    fn heading(self) -> String {
        if self.count == 0 {
            "Alone, and with ⇧".to_owned()
        } else {
            let symbols = self.symbols();
            let shifted: String = symbols.replace('⌘', "⇧⌘");
            let shifted = if shifted == symbols {
                format!("{symbols}⇧")
            } else {
                shifted
            };
            format!("With {symbols}, and with {shifted}")
        }
    }
}

/// A key a command starts out with, where it is.
struct Binding {
    spec: &'static Spec,
    /// As gpui writes it, and menus show it.
    keystroke: String,
    held: Held,
    shift: bool,
    /// Which of `KEYS` it's on.
    on: usize,
}

/// Every key commands start out with, each where it is; or the first that
/// has no place on the keyboard.
fn bindings() -> Result<Vec<Binding>, String> {
    let mut bindings = Vec::new();
    for spec in reference::commands().filter(|spec| spec.takes_keys()) {
        for key in spec.keys {
            let keystroke = hotkeys::normalize(key).ok_or_else(|| format!("{key} isn't a key"))?;
            let parsed = Keystroke::parse(&keystroke).map_err(|err| format!("{key}: {err}"))?;
            let mut name = parsed.key.clone();
            let mut shift = parsed.modifiers.shift;
            let mut chars = name.chars();
            if let (Some(typed), None) = (chars.next(), chars.next())
                && let Some(&(_, on)) = SHIFTED.iter().find(|(shifted, _)| *shifted == typed)
            {
                name = on.to_string();
                shift = true;
            }
            let on = KEYS
                .iter()
                .position(|key| key.name == name)
                .ok_or_else(|| format!("{key} ({}) has no place on the keyboard", spec.id))?;
            let modifiers = parsed.modifiers;
            bindings.push(Binding {
                spec,
                keystroke,
                held: Held::new(modifiers.control, modifiers.alt, modifiers.platform),
                shift,
                on,
            });
        }
    }
    // A block's first, then a window's, then the app's.
    let scope = |binding: &Binding| match binding.spec.id.split('.').next() {
        Some("block") => 0,
        Some("window") => 1,
        _ => 2,
    };
    bindings.sort_by_key(scope);
    Ok(bindings)
}

/// The page and its drawings, each by its path from the folder they're
/// written in.
fn pages() -> Result<Vec<(String, String)>, String> {
    let bindings = bindings()?;
    let mut held: BTreeMap<Held, Vec<&Binding>> = BTreeMap::new();
    for binding in &bindings {
        held.entry(binding.held).or_default().push(binding);
    }
    let anchors = reference::command_anchors();
    let mut page = String::from(
        "# Keyboard\n\n\
         This page shows the keys that commands have by default, at their places on a Mac \
         keyboard. `plays actions --keyboard docs` draws them. You can change the keys in \
         Settings → Shortcuts. There is a drawing for the keys alone, and a drawing for each \
         of ⌘, ⌥ and ⌃ held with them. Each key tells what it does, and what it does with ⇧ \
         too. The table under each drawing lists its keys. A key without ⌘ or ⌃ is the key \
         at that place on the drawing, whatever the keyboard layout is. Keys with ⌘ or ⌃ \
         follow the layout, as in other apps. On Linux, Ctrl stands for ⌘, and Alt stands \
         for ⌥. On Linux, the key for full screen is F11, not ⌃⌘F. Linux has no picture in \
         picture, and macOS before 26 has none either.\n",
    );
    let mut files = Vec::new();
    for (held, bindings) in &held {
        let file = held.file();
        let heading = held.heading();
        writeln!(page, "\n## {heading}\n\n![{heading}]({file})\n").ok();
        page.push_str("| Keys | Command |\n| --- | --- |\n");
        let mut listed: Vec<&&Binding> = bindings.iter().collect();
        listed.sort_by(|a, b| {
            let (a_key, b_key) = (&KEYS[a.on], &KEYS[b.on]);
            a_key
                .row
                .cmp(&b_key.row)
                .then(a_key.at.total_cmp(&b_key.at))
                .then(a.shift.cmp(&b.shift))
        });
        for binding in listed {
            let spec = binding.spec;
            let link = anchors
                .get(spec.id)
                .map_or_else(String::new, |anchor| format!("commands.md#{anchor}"));
            writeln!(
                page,
                "| {} | [{}]({link}) |",
                cell(&hotkeys::display(&binding.keystroke)),
                cell(spec.title),
            )
            .ok();
        }
        files.push((file, drawing(*held, bindings)));
    }
    let mut pages = vec![("keyboard.md".to_owned(), page)];
    pages.extend(files);
    Ok(pages)
}

/// Text that goes in a table's cell, as itself.
fn cell(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('`', "\\`")
}

/// Write the page and its drawings into `folder`, and print where.
pub(super) fn write(out: &mut dyn Write, folder: &Path) -> Done {
    let pages = pages().map_err(Stop::Usage)?;
    std::fs::create_dir_all(folder.join(DRAWINGS))
        .map_err(|err| Stop::Usage(format!("can't make {}: {err}", folder.display())))?;
    for (path, text) in pages {
        let path: PathBuf = folder.join(path);
        std::fs::write(&path, text)
            .map_err(|err| Stop::Usage(format!("can't write {}: {err}", path.display())))?;
        writeln!(out, "{}", path.display())?;
    }
    Ok(())
}

/// What a key's drawn as: what it's about, which its color says; a held
/// modifier; or nothing.
fn kind(id: Option<&str>) -> &'static str {
    match id.map(reference::function) {
        None => "free",
        Some("Playback") => "playback",
        Some("Audio") => "audio",
        Some("Subtitles") => "subtitles",
        Some("Video") => "video",
        Some("Interface") => "interface",
        Some("Blocks") => "blocks",
        Some("Windows") => "windows",
        Some(_) => "other",
    }
}

/// What each color says, in the order the key under the keyboard has them.
const COLORS: [(&str, &str); 8] = [
    ("playback", "Playback"),
    ("audio", "Audio"),
    ("subtitles", "Subtitles"),
    ("video", "Video"),
    ("interface", "Interface"),
    ("blocks", "Blocks"),
    ("windows", "Windows"),
    ("other", "App and Settings"),
];

const STYLE: &str = "\
.board{fill:#f3f4f6}\
.cap{stroke:#9ca3af;stroke-width:0.75}\
.free{fill:#ffffff}.held{fill:#374151}\
.playback{fill:#dbeafe}.audio{fill:#dcfce7}.subtitles{fill:#fef9c3}.video{fill:#fce7f3}\
.interface{fill:#ede9fe}.blocks{fill:#ffedd5}.windows{fill:#ccfbf1}.other{fill:#e5e7eb}\
text{fill:#111827}.legend{font-size:12px;font-weight:600}.label{font-size:9.5px}\
.shifted{fill:#4b5563}.held-text{fill:#f9fafb}.note{font-size:11px}\
@media (prefers-color-scheme:dark){\
.board{fill:#111827}.cap{stroke:#4b5563}\
.free{fill:#1f2937}.held{fill:#e5e7eb}\
.playback{fill:#1e3a5f}.audio{fill:#14532d}.subtitles{fill:#713f12}.video{fill:#831843}\
.interface{fill:#4c1d95}.blocks{fill:#7c2d12}.windows{fill:#134e4a}.other{fill:#374151}\
text{fill:#f3f4f6}.shifted{fill:#d1d5db}.held-text{fill:#111827}}";

/// The drawing of the keys with `held` held: what each does so, and with
/// ⇧ too, and a key of its colors.
fn drawing(held: Held, bindings: &[&Binding]) -> String {
    let width = 16.0 * UNIT + 2.0 * MARGIN;
    let rows = 6.0;
    let height = rows * ROW + 2.0 * MARGIN + COLORS_HEIGHT;
    let mut on_key: HashMap<usize, (Vec<&Spec>, Vec<&Spec>)> = HashMap::new();
    for binding in bindings {
        let (alone, shifted) = on_key.entry(binding.on).or_default();
        let specs = if binding.shift { shifted } else { alone };
        if !specs.iter().any(|spec| spec.id == binding.spec.id) {
            specs.push(binding.spec);
        }
    }
    let mut svg = String::new();
    writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\" font-family=\"-apple-system, BlinkMacSystemFont, \
         'Segoe UI', Helvetica, Arial, sans-serif\">\n<title>{}</title>\n<style>{STYLE}</style>\n\
         <rect class=\"board\" width=\"{width}\" height=\"{height}\" rx=\"10\"/>",
        escape(&held.heading())
    )
    .ok();
    let mut kinds_shown = Vec::new();
    for (at, key) in KEYS.iter().enumerate() {
        let x = MARGIN + key.at * UNIT;
        let y = MARGIN + f32::from(key.row) * ROW;
        let (w, h) = (key.width * UNIT - GAP, ROW - GAP);
        let (alone, shifted) = on_key.remove(&at).unwrap_or_default();
        let held_here = held.holds(key.name);
        let kind = if held_here {
            "held"
        } else {
            kind(alone.first().or(shifted.first()).map(|spec| spec.id))
        };
        if !matches!(kind, "free" | "held") && !kinds_shown.contains(&kind) {
            kinds_shown.push(kind);
        }
        writeln!(
            svg,
            "<rect class=\"cap {kind}\" x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"6\"/>"
        )
        .ok();
        let text_class = if held_here {
            "legend held-text"
        } else {
            "legend"
        };
        if !key.legend.is_empty() {
            writeln!(
                svg,
                "<text class=\"{text_class}\" x=\"{}\" y=\"{}\">{}</text>",
                x + 6.0,
                y + 15.0,
                escape(key.legend)
            )
            .ok();
        }
        let room = w - 9.0;
        for (line, (text, shifted)) in labels(&alone, &shifted, room).into_iter().enumerate() {
            let class = if shifted { "label shifted" } else { "label" };
            // A word wider than the key is squeezed into it.
            let squeezed = if text_width(&text, LABEL_SIZE) > room {
                format!(" textLength=\"{room}\" lengthAdjust=\"spacingAndGlyphs\"")
            } else {
                String::new()
            };
            writeln!(
                svg,
                "<text class=\"{class}\" x=\"{}\" y=\"{}\"{squeezed}>{}</text>",
                x + 6.0,
                y + 28.0 + line as f32 * LINE,
                escape(&text)
            )
            .ok();
        }
    }
    let mut x = MARGIN + 4.0;
    let y = MARGIN + rows * ROW + 10.0;
    for (kind, title) in COLORS {
        if !kinds_shown.contains(&kind) {
            continue;
        }
        writeln!(
            svg,
            "<rect class=\"cap {kind}\" x=\"{x}\" y=\"{}\" width=\"14\" height=\"14\" rx=\"3\"/>\
             <text class=\"note\" x=\"{}\" y=\"{}\">{title}</text>",
            y - 1.0,
            x + 20.0,
            y + 10.0
        )
        .ok();
        x += 20.0 + text_width(title, 11.0) + 20.0;
    }
    writeln!(
        svg,
        "<text class=\"note shifted\" x=\"{}\" y=\"{}\" text-anchor=\"end\">⇧ with Shift too</text>",
        width - MARGIN - 4.0,
        y + 10.0
    )
    .ok();
    svg.push_str("</svg>\n");
    svg
}

/// The lines a key says what it does in, `room` wide: what `alone` do,
/// then, after ⇧, what `shifted` do, each wrapped, as many as fit, the
/// last cut short with … where more doesn't; each, whether it's for ⇧.
fn labels(alone: &[&Spec], shifted: &[&Spec], room: f32) -> Vec<(String, bool)> {
    let wrap = |specs: &[&Spec], prefix: &str| -> Vec<String> {
        specs
            .iter()
            .flat_map(|spec| wrapped(&format!("{prefix}{}", spec.title), room))
            .collect()
    };
    let alone = wrap(alone, "");
    // ⇧ stays with the word after it.
    let shifted = wrap(shifted, "⇧\u{a0}");
    // Each has two lines at least, if it needs them; the spare ones go to
    // what the key does alone, then with ⇧.
    let mut for_alone = alone.len().min(LINES / 2);
    let mut for_shifted = shifted.len().min(LINES / 2);
    let spare = LINES - for_alone - for_shifted;
    let more = spare.min(alone.len() - for_alone);
    for_alone += more;
    for_shifted += (spare - more).min(shifted.len() - for_shifted);
    let mut lines = cut(alone, for_alone, room)
        .into_iter()
        .map(|line| (line, false))
        .collect::<Vec<_>>();
    lines.extend(
        cut(shifted, for_shifted, room)
            .into_iter()
            .map(|line| (line, true)),
    );
    lines
}

/// The first `count` of `lines`, the last ending … if any are left out.
fn cut(mut lines: Vec<String>, count: usize, room: f32) -> Vec<String> {
    if lines.len() > count {
        lines.truncate(count);
        if let Some(last) = lines.last_mut() {
            while !last.is_empty() && text_width(&format!("{last}…"), LABEL_SIZE) > room {
                last.pop();
            }
            *last = format!("{}…", last.trim_end());
        }
    }
    lines
}

/// `text` in lines no wider than `room`, by words, a word with a slash
/// broken after it where it must be; a word wider than that on a line of
/// its own.
fn wrapped(text: &str, room: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        for (at, piece) in word.split_inclusive('/').enumerate() {
            let joined = match lines.last() {
                Some(line) if at == 0 => format!("{line} {piece}"),
                Some(line) => format!("{line}{piece}"),
                None => piece.to_owned(),
            };
            match lines.last_mut() {
                Some(line) if text_width(&joined, LABEL_SIZE) <= room => *line = joined,
                _ => lines.push(piece.to_owned()),
            }
        }
    }
    lines
}

/// About how wide `text` is written `size` points high, in a sans-serif
/// face: a little wider than it is, so it fits.
fn text_width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | 't' | 'f' | 'r' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | '/'
            | ' ' | '\u{a0}' => 0.32,
            'm' | 'w' | 'M' | 'W' => 0.86,
            c if c.is_ascii_uppercase() => 0.68,
            c if c.is_ascii() => 0.56,
            _ => 0.95,
        })
        .sum::<f32>()
        * size
}

/// Text as SVG takes it.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
#[path = "tests/keyboard.rs"]
mod tests;
