//! A `Lookup` for tests, answering as it's told, with no app.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::Lookup;
use crate::api::{self, Target, sketch};
use crate::cast::Protocol;

/// A window as `window.ls` lists it: by `id`, `label` and `title`, its
/// number, whether it is in front, and how many blocks it has.
pub fn listed_window(
    id: &str,
    label: Option<&str>,
    title: &str,
    number: u64,
    front: bool,
    blocks: u64,
) -> Value {
    json!({
        "id": id,
        "label": label,
        "title": title,
        "number": number,
        "front": front,
        "blocks": blocks,
    })
}

/// A block as `block.ls` lists it: by `id`, `label` and `title`, which
/// plays /m/`title`.mkv. Then its place and its place as read, both from
/// 1, and whether keys go to it.
pub fn listed(
    id: &str,
    label: Option<&str>,
    title: &str,
    number: u64,
    read: u64,
    front: bool,
) -> Value {
    json!({
        "id": id,
        "label": label,
        "title": title,
        "file": format!("/m/{title}.mkv"),
        "url": null,
        "playing": false,
        "opened": true,
        "error": null,
        "number": number,
        "read": read,
        "front": front,
        "floating": null,
    })
}

/// What it's told to answer, and what it's asked.
#[derive(Default)]
pub(in crate::palette) struct Told {
    /// What a query hands back: by command, and the window it's aimed
    /// at, or any.
    queries: Vec<(&'static str, Option<&'static str>, Value)>,
    states: HashMap<&'static str, Value>,
    /// The commands that can't run.
    cannot: Vec<&'static str>,
    keys: HashMap<&'static str, Vec<String>>,
    pub folder: (Vec<PathBuf>, Option<PathBuf>),
    pub recent: Vec<String>,
    settings: HashMap<&'static str, Value>,
    pub fonts: Vec<String>,
    /// Each query and state asked for, and what it was aimed at.
    pub asked: Vec<(String, Target)>,
}

impl Told {
    /// `command` hands back `value`, aimed at the window `window`, or at
    /// any. It must be as the command hands it back: as its reference
    /// sketches it.
    pub fn query(
        mut self,
        command: &'static str,
        window: Option<&'static str>,
        value: Value,
    ) -> Self {
        let spec = api::find(command).unwrap_or_else(|| panic!("no command {command}"));
        sketch::hooks::check(spec, &value);
        self.queries.push((command, window, value));
        self
    }

    pub fn state(mut self, command: &'static str, value: Value) -> Self {
        self.states.insert(command, value);
        self
    }

    pub fn cannot(mut self, command: &'static str) -> Self {
        self.cannot.push(command);
        self
    }

    pub fn keys(mut self, command: &'static str, keys: &[&str]) -> Self {
        self.keys
            .insert(command, keys.iter().map(|&key| key.to_owned()).collect());
        self
    }

    pub fn setting(mut self, key: &'static str, value: Value) -> Self {
        self.settings.insert(key, value);
        self
    }
}

impl Lookup for Told {
    fn query(&mut self, command: &str, target: &Target) -> Value {
        self.asked.push((command.to_owned(), target.clone()));
        self.queries
            .iter()
            .find(|(asked, window, _)| {
                *asked == command
                    && window.is_none_or(|window| target.window.as_deref() == Some(window))
            })
            .map(|(_, _, value)| value.clone())
            .unwrap_or_default()
    }

    fn state(&mut self, command: &str, target: &Target) -> Value {
        self.asked.push((command.to_owned(), target.clone()));
        self.states.get(command).cloned().unwrap_or_default()
    }

    fn can_run(&mut self, command: &str, _: &Target) -> bool {
        !self.cannot.contains(&command)
    }

    fn keys(&self, command: &str) -> Vec<String> {
        self.keys.get(command).cloned().unwrap_or_default()
    }

    fn folder_files(&self, _: &Target) -> (Vec<PathBuf>, Option<PathBuf>) {
        self.folder.clone()
    }

    fn recent_files(&mut self) -> Vec<String> {
        self.recent.clone()
    }

    fn protocols(&self) -> Vec<Protocol> {
        Vec::new()
    }

    fn setting(&self, key: &str) -> Value {
        self.settings.get(key).cloned().unwrap_or_default()
    }

    fn fonts(&self) -> Vec<String> {
        self.fonts.clone()
    }
}

/// The target naming the window `window`.
pub(in crate::palette) fn window(window: &str) -> Target {
    Target {
        window: Some(window.to_owned()),
        block: None,
    }
}

#[test]
#[should_panic(expected = "window.ls hands back what the command reference doesn't say")]
fn the_palette_is_told_only_what_a_command_hands_back() {
    let _ = Told::default().query("window.ls", None, json!([{"id": "w1", "number": 1}]));
}

#[test]
fn the_palette_is_told_what_a_command_hands_back() {
    let windows = json!([listed_window("w1", None, "Clip", 1, true, 1)]);
    let blocks = json!([listed("b1", None, "Clip", 1, 1, true)]);
    let mut told = Told::default()
        .query("window.ls", None, windows.clone())
        .query("block.ls", Some("w1"), blocks.clone());
    let asked = Lookup::query(&mut told, "window.ls", &Target::default());
    assert_eq!(asked, windows);
    assert_eq!(Lookup::query(&mut told, "block.ls", &window("w1")), blocks);
}
