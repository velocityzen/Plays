use std::fs;
use std::path::Path;

use super::*;

#[test]
fn the_keyboard_in_the_docs_is_current() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    let pages = pages().unwrap();
    for (path, text) in &pages {
        let kept = fs::read_to_string(docs.join(path)).unwrap_or_default();
        assert!(
            kept == *text,
            "docs/{path} isn't as the keys are: cargo run -- actions --keyboard docs"
        );
    }
    let mut drawn: Vec<String> = fs::read_dir(docs.join(DRAWINGS))
        .unwrap()
        .map(|entry| {
            format!(
                "{DRAWINGS}/{}",
                entry.unwrap().file_name().to_string_lossy()
            )
        })
        .collect();
    drawn.sort();
    let mut written: Vec<String> = pages[1..].iter().map(|(path, _)| path.clone()).collect();
    written.sort();
    assert_eq!(drawn, written, "no drawing left over in docs/{DRAWINGS}");
}
