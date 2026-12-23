//! Which of the app's modules use each other. One that uses another that
//! uses it, itself or through others, can't be read, tested or moved
//! without all of those in the circle.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// The modules in the circle there still is. Take one out as it leaves;
/// none joins.
const CIRCLE: [&str; 9] = [
    "api",
    "app",
    "block",
    "hotkeys",
    "palette",
    "player_window",
    "receiving",
    "settings_window",
    "telemetry",
];

type Uses = BTreeMap<String, BTreeSet<String>>;

#[test]
fn no_module_joins_the_circle() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut uses = Uses::new();
    for entry in fs::read_dir(source).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
        if !["main", "tests", "testing"].contains(&name.as_str()) {
            read(&path, uses.entry(name).or_default());
        }
    }
    assert!(uses["settings_window"].contains("settings"), "they're read");
    assert_eq!(circle(&uses), CIRCLE);
}

#[test]
fn a_circle_is_found_through_others() {
    let uses = |all: &[(&str, &[&str])]| -> Uses {
        (all.iter())
            .map(|(name, used)| {
                let used = used.iter().map(|&used| used.to_owned()).collect();
                ((*name).to_owned(), used)
            })
            .collect()
    };
    let straight = uses(&[("a", &["b", "c"]), ("b", &["c"]), ("c", &[])]);
    assert_eq!(circle(&straight), [] as [&str; 0]);
    let round = uses(&[("a", &["b"]), ("b", &["c"]), ("c", &["b"]), ("d", &["d"])]);
    assert_eq!(circle(&round), ["b", "c"], "not one that names itself");
}

#[test]
fn each_way_to_name_a_module_is_read() {
    let mut used = BTreeSet::new();
    let code = "\
        use crate::{api::{self, commands::{app, block}}, hotkeys};\n\
        use crate::cast::Protocol;\n\
        // crate::palette, in a comment\n\
        let tag = crate::tags::Tags { id: crate::id::next() };\n";
    named(code, &mut used);
    let used: Vec<&str> = used.iter().map(String::as_str).collect();
    assert_eq!(used, ["api", "cast", "hotkeys", "id", "tags"]);
}

/// The modules that `path`, a file or a folder of them, uses, into `used`,
/// but for its tests.
fn read(path: &Path, used: &mut BTreeSet<String>) {
    if path.is_dir() {
        if !path.ends_with("tests") {
            for entry in fs::read_dir(path).unwrap() {
                read(&entry.unwrap().path(), used);
            }
        }
    } else if path.extension().is_some_and(|extension| extension == "rs") {
        named(&fs::read_to_string(path).unwrap(), used);
    }
}

/// The modules `code` names after `crate::`, one or some in braces.
fn named(code: &str, used: &mut BTreeSet<String>) {
    let code: String = code
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(|line| [line, "\n"])
        .collect();
    for after in code.split("crate::").skip(1) {
        let Some(within) = after.strip_prefix('{') else {
            used.extend(first_name(after));
            continue;
        };
        let mut depth = 0;
        let end = within.find(|c| {
            depth += i32::from(c == '{') - i32::from(c == '}');
            depth < 0
        });
        let mut depth = 0;
        let names = within[..end.unwrap_or(within.len())].split(|c| {
            depth += i32::from(c == '{') - i32::from(c == '}');
            c == ',' && depth == 0
        });
        used.extend(names.filter_map(first_name));
    }
}

fn first_name(code: &str) -> Option<String> {
    let code = code.trim_start();
    let end = code.find(|c: char| !c.is_alphanumeric() && c != '_');
    let name = &code[..end.unwrap_or(code.len())];
    (!name.is_empty()).then(|| name.to_owned())
}

/// The modules of `uses` that use themselves through others.
fn circle(uses: &Uses) -> Vec<&str> {
    let reaches_itself = |module: &str| {
        let mut seen = BTreeSet::new();
        let mut left: Vec<&String> = uses[module].iter().filter(|used| *used != module).collect();
        while let Some(used) = left.pop() {
            if used == module {
                return true;
            }
            if seen.insert(used) {
                left.extend(uses.get(used).into_iter().flatten());
            }
        }
        false
    };
    uses.keys()
        .map(String::as_str)
        .filter(|module| reaches_itself(module))
        .collect()
}
