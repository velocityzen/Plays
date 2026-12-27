//! The messages on the socket: JSON in both directions, with one object on
//! each line.
//!
//! # Requests
//!
//! A client sends requests. Each request can have an `id` that the client
//! chooses, and the answer has the same `id`.
//!
//! - `{"id": 1, "method": "call", "command": "block.playback.seek", "args":
//!   {"time": 30}, "target": {"window": "2"}}` runs a command, in the same way
//!   as a key does. The fields `args` and `target` are optional.
//! - `{"method": "commands"}` lists the descriptions of all commands, sorted
//!   by id.
//! - `{"method": "describe", "command": "block.playback.seek"}` returns the
//!   description of one command.
//! - `{"method": "subscribe", "scope": "all", "positions": true}` starts to
//!   send events. The scope is `"app"`, `"all"`, or one window, as `{"window":
//!   "2"}`. The default is `"all"`. With `positions`, the client also gets the
//!   positions of blocks, at most once a second.
//! - `{"method": "unsubscribe"}` stops the events and removes the cues.
//! - `{"method": "cue", "name": "block.3fa9c2d1.position@120.5s"}` sets a cue,
//!   which reports once that a block reached a place. The module
//!   `events::cues` lists the places. The client must subscribe first. The
//!   answer has the ids of the block and of its window, `{"block": "3fa9c2d1",
//!   "window": "2"}`. The type of the event is the name of the cue. The client
//!   keeps its cues if it subscribes again.
//! - `{"method": "hello"}` returns the version of Plays, its process id and
//!   the number of the client.
//! - `{"method": "hand_over", "urls": [...]}` opens files and streams, and
//!   brings Plays to the front. A Plays that starts with files sends it to the
//!   one that already runs.
//!
//! # Answers and events
//!
//! The answer to a request is `{"id": 1, "result": ...}`. If the request
//! failed, the answer has the fields of an [`Error`] and a message: `{"id": 1,
//! "error": "not_found", "what": "window", "name": "9", "message": "no window
//! 9"}`. If Plays cannot read the request, the error is `bad_request`.
//!
//! An event is `{"type": ..., "payload": ...}`, without an id. Events can come
//! between answers. Events from before the answer, such as `app.command_run`
//! of the command, arrive before it. Events for what the command changed
//! arrive after the answer, because Plays sends them when the change is
//! complete.
//!
//! Readers must ignore fields that they do not know, so that later versions
//! can add more.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::{Error, Target};

/// A request, with the id that its answer must have.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub id: Value,
    #[serde(flatten)]
    pub ask: Ask,
}

/// The kinds of requests, with their parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Ask {
    /// Returns the version of Plays, its process id and the number of the
    /// client.
    Hello,
    /// Runs a command on a target.
    Call {
        command: String,
        #[serde(default, skip_serializing_if = "Value::is_null")]
        args: Value,
        #[serde(default, skip_serializing_if = "Target::is_empty")]
        target: Target,
    },
    /// Returns the descriptions of all commands, sorted by id.
    Commands,
    /// Returns the description of one command.
    Describe { command: String },
    /// Sends the events of `scope` from now on, in place of those that the
    /// client heard before. With `positions`, it also sends the positions of
    /// blocks.
    Subscribe {
        #[serde(default)]
        scope: Heard,
        #[serde(default)]
        positions: bool,
    },
    /// Stops the events, and removes the cues.
    Unsubscribe,
    /// Reports once that a block reached the place that `name` holds.
    Cue { name: String },
    /// Opens `urls`, which are full paths and URLs, and brings Plays to the
    /// front.
    ///
    /// If the list is empty, it only brings the window in front forward, or
    /// opens a new window if there is none.
    HandOver {
        #[serde(default)]
        urls: Vec<String>,
    },
}

/// The events that a client hears. A window has a name, as in a target.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heard {
    App,
    #[default]
    All,
    Window(String),
}

/// Returns the answer to the request with the id `id`, for the result
/// `outcome`.
pub fn answer(id: &Value, outcome: Result<Value, Error>) -> Value {
    match outcome {
        Ok(result) => json!({"id": id, "result": result}),
        Err(err) => {
            let mut answer = serde_json::Map::new();
            answer.insert("id".into(), id.clone());
            if let Ok(Value::Object(why)) = serde_json::to_value(&err) {
                answer.extend(why);
            }
            // Bad arguments and failures say why in their own.
            answer
                .entry("message")
                .or_insert_with(|| err.to_string().into());
            Value::Object(answer)
        }
    }
}

/// Returns the answer to a request that Plays cannot read. `why` is the
/// reason.
pub fn bad_request(id: &Value, why: &str) -> Value {
    json!({"id": id, "error": "bad_request", "message": why})
}

/// Reads a line as a request.
///
/// If the line is not a request, the error has its id, or null, and the
/// reason.
pub fn read(line: &str) -> Result<Request, (Value, String)> {
    let value: Value = serde_json::from_str(line).map_err(|err| (Value::Null, err.to_string()))?;
    let id = value.get("id").cloned().unwrap_or_default();
    serde_json::from_value(value).map_err(|err| (id, err.to_string()))
}

/// A message that a client received.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    /// An event, with its type and payload.
    Event { kind: String, payload: Value },
    /// The answer to the request with the id `id`.
    Answer {
        id: Value,
        outcome: Result<Value, Refusal>,
    },
}

/// The reason that Plays gave for a request that failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// The command did not run, or it failed.
    Command(Error),
    /// Plays did not understand the request, or this client does not know the
    /// error in the answer.
    BadRequest(String),
}

impl Incoming {
    /// Reads a line that Plays sent.
    ///
    /// If the line is not a message, the error says why.
    pub fn read(line: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(line).map_err(|err| err.to_string())?;
        if let Some(kind) = value.get("type").and_then(Value::as_str) {
            return Ok(Self::Event {
                kind: kind.to_owned(),
                payload: value.get("payload").cloned().unwrap_or_default(),
            });
        }
        let id = value.get("id").cloned().unwrap_or_default();
        let outcome = if let Some(result) = value.get("result") {
            Ok(result.clone())
        } else if value.get("error").is_some() {
            let message = value.get("message").and_then(Value::as_str);
            let message = message.unwrap_or("Plays didn't say why").to_owned();
            // A bad request, or an error a later Plays has, is told as said.
            Err(serde_json::from_value(value)
                .map_or(Refusal::BadRequest(message), Refusal::Command))
        } else {
            return Err(format!("neither an answer nor an event: {line}"));
        };
        Ok(Self::Answer { id, outcome })
    }
}

#[cfg(test)]
#[path = "tests/protocol.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/protocol_properties.rs"]
mod properties;
