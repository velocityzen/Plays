//! The example scripts in `lua/`: each is Lua, says what it is on its
//! first line, and `plays do --check` finds nothing in it.

use std::fs;
use std::path::Path;

use mlua::Lua;

use super::check::check;

/// The scripts in `lua/`, by name, but the definitions, `plays.lua`: each's
/// name and code.
fn scripts() -> Vec<(String, String)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("lua");
    let mut scripts: Vec<(String, String)> = fs::read_dir(&folder)
        .expect("lua/")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "lua"))
        .filter(|path| !path.ends_with("plays.lua"))
        .map(|path| {
            let name = path.file_name().expect("a name").to_string_lossy();
            (
                name.into_owned(),
                fs::read_to_string(&path).expect("a script"),
            )
        })
        .collect();
    scripts.sort();
    scripts
}

#[test]
fn every_example_is_lua_says_what_it_is_and_has_no_mistakes() {
    let lua = Lua::new();
    let scripts = scripts();
    assert!(!scripts.is_empty(), "lua/ has examples");
    for (name, code) in &scripts {
        let compiled = lua
            .load(code.as_str())
            .set_name(name.as_str())
            .into_function();
        assert!(compiled.is_ok(), "{name}: {compiled:?}");
        assert!(
            code.starts_with(&format!("-- {name}: ")),
            "{name} says what it is first"
        );
        assert_eq!(check(code), [], "{name}");
    }
}
