//! The booleans side by side in what a lock guards. Two that say how far
//! the same thing is, as `running` and `ended`, can say what never is, as
//! both at once, and each reader has to know which goes first: one enum
//! has the states there are and no others. The files that still have some
//! are listed in `booleans`, each with how many, and this crate's tests
//! fail where a file has more, or fewer.
//!
//! What's counted is a struct's fields that are a `bool` or an
//! `Option<bool>`, where it has two or more of them and a lock in the same
//! file guards it. One in an `Arc` isn't guarded, only which one it is.

use std::collections::BTreeMap;
use std::io;
use std::ops::Range;
use std::path::Path;

use test_timers::{List, blanked};

use crate::{Found, LOCKS, field, is_ident, names, places, scan_for};

/// The list of the files that have booleans side by side under a lock.
pub const LIST: List = List {
    path: "crates/test-flags/booleans",
    what: "booleans side by side under a lock",
    why: "how far one thing is, is one enum of the states there are",
};

/// The booleans side by side under a lock in a file's text, each by its
/// line, counted from 1, and its name.
pub fn booleans(text: &str) -> Found {
    let code = blanked(text);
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
        .map(|(at, name)| (code[..at].matches('\n').count() + 1, name.to_owned()))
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
fn structs(code: &str) -> impl Iterator<Item = (&str, Range<usize>)> {
    places(code, "struct").filter_map(|at| {
        let after = code[at + "struct".len()..].trim_start();
        let name = &after[..after.find(|c| !is_ident(c))?];
        let from = code.len() - after.len() + name.len();
        let at = from + code[from..].find(['{', ';', '('])?;
        Some((name, within(code, at, ('{', '}'))?))
    })
}

/// The booleans side by side under a lock in each file in `src/` and
/// `crates/` under `root`, by its path from there; files with none left
/// out.
pub fn scan(root: &Path) -> io::Result<BTreeMap<String, Found>> {
    scan_for(root, booleans)
}

#[cfg(test)]
#[path = "tests/booleans.rs"]
mod tests;
