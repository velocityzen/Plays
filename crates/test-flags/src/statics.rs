//! Counts the statics that hold changing state in the library crates.
//!
//! A static belongs to the whole process, so no caller of the crate can see
//! its state, replace it, or have two of it. The caller must make the value
//! and give it to the crate.
//!
//! The file `statics` of this crate lists the files that still have such
//! statics, with the number for each file. The tests of this crate fail if a
//! number is not correct.
//!
//! The search counts each static, also in `thread_local!`, whose type contains
//! a lock, an atomic or a cell. The type can also be a struct of a library
//! crate that contains one of these. These statics do not count:
//!
//! - a constant, or a value that is set one time and does not change, such as
//!   a table in a `LazyLock`
//! - a number that is only increased, such as the next free id
//! - one that only tests use

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use test_timers::{List, files};

use crate::booleans::structs;
use crate::{
    Found, atomics, is_ident, is_in_library, line, locks, names, only_counts, places, shipped,
    without_spaces,
};

/// The list of files in library crates that still have statics with changing
/// state.
pub const LIST: List = List {
    path: "crates/test-flags/statics",
    what: "statics that hold changing state",
    why: "the caller of a crate makes the value, and gives it to the crate",
};

/// The types that change through a shared reference, with the locks and the
/// atomics.
const CELLS: [&str; 3] = ["Cell", "RefCell", "UnsafeCell"];

/// Returns the statics with changing state in the source code `text`, each
/// with its line and its name.
///
/// The first line has the number 1. `changing` contains the names of the
/// structs that contain changing state, from [`changing`].
pub fn statics(text: &str, changing: &BTreeSet<String>) -> Found {
    let code = shipped(text);
    let compact = without_spaces(&code);
    places(&code, "static")
        // Not the lifetime.
        .filter(|&at| !code[..at].ends_with('\''))
        .filter_map(|at| {
            let after = code[at + "static".len()..].trim_start();
            let is_mut = after
                .strip_prefix("mut")
                .filter(|rest| !rest.starts_with(is_ident));
            let after = is_mut.map_or(after, str::trim_start);
            let (name, of) = after.split_once(':')?;
            let of = &of[..of.find(['=', ';'])?];
            let changes = is_mut.is_some() || changes(of, changing);
            let counts = atomics(of).next().is_some() && only_counts(&compact, name.trim_end());
            (changes && !counts).then(|| (line(&code, at), name.trim_end().to_owned()))
        })
        .collect()
}

/// Whether a value of the type `of`, or one with fields of these types, can
/// change through a shared reference.
fn changes(of: &str, changing: &BTreeSet<String>) -> bool {
    (locks::TYPES.iter().chain(&CELLS)).any(|name| names(of, name))
        || atomics(of).next().is_some()
        || (of.split(|c| !is_ident(c))).any(|name| changing.contains(name))
}

/// Returns the names of the structs in the files `texts` that contain a lock,
/// an atomic or a cell, also inside another struct.
pub fn changing<'a>(texts: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    let codes: Vec<String> = (texts.into_iter()).map(shipped).collect();
    let mut structs: Vec<(&str, &str)> = (codes.iter())
        .flat_map(|code| structs(code).map(|(name, body)| (name, &code[body])))
        .collect();
    let mut found = BTreeSet::new();
    loop {
        let before = found.len();
        structs.retain(|(name, body)| {
            let changes = changes(body, &found);
            if changes {
                found.insert((*name).to_owned());
            }
            !changes
        });
        if found.len() == before {
            return found;
        }
    }
}

/// Returns the statics with changing state in all files of the library crates
/// of the workspace at `root`, by path.
///
/// The paths start at `root`. Files without such statics are not included.
///
/// # Errors
///
/// Returns an error if a folder or a file cannot be read, or if a file is not
/// UTF-8 text.
pub fn scan(root: &Path) -> io::Result<BTreeMap<String, Found>> {
    let files = files(root, is_in_library)?;
    let changing = changing(files.values().map(String::as_str));
    Ok((files.into_iter())
        .map(|(path, text)| (path, statics(&text, &changing)))
        .filter(|(_, found)| !found.is_empty())
        .collect())
}

#[cfg(test)]
#[path = "tests/statics.rs"]
mod tests;
