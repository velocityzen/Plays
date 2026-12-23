use hegel::TestCase;
use hegel::generators as gs;
use serde_json::json;

use super::tests::{read, twice};
use super::*;

/// A settings file's keys: some commands, or names no command has (any
/// text, as an older Plays or a hand may have left), each given some of a
/// few keys that many might be, written as gpui writes them or not, or
/// any text, some no keys at all.
#[hegel::composite]
fn saved(tc: &TestCase) -> BTreeMap<String, Vec<String>> {
    let ids: Vec<String> = commands().map(|spec| spec.id.to_owned()).collect();
    let keys: Vec<String> = [
        "p",
        " p ",
        "k",
        "space",
        "shift-s",
        "shift-S",
        "secondary-o",
        "cmd-o",
        "secondary-k",
        "secondary-shift-k",
        "shift-secondary-k",
        "=",
        "alt-left",
        "alt-Left",
        "bad key",
        "",
    ]
    .map(str::to_owned)
    .to_vec();
    let entries = tc.draw(
        gs::vecs(hegel::tuples!(
            hegel::one_of!(gs::sampled_from(ids), gs::text()),
            gs::vecs(hegel::one_of!(gs::sampled_from(keys), gs::text())).max_size(4)
        ))
        .max_size(8),
    );
    entries.into_iter().collect()
}

#[hegel::test]
fn any_file_read_gives_each_key_one_command_where_it_works(tc: TestCase) {
    let mut saved = tc.draw(saved());
    let hotkeys = read(json!(saved));
    assert_eq!(twice(&hotkeys), [] as [String; 0]);
    // Names no command has are left out, with their keys.
    saved.retain(|name, _| commands().any(|spec| spec.id == name));
    let known = read(json!(saved));
    assert_eq!(hotkeys, known);
    // What Settings keep of them says the same again.
    assert_eq!(read(json!(hotkeys.changed())), hotkeys);
    // Each key saved runs one of those it was saved for.
    for (command, keys) in &saved {
        for key in keys.iter().filter_map(|key| normalize(key)) {
            assert!(
                saved
                    .iter()
                    .filter(|(_, keys)| keys.iter().any(|k| normalize(k).as_ref() == Some(&key)))
                    .any(|(other, _)| hotkeys.keys(other).contains(&key)),
                "{key}, saved for {command}"
            );
        }
    }
}
