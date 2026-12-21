//! Plays: each addition's shaders, in a file of their own beside the
//! shaders it adds to, which a line `#include "shaders/…"` at their end
//! names. Metal's compiler reads those lines itself; for WGSL, and for
//! Metal compiled at runtime, they are put in place here (see PLAYS.md).

use std::path::Path;

/// `path`'s source, each line `#include "shaders/…"` in it replaced by
/// the source of the file it names, beside `path`; cargo builds again
/// when any of them changes.
pub fn expand(path: &Path) -> String {
    put_in_place(&read(path), |name| read(&path.with_file_name(name)))
}

/// The source at `path`, which cargo builds again when it changes; the
/// build fails naming it where it can't be read.
fn read(path: &Path) -> String {
    println!("cargo:rerun-if-changed={}", path.display());
    std::fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

/// `source`, each line `#include "shaders/…"` in it replaced by what
/// `read` gives for the file it names, ending its line.
fn put_in_place(source: &str, mut read: impl FnMut(&str) -> String) -> String {
    let mut expanded = String::with_capacity(source.len());
    for line in source.lines() {
        match included(line) {
            Some(name) => {
                let source = read(name);
                expanded.push_str(&source);
                if !source.ends_with('\n') {
                    expanded.push('\n');
                }
            }
            None => {
                expanded.push_str(line);
                expanded.push('\n');
            }
        }
    }
    expanded
}

/// The file a line `#include "shaders/…"` names.
fn included(line: &str) -> Option<&str> {
    let name = line.strip_prefix("#include \"")?.strip_suffix('"')?;
    name.starts_with("shaders/").then_some(name)
}

#[cfg(test)]
#[path = "tests/includes.rs"]
mod tests;
