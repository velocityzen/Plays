//! The function `plays.on`, which registers a handler for a type of event.
//!
//! A script registers its handlers during its first run. They run after that,
//! when their events come (`listening`). Only one handler runs at a time, so a
//! wait in one handler delays the others. The calls in a handler act on the
//! window and block of its event.
//!
//! The handler of a cue runs once, when the block reaches the cue, and is then
//! removed. If the block closes first, the handler is removed without a run.

use std::cell::{Cell, RefCell};

use mlua::Function;
use serde_json::Value;

use super::listening::Listener;
use super::to_lua;
use crate::api::Target;
use crate::api::events::cues::is_cue;
use crate::cli::show;

/// The handlers of a script, each with its type of event, in the order of
/// registration.
#[derive(Default)]
pub struct Handlers {
    each: RefCell<Vec<(String, Function)>>,
    /// Whether the script's first run is over: none registered then.
    closed: Cell<bool>,
    /// The cues set for them, and their blocks' ids.
    cues: RefCell<Vec<(String, String)>>,
}

impl Handlers {
    /// Registers `handler` for each event of type `kind`. This is `plays.on`.
    ///
    /// It fails after [`close`](Self::close).
    pub fn on(&self, (kind, handler): (String, Function)) -> mlua::Result<()> {
        if self.closed.get() {
            return Err(mlua::Error::runtime(
                "plays.on registers handlers as the script first runs, not after",
            ));
        }
        self.each.borrow_mut().push((kind, handler));
        Ok(())
    }

    /// Ends the registration of handlers, and returns the number of handlers.
    /// Call this after the first run of the script.
    pub fn close(&self) -> usize {
        self.closed.set(true);
        self.each.borrow().len()
    }

    /// Returns the number of handlers that are left.
    pub fn count(&self) -> usize {
        self.each.borrow().len()
    }

    /// Returns `true` if there is a handler for events of type `kind`.
    pub fn has_handler_for(&self, kind: &str) -> bool {
        self.each.borrow().iter().any(|(of, _)| of == kind)
    }

    /// Returns the names of the cues that have handlers, without duplicates.
    pub fn cues(&self) -> Vec<String> {
        let mut cues: Vec<String> = Vec::new();
        for (kind, _) in self.each.borrow().iter() {
            if is_cue(kind) && !cues.contains(kind) {
                cues.push(kind.clone());
            }
        }
        cues
    }

    /// Records that the cue `kind` is set on the block with the id `block`.
    pub fn record_cue(&self, kind: &str, block: String) {
        self.cues.borrow_mut().push((kind.to_owned(), block));
    }

    /// Removes the cue `kind` and its handlers. Call this when the block
    /// reaches the cue.
    pub fn spend(&self, kind: &str) {
        self.each.borrow_mut().retain(|(of, _)| of != kind);
        self.cues.borrow_mut().retain(|(cue, _)| cue != kind);
    }

    /// Removes the cues of a closed block and their handlers, and returns the
    /// names of these cues.
    pub fn block_closed(&self, block: &str) -> Vec<String> {
        let gone: Vec<String> = self
            .cues
            .borrow()
            .iter()
            .filter(|(_, on)| on == block)
            .map(|(cue, _)| cue.clone())
            .collect();
        for cue in &gone {
            self.spend(cue);
        }
        gone
    }

    /// Returns the handlers for events of type `kind`.
    pub fn for_kind(&self, kind: &str) -> Vec<Function> {
        let each = self.each.borrow();
        let matching = each.iter().filter(|(of, _)| of == kind);
        matching.map(|(_, handler)| handler.clone()).collect()
    }
}

/// Calls `handler` with the ids of the window and block of an event, and its
/// `payload`.
///
/// While the handler runs, calls act on this window and block.
pub fn call(listener: &Listener, payload: &Value, handler: &Function) -> mlua::Result<()> {
    let named = |key| {
        let named = payload.get(key).filter(|name| !name.is_null());
        named.map(show::text)
    };
    let event = Target {
        window: named("window_id"),
        block: named("block_id"),
    };
    let ctx = listener.lua.create_table()?;
    ctx.set("window_id", event.window.clone())?;
    ctx.set("block_id", event.block.clone())?;
    let payload = to_lua(listener.lua, payload)?;
    let script = event.window.is_some().then(|| listener.here.replace(event));
    let ran = handler.call((ctx, payload));
    if let Some(script) = script {
        listener.here.replace(script);
    }
    ran
}

#[cfg(test)]
#[path = "tests/handlers.rs"]
mod tests;
