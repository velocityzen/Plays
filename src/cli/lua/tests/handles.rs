//! Handles: which commands each has and under what names, the events its
//! waits are for, and scripts holding blocks and windows of a Plays of the
//! test's own.

use gpui::TestAppContext;
use mlua::{Lua, LuaSerdeExt, Table, Value as LuaValue};
use serde_json::{Value, json};

use super::*;
use crate::api::socket::tests::serving;
use crate::cli::tests::{playing_the_clip, plays, plays_stepping, step, window_id};
use crate::testing::wait_until;

/// The handle of the one of `kind` whose id is `id`, its commands and
/// waits handing back what they're given.
fn held(lua: &Lua, kind: Kind, id: &str) -> Table {
    let echo = lua.create_function(|_, args: MultiValue| Ok(args)).unwrap();
    handle(lua, kind, id, &echo, &echo).unwrap()
}

/// The command under `path` in `handle`: its id and what it's bound to.
fn command(handle: &Table, path: &str) -> Option<(String, String, String)> {
    let mut node = handle.clone();
    for part in path.split('.') {
        node = node.raw_get::<Option<Table>>(part).unwrap()?;
    }
    let runs = node.metatable()?;
    let id: String = runs.raw_get("id").ok()?;
    Some((
        id,
        runs.raw_get("bound").unwrap(),
        runs.raw_get("on").unwrap(),
    ))
}

#[test]
fn a_handle_has_the_commands_that_act_on_what_it_holds_its_namespace_left_off() {
    let lua = Lua::new();
    let block = held(&lua, Kind::Block, "3fa9");
    for spec in api::all() {
        let path = spec.id.strip_prefix("block.").unwrap_or(spec.id);
        let found = command(&block, path).filter(|(id, ..)| id == spec.id);
        if spec.scope == Scope::Block {
            let bound = ("block_id".to_owned(), "3fa9".to_owned());
            assert_eq!(
                found.map(|(_, key, on)| (key, on)),
                Some(bound),
                "{}",
                spec.id
            );
        } else {
            assert_eq!(found, None, "{}", spec.id);
        }
    }
    let window = held(&lua, Kind::Window, "2");
    for (path, id) in [
        ("full_screen.on", Some("window.full_screen.on")),
        ("playback.pause", Some("window.playback.pause")),
        ("inspect", Some("window.inspect")),
        ("block.ls", Some("block.ls")),
        ("block.close_all", Some("block.close_all")),
        ("app.open", Some("app.open")),
        ("new", None),
        ("block.playback.play", None),
    ] {
        let found = command(&window, path);
        assert_eq!(found.as_ref().map(|(id, ..)| id.as_str()), id, "{path}");
        if let Some((_, key, on)) = found {
            assert_eq!((key.as_str(), on.as_str()), ("window_id", "2"));
        }
    }
    for (handle, id) in [(&block, "3fa9"), (&window, "2")] {
        assert_eq!(handle.raw_get::<String>("id").unwrap(), id);
        assert!(matches!(handle.raw_get("wait"), Ok(LuaValue::Function(_))));
    }
}

#[test]
fn no_command_is_named_as_a_handles_own_or_as_its_namespace() {
    for spec in api::all() {
        for kind in Kind::ALL {
            assert_ne!(
                spec.id,
                kind.namespace(),
                "plays.{} is called for handles",
                spec.id
            );
            let path = spec.id.strip_prefix(&format!("{}.", kind.namespace()));
            let first = path.and_then(|path| path.split('.').next());
            assert!(!matches!(first, Some("id" | "wait")), "{}", spec.id);
        }
    }
}

#[test]
fn a_handles_events_are_named_as_its_commands_are_or_in_full() {
    for (kind, given, read) in [
        (Kind::Block, "playback.ended", "block.playback.ended"),
        (Kind::Block, "closed", "block.closed"),
        (Kind::Block, "position@+10s", "block.3fa9.position@+10s"),
        (Kind::Block, "position@300f", "block.3fa9.position@300f"),
        (Kind::Block, "block.playback.ended", "block.playback.ended"),
        (
            Kind::Block,
            "block.3fa9.position@1s",
            "block.3fa9.position@1s",
        ),
        (Kind::Window, "full_screen.on", "window.full_screen.on"),
        (Kind::Window, "label_changed", "window.label_changed"),
        (Kind::Window, "block.created", "block.created"),
        (Kind::Window, "window.closed", "window.closed"),
        (Kind::Window, "position@1s", "window.position@1s"),
    ] {
        assert_eq!(kind.event("3fa9", given), read, "{kind:?} {given}");
    }
}

#[test]
fn a_handles_wait_is_for_its_events_alone_however_filtered_and_called() {
    let lua = Lua::new();
    let block = held(&lua, Kind::Block, "3fa9");
    lua.globals().set("b", block).unwrap();
    let waited = |code: &str| -> Value {
        let returned: LuaValue = lua.load(code).eval().unwrap();
        lua.from_value(returned).unwrap()
    };
    assert_eq!(
        waited("return {b.wait('playback.ended', nil, 5, 3)}"),
        json!(["block.playback.ended", {"block_id": "3fa9"}, 5, 3])
    );
    assert_eq!(
        waited("return {b:wait({'closed', 'position@+1s'}, {time = 1, block_id = 'x'})}"),
        json!([["block.closed", "block.3fa9.position@+1s"], {"time": 1, "block_id": "3fa9"}]),
        "a method too, and its block in place of another"
    );
    assert_eq!(
        waited(
            "local _, f = b.wait('closed', function(e) return e.time > 1 end); \
                return {f{block_id = '3fa9', time = 2}, f{block_id = '3fa9', time = 0}, \
                        f{block_id = 'x', time = 2}, f(1)}"
        ),
        json!([true, false, false, false]),
        "a function, for its block alone"
    );
}

#[gpui::test]
fn a_script_holds_a_block_or_a_window_and_calls_its_commands_on_it(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("lua-handles", cx);
    let id = window_id(window, &cx);
    let code = "local b, why = plays.block(); local n, nope = plays.block('Attic'); \
                return {b == nil, why, n == nil, nope}";
    let ran = plays(&mut cx, &path, &["--json", "do", "-e", code]);
    assert_eq!(
        ran.json(),
        json!([
            true,
            format!("no block in window {id}"),
            true,
            "no block Attic"
        ])
    );

    plays(
        &mut cx,
        &path,
        &["open", "tests/fixtures/clip.mp4", "tests/fixtures/tone.m4a"],
    );
    let opened = wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.players().len())
            .unwrap()
            == 2
    });
    assert!(opened);
    let block = |cx: &mut TestAppContext, args: &[&str]| {
        let args = [args, &["--json", "do", "block.inspect"]].concat();
        plays(cx, &path, &args).json()["id"].clone()
    };
    let (front, second) = (block(&mut cx, &[]), block(&mut cx, &["-b", "2"]));
    let code = r#"
        local b = assert(plays.block(2))
        assert(b.playback.loop.on())
        assert(b.rename{label = "Second"})
        local w = assert(plays.window())
        local listed = assert(w.block.ls())
        return {b.id, b.inspect().looping, plays.block.inspect().looping,
          assert(plays.block("Second")).id, plays.block().id, w.id, #listed,
          w.inspect().id}
    "#;
    let ran = plays(&mut cx, &path, &["--json", "do", "-e", code]);
    assert_eq!(
        ran.json(),
        json!([second, true, false, second, front, id, 2, id]),
        "{ran:?}"
    );
}

#[gpui::test]
fn a_handle_holds_its_window_as_others_come_and_waits_for_its_events_alone(
    cx: &mut TestAppContext,
) {
    let (path, _, mut cx) = serving("lua-handles-wait", cx);
    let code = r#"
        local w = assert(plays.window())
        local other = assert(plays.window(assert(plays.window.new()).window))
        assert(other.rename{label = "Den"})
        local _, why = w.wait("label_changed", nil, 0.2)
        assert(w.rename{label = "Attic"})
        local heard = assert(w.wait("label_changed", nil, 5))
        return {why, heard.label, heard.window_id == w.id, w.id ~= other.id,
          w.inspect().label, other.inspect().label}
    "#;
    let ran = plays(&mut cx, &path, &["--json", "do", "-e", code]);
    assert_eq!(
        ran.json(),
        json!(["timeout", "Attic", true, true, "Attic", "Den"]),
        "{ran:?}"
    );
}

#[gpui::test]
fn a_blocks_handle_waits_for_its_cues(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("lua-handles-cue", cx);
    playing_the_clip(&mut cx, &path, window);
    let code = r#"
        local b = assert(plays.block())
        assert(b.playback.seek{time = 0})
        local heard = assert(b.wait("position@+10f", nil, 10))
        return {heard.frame >= 10, heard.block_id == b.id}
    "#;
    let ran = plays_stepping(&mut cx, &path, &["--json", "do", "-e", code], |cx, _| {
        step(cx)
    });
    assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
    assert_eq!(ran.json(), json!([true, true]));
}
