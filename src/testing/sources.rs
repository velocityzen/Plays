//! A reader for the source files of the app, to test which modules they use.
//!
//! With it, a test makes sure that a part of the app does not depend on other
//! parts.

use std::fs;
use std::path::{Path, PathBuf};

/// Adds the Rust files in `folder` and in its subfolders to `found`. It skips
/// folders with the name `tests`.
pub fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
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

/// Returns the names that follow `crate::` in `text`, such as `api` for
/// `crate::api::run`.
///
/// For a group such as `crate::{api, app::about}`, it returns the first name
/// of each item.
pub fn named(text: &str) -> Vec<&str> {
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
