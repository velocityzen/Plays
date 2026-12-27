//! The functions `plays.block(name)` and `plays.window(name)`, which return a
//! handle.
//!
//! A handle stands for one block or window. The name has the same form as for
//! `-b` and `-w`. Without a name, the handle is for the block or window of the
//! script. A handle keeps the id, so it stays valid when the numbers of the
//! blocks change. A handle has the following:
//!
//! - The commands for its block or window, without the prefix `block.` or
//!   `window.`, such as `b.playback.play()` and `w.block.ls()`.
//! - The id, as `h.id`.
//! - `h.wait`, which works like `plays.wait` for the events of this block or
//!   window only. The types also have no prefix, such as
//!   `b.wait("playback.ended")`. A block also accepts cues, such as
//!   `b.wait("position@+10s")`.

use mlua::{Function, Lua, LuaString, MultiValue, Table, Value as LuaValue};

use super::add_commands;
use crate::api::{self, Scope};

/// The kind of thing that a handle stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Block,
    Window,
}

impl Kind {
    /// All kinds.
    pub const ALL: [Self; 2] = [Self::Block, Self::Window];

    /// Returns the name of the function and namespace under `plays`: `block`
    /// or `window`.
    pub fn namespace(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Window => "window",
        }
    }

    /// Returns the argument that names a block or a window in a command:
    /// `block_id` or `window_id`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Block => "block_id",
            Self::Window => "window_id",
        }
    }

    /// Returns the id of the command that describes a block or a window. Its
    /// result includes the id.
    pub fn inspect(self) -> &'static str {
        match self {
            Self::Block => "block.inspect",
            Self::Window => "window.inspect",
        }
    }

    /// Returns the path of the command `id` in a handle. This is the id
    /// without the prefix `block.` or `window.`.
    pub fn path(self, id: &'static str) -> &'static str {
        id.strip_prefix(self.namespace())
            .and_then(|rest| rest.strip_prefix('.'))
            .unwrap_or(id)
    }

    /// Whether a command acting on `scope` acts on one: a window's acts
    /// on its blocks too.
    pub(super) fn holds(self, scope: Scope) -> bool {
        match self {
            Self::Block => scope == Scope::Block,
            Self::Window => matches!(scope, Scope::AnyWindow | Scope::Window | Scope::Blocks),
        }
    }

    /// Returns the full event type for `kind`, as given to the `wait` of the
    /// handle with the id `id`.
    ///
    /// A type that starts with `block.` or `window.` stays as it is. For a
    /// block, a type that starts with `position@` becomes the cue of that
    /// block. Any other type gets the prefix of the handle.
    pub fn event(self, id: &str, kind: &str) -> String {
        if kind.starts_with("block.") || kind.starts_with("window.") {
            kind.to_owned()
        } else if self == Self::Block && kind.starts_with("position@") {
            format!("block.{id}.{kind}")
        } else {
            format!("{}.{kind}", self.namespace())
        }
    }
}

/// Creates the handle of the block or window with the id `id`.
///
/// `command` is the Lua function that runs a command, and `wait` is
/// `plays.wait`.
pub fn handle(
    lua: &Lua,
    kind: Kind,
    id: &str,
    command: &Function,
    wait: &Function,
) -> mlua::Result<Table> {
    let handle = lua.create_table()?;
    let prefix = format!("{}.", kind.namespace());
    let held = api::all().filter(|spec| kind.holds(spec.scope));
    add_commands(lua, &handle, command, held, &prefix, Some((kind.key(), id)))?;
    handle.raw_set("id", id)?;
    handle.raw_set("wait", waits(lua, kind, id, wait)?)?;
    Ok(handle)
}

/// A handle's `wait`: `wait`, its types as `Kind::event` reads them, for
/// the events of the one whose id is `id` alone. Called with a colon, as
/// a method, it takes no notice of the handle.
fn waits(lua: &Lua, kind: Kind, id: &str, wait: &Function) -> mlua::Result<Function> {
    let (id, wait) = (id.to_owned(), wait.clone());
    lua.create_function(move |lua, mut args: MultiValue| {
        if args.front().is_some_and(is_handle) {
            args.pop_front();
        }
        let kinds = args.pop_front().unwrap_or(LuaValue::Nil);
        let filter = args.pop_front().unwrap_or(LuaValue::Nil);
        args.push_front(only(lua, filter, kind.key(), &id)?);
        args.push_front(events(lua, kinds, kind, &id)?);
        wait.call::<MultiValue>(args)
    })
}

/// Whether `value` is a handle.
fn is_handle(value: &LuaValue) -> bool {
    let LuaValue::Table(table) = value else {
        return false;
    };
    let has = |key| !matches!(table.raw_get(key), Ok(LuaValue::Nil) | Err(_));
    has("id") && has("wait")
}

/// The types `kinds`, one or a list, as `Kind::event` reads them; given
/// otherwise, as they are, for `plays.wait` to say what's wrong.
fn events(lua: &Lua, kinds: LuaValue, kind: Kind, id: &str) -> mlua::Result<LuaValue> {
    let event = |name: &LuaString| -> mlua::Result<LuaValue> {
        let name = kind.event(id, &name.to_str()?);
        Ok(LuaValue::String(lua.create_string(name)?))
    };
    match kinds {
        LuaValue::String(name) => event(&name),
        LuaValue::Table(list) => {
            let read = lua.create_table()?;
            for (at, value) in list.sequence_values::<LuaValue>().enumerate() {
                let value = match value? {
                    LuaValue::String(name) => event(&name)?,
                    other => other,
                };
                read.raw_set(at + 1, value)?;
            }
            Ok(LuaValue::Table(read))
        }
        other => Ok(other),
    }
}

/// `filter` for the events whose `key` is `id` alone: a table of fields
/// with that one too, or a function so only for them; given otherwise,
/// as it is, for `plays.wait` to say what's wrong.
fn only(lua: &Lua, filter: LuaValue, key: &'static str, id: &str) -> mlua::Result<LuaValue> {
    match filter {
        LuaValue::Nil => {
            let fields = lua.create_table()?;
            fields.raw_set(key, id)?;
            Ok(LuaValue::Table(fields))
        }
        LuaValue::Table(given) => {
            let fields = lua.create_table()?;
            for pair in given.pairs::<LuaValue, LuaValue>() {
                let (field, value) = pair?;
                fields.raw_set(field, value)?;
            }
            fields.raw_set(key, id)?;
            Ok(LuaValue::Table(fields))
        }
        LuaValue::Function(matches) => {
            let id = id.to_owned();
            let only = lua.create_function(move |_, event: LuaValue| {
                let LuaValue::Table(fields) = &event else {
                    return Ok(LuaValue::Boolean(false));
                };
                if fields.raw_get::<Option<String>>(key)?.as_deref() != Some(id.as_str()) {
                    return Ok(LuaValue::Boolean(false));
                }
                matches.call::<LuaValue>(event)
            })?;
            Ok(LuaValue::Function(only))
        }
        other => Ok(other),
    }
}

/// Makes the table `plays.block` or `plays.window` callable, so that it
/// returns a handle.
///
/// A call of the table runs `named`, with or without a name. The table still
/// holds the commands of its namespace.
pub fn callable(lua: &Lua, plays: &Table, kind: Kind, named: Function) -> mlua::Result<()> {
    let namespace: Table = plays.raw_get(kind.namespace())?;
    let calls = lua.create_table()?;
    calls.raw_set("__call", named)?;
    namespace.set_metatable(Some(calls))
}

#[cfg(test)]
#[path = "tests/handles.rs"]
mod tests;
