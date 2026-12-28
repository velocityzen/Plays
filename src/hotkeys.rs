//! The keyboard shortcuts of the commands.
//!
//! Each command has default keys (`api::Spec::keys`). The settings file
//! contains only the shortcuts that the user changed. A shortcut is text in
//! the format of GPUI, such as `cmd-shift-l`.
//!
//! A key without ⌘ or Ctrl has the name that it has on a US keyboard. The
//! position of the key is therefore important, and not the character that it
//! types with the current keyboard layout.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{App, DummyKeyboardMapper, KeyBinding, KeyBindingContextPredicate, Keystroke};
use serde_json::json;

use crate::api::{self, Invocation, Reach, Run, Scope, Spec};
use crate::settings::{ChangedKeys, Settings};

/// Where `key` works, given to a command whose keys reach `reach`: a
/// player window's in one with files open. A key that types (one without
/// ⌘ or Ctrl) doesn't work while typing, in a text field there (the
/// stream URL), so Space and letters type, nor in Settings and an equalizer
/// window, whose controls take Tab, the arrows, Space and Return; and none
/// works while Settings or the palette waits for keys to record (the key
/// context then has `Recording`), so it can take them.
fn context(reach: Reach, key: &Keystroke) -> &'static str {
    match (reach, types(key)) {
        (Reach::NotTyping, _) | (Reach::Files, true) => "PlayerWindow && !TextInput && !Recording",
        (Reach::Files, false) => "PlayerWindow && !Recording",
        (Reach::Anywhere, true) => "!TextInput && !Settings && !EqualizerWindow && !Recording",
        (Reach::Anywhere, false) => "!Recording",
    }
}

/// Whether `key` types: whether it's without ⌘ and Ctrl.
fn types(key: &Keystroke) -> bool {
    !(key.modifiers.platform || key.modifiers.control)
}

/// Where a block's keys work too: in its playlist window, but while typing
/// there, in the sheet asking for URLs. Its list's keys win there.
const PLAYLIST_WINDOW: &str = "PlaylistWindow && !TextInput && !Recording";

/// Where they work too, but for those that type: in its equalizer window, but
/// while typing there, in the sheet asking for a name.
const EQUALIZER_WINDOW: &str = "EqualizerWindow && !TextInput && !Recording";

/// Whether a command's keys work only in a player window with files open.
/// A key goes to one such command, and one other: the player window's
/// wins there, as ⌘W closes the file in front there and the window in
/// front elsewhere.
fn in_players(reach: Reach) -> bool {
    reach != Reach::Anywhere
}

/// Returns the commands that can have shortcuts, in the order of their list.
pub fn commands() -> impl Iterator<Item = &'static Spec> {
    api::all().filter(|spec| spec.takes_keys())
}

/// The shortcuts of all commands, by the id of the command.
#[derive(Clone, Debug, PartialEq)]
pub struct Hotkeys(BTreeMap<&'static str, Vec<String>>);

impl Default for Hotkeys {
    fn default() -> Self {
        Self(
            commands()
                .map(|spec| (spec.id, default_keys(spec)))
                .collect(),
        )
    }
}

fn default_keys(spec: &Spec) -> Vec<String> {
    spec.keys.iter().filter_map(|key| normalize(key)).collect()
}

/// Converts a shortcut to the standard format of GPUI, so that equal shortcuts
/// have equal text.
///
/// Returns `None` if `key` is not a valid shortcut.
pub fn normalize(key: &str) -> Option<String> {
    // A space would make it a sequence of keystrokes, which isn't offered.
    let key = key.trim();
    if key.is_empty() || key.contains(char::is_whitespace) {
        return None;
    }
    Keystroke::parse(key)
        .ok()
        .filter(|keystroke| !keystroke.key.is_empty())
        .map(|keystroke| keystroke.unparse())
}

impl Hotkeys {
    /// Combines the default shortcuts with the changes in `settings`.
    ///
    /// A command that the settings do not contain has its default keys. If two
    /// commands in the same place have the same key, only one of them gets it.
    /// The last command in the order of the settings file wins, and a changed
    /// command wins over a default. Unknown commands and keys are ignored.
    ///
    /// The last result is cached, because every button that shows a shortcut
    /// calls this function.
    pub fn of(settings: &Settings) -> Rc<Self> {
        thread_local! {
            static LAST: RefCell<Option<(ChangedKeys, Rc<Hotkeys>)>> = const { RefCell::new(None) };
        }
        let changed = &settings.hotkeys;
        LAST.with_borrow_mut(|last| match last {
            Some((from, hotkeys)) if from == changed => Rc::clone(hotkeys),
            _ => {
                let hotkeys = Rc::new(Self::changed_as(changed));
                *last = Some((changed.clone(), Rc::clone(&hotkeys)));
                hotkeys
            }
        })
    }

    fn changed_as(changed: &ChangedKeys) -> Self {
        let mut hotkeys = Self::default();
        for (name, keys) in &changed.0 {
            let named = commands().find(|spec| spec.id == name);
            if let Some(spec) = named {
                hotkeys.0.insert(spec.id, Vec::new());
                for key in keys {
                    hotkeys.add(spec.id, key);
                }
            }
        }
        hotkeys
    }

    /// Returns only the commands that do not have their default keys. The
    /// settings file stores this value, so the other commands get new defaults
    /// with an update of the app.
    pub fn changed(&self) -> ChangedKeys {
        let changed = commands()
            .filter_map(|spec| Some((spec, self.0.get(spec.id)?)))
            .filter(|(spec, keys)| **keys != default_keys(spec))
            .map(|(spec, keys)| (spec.id.to_owned(), keys.clone()))
            .collect();
        ChangedKeys(changed)
    }

    /// Returns the shortcuts of the command with this id.
    pub fn keys(&self, command: &str) -> &[String] {
        self.0.get(command).map_or(&[], Vec::as_slice)
    }

    /// Adds a shortcut to a command, and removes it from any other command in
    /// the same place.
    ///
    /// Returns the id of the command that lost the shortcut. Nothing happens
    /// if the command cannot have shortcuts, or if `key` is not valid.
    pub fn add(&mut self, command: &str, key: &str) -> Option<&'static str> {
        let key = normalize(key)?;
        let spec = api::find(command).filter(|spec| self.0.contains_key(spec.id))?;
        let clashes = |other: &str| {
            api::find(other).is_some_and(|other| in_players(other.reach) == in_players(spec.reach))
        };
        let mut previous = None;
        for (other, keys) in &mut self.0 {
            if *other != spec.id && clashes(other) && keys.contains(&key) {
                keys.retain(|k| *k != key);
                previous = previous.or(Some(*other));
            }
        }
        let keys = self.0.entry(spec.id).or_default();
        keys.retain(|k| *k != key);
        keys.push(key);
        previous
    }

    /// Removes a shortcut from a command.
    pub fn remove(&mut self, command: &str, key: &str) {
        if let Some(keys) = self.0.get_mut(command) {
            keys.retain(|k| k != key);
        }
    }

    /// Returns the key bindings for GPUI. Each one runs a command.
    ///
    /// The order is important, because a later binding wins:
    ///
    /// 1. The shortcuts of blocks, for the playlist window and the equalizer
    ///    window. A shortcut that works everywhere wins there. For example, ⌘W
    ///    closes the playlist window.
    /// 2. The shortcuts that work everywhere.
    /// 3. The shortcuts for player windows, which win in these windows.
    pub fn bindings(&self) -> Vec<KeyBinding> {
        let mut commands: Vec<(&Spec, &Vec<String>)> = self
            .0
            .iter()
            .filter_map(|(command, keys)| Some((api::find(command)?, keys)))
            .collect();
        commands.sort_by_key(|(spec, _)| in_players(spec.reach));
        let keys = || {
            (commands.iter())
                .flat_map(|(spec, keys)| keys.iter().map(move |key| (*spec, key.as_str())))
        };
        let in_windows_of_blocks = keys()
            .filter(|(spec, _)| spec.scope == Scope::Block)
            .flat_map(|(spec, key)| {
                let types = Keystroke::parse(key).is_ok_and(|key| types(&key));
                let places = [Some(PLAYLIST_WINDOW), (!types).then_some(EQUALIZER_WINDOW)];
                places
                    .into_iter()
                    .flatten()
                    .map(move |place| (spec, key, place))
            });
        let where_they_work = keys().filter_map(|(spec, key)| {
            let keystroke = Keystroke::parse(key).ok()?;
            Some((spec, key, context(spec.reach, &keystroke)))
        });
        in_windows_of_blocks
            .chain(where_they_work)
            .filter_map(|(spec, key, context)| {
                let context = KeyBindingContextPredicate::parse(context)
                    .ok()
                    .map(Into::into);
                KeyBinding::load(
                    key,
                    Box::new(Run::command(spec.id)),
                    context,
                    false,
                    None,
                    &DummyKeyboardMapper,
                )
                .inspect_err(|err| log::warn!("skipping the shortcut {key}: {err}"))
                .ok()
            })
            .collect()
    }
}

/// Returns `settings` with valid shortcuts only. Each shortcut belongs to one
/// command in the same place.
///
/// Use this for settings from a file or from a command.
pub fn settled(settings: Settings) -> Settings {
    let hotkeys = Hotkeys::of(&settings).changed();
    Settings {
        hotkeys,
        ..settings
    }
}

/// Changes the shortcuts in `settings`, for a test.
#[cfg(test)]
pub fn change(settings: &mut Settings, how: impl FnOnce(&mut Hotkeys)) {
    let mut hotkeys = Hotkeys::clone(&Hotkeys::of(settings));
    how(&mut hotkeys);
    settings.hotkeys = hotkeys.changed();
}

/// Returns the current shortcuts of the command with this id.
pub fn keys(command: &str, cx: &App) -> Vec<String> {
    Hotkeys::of(cx.global::<Settings>()).keys(command).to_vec()
}

/// Returns `true` if `key` is a default shortcut of the command.
pub fn is_default(command: &str, key: &str) -> bool {
    api::find(command).is_some_and(|spec| default_keys(spec).iter().any(|k| k == key))
}

/// Adds the keys that the user pressed to a command, and saves the settings.
///
/// Returns the shortcuts of the command. If another command lost this
/// shortcut, the function also returns a message with its title.
pub fn record(command: &str, pressed: &Keystroke, cx: &mut App) -> (Vec<String>, Option<String>) {
    let key = Keystroke {
        modifiers: pressed.modifiers,
        key: pressed.key.clone(),
        key_char: None,
    }
    .unparse();
    let mut hotkeys = Hotkeys::clone(&Hotkeys::of(cx.global::<Settings>()));
    let taken = hotkeys.add(command, &key);
    save(&hotkeys, cx);
    let note = taken.map(|from| {
        let title = api::find(from).map_or(from, |spec| spec.title);
        format!("{} was for “{}”", display(&key), title)
    });
    (hotkeys.keys(command).to_vec(), note)
}

/// Removes `key` from a command, and saves the settings. Returns the remaining
/// shortcuts of the command.
pub fn unrecord(command: &str, key: &str, cx: &mut App) -> Vec<String> {
    let mut hotkeys = Hotkeys::clone(&Hotkeys::of(cx.global::<Settings>()));
    hotkeys.remove(command, key);
    save(&hotkeys, cx);
    hotkeys.keys(command).to_vec()
}

fn save(hotkeys: &Hotkeys, cx: &mut App) {
    let args = json!({"key": "hotkeys", "value": hotkeys.changed()});
    api::dispatch(Invocation::new("app.settings.set").with_args(args), cx);
}

/// Returns a shortcut as text for the user, such as `⌃⌘F` on macOS and
/// `Ctrl+Alt+F` on other systems.
pub fn display(key: &str) -> String {
    let Ok(keystroke) = Keystroke::parse(key) else {
        return key.to_owned();
    };
    let modifiers = keystroke.modifiers;
    let name = key_name(&keystroke.key);
    if cfg!(target_os = "macos") {
        let mut text = String::new();
        for (on, symbol) in [
            (modifiers.control, "⌃"),
            (modifiers.alt, "⌥"),
            (modifiers.shift, "⇧"),
            (modifiers.platform, "⌘"),
            (modifiers.function, "fn "),
        ] {
            if on {
                text.push_str(symbol);
            }
        }
        text + &name
    } else {
        let mut parts: Vec<&str> = [
            (modifiers.control, "Ctrl"),
            (modifiers.alt, "Alt"),
            (modifiers.shift, "Shift"),
            (modifiers.platform, "Super"),
            (modifiers.function, "Fn"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        parts.push(&name);
        parts.join("+")
    }
}

fn key_name(key: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let name = match key {
        "space" => "Space",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "enter" if mac => "↩",
        "enter" => "Enter",
        "escape" if mac => "⎋",
        "escape" => "Esc",
        "backspace" if mac => "⌫",
        "backspace" => "Backspace",
        "delete" if mac => "⌦",
        "delete" => "Delete",
        "tab" if mac => "⇥",
        "tab" => "Tab",
        "home" if mac => "↖",
        "home" => "Home",
        "end" if mac => "↘",
        "end" => "End",
        "pageup" if mac => "⇞",
        "pageup" => "PgUp",
        "pagedown" if mac => "⇟",
        "pagedown" => "PgDn",
        other if other.chars().count() == 1 => return other.to_uppercase(),
        // F1 and the like.
        other if other.starts_with('f') && other[1..].parse::<u8>().is_ok() => {
            return other.to_uppercase();
        }
        other => other,
    };
    name.to_owned()
}

#[cfg(test)]
#[path = "tests/hotkeys.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/hotkeys_properties.rs"]
mod properties;
