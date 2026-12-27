//! Commands and events for the settings (`app.settings.`).
//!
//! They open the Settings window, read, change and reset each setting by its
//! key, and work with the settings file.

use gpui::App;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::Error;
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventField, EventKind};
use crate::api::registry::{Args, Outcome, Scope, Spec};
use crate::cast::{Casting, Protocol};
use crate::files::Folder;
use crate::hotkeys::{self, Hotkeys};
use crate::settings::fields::{self, Field, Values};
use crate::settings::{Save, Settings};
use crate::settings_window::SettingsView;
use ui::fonts::installed_fonts;

const KEY: Arg = Arg::required(
    "key",
    Kind::Text,
    "The key of the setting, which is its path in the settings file, for example autoplay or \
     subtitles.size.",
);

const SET: &[Arg] = &[
    KEY,
    Arg::required(
        "value",
        Kind::Any,
        "The new value, as the settings file keeps it, for example true, 0.5 or \"dark\".",
    ),
];

/// The commands for the settings.
pub const COMMANDS: &[Spec] = &[
    Spec::app(
        "app.settings.open",
        "Settings…",
        "Open the Settings window, or bring it to the front.",
        SettingsView::open_window,
    )
    .keywords(&["preferences", "options", "shortcuts", "hotkeys"])
    .keys(&["secondary-,"]),
    Spec::query(
        "app.settings.ls",
        "List Settings",
        "List every setting with its key, its name in Settings, its pane, the kind of value it \
         takes, and its value.",
        Scope::App,
        "[{key, title, pane, kind, value, default, choices?: [{value, label}], min?, max?}], in \
         the order that Settings shows them. The kind is toggle, choice (with its choices), \
         number (with its min and max), font, folder, output, screens, keys, languages, \
         name or pattern. A screens setting has a choice for each screen, by its name: default, never or \
         always. A languages setting is a list, by name or \
         code, and Plays keeps it by code. A pattern setting is a line of text in which tags such \
         as {title} stand for what a file says.",
        |_, _, cx| Ok(listing(cx)),
    )
    .keywords(&["list", "ls", "preferences", "options"]),
    Spec::query_with(
        "app.settings.get",
        "Get Setting",
        "Read a setting by its key, such as subtitles.size.",
        Scope::App,
        &[KEY],
        "The value of the setting, as the settings file keeps it.",
        |args, _, cx| {
            let field = field(args, cx)?;
            Ok(fields::get(cx.global::<Settings>(), &field.key))
        },
    )
    .keywords(&["preferences", "options", "read"]),
    Spec::query(
        "app.settings.keymap",
        "List Shortcuts",
        "List each command that keys can run, with the keys that run it now, as Settings → Shortcuts \
         shows them.",
        Scope::App,
        "[{command, title, keys, shown}]: the id and title of each command, its keys as the \
         settings file keeps them, and its keys as the menus show them. For a command with no \
         keys, both lists are empty.",
        |_, _, cx| Ok(keymap(cx)),
    )
    .keywords(&["keys", "hotkeys", "shortcuts", "bindings", "keymap"]),
    Spec::app_with(
        "app.settings.set",
        "Change Setting",
        "Change a setting by its key to a value that Settings offers, and save it.",
        SET,
        set,
    )
    .tells(&[
        "app.settings.changed",
        "app.settings.keymap_changed",
        "app.notes.off",
        "window.notes.off",
        "block.notes.off",
    ])
    .keywords(&["preferences", "options"])
    .returns("The new value of the setting."),
    Spec::app_with(
        "app.settings.reset",
        "Reset Setting",
        "Put a setting back to its default value, and save it.",
        &[KEY],
        reset,
    )
    .tells(&[
        "app.settings.changed",
        "app.settings.keymap_changed",
        "app.notes.on",
        "window.notes.on",
        "block.notes.on",
    ])
    .keywords(&["preferences", "options", "default", "restore"])
    .returns("The new value of the setting."),
    Spec::app_with(
        "app.settings.reveal_file",
        "Show Settings File",
        "Show the settings file in the file manager of the system. If the file does not exist yet, \
         save it first.",
        &[],
        reveal,
    )
    .keywords(&["preferences", "json", "finder", "reveal"])
    .returns("The path of the file."),
    Spec::app_with(
        "app.settings.reload",
        "Reload Settings",
        "Read the settings file again, after you change it by hand.",
        &[],
        reload,
    )
    .tells(&[
        "app.settings.changed",
        "app.settings.keymap_changed",
        "app.notes.off",
        "window.notes.off",
        "block.notes.off",
    ])
    .keywords(&["preferences", "json", "refresh"])
    .returns("[key]: the keys of the settings that the file changed."),
];

/// The events for the settings.
pub const EVENTS: &[EventKind] = &[
    EventKind::app(
        "app.settings.changed",
        "Settings changed.",
        &[EventField::new(
            "keys",
            "The keys of the settings that changed, as `app.settings.get` takes them.",
        )],
    )
    .causes(&["Settings moving a slider, importing a settings file or resetting every setting"]),
    EventKind::app(
        "app.settings.keymap_changed",
        "The keys that run commands changed.",
        &[EventField::new(
            "commands",
            "The ids of the commands whose keys changed.",
        )],
    )
    .causes(&["Settings importing a settings file or resetting every setting"]),
];

/// Returns the protocols that can find devices to cast to. Each has its own
/// setting.
pub fn protocols(cx: &App) -> Vec<Protocol> {
    Casting::protocols(cx)
        .into_iter()
        .map(|(protocol, _)| protocol)
        .collect()
}

/// Returns the keys and the values of the settings that are not at their
/// defaults, in the order of Settings.
pub fn changed(cx: &App) -> Vec<(String, Value)> {
    let settings = Values::of(cx.global::<Settings>());
    let defaults = Values::of(&Settings::default());
    fields::all(&protocols(cx))
        .into_iter()
        .filter_map(|field| {
            let value = settings.get(&field.key);
            (value != defaults.get(&field.key)).then(|| (field.key.into_owned(), value))
        })
        .collect()
}

/// Each command keys can run, with its keys now.
fn keymap(cx: &App) -> Value {
    let hotkeys = Hotkeys::of(cx.global::<Settings>());
    hotkeys::commands()
        .map(|spec| {
            let keys = hotkeys.keys(spec.id);
            json!({
                "command": spec.id,
                "title": spec.title,
                "keys": keys,
                "shown": keys.iter().map(|key| hotkeys::display(key)).collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// What `app.settings.ls` says.
fn listing(cx: &App) -> Value {
    let settings = Values::of(cx.global::<Settings>());
    let defaults = Values::of(&Settings::default());
    let listed: Vec<Value> = fields::all(&protocols(cx))
        .iter()
        .map(|field| {
            let mut about = json!({
                "key": field.key,
                "title": field.title,
                "pane": field.pane,
                "kind": field.kind.name(),
                "value": settings.get(&field.key),
                "default": defaults.get(&field.key),
            });
            match field.kind {
                fields::Kind::Choice(choices) => {
                    let choices: Vec<Value> = choices()
                        .into_iter()
                        .map(|(value, label)| json!({"value": value, "label": label}))
                        .collect();
                    about["choices"] = choices.into();
                }
                fields::Kind::Number { min, max } => {
                    about["min"] = min.into();
                    about["max"] = max.into();
                }
                _ => {}
            }
            about
        })
        .collect();
    listed.into()
}

#[derive(Deserialize)]
struct Key {
    key: String,
}

/// The setting `args` names by its key.
fn field(args: Args, cx: &App) -> Result<Field, Error> {
    let Key { key } = args.read()?;
    fields::find(&key, &protocols(cx)).ok_or_else(|| Error::not_found("setting", key))
}

/// Set `field` to `value`, if it takes it, and save it.
fn put(field: &Field, value: Value, command: &str, cx: &mut App) -> Outcome {
    let fonts: Vec<String> = match field.kind {
        fields::Kind::Font => installed_fonts(cx)
            .into_iter()
            .map(|font| font.to_string())
            .collect(),
        _ => Vec::new(),
    };
    let changed = fields::with(cx.global::<Settings>(), field, value, &fonts)
        .map_err(|why| Error::bad_args(command, why))?;
    let changed = hotkeys::settled(changed);
    Settings::update(cx, Save::Now, |settings| *settings = changed);
    Ok(fields::get(cx.global::<Settings>(), &field.key))
}

fn set(args: Args, cx: &mut App) -> Outcome {
    #[derive(Deserialize)]
    struct Set {
        value: Value,
    }
    let field = field(args, cx)?;
    let Set { value } = args.read()?;
    put(&field, value, args.command, cx)
}

fn reset(args: Args, cx: &mut App) -> Outcome {
    let field = field(args, cx)?;
    let value = fields::get(&Settings::default(), &field.key);
    put(&field, value, args.command, cx)
}

/// Where the settings are kept, or why they aren't.
fn file(cx: &App) -> Result<std::path::PathBuf, Error> {
    Settings::path(cx).ok_or_else(|| Error::failed("the settings aren't kept in a file here"))
}

fn reveal(_: Args, cx: &mut App) -> Outcome {
    let path = file(cx)?;
    if !path.exists() {
        Settings::save_now(cx);
    }
    // gpui's test platform can't.
    #[cfg(not(test))]
    cx.reveal_path(&path);
    Ok(json!(path.display().to_string()))
}

fn reload(_: Args, cx: &mut App) -> Outcome {
    let path = file(cx)?;
    if !path.exists() {
        return Err(Error::failed(
            "there's no settings file yet: every setting is as Plays starts it out",
        ));
    }
    let loaded = hotkeys::settled(Settings::load(&Folder::of(cx)));
    let changed = fields::changed(cx.global::<Settings>(), &loaded, &protocols(cx));
    // Read from the file, so not saved over it.
    Settings::update(cx, Save::Later, |settings| *settings = loaded);
    Ok(json!(changed))
}
