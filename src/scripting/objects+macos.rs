//! What scripts see of Plays: the app, its windows and its blocks, with their
//! properties.
//!
//! Each property has a key, which `resources/macos/Plays.sdef` names too. It
//! reads a field of the commands `window.inspect` and `block.inspect`, and a
//! command sets it.

use std::path::PathBuf;

use gpui::App;
use serde_json::{Map, Value, json};

use super::check_allowed;
use crate::api::{self, Error, Invocation, Source, Target};
use crate::app::front_to_back;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};

/// What a script names: the app, or a window or a block by its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Subject {
    App,
    Window(String),
    Block(String),
}

/// The value of a property.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Got {
    Value(Value),
    File(PathBuf),
    /// The id of a block, or `None` in an empty window.
    Block(Option<String>),
    /// The ids of windows.
    Windows(Vec<String>),
    /// The ids of blocks.
    Blocks(Vec<String>),
}

/// A property of a window or of a block.
struct Property {
    key: &'static str,
    reads: Reads,
    sets: Option<Sets>,
}

/// Where the value of a property comes from.
enum Reads {
    /// The id, which the script's object holds.
    Id,
    /// A field of `window.inspect` or `block.inspect`.
    Field(&'static str),
    /// The field `file` of `block.inspect`, as a file.
    File,
    /// The place of the window from front to back, from 1.
    Place,
    /// The block of the window that gets the keys.
    CurrentBlock,
    /// The blocks of the window.
    Blocks,
}

/// What sets a property.
enum Sets {
    /// A command that takes the value as its argument with this name.
    Argument(&'static str, &'static str),
    /// The commands that turn it on and off.
    Switch { on: &'static str, off: &'static str },
}

impl Property {
    const fn new(key: &'static str, reads: Reads) -> Self {
        Self {
            key,
            reads,
            sets: None,
        }
    }

    const fn set(mut self, sets: Sets) -> Self {
        self.sets = Some(sets);
        self
    }
}

const WINDOW: &[Property] = &[
    Property::new("uniqueID", Reads::Id),
    Property::new("playsName", Reads::Field("title")),
    Property::new("playsLabel", Reads::Field("label"))
        .set(Sets::Argument("window.rename", "label")),
    Property::new("playsIndex", Reads::Place),
    Property::new("playsFullScreen", Reads::Field("full_screen")).set(Sets::Switch {
        on: "window.full_screen.on",
        off: "window.full_screen.off",
    }),
    Property::new("playsCurrentBlock", Reads::CurrentBlock),
    Property::new("playsBlocks", Reads::Blocks),
];

const BLOCK: &[Property] = &[
    Property::new("uniqueID", Reads::Id),
    Property::new("playsName", Reads::Field("title")),
    Property::new("playsLabel", Reads::Field("label")).set(Sets::Argument("block.rename", "label")),
    Property::new("playsIndex", Reads::Field("number")),
    Property::new("playsFile", Reads::File),
    Property::new("playsURL", Reads::Field("url")),
    Property::new("playsPlaying", Reads::Field("playing")),
    Property::new("playsPosition", Reads::Field("position"))
        .set(Sets::Argument("block.playback.seek", "time")),
    Property::new("playsDuration", Reads::Field("duration")),
    Property::new("playsVolume", Reads::Field("volume"))
        .set(Sets::Argument("block.audio.set_volume", "volume")),
    Property::new("playsMuted", Reads::Field("muted")).set(Sets::Switch {
        on: "block.audio.mute.on",
        off: "block.audio.mute.off",
    }),
    Property::new("playsSpeed", Reads::Field("speed"))
        .set(Sets::Argument("block.playback.set_speed", "speed")),
];

/// The keys of the app that are the windows and the blocks of every window.
const WINDOWS_KEY: &str = "playsWindows";
const BLOCKS_KEY: &str = "playsBlocks";

/// The keys of the app that are those of the window in front, and of the
/// block in front.
const FRONT_WINDOW: &[&str] = &["playsCurrentBlock", "playsFullScreen"];
const FRONT_BLOCK: &[&str] = &[
    "playsPlaying",
    "playsPosition",
    "playsDuration",
    "playsVolume",
    "playsMuted",
    "playsSpeed",
];

/// The verbs of the dictionary that act on a window or on a block, and the end
/// of the id of the command for each.
pub(super) const VERBS: &[(&str, &str)] = &[
    ("close", "close"),
    ("play", "playback.play"),
    ("pause", "playback.pause"),
    ("playpause", "playback.play_pause"),
    ("next track", "playback.next_file"),
    ("previous track", "playback.previous_file"),
];

/// Returns the keys of the properties of the app, and whether a script can set
/// each.
pub(super) fn app_keys() -> Vec<(&'static str, bool)> {
    let settable =
        |key: &str, of: &[Property]| find(key, of).is_some_and(|property| property.sets.is_some());
    let window = FRONT_WINDOW.iter().map(|&key| (key, settable(key, WINDOW)));
    let block = FRONT_BLOCK.iter().map(|&key| (key, settable(key, BLOCK)));
    [(WINDOWS_KEY, false), (BLOCKS_KEY, false)]
        .into_iter()
        .chain(window)
        .chain(block)
        .collect()
}

fn find<'a>(key: &str, among: &'a [Property]) -> Option<&'a Property> {
    among.iter().find(|property| property.key == key)
}

impl Subject {
    /// Returns the target of a command on this subject.
    pub(super) fn target(&self) -> Target {
        let mut target = Target::default();
        match self {
            Self::App => {}
            Self::Window(id) => target.window = Some(id.clone()),
            Self::Block(id) => target.block = Some(id.clone()),
        }
        target
    }

    /// Returns `true` if the subject has a property with this key.
    pub(super) fn has(&self, key: &str) -> bool {
        match self {
            Self::App => app_keys().iter().any(|&(has, _)| has == key),
            Self::Window(_) => find(key, WINDOW).is_some(),
            Self::Block(_) => find(key, BLOCK).is_some(),
        }
    }

    /// The property with this key, of the window or the block in front for one
    /// of the app; and whether it is a window's.
    fn property(&self, key: &str) -> Option<(&'static Property, bool)> {
        let of_window = match self {
            Self::App => FRONT_WINDOW.contains(&key),
            Self::Window(_) => true,
            Self::Block(_) => false,
        };
        let among = if of_window { WINDOW } else { BLOCK };
        Some((find(key, among)?, of_window))
    }

    /// Returns the value of the property with this key.
    ///
    /// Fails if Settings do not allow control, or if the window or the block
    /// is not open.
    pub(super) fn get(&self, key: &str, cx: &mut App) -> Result<Got, Error> {
        check_allowed(cx)?;
        match (self, key) {
            (Self::App, WINDOWS_KEY) => return Ok(Got::Windows(windows(cx))),
            (Self::App, BLOCKS_KEY) => return Ok(Got::Blocks(blocks(cx))),
            _ => {}
        }
        let (property, of_window) = self.property(key).ok_or_else(|| unknown(key))?;
        let inspected = |cx: &mut App| {
            let query = match of_window {
                true => "window.inspect",
                false => "block.inspect",
            };
            self.run(query, Value::Null, cx).map(|value| match value {
                Value::Object(fields) => fields,
                _ => Map::new(),
            })
        };
        let field = |name: &str, cx: &mut App| {
            inspected(cx).map(|mut fields| fields.remove(name).unwrap_or_default())
        };
        Ok(match property.reads {
            Reads::Id => Got::Value(match self {
                Self::App => Value::Null,
                Self::Window(id) | Self::Block(id) => id.as_str().into(),
            }),
            Reads::Field(name) => Got::Value(field(name, cx)?),
            Reads::File => match field("file", cx)? {
                Value::String(address) => Got::File(media::source::addressed(&address)),
                none => Got::Value(none),
            },
            Reads::Place => {
                let Value::String(id) = field("id", cx)? else {
                    return Ok(Got::Value(Value::Null));
                };
                let place = windows(cx).iter().position(|other| *other == id);
                Got::Value(json!(place.map(|place| place + 1)))
            }
            Reads::CurrentBlock => {
                let window = api::window(&self.target(), cx)?;
                let current = read(window, cx, PlayerWindow::active_player).flatten();
                Got::Block(current.map(|block| block.read(cx).id().to_string()))
            }
            Reads::Blocks => Got::Blocks(blocks_of(api::window(&self.target(), cx)?, cx)),
        })
    }

    /// Sets the property with this key to `value`.
    ///
    /// Fails if Settings do not allow control, or if the command that sets the
    /// property fails.
    pub(super) fn set(&self, key: &str, value: Value, cx: &mut App) -> Result<(), Error> {
        check_allowed(cx)?;
        let sets = self
            .property(key)
            .and_then(|(property, _)| property.sets.as_ref())
            .ok_or_else(|| unknown(key))?;
        let (command, args) = match *sets {
            Sets::Argument(command, name) => (command, json!({ name: value })),
            Sets::Switch { on, off } => match value.as_bool() {
                Some(true) => (on, Value::Null),
                Some(false) => (off, Value::Null),
                None => return Err(Error::failed("the value must be true or false")),
            },
        };
        self.run(command, args, cx).map(drop)
    }

    /// Runs the command of a verb of the dictionary, such as `play`, on this
    /// subject. For the app, this is the block in front.
    pub(super) fn act(&self, verb: &str, cx: &mut App) -> Result<(), Error> {
        check_allowed(cx)?;
        let (_, end) = VERBS
            .iter()
            .find(|&&(name, _)| name == verb)
            .ok_or_else(|| unknown(verb))?;
        let kind = match self {
            Self::Window(_) => "window",
            Self::App | Self::Block(_) => "block",
        };
        self.run(&format!("{kind}.{end}"), Value::Null, cx)
            .map(drop)
    }

    /// Run `command` on this subject, as from a script.
    fn run(&self, command: &str, args: Value, cx: &mut App) -> Result<Value, Error> {
        api::run(self.invocation(command, args), cx)
    }

    /// Returns the invocation of `command` on this subject, from AppleScript.
    pub(super) fn invocation(&self, command: &str, args: Value) -> Invocation {
        let mut invocation = Invocation::new(command)
            .with_args(args)
            .from(Source::AppleScript);
        invocation.target = self.target();
        invocation
    }
}

fn unknown(what: &str) -> Error {
    Error::failed(format!("Plays has no {what} for scripts"))
}

/// The ids of the player windows, from front to back.
fn windows(cx: &App) -> Vec<String> {
    handles(cx)
        .filter_map(|window| read(window, cx, |window| window.id().to_string()))
        .collect()
}

/// The ids of the blocks of every window, those of the window in front first.
fn blocks(cx: &App) -> Vec<String> {
    handles(cx)
        .flat_map(|window| blocks_of(window, cx))
        .collect()
}

/// The ids of the blocks of `window`, in the order of its grid.
fn blocks_of(window: PlayerWindowHandle, cx: &App) -> Vec<String> {
    read(window, cx, PlayerWindow::all_blocks)
        .into_iter()
        .flatten()
        .map(|block| block.read(cx).id().to_string())
        .collect()
}

fn handles(cx: &App) -> impl Iterator<Item = PlayerWindowHandle> + use<> {
    front_to_back(cx)
        .into_iter()
        .filter_map(PlayerWindowHandle::of)
}

fn read<T>(window: PlayerWindowHandle, cx: &App, of: impl Fn(&PlayerWindow) -> T) -> Option<T> {
    window.read(cx).ok().map(of)
}

#[cfg(test)]
#[path = "tests/objects+macos.rs"]
mod tests;
