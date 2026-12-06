//! A `Lookup` for tests, answering as it's told, with no app.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;

use super::Lookup;
use crate::api::Target;
use crate::cast::Protocol;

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
    /// any.
    pub fn query(
        mut self,
        command: &'static str,
        window: Option<&'static str>,
        value: Value,
    ) -> Self {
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
