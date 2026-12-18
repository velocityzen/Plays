//! `src/ui` is generic: components, the theme, the text field, the
//! window's frame. The app's features use it, and it names none of them;
//! its tests may, driving the app.

use std::fs;
use std::path::Path;

use crate::testing::sources::{named, sources};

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
