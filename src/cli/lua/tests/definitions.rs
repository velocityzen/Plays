//! The definitions: Lua, with every command, handle and event in them, and
//! what commands hand back typed as their reference sketches it.

use mlua::Lua;

use super::*;

#[cfg(target_os = "macos")]
#[test]
fn lua_has_the_definitions_as_they_are() {
    let kept = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("lua/plays.lua");
    assert!(
        std::fs::read_to_string(kept).is_ok_and(|kept| kept == definitions()),
        "lua/plays.lua isn't as the commands are: \
         cargo run -- completions lua > lua/plays.lua"
    );
}

/// The lines of the class `name`, from its `---@class` to the line before
/// the next blank one or code.
fn class_lines<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let head = format!("---@class {name}");
    let mut lines = text.lines().map(str::trim_start);
    let found = lines.find(|line| *line == head || line.starts_with(&format!("{head}:")));
    let Some(found) = found else {
        return Vec::new();
    };
    std::iter::once(found)
        .chain(lines.take_while(|line| line.starts_with("---@")))
        .collect()
}

#[test]
fn the_definitions_are_lua_with_every_command_handle_and_event() {
    let text = definitions();
    Lua::new()
        .load(&text)
        .set_name("plays.lua")
        .into_function()
        .expect("Lua");
    assert!(text.starts_with("---@meta plays\n"));
    assert!(!text.contains("--{"), "every place filled");
    for spec in api::all().filter(|spec| !spec.developer) {
        assert!(
            text.contains(&format!("---| \"{}\" #", spec.id)),
            "{}",
            spec.id
        );
    }
    for (_, kind) in kinds::all() {
        let class = payload(kind);
        assert!(!class_lines(&text, &class).is_empty(), "{class}");
        assert!(text.contains(&format!(
            "---@overload fun(event: \"{}\", filter?",
            kind.name
        )));
    }
    let developer = api::all().find(|spec| spec.developer);
    if let Some(spec) = developer {
        assert!(!text.contains(&format!("\"{}\"", spec.id)), "{}", spec.id);
    }
}

#[test]
fn a_commands_arguments_are_a_class_typed_with_what_it_acts_on_but_on_a_handle() {
    let text = definitions();
    assert_eq!(
        class_lines(&text, "plays.block.playback.seek.Args"),
        ["---@class plays.block.playback.seek.Args: plays.Block.playback.seek.Args, plays.OnBlock"]
    );
    let seek = class_lines(&text, "plays.Block.playback.seek.Args");
    assert!(
        seek.iter()
            .any(|line| line.starts_with("---@field time number ")),
        "{seek:?}"
    );
    let open = class_lines(&text, "plays.Window.app.open.Args").join("\n");
    assert!(open.contains("---@field urls string[] "), "{open}");
    assert!(
        open.contains("From where the script runs, or from `~`."),
        "{open}"
    );
    assert!(
        open.contains("---@field several_files? \"together\"|"),
        "a choice, its words: {open}"
    );
    assert!(text.contains(
        "  ---@param args plays.block.playback.seek.Args\n  \
         ---@return true? ok\n  \
         ---@return string? why Why not, if it failed.\n  \
         function node.seek(args) end"
    ));
    assert!(
        text.contains("  ---@return true? ok\n  ---@return string? why Why not, if it failed.\n  function node.pause() end"),
        "none but what it acts on, none on a handle"
    );
}

#[test]
fn namespaces_that_are_commands_too_and_plays_block_and_window_are_callable() {
    let text = definitions();
    let block = class_lines(&text, "plays.block").join("\n");
    assert!(
        block.contains("---@overload fun(name?: plays.BlockName): plays.Block?, string?"),
        "{block}"
    );
    let window = class_lines(&text, "plays.window").join("\n");
    assert!(window.contains("): plays.Window?, string?"), "{window}");
    for id in ["block.focus", "block.move", "window.move"] {
        let class = class_lines(&text, &format!("plays.{id}")).join("\n");
        assert!(class.contains("---@overload fun("), "{id}: {class}");
    }
    let held = class_lines(&text, "plays.Block").join("\n");
    assert!(held.contains("---@field id string"), "{held}");
    assert!(
        held.contains("---@field playback plays.Block.playback"),
        "{held}"
    );
    assert!(text.contains("---@overload fun(event: \"playback.ended\", filter?"));
}

#[test]
fn what_a_command_hands_back_is_typed_as_its_reference_sketches_it() {
    let text = definitions();
    assert_eq!(
        class_lines(&text, "plays.app.open.Result"),
        [
            "---@class plays.app.open.Result",
            "---@field window any",
            "---@field blocks any"
        ]
    );
    let inspect = class_lines(&text, "plays.block.inspect.Result").join("\n");
    assert!(
        inspect.starts_with("---@class plays.block.inspect.Result: plays.block.ls.Item\n"),
        "{inspect}"
    );
    assert!(inspect.contains("---@field tracks plays.block.inspect.Result.tracks\n"));
    assert!(inspect.contains("---@field casting? plays.block.inspect.Result.casting\n"));
    assert!(inspect.contains("---@field chapters plays.block.inspect.Result.chapters[]\n"));
    let skip = class_lines(&text, "plays.block.inspect.Result.skip").join("\n");
    assert!(
        skip.contains("---@field label any\n---@field to? any\n---@field countdown? any"),
        "one or the other: {skip}"
    );
    let chapters = class_lines(&text, "plays.block.inspect.Result.chapters").join("\n");
    assert!(
        chapters.contains("---@field [\"end\"] any"),
        "Lua's words quoted: {chapters}"
    );
    let devices = class_lines(&text, "plays.cast.ls.Result").join("\n");
    assert!(
        devices.contains(
            "---@field AirPlay plays.cast.ls.Result.Chromecast[]\n---@field DLNA plays.cast.ls.Result.Chromecast[]"
        ),
        "[…] as the field before: {devices}"
    );
    assert!(text.contains("---@return plays.block.ls.Item[]? result "));
    assert!(text.contains("---@return any? result The path or URL copied."));
}

#[test]
fn every_sketch_a_command_hands_back_reads_and_names_commands_that_hand_back_items() {
    for spec in api::all() {
        let Some(returns) = spec
            .returns
            .filter(|returns| returns.starts_with(['{', '[']))
        else {
            continue;
        };
        let shape = sketch(returns);
        assert!(shape.is_some(), "{}: {returns}", spec.id);
        let mut classes = String::new();
        let mut sketched = Sketched {
            classes: &mut classes,
            missing: Vec::new(),
        };
        sketched.render(&shape.unwrap(), "x", None);
        assert_eq!(sketched.missing, Vec::<String>::new(), "{}", spec.id);
    }
}

#[test]
fn a_sketch_is_read_to_its_end_and_no_further() {
    assert_eq!(
        sketch("{a, b: [{c}] or null}: what it is."),
        Some(Shape::Object {
            like: None,
            fields: vec![
                ("a".to_owned(), Shape::Value),
                (
                    "b".to_owned(),
                    Shape::Or(vec![
                        Shape::List(Box::new(Shape::Object {
                            like: None,
                            fields: vec![("c".to_owned(), Shape::Value)]
                        })),
                        Shape::Null
                    ])
                ),
            ]
        })
    );
    assert_eq!(
        sketch("[as block.ls]."),
        Some(Shape::List(Box::new(Shape::As("block.ls".to_owned()))))
    );
    for text in ["The path.", "{a", "{a,}", "[", "{a: }", "{as}", "[…"] {
        assert_eq!(sketch(text), None, "{text}");
    }
}
