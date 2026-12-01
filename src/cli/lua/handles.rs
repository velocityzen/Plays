//! Handles, `plays.block(name)` and `plays.window(name)`: a block or a
//! window named as `-b` and `-w` name one, or with no name the script's,
//! held by its id as it's asked for, so it stays that one as blocks are
//! numbered anew. A handle has the commands that act on what it holds,
//! under their ids, `block.` or `window.` left off, each run on it
//! (`b.playback.play()`, `w.block.ls()`); its id (`h.id`); and `h.wait`,
//! as `plays.wait`, for its events alone, their types as its commands are
//! named (`b.wait("playback.ended")`), a block's cues too
//! (`b.wait("position@+10s")`).

use mlua::{Function, Lua, LuaString, MultiValue, Table, Value as LuaValue};

use super::add_commands;
use crate::api::{self, Scope};

/// What a handle holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Block,
    Window,
}

impl Kind {
    pub const ALL: [Self; 2] = [Self::Block, Self::Window];

    /// Its namespace, under `plays`.
    pub fn namespace(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Window => "window",
        }
    }

    /// The argument that names one.
    pub fn key(self) -> &'static str {
        match self {
            Self::Block => "block_id",
            Self::Window => "window_id",
        }
    }

    /// The command that says what one is, its id among it.
    pub fn inspect(self) -> &'static str {
        match self {
            Self::Block => "block.inspect",
            Self::Window => "window.inspect",
        }
    }

    /// Where its handle has the command `id`: under its id, `block.` or
    /// `window.` left off.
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

    /// The type of the event `kind` names, on the handle of the one whose
    /// id is `id`: as its commands are named, its namespace left off; in
    /// full, starting with `block.` or `window.`; or a block's cue, from
    /// `position@`.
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

/// The handle of the one of `kind` whose id is `id`: its commands, each
/// called through `command`, and its waits, through `wait`.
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

/// `plays.<namespace>` called, with a name or none: `named`, which hands
/// back the handle. No command is the namespace's own, so it's free.
pub fn callable(lua: &Lua, plays: &Table, kind: Kind, named: Function) -> mlua::Result<()> {
    let namespace: Table = plays.raw_get(kind.namespace())?;
    let calls = lua.create_table()?;
    calls.raw_set("__call", named)?;
    namespace.set_metatable(Some(calls))
}

#[cfg(test)]
#[path = "tests/handles.rs"]
mod tests;
