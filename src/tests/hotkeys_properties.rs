use hegel::TestCase;
use hegel::generators as gs;
use serde_json::json;

use super::tests::twice;
use super::*;

/// A settings file's keys: some commands, each given some of a few keys
/// that many might be, some no keys at all.
#[hegel::composite]
fn saved(tc: &TestCase) -> BTreeMap<String, Vec<String>> {
    let ids: Vec<String> = commands().map(|spec| spec.id.to_owned()).collect();
    let keys: Vec<String> = [
        "p",
        "k",
        "space",
        "shift-s",
        "secondary-o",
        "secondary-k",
        "=",
        "alt-left",
        "bad key",
        "",
    ]
    .map(str::to_owned)
    .to_vec();
    let entries = tc.draw(
        gs::vecs(hegel::tuples!(
            gs::sampled_from(ids),
            gs::vecs(gs::sampled_from(keys)).max_size(4)
        ))
        .max_size(8),
    );
    entries.into_iter().collect()
}

#[hegel::test]
fn any_file_read_gives_each_key_one_command_where_it_works(tc: TestCase) {
    let saved = tc.draw(saved());
    let hotkeys: Hotkeys = serde_json::from_value(json!(saved)).unwrap();
    assert_eq!(twice(&hotkeys), [] as [String; 0]);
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
