//! `app.settings`: the Settings window; every setting, read, changed and
//! put back by its key, as the window changes it; and the settings file.

use gpui::App;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::Error;
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventField, EventKind};
use crate::api::registry::{Args, Outcome, Scope, Spec};
use crate::cast::{Casting, Protocol};
use crate::files::Folder;
use crate::hotkeys;
use crate::settings::fields::{self, Field, Values};
use crate::settings::fonts::installed_fonts;
use crate::settings::window::SettingsView;
use crate::settings::{Save, Settings};

const KEY: Arg = Arg::required(
    "key",
    Kind::Text,
    "The setting's key, its path in the settings file: autoplay, subtitles.size.",
);

const SET: &[Arg] = &[
    KEY,
    Arg::required(
        "value",
        Kind::Any,
        "What to set it to, as the settings file keeps it: true, 0.5, \"dark\".",
    ),
];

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
        "List every setting: its key, what Settings calls it and the pane it's on, what \
         it takes, and its value.",
        Scope::App,
        "[{key, title, pane, kind, value, default}], in the order Settings has them: \
         kind is toggle, choice (with choices: [{value, label}]), number (with min and \
         max), font, folder, output, screens (a choice for each, by its name: \
         default, never or always), keys or languages (a list, by name or code, kept \
         by code).",
        |_, _, cx| Ok(listing(cx)),
    )
    .keywords(&["list", "ls", "preferences", "options"]),
    Spec::query_with(
        "app.settings.get",
        "Get Setting",
        "Read a setting by its key, such as subtitles.size.",
        Scope::App,
        &[KEY],
        "Its value, as the settings file keeps it.",
        |args, _, cx| {
            let field = field(args, cx)?;
            Ok(fields::get(cx.global::<Settings>(), &field.key))
        },
    )
    .keywords(&["preferences", "options", "read"]),
    Spec::query(
        "app.settings.keymap",
        "List Shortcuts",
        "List each command keys can run, with the keys that run it now, as Settings → \
         Hotkeys has them.",
        Scope::App,
        "[{command, title, keys, shown}]: each command's id and title, its keys as the \
         settings file keeps them, and as the menus show them; none for a command with \
         no keys.",
        |_, _, cx| Ok(keymap(cx)),
    )
    .keywords(&["keys", "hotkeys", "shortcuts", "bindings", "keymap"]),
    Spec::app_with(
        "app.settings.set",
        "Change Setting",
        "Change a setting by its key, to a value Settings offers, and save it.",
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
    .returns("Its value now."),
    Spec::app_with(
        "app.settings.reset",
        "Reset Setting",
        "Put a setting back as Plays starts it out, and save it.",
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
    .returns("Its value now."),
    Spec::app_with(
        "app.settings.reveal_file",
        "Show Settings File",
        "Show the settings file where the system shows files, saving it first if it \
         isn't there yet.",
        &[],
        reveal,
    )
    .keywords(&["preferences", "json", "finder", "reveal"])
    .returns("The file's path."),
    Spec::app_with(
        "app.settings.reload",
        "Reload Settings",
        "Read the settings file again, after it was changed by hand.",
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
    .returns("[key]: the settings the file changed."),
];

/// The settings' events.
pub const EVENTS: &[EventKind] = &[
    EventKind::app(
        "app.settings.changed",
        "Settings changed.",
        &[EventField::new(
            "keys",
            "The keys of those that changed, as `app.settings.get` takes them.",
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

/// The protocols that look for devices to cast to, each a setting.
pub fn protocols(cx: &App) -> Vec<Protocol> {
    Casting::protocols(cx)
        .into_iter()
        .map(|(protocol, _)| protocol)
        .collect()
}

/// Each setting changed from how Plays starts it out, with its value, in
/// the order Settings has them.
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
    let hotkeys = &cx.global::<Settings>().hotkeys;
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
    let loaded = Settings::load(&Folder::of(cx));
    let changed = fields::changed(cx.global::<Settings>(), &loaded, &protocols(cx));
    // Read from the file, so not saved over it.
    Settings::update(cx, Save::Later, |settings| *settings = loaded);
    Ok(json!(changed))
}
