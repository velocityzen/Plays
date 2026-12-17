//! `src/ui` is generic: components, the theme, the text field, the
//! window's frame. The app's features use it, and it names none of them;
//! its tests may, driving the app.

use std::fs;
use std::path::{Path, PathBuf};

/// The crate's modules as `main.rs` declares them, but `ui` and `hooks`,
/// which every module's hooks for tests share.
fn features(main: &Path) -> Vec<String> {
    fs::read_to_string(main)
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("mod ")?.strip_suffix(';'))
        .filter(|name| !["ui", "hooks"].contains(name))
        .map(str::to_owned)
        .collect()
}

/// The source files in `folder` and below, but tests'.
fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "tests") {
                sources(&path, found);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// What `text` names after `crate::`: each name, or each in a `{…}`
/// group, at its top.
fn named(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    for (at, _) in text.match_indices("crate::") {
        let rest = &text[at + "crate::".len()..];
        if let Some(group) = rest.strip_prefix('{') {
            let mut depth = 0;
            let end = group
                .find(|c| {
                    match c {
                        '{' => depth += 1,
                        '}' if depth == 0 => return true,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    false
                })
                .unwrap_or(group.len());
            let mut depth = 0;
            for part in group[..end].split(|c| {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    ',' if depth == 0 => return true,
                    _ => {}
                }
                false
            }) {
                names.push(head(part.trim()));
            }
        } else {
            names.push(head(rest));
        }
    }
    names
}

/// The name `path` starts with.
fn head(path: &str) -> &str {
    let end = path
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(path.len());
    &path[..end]
}

#[test]
fn what_crate_paths_name_is_read_whole_and_in_groups() {
    assert_eq!(named("use crate::settings::Settings;"), ["settings"]);
    assert_eq!(
        named("use crate::{api, block::{self, Block}, ui::theme};"),
        ["api", "block", "ui"]
    );
    assert_eq!(named("crate::ui::theme::Theme::get(window, cx)"), ["ui"]);
    assert!(named("use super::theme;").is_empty());
}

#[test]
fn nothing_in_src_ui_but_its_tests_names_a_feature() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let features = features(&src.join("main.rs"));
    assert!(!features.iter().any(|name| name == "hooks"));
    for feature in [
        "api",
        "app",
        "block",
        "cast",
        "media",
        "player_window",
        "settings",
    ] {
        assert!(features.iter().any(|name| name == feature), "{feature}");
    }
    let mut files = Vec::new();
    sources(&src.join("ui"), &mut files);
    assert!(files.iter().any(|file| file.ends_with("ui/theme.rs")));
    assert!(!files.iter().any(|file| file.ends_with("ui/tests/frame.rs")));
    let mut naming = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        for name in named(&text) {
            if features.iter().any(|feature| feature == name) {
                naming.push(format!("{}: crate::{name}", file.display()));
            }
        }
    }
    assert!(naming.is_empty(), "{naming:#?}");
}
