//! Counts boolean fields that are together under one lock.
//!
//! Two booleans that describe the same state, such as `running` and `ended`,
//! allow combinations that have no meaning. An enum with one variant for each
//! state does not have this problem.
//!
//! The file `booleans` of this crate lists the files that still have such
//! fields, with the number for each file. The tests of this crate fail if a
//! number is not correct.
//!
//! The search finds structs with at least two fields of the type `bool` or
//! `Option<bool>`. It counts them if a lock in the same file contains the
//! struct. A struct inside an `Arc` does not count, because the lock then
//! protects only the pointer.

use std::collections::BTreeMap;
use std::io;
use std::ops::Range;
use std::path::Path;

use test_timers::List;

use crate::{Found, LOCKS, field, is_ident, is_read, line, names, places, scan_in, shipped};

/// The list of files that still have several boolean fields under one lock.
pub const LIST: List = List {
    path: "crates/test-flags/booleans",
    what: "booleans side by side under a lock",
    why: "how far one thing is, is one enum of the states there are",
};

/// Returns the boolean fields under a lock in the source code `text`, each
/// with its line and its name.
///
/// The first line has the number 1. Structs with only one boolean field are
/// not included.
pub fn booleans(text: &str) -> Found {
    let code = shipped(text);
    let guarded: String = LOCKS
        .iter()
        .flat_map(|lock| places(&code, lock).map(move |at| at + lock.len()))
        .filter_map(|at| within(&code, at, ('<', '>')))
        .map(|of| unshared(&code[of]) + " ")
        .collect();
    structs(&code)
        .filter(|(name, _)| names(&guarded, name))
        .map(|(_, body)| {
            let fields = places(&code, "bool").filter(|&at| {
                let before = code[..at].trim_end();
                body.contains(&at) && (before.ends_with(':') || before.ends_with("Option<"))
            });
            fields.filter_map(|at| field(&code, at)).collect()
        })
        .filter(|fields: &Vec<_>| fields.len() > 1)
        .flatten()
        .map(|(at, name)| (line(&code, at), name.to_owned()))
        .collect()
}

/// What's in the brackets that open at `at`, if they do there.
fn within(code: &str, at: usize, (open, close): (char, char)) -> Option<Range<usize>> {
    let rest = &code[at..];
    if !rest.starts_with(open) {
        return None;
    }
    let (mut depth, mut before) = (0, ' ');
    for (to, c) in rest.char_indices() {
        // Not the arrow of a function's type.
        let arrow = before == '-' && c == '>';
        before = c;
        if c == open {
            depth += 1;
        } else if c == close && !arrow {
            depth -= 1;
        }
        if depth == 0 {
            return Some(at + open.len_utf8()..at + to);
        }
    }
    None
}

/// `kept`, a type, without what's in an `Arc`.
fn unshared(kept: &str) -> String {
    let mut kept = kept.to_owned();
    loop {
        let shared = places(&kept, "Arc").find_map(|at| within(&kept, at + 3, ('<', '>')));
        let Some(shared) = shared else {
            return kept;
        };
        kept.replace_range(shared.start - "Arc<".len()..=shared.end, " ");
    }
}

/// Each struct in `code` whose fields have names: its name, and where they
/// are.
pub(crate) fn structs(code: &str) -> impl Iterator<Item = (&str, Range<usize>)> {
    places(code, "struct").filter_map(|at| {
        let after = code[at + "struct".len()..].trim_start();
        let name = &after[..after.find(|c| !is_ident(c))?];
        let from = code.len() - after.len() + name.len();
        let at = from + code[from..].find(['{', ';', '('])?;
        Some((name, within(code, at, ('{', '}'))?))
    })
}

/// Returns the boolean fields under a lock in all files of the workspace at
/// `root`, by path.
///
/// The function reads the folders `src` and `crates`. The paths start at
/// `root`. Files without such fields are not included.
///
/// # Errors
///
/// Returns an error if a folder or a file cannot be read, or if a file is not
/// UTF-8 text.
pub fn scan(root: &Path) -> io::Result<BTreeMap<String, Found>> {
    scan_in(root, is_read, booleans)
}

#[cfg(test)]
#[path = "tests/booleans.rs"]
mod tests;
