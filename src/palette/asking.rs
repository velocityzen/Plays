//! The questions that the palette asks before it runs a command with
//! arguments.
//!
//! The palette asks for each required argument. It asks for an optional
//! argument only if there is a list of choices for it. Choices are, for
//! example, the audio tracks of a block, the screens, or the values of a
//! setting. They come from the same queries as on the command line. The user
//! types any other argument, such as the time 1:23:45 for a seek.

use std::cmp::Reverse;
use std::rc::Rc;

use serde_json::{Map, Value, json};

use super::commands::aimed;
use super::lookup::Lookup;
use super::palette::Row;
use super::places::{text, window_name};
use super::search::{self, Found};
use crate::api::args::{Arg, Kind};
use crate::api::commands::output;
use crate::api::{self, Spec, Target};
use crate::files;
use crate::pattern;
use crate::settings::fields::{self, Field};
use crate::time::Seconds;
use media::tempo::{SPEEDS, speed_text};
use media::tracks;
use ui::sentence::capitalized;

/// A choice for an argument.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    /// More information, which the row shows dimmed after the label. Examples
    /// are the start of a chapter and the protocol of a device.
    pub detail: Option<String>,
    /// The arguments that this choice sets, such as `{number: 2}` or `{device,
    /// kind}`.
    ///
    /// An empty map stands for the behavior of the command without the
    /// argument.
    pub args: Map<String, Value>,
    /// Whether this is the current value.
    pub current: bool,
}

impl Choice {
    fn new(label: impl Into<String>, args: Value) -> Self {
        Self {
            label: label.into(),
            detail: None,
            args: match args {
                Value::Object(args) => args,
                _ => Map::new(),
            },
            current: false,
        }
    }

    fn detail(mut self, detail: Option<impl Into<String>>) -> Self {
        self.detail = detail.map(Into::into);
        self
    }

    fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }
}

/// Converts a typed text to the value of an argument, or returns the reason
/// that the text is not valid.
pub type Read = Rc<dyn Fn(&str) -> Result<Value, String>>;

/// The way in which the palette asks for an argument.
#[derive(Clone)]
pub enum Ask {
    /// The user picks one of these choices.
    Choose(Vec<Choice>),
    /// The user types a text, which this function converts.
    Type(Read),
}

/// A question for one argument.
#[derive(Clone)]
pub struct Question {
    /// The name of the argument.
    pub arg: &'static str,
    /// The text in the empty search field.
    pub prompt: String,
    pub ask: Ask,
}

/// Returns the next question before `spec` can run on `window`, or `None` if
/// there are no more questions.
///
/// `args` are the arguments so far, and `asked` has the names of the arguments
/// that the palette already asked for. The questions follow the order of the
/// arguments. `window` must name a window.
pub fn next(
    spec: &'static Spec,
    asked: &[&'static str],
    args: &Map<String, Value>,
    window: &Target,
    lookup: &mut dyn Lookup,
) -> Option<Question> {
    let mut on = On { window, lookup };
    spec.args
        .iter()
        .filter(|arg| !asked.contains(&arg.name) && !args.contains_key(arg.name))
        .find_map(|arg| question(spec, arg, args, &mut on))
}

/// Returns `true` if each argument of `spec` has a value in `args` or its name
/// is in `asked`.
pub fn all_asked(spec: &Spec, args: &Map<String, Value>, asked: &[&'static str]) -> bool {
    spec.args
        .iter()
        .all(|arg| asked.contains(&arg.name) || args.contains_key(arg.name))
}

/// The window asked about, and what's read of the app.
struct On<'a, 'b> {
    window: &'a Target,
    lookup: &'b mut dyn Lookup,
}

impl On<'_, '_> {
    /// What a query hands back about the window, or what's in it, or null.
    fn query(&mut self, command: &str) -> Value {
        let target =
            api::find(command).map_or_else(Target::default, |spec| aimed(spec, self.window));
        self.lookup.query(command, &target)
    }

    /// What `command` changes, as it is now, on the window or what's in
    /// it, or null.
    fn state(&mut self, command: &str) -> Value {
        let target =
            api::find(command).map_or_else(Target::default, |spec| aimed(spec, self.window));
        self.lookup.state(command, &target)
    }

    /// The API's name for the window.
    fn window_id(&self) -> Option<&str> {
        self.window.window.as_deref()
    }
}

/// Asking for `arg` of `spec`, given `args`: from its choices if it has
/// them, else typed if it's needed. `None` for one it can do without.
fn question(
    spec: &Spec,
    arg: &'static Arg,
    args: &Map<String, Value>,
    on: &mut On,
) -> Option<Question> {
    let asking = |prompt: &str, ask| {
        Some(Question {
            arg: arg.name,
            prompt: prompt.to_owned(),
            ask,
        })
    };
    if let Some((prompt, choices)) = choices(spec, arg, args, on) {
        return asking(prompt, Ask::Choose(choices));
    }
    if !arg.required {
        return None;
    }
    if let Some((prompt, read)) = typed(spec, arg, args, on.lookup) {
        return asking(&prompt, Ask::Type(read));
    }
    let read: Read = Rc::new(move |typed| read_typed(arg, typed));
    asking(prompt_for(arg), Ask::Type(read))
}

/// What the field says for `arg`, typed: its description, without the
/// full stop.
fn prompt_for(arg: &Arg) -> &'static str {
    arg.description.trim_end_matches('.')
}

/// The command whose arguments `id`'s are asked as: a window's, or every
/// window's, command for its blocks asks as the block's does, from the
/// block in front.
fn asked_as(id: &'static str) -> &'static str {
    match id.split_once('.') {
        Some(("window" | "app", rest)) if rest.contains('.') => {
            api::find(&format!("block.{rest}")).map_or(id, |spec| spec.id)
        }
        _ => id,
    }
}

/// What lists the choices of an argument: given the command, what's
/// given so far and the window, the choices, if any.
type List = fn(&Spec, &Map<String, Value>, &mut On) -> Option<Vec<Choice>>;

/// The arguments with choices of their own: each as the command it's of
/// is asked as, the argument, what the field says, and what lists them.
const LISTED: [(&str, &str, &str, List); 31] = [
    (
        "block.audio.select_track",
        "number",
        "Audio track",
        |_, _, on| Some(tracks("audio", None, on)),
    ),
    (
        "block.video.select_track",
        "number",
        "Video track",
        |_, _, on| Some(tracks("video", None, on)),
    ),
    (
        "block.subtitles.select_track",
        "number",
        "Subtitles",
        |_, _, on| Some(tracks("subtitles", Some("Off"), on)),
    ),
    (
        "block.playback.go_to_chapter",
        "number",
        "Chapter",
        |_, _, on| Some(chapters(on)),
    ),
    (
        "block.playback.set_speed",
        "speed",
        "Speed",
        |spec, _, on| Some(speeds(spec, on)),
    ),
    (
        "block.playback.seek_to_percent",
        "percent",
        "Where",
        |_, _, _| Some(tenths()),
    ),
    ("block.playback.play_file", "path", "File", |_, _, on| {
        Some(folder_files(on))
    }),
    ("block.playlist.play", "number", "File", |_, _, on| {
        Some(playlist_files("number", false, on))
    }),
    ("block.playlist.remove", "numbers", "File", |_, _, on| {
        Some(playlist_files("numbers", true, on))
    }),
    ("block.playlist.reveal", "numbers", "File", |_, _, on| {
        Some(playlist_files("numbers", true, on))
    }),
    ("block.playlist.move", "from", "Move", |_, _, on| {
        Some(playlist_files("from", true, on))
    }),
    ("block.playlist.move", "to", "To", |_, _, on| {
        Some(playlist_places(on))
    }),
    ("window.move", "position", "Where", |_, _, on| {
        Some(window_places(on))
    }),
    ("window.show_on_screen", "screen", "Screen", |_, _, on| {
        Some(screens(on))
    }),
    ("block.move", "position", "Where", |_, _, on| {
        Some(block_places(on))
    }),
    ("block.float.set_size", "width", "Width", |spec, _, on| {
        Some(float_sizes(spec, on))
    }),
    ("block.float.set_position", "x", "Where", |spec, _, on| {
        Some(float_places(spec, on))
    }),
    ("block.focus.number", "number", "Block", |_, _, on| {
        Some(blocks_as_read(on))
    }),
    ("block.move_to_window", "window", "Window", |_, _, on| {
        Some(other_windows(on))
    }),
    ("block.place", "beside", "Beside", |_, _, on| {
        Some(other_blocks("beside", |block| !floats(block), on))
    }),
    ("block.swap", "with", "With", |_, _, on| {
        Some(other_blocks("with", |_| true, on))
    }),
    (
        "block.audio.equalizer.set_preset",
        "preset",
        "Preset",
        |_, _, on| Some(presets(false, on)),
    ),
    (
        "app.equalizer.delete_preset",
        "preset",
        "Preset",
        |_, _, on| Some(presets(true, on)),
    ),
    ("cast.to", "device", "Device", |_, _, on| Some(devices(on))),
    ("cast.pair", "device", "Device", |_, _, on| {
        Some(devices(on))
    }),
    ("cast.trust", "device", "Device", |_, _, on| {
        Some(devices(on))
    }),
    ("output.set_device", "id", "Output", |spec, _, on| {
        Some(outputs(spec.id, "System Default", on))
    }),
    ("output.set_block_device", "id", "Output", |spec, _, on| {
        Some(outputs(spec.id, output::SAME_AS_APP, on))
    }),
    ("app.settings.get", "key", "Setting", |_, _, on| {
        Some(settings(true, on.lookup))
    }),
    ("app.settings.reset", "key", "Setting", |_, _, on| {
        Some(settings(true, on.lookup))
    }),
    ("app.settings.set", "key", "Setting", |_, _, on| {
        Some(settings(false, on.lookup))
    }),
];

/// `app.settings.set`'s value, which lists what the key picked takes.
const SETTING_VALUE: (&str, &str, &str) = ("app.settings.set", "value", "Value");

/// The command opened as Settings say: the palette asks only what to open.
const OPENED: &str = "app.open";

/// What a command's optional choice of words calls none, where it isn't
/// "None".
const NONE_CALLED: [(&str, &str); 2] = [
    ("block.video.set_aspect_ratio", "Original"),
    ("block.video.set_crop", "No Crop"),
];

/// The choices of `arg` of `spec`, and what the field says: a block's
/// tracks, the screens, and so on; for one of a set of words, those.
fn choices(
    spec: &Spec,
    arg: &Arg,
    args: &Map<String, Value>,
    on: &mut On,
) -> Option<(&'static str, Vec<Choice>)> {
    let asked = asked_as(spec.id);
    if asked == OPENED {
        return None;
    }
    if let Some(&(_, _, says, list)) = LISTED
        .iter()
        .find(|&&(command, name, ..)| command == asked && name == arg.name)
    {
        return Some((says, list(spec, args, on)?));
    }
    let (command, name, says) = SETTING_VALUE;
    if (asked, arg.name) == (command, name) {
        return Some((says, setting_values(args, on)?));
    }
    match arg.kind {
        Kind::Choice(words) => {
            let none = (!arg.required).then(|| {
                NONE_CALLED
                    .iter()
                    .find(|&&(command, _)| command == asked)
                    .map_or("None", |&(_, none)| none)
            });
            Some(("Pick one", words_of(spec, arg.name, words(), none, on)))
        }
        Kind::Choices(words) => Some(("Pick", lists_of(spec, arg.name, words(), on))),
        _ => None,
    }
}

/// The front block's tracks of `kind` (`audio`, `video`, `subtitles`),
/// after `none` for none, if they can be turned off.
fn tracks(kind: &str, none: Option<&'static str>, on: &mut On) -> Vec<Choice> {
    let block = on.query("block.inspect");
    let picked = block["picked"][kind].as_u64();
    let off = none.map(|label| Choice::new(label, json!({})).current(picked.is_none()));
    let listed = block["tracks"][kind]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|track| {
            let number = track["number"].as_u64()?;
            let label =
                text(&track["label"]).map_or_else(|| format!("Track {number}"), str::to_owned);
            Some(Choice::new(label, json!({ "number": number })).current(picked == Some(number)))
        });
    off.into_iter().chain(listed).collect()
}

/// The media files in the front block's folder, the one it plays picked,
/// each named whole (`media::source::address`).
fn folder_files(on: &mut On) -> Vec<Choice> {
    let (files, playing) = on.lookup.folder_files(on.window);
    files
        .into_iter()
        .map(|file| {
            let current = playing.as_ref() == Some(&file);
            let path = media::source::address(&file);
            Choice::new(files::name(&file), json!({ "path": path })).current(current)
        })
        .collect()
}

/// The files in the front block's playlist, by name, each as `arg`, its
/// place, or a list of it if `listed`, the one it plays picked.
fn playlist_files(arg: &str, listed: bool, on: &mut On) -> Vec<Choice> {
    playlist_items(on)
        .into_iter()
        .map(|(number, name, playing)| {
            let place = if listed {
                json!([number])
            } else {
                json!(number)
            };
            Choice::new(name, json!({ arg: place }))
                .detail(Some(number.to_string()))
                .current(playing)
        })
        .collect()
}

/// The places in the front block's playlist, by the file there now.
fn playlist_places(on: &mut On) -> Vec<Choice> {
    playlist_items(on)
        .into_iter()
        .map(|(number, name, playing)| {
            Choice::new(number.to_string(), json!({ "to": number }))
                .detail(Some(name))
                .current(playing)
        })
        .collect()
}

/// The front block's playlist: each file's place, name, and whether it's
/// the one it plays.
fn playlist_items(on: &mut On) -> Vec<(u64, String, bool)> {
    let playlist = on.query("block.playlist.ls");
    let playing = playlist["playing"].as_u64();
    playlist["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let number = item["number"].as_u64()?;
            let name = text(&item["title"]).map_or_else(|| format!("File {number}"), str::to_owned);
            Some((number, name, playing == Some(number)))
        })
        .collect()
}

/// The front block's chapters, each with where it starts.
fn chapters(on: &mut On) -> Vec<Choice> {
    let block = on.query("block.inspect");
    let current = block["chapter"].as_u64();
    block["chapters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|chapter| {
            let number = chapter["number"].as_u64()?;
            let name =
                text(&chapter["name"]).map_or_else(|| format!("Chapter {number}"), str::to_owned);
            let start = chapter["start"]
                .as_f64()
                .map(|start| Seconds(start).to_string());
            Some(
                Choice::new(name, json!({ "number": number }))
                    .detail(start)
                    .current(current == Some(number)),
            )
        })
        .collect()
}

/// Each player window's place, ⌥⌘1 and on, by the window there now.
fn window_places(on: &mut On) -> Vec<Choice> {
    let windows = on.query("window.ls");
    let this = on.window_id();
    windows
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|window| {
            let number = window["number"].as_u64()?;
            Some(
                Choice::new(number.to_string(), json!({ "position": number }))
                    .detail(Some(window_name(window)))
                    .current(this.is_some_and(|this| window["id"] == this)),
            )
        })
        .collect()
}

/// Whether `block`, as `block.ls` lists it, floats over the others.
fn floats(block: &Value) -> bool {
    !block["floating"].is_null()
}

/// Each place in the window's grid, by the block there now, the one keys go
/// to picked; and after them, for one that floats, the place it would add.
fn block_places(on: &mut On) -> Vec<Choice> {
    let blocks = on.query("block.ls");
    let blocks = blocks.as_array().into_iter().flatten();
    let joins = (blocks.clone()).any(|block| block["front"] == true && floats(block));
    let grid = blocks.filter(|block| !floats(block));
    let after = joins.then(|| {
        let last = (grid.clone()).filter_map(|block| block["number"].as_u64());
        let place = last.max().unwrap_or_default() + 1;
        Choice::new(place.to_string(), json!({ "position": place }))
    });
    grid.filter_map(|block| {
        let number = block["number"].as_u64()?;
        let name = text(&block["label"]).or_else(|| text(&block["title"]));
        Some(
            Choice::new(number.to_string(), json!({ "position": number }))
                .detail(name.map(str::to_owned))
                .current(block["front"] == true),
        )
    })
    .chain(after)
    .collect()
}

/// How wide a floating block gets, in percent of its window, as high as its
/// picture; the width it has now picked.
fn float_sizes(spec: &Spec, on: &mut On) -> Vec<Choice> {
    let now = on.state(spec.id);
    let wide = now["width"].as_f64().filter(|_| now["height"].is_null());
    [20, 25, 33, 50, 75]
        .into_iter()
        .map(|width| {
            Choice::new(format!("{width}%"), json!({ "width": width }))
                .current(wide.is_some_and(|wide| (wide - f64::from(width)).abs() < 0.5))
        })
        .collect()
}

/// Where a floating block goes, by the edges and the middle of its window;
/// the place it has now picked.
fn float_places(spec: &Spec, on: &mut On) -> Vec<Choice> {
    let now = on.state(spec.id);
    let at = |axis: &str, place: i32| {
        (now[axis].as_f64()).is_some_and(|now| (now - f64::from(place)).abs() < 0.5)
    };
    [
        ("Top Left", 0, 0),
        ("Top", 50, 0),
        ("Top Right", 100, 0),
        ("Left", 0, 50),
        ("Middle", 50, 50),
        ("Right", 100, 50),
        ("Bottom Left", 0, 100),
        ("Bottom", 50, 100),
        ("Bottom Right", 100, 100),
    ]
    .into_iter()
    .map(|(label, x, y)| {
        Choice::new(label, json!({ "x": x, "y": y })).current(at("x", x) && at("y", y))
    })
    .collect()
}

/// Each block by its number as the blocks are read, in that order, the
/// one keys go to picked.
fn blocks_as_read(on: &mut On) -> Vec<Choice> {
    let blocks = on.query("block.ls");
    let mut read: Vec<(u64, Choice)> = blocks
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| {
            let number = block["read"].as_u64()?;
            let name = text(&block["label"]).or_else(|| text(&block["title"]));
            let choice = Choice::new(number.to_string(), json!({ "number": number }))
                .detail(name.map(str::to_owned))
                .current(block["front"] == true);
            Some((number, choice))
        })
        .collect();
    read.sort_by_key(|&(number, _)| number);
    read.into_iter().map(|(_, choice)| choice).collect()
}

/// The blocks in the window but the one keys go to, of those that
/// `fit`, each named by `arg`.
fn other_blocks(arg: &str, fit: fn(&Value) -> bool, on: &mut On) -> Vec<Choice> {
    let blocks = on.query("block.ls");
    blocks
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["front"] != true && fit(block))
        .filter_map(|block| {
            let id = text(&block["id"])?;
            let number = block["number"].as_u64()?;
            let name = text(&block["label"]).or_else(|| text(&block["title"]));
            Some(
                Choice::new(number.to_string(), json!({ arg: id })).detail(name.map(str::to_owned)),
            )
        })
        .collect()
}

/// The player windows but this one.
fn other_windows(on: &mut On) -> Vec<Choice> {
    let windows = on.query("window.ls");
    let this = on.window_id();
    windows
        .as_array()
        .into_iter()
        .flatten()
        .filter(|window| this.is_none_or(|this| window["id"] != this))
        .filter_map(|window| {
            let id = text(&window["id"])?;
            let blocks = window["blocks"].as_u64().unwrap_or_default();
            let files = match blocks {
                1 => "1 file".to_owned(),
                blocks => format!("{blocks} files"),
            };
            Some(Choice::new(window_name(window), json!({ "window": id })).detail(Some(files)))
        })
        .collect()
}

/// The screens, the one the window is on picked.
fn screens(on: &mut On) -> Vec<Choice> {
    let shown_on = on.query("window.inspect")["screen"].as_u64();
    let screens = on.query("screen.ls");
    screens
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|screen| {
            let id = screen["id"].as_u64()?;
            let name = text(&screen["name"]).map_or_else(|| format!("Screen {id}"), str::to_owned);
            Some(Choice::new(name, json!({ "screen": id })).current(shown_on == Some(id)))
        })
        .collect()
}

/// The devices found to cast to, each with its protocol, which a device's
/// id is told apart by.
fn devices(on: &mut On) -> Vec<Choice> {
    let casting = on.state("cast.to");
    let found = on.query("cast.ls");
    found
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(kind, devices)| {
            devices
                .as_array()
                .into_iter()
                .flatten()
                .map(move |device| (kind, device))
        })
        .filter_map(|(kind, device)| {
            let id = text(&device["id"])?;
            let name = text(&device["name"]).unwrap_or(id);
            let current = casting["id"] == id && casting["kind"] == kind.as_str();
            Some(
                Choice::new(name.to_owned(), json!({ "device": id, "kind": kind }))
                    .detail(Some(kind.clone()))
                    .current(current),
            )
        })
        .collect()
}

/// The outputs connected, after `none`, for what the command does given
/// none; the one `command` has picked now.
fn outputs(command: &str, none: &str, on: &mut On) -> Vec<Choice> {
    let picked = on.state(command);
    let listed = on.query("output.ls");
    let default = Choice::new(none.to_owned(), json!({})).current(picked.is_null());
    let connected = listed["outputs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|output| {
            let id = text(&output["id"])?;
            let name = text(&output["name"]).unwrap_or(id);
            Some(
                Choice::new(name.to_owned(), json!({ "id": id, "name": name }))
                    .detail(text(&output["kind"]).map(str::to_owned))
                    .current(picked["id"] == id),
            )
        })
        .collect::<Vec<_>>();
    std::iter::once(default).chain(connected).collect()
}

/// The presets of the equalizer, or only the user's `own`; the one with the
/// bands of the front block now.
fn presets(own: bool, on: &mut On) -> Vec<Choice> {
    let picked = on.state("block.audio.equalizer.set_preset");
    (preset_names(own, on).into_iter())
        .map(|name| {
            let current = picked == name.as_str();
            Choice::new(name.clone(), json!({ "preset": name })).current(current)
        })
        .collect()
}

/// The names of the presets of the equalizer, or only of the user's `own`.
fn preset_names(own: bool, on: &mut On) -> Vec<String> {
    preset_bands(on)
        .into_iter()
        .filter(|(_, _, is_own)| !own || *is_own)
        .map(|(name, ..)| name)
        .collect()
}

/// The name of each preset of the equalizer, its bands, and whether it's the
/// user's.
fn preset_bands(on: &mut On) -> Vec<(String, Value, bool)> {
    let listed = on.query("app.equalizer.ls");
    (listed.as_array().into_iter().flatten())
        .filter_map(|preset| {
            let name = text(&preset["name"])?.to_owned();
            Some((name, preset["bands"].clone(), preset["own"] == true))
        })
        .collect()
}

/// Every setting, as Settings calls it, by its pane; with the shortcuts and
/// each screen's speakers, which can't be typed here but can be read and put
/// back, if `keys`.
fn settings(keys: bool, lookup: &dyn Lookup) -> Vec<Choice> {
    fields::all(&lookup.protocols())
        .into_iter()
        .filter(|field| {
            use fields::Kind::{Keys, Screens};
            keys || !matches!(field.kind, Keys | Screens)
        })
        .map(|field| {
            Choice::new(field.title.to_string(), json!({ "key": field.key }))
                .detail(Some(field.pane))
        })
        .collect()
}

/// The setting `args` names.
fn field(args: &Map<String, Value>, lookup: &dyn Lookup) -> Option<Field> {
    fields::find(args.get("key")?.as_str()?, &lookup.protocols())
}

/// The values the setting `args` names can be picked from, as Settings
/// offers them, the one it has now picked; `None` for one typed.
fn setting_values(args: &Map<String, Value>, on: &mut On) -> Option<Vec<Choice>> {
    let field = field(args, on.lookup)?;
    let now = on.lookup.setting(&field.key);
    let value = |label: &str, value: Value| {
        let current = value == now;
        Choice::new(label.to_owned(), json!({ "value": value })).current(current)
    };
    let values = match field.kind {
        fields::Kind::Toggle => vec![value("On", json!(true)), value("Off", json!(false))],
        fields::Kind::Choice(choices) => choices()
            .into_iter()
            .map(|(choice, label)| value(label, choice))
            .collect(),
        fields::Kind::Font => std::iter::once(value("System", json!("")))
            .chain(
                on.lookup
                    .fonts()
                    .iter()
                    .map(|font| value(font, json!(font))),
            )
            .collect(),
        fields::Kind::Output => {
            let listed = on.query("output.ls");
            std::iter::once(value("System Default", Value::Null))
                .chain(
                    listed["outputs"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|output| {
                            let id = text(&output["id"])?;
                            let name = text(&output["name"]).unwrap_or(id);
                            let current = now["id"] == id;
                            Some(
                                Choice::new(
                                    name.to_owned(),
                                    json!({ "value": { "id": id, "name": name } }),
                                )
                                .current(current),
                            )
                        }),
                )
                .collect()
        }
        fields::Kind::Bands => (preset_bands(on).into_iter())
            .map(|(name, bands, _)| value(&name, bands))
            .collect(),
        fields::Kind::Number { .. }
        | fields::Kind::Folder
        | fields::Kind::Screens
        | fields::Kind::Keys
        | fields::Kind::Languages
        | fields::Kind::Name
        | fields::Kind::Pattern => return None,
    };
    Some(values)
}

/// One of `words`, after `none` if it can be done without: the one
/// `spec` has now picked.
fn words_of(
    spec: &Spec,
    name: &str,
    words: Vec<&'static str>,
    none: Option<&'static str>,
    on: &mut On,
) -> Vec<Choice> {
    let now = on.state(spec.id);
    let off = none.map(|label| Choice::new(label, json!({})).current(now.is_null()));
    let listed = words.into_iter().map(|word| {
        let mut args = Map::new();
        args.insert(name.to_owned(), json!(word));
        Choice::new(word, Value::Object(args)).current(now == word)
    });
    off.into_iter().chain(listed).collect()
}

/// The speeds the Speed menu lists, as `spec` takes them; the one it
/// plays at now picked.
fn speeds(spec: &Spec, on: &mut On) -> Vec<Choice> {
    let now = on.state(spec.id).as_f64();
    SPEEDS
        .into_iter()
        .map(|speed| {
            let current = now.is_some_and(|now| (now - speed).abs() < 1e-6);
            Choice::new(speed_text(speed), json!({ "speed": speed })).current(current)
        })
        .collect()
}

/// From the start to the end of a file by tenths, as the keys 1 to 9 seek.
fn tenths() -> Vec<Choice> {
    (0..=100)
        .step_by(10)
        .map(|percent| Choice::new(format!("{percent}%"), json!({ "percent": percent })))
        .collect()
}

/// Lists of `words` to pick from for the argument `name`, as `spec` takes
/// them: none, all of them, and each alone; the one it has now picked.
fn lists_of(spec: &Spec, name: &str, words: Vec<&'static str>, on: &mut On) -> Vec<Choice> {
    let now = on.state(spec.id);
    let list = |label: String, listed: Vec<&'static str>| {
        let current = now == json!(listed);
        let mut args = Map::new();
        args.insert(name.to_owned(), json!(listed));
        Choice::new(label, Value::Object(args)).current(current)
    };
    let mut lists = vec![
        list("None".to_owned(), Vec::new()),
        list("All".to_owned(), words.clone()),
    ];
    if words.len() > 1 {
        lists.extend(
            words
                .iter()
                .map(|&word| list(format!("Only {}", titled(word)), vec![word])),
        );
    }
    lists
}

/// A word as a label: `top_bar` as Top Bar.
fn titled(word: &str) -> String {
    word.split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// For one typed that's read otherwise than its kind says, what the
/// field says and how it's read: a time, a path, a setting's number.
fn typed(
    spec: &Spec,
    arg: &'static Arg,
    args: &Map<String, Value>,
    lookup: &dyn Lookup,
) -> Option<(String, Read)> {
    match (asked_as(spec.id), arg.name) {
        ("block.playback.seek", "time") => Some((
            "A time, such as 1:23:45 or 90".to_owned(),
            Rc::new(move |typed| {
                let Seconds(seconds) = typed
                    .trim()
                    .parse()
                    .map_err(|_| "That's not a time: try 1:23:45 or 90".to_owned())?;
                Ok(json!(seconds))
            }),
        )),
        ("app.open", "urls") => Some((
            "A file's or folder's full path, or a stream's URL".to_owned(),
            Rc::new(move |typed| {
                let typed = typed.trim();
                if typed.is_empty() {
                    return Err("Type a path or a URL".to_owned());
                }
                Ok(json!([typed]))
            }),
        )),
        ("app.settings.set", "value") => {
            let field = field(args, lookup)?;
            match field.kind {
                fields::Kind::Number { min, max } => Some((
                    format!("A number from {min} to {max}"),
                    Rc::new(move |typed| match typed.trim().parse::<f64>() {
                        Ok(number) if (min..=max).contains(&number) => Ok(json!(number)),
                        _ => Err(format!("Type a number from {min} to {max}")),
                    }),
                )),
                fields::Kind::Folder => Some((
                    "A folder's full path; none for Pictures".to_owned(),
                    Rc::new(|typed| {
                        let typed = typed.trim();
                        Ok(if typed.is_empty() {
                            Value::Null
                        } else {
                            json!(typed)
                        })
                    }),
                )),
                fields::Kind::Name => Some((
                    "A name; none for this computer's".to_owned(),
                    Rc::new(|typed| Ok(json!(typed.trim()))),
                )),
                fields::Kind::Pattern => Some((
                    format!("Text with {}; none for its name", pattern::tags()),
                    Rc::new(|typed| Ok(json!(typed.trim()))),
                )),
                fields::Kind::Languages => Some((
                    "Languages, first first, such as English, fr; none for each file's own"
                        .to_owned(),
                    Rc::new(|typed| languages_typed(typed).map(|codes| json!(codes))),
                )),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The languages typed, by name or code and split by commas, as Settings
/// keeps them; none is none.
fn languages_typed(typed: &str) -> Result<Vec<&'static str>, String> {
    let words: Vec<&str> = typed
        .split(',')
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .collect();
    if let Some(unknown) = words
        .iter()
        .find(|word| tracks::canonical_language_code(word).is_none())
    {
        return Err(format!("{unknown} isn't a language Plays knows"));
    }
    fields::languages(&json!(words)).ok_or_else(|| "Type languages, such as English, fr".to_owned())
}

/// What's typed for `arg`, read as its kind says, and checked.
fn read_typed(arg: &Arg, typed: &str) -> Result<Value, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(format!("Type {}", prompt_for(arg).to_lowercase()));
    }
    let value = match arg.kind {
        Kind::Integer { .. } => typed
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| "Type a whole number".to_owned())?,
        Kind::Number { .. } => match typed.parse::<f64>() {
            Ok(number) if number.is_finite() => json!(number),
            _ => return Err("Type a number".to_owned()),
        },
        Kind::Texts => json!([typed]),
        Kind::Integers { .. } => {
            let numbers = typed.split([',', ' ']).filter(|number| !number.is_empty());
            let numbers: Result<Vec<i64>, _> = numbers.map(str::parse::<i64>).collect();
            json!(numbers.map_err(|_| "Type whole numbers, such as 2, 5".to_owned())?)
        }
        Kind::Toggle => match typed.to_lowercase().as_str() {
            "true" | "on" | "yes" => json!(true),
            "false" | "off" | "no" => json!(false),
            _ => return Err("Type true or false".to_owned()),
        },
        Kind::Choices(_) => json!(
            typed
                .split([',', ' '])
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
        ),
        Kind::Any => serde_json::from_str(typed).unwrap_or_else(|_| json!(typed)),
        Kind::Text | Kind::Choice(_) => json!(typed),
    };
    arg.check(&value).map_err(|why| capitalized(&why))?;
    Ok(value)
}

/// Returns the choices that match `query` in their name or detail, starting
/// with the best match.
///
/// An empty query returns all choices in their order.
pub fn order_choices(query: &str, choices: &[Choice]) -> Vec<Row> {
    let mut found: Vec<(i32, Row)> = choices
        .iter()
        .enumerate()
        .filter_map(|(index, choice)| {
            let in_label = search::find(query, &choice.label);
            let in_detail = choice
                .detail
                .as_ref()
                .and_then(|detail| search::find(query, detail));
            let in_label = match (in_label, in_detail) {
                (Some(found), None) => found,
                (Some(found), Some(detail)) if found.score >= detail.score => found,
                (_, Some(detail)) => Found {
                    score: detail.score,
                    offsets: Vec::new(),
                },
                (None, None) => return None,
            };
            Some((
                in_label.score,
                Row {
                    index,
                    offsets: in_label.offsets,
                },
            ))
        })
        .collect();
    if !query.trim().is_empty() {
        found.sort_by_key(|(score, row)| (Reverse(*score), row.index));
    }
    found.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
#[path = "tests/asking.rs"]
mod tests;
