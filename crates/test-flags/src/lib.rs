//! Counts the thread flags in the source code of the workspace, so that no
//! file gets a new one.
//!
//! A thread flag is an atomic variable that tells what a thread does. The
//! state of the thread is usually under a lock. If the flag is separate from
//! this lock, a reader can see that one of them changed and the other one did
//! not. The flag must therefore be under the lock too. The crate `threads`
//! helps with this.
//!
//! The file `allowed` lists the files that still have such flags, with the
//! number for each file. The tests of this crate fail if a file has more flags
//! than the list allows. They also fail if it has fewer, so that the list
//! stays correct.
//!
//! The search is per file, and only in files that both start threads and have
//! a lock. These atomic variables are not counted:
//!
//! - a flag that tells a thread to stop, with a name that starts with `stop`
//!   or `stopping`
//! - a number that is only increased, such as the next free id
//!
//! The module [`booleans`] does the same for boolean fields under a lock.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use test_timers::{List, blanked, files, is_test_file};

pub mod booleans;

/// What a state is kept under.
const LOCKS: [&str; 3] = ["Mutex", "RwLock", "Watched"];

/// What's found in a file: each by its line and its name.
type Found = Vec<(usize, String)>;

/// The list of files that still have flags beside a lock.
pub const LIST: List = List {
    path: "crates/test-flags/allowed",
    what: "flags beside a lock",
    why: "what a thread does is kept under the lock of what it works on (crates/threads)",
};

/// Returns the flags in the source code `text`, each with its line and its
/// name.
///
/// The first line has the number 1. The result is empty if the file starts no
/// thread or has no lock.
pub fn flags(text: &str) -> Found {
    let code = blanked(text);
    let starts = ["thread::Builder", "thread::spawn", "threads::start", "Runs"];
    if !starts.iter().any(|start| names(&code, start))
        || !LOCKS.iter().any(|lock| names(&code, lock))
    {
        return Vec::new();
    }
    let kept: Vec<(usize, &str)> = atomics(&code).filter_map(|at| field(&code, at)).collect();
    let fields: BTreeSet<&str> = kept.iter().map(|(_, name)| *name).collect();
    // One made for a field of its name is that one.
    let made = (atomics(&code).filter_map(|at| variable(&code, at)))
        .filter(|(_, name)| !fields.contains(name));
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut flags: Found = (kept.iter().copied().chain(made))
        .filter(|(_, name)| !tells_to_stop(name) && !only_counts(&compact, name))
        .map(|(at, name)| (code[..at].matches('\n').count() + 1, name.to_owned()))
        .collect();
    flags.sort();
    flags
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where `code` has `name` as a whole name.
fn places(code: &str, name: &str) -> impl Iterator<Item = usize> {
    let whole = |at: usize| {
        !code[..at].ends_with(is_ident) && !code[at + name.len()..].starts_with(is_ident)
    };
    (code.match_indices(name))
        .map(|(at, _)| at)
        .filter(move |&at| whole(at))
}

/// Whether `code` has `name` as a whole name.
fn names(code: &str, name: &str) -> bool {
    places(code, name).next().is_some()
}

/// Where each atomic's type is named in `code`, as `AtomicBool`.
fn atomics(code: &str) -> impl Iterator<Item = usize> {
    code.match_indices("Atomic")
        .map(|(at, _)| at)
        .filter(|&at| !code[..at].ends_with(is_ident))
}

/// Whether the atomic's type named at `at` is part of a path to what makes
/// one, as `AtomicBool::new`.
fn is_made(code: &str, at: usize) -> bool {
    code[at..].trim_start_matches(is_ident).starts_with("::")
}

/// `code` without what an atomic is wrapped in at its end, each opened
/// with `open`: `Arc::new(` or `Arc<`, and its path.
fn unwrapped(code: &str, open: char) -> &str {
    let mut rest = code.trim_end_matches(|c| is_ident(c) || c == ':');
    while let Some(within) = rest.strip_suffix(open) {
        rest = within.trim_end_matches(|c| is_ident(c) || c == ':');
    }
    // A name's own colon went with the path.
    let after = &code[rest.len()..];
    let colon = after.starts_with(':') && !after.starts_with("::");
    &code[..rest.len() + usize::from(colon)]
}

/// The name `code` ends with, and where it is.
fn last_name(code: &str) -> Option<(usize, &str)> {
    let code = code.trim_end();
    let at = code.trim_end_matches(is_ident).len();
    (at < code.len()).then(|| (at, &code[at..]))
}

/// The field, static or typed variable the type named at `at` is of, as
/// `ended: Arc<AtomicBool>`, and where it is: not a function's parameter,
/// which is one kept elsewhere, nor one only tests have. One in a struct
/// with no names for its fields goes by the struct's.
fn field(code: &str, at: usize) -> Option<(usize, &str)> {
    if is_made(code, at) {
        return None;
    }
    let before = unwrapped(&code[..at], '<').trim_end();
    if let Some(of) = before.strip_suffix('(') {
        let (at, name) = last_name(of)?;
        let is_struct = last_name(&code[..at]).is_some_and(|(_, word)| word == "struct");
        return is_struct.then_some((at, name));
    }
    let (at, name) = last_name(before.strip_suffix(':')?)?;
    let before = &code[..at];
    let mut open = Vec::new();
    for c in before.chars() {
        match c {
            '(' | '{' | '[' => open.push(c),
            ')' | '}' | ']' => drop(open.pop()),
            _ => {}
        }
    }
    let before = before.trim_end();
    let before = before.strip_suffix("pub").unwrap_or(before).trim_end();
    let kept = matches!(open.last(), None | Some('{')) && !before.ends_with("#[cfg(test)]");
    kept.then_some((at, name))
}

/// The variable the atomic made at `at` is, as `let ended =
/// Arc::new(AtomicBool::new(false))`, and where it is.
fn variable(code: &str, at: usize) -> Option<(usize, &str)> {
    if !is_made(code, at) {
        return None;
    }
    let before = unwrapped(&code[..at], '(').trim_end();
    let (at, name) = last_name(before.strip_suffix('=')?)?;
    let before = code[..at].trim_end();
    let before = before.strip_suffix("mut").unwrap_or(before);
    (last_name(before).is_some_and(|(_, word)| word == "let")).then_some((at, name))
}

/// Whether a flag called `name` tells a thread to stop, as `stop`,
/// `stop_reading` and `STOPPING` do: not `stopped`, which says that it did.
fn tells_to_stop(name: &str) -> bool {
    let name = name.to_lowercase();
    let word = name.split('_').next().unwrap_or_default();
    word == "stop" || word == "stopping"
}

/// Whether what's called `name` is only added to in `code`, which has no
/// spaces, as a count or the next id is.
fn only_counts(code: &str, name: &str) -> bool {
    let mut added = false;
    for (at, _) in code.match_indices(name) {
        let rest = &code[at + name.len()..];
        if code[..at].ends_with(is_ident) || !rest.starts_with('.') {
            continue;
        }
        if rest.starts_with(".fetch_add(") {
            added = true;
        } else if [
            ".store(",
            ".swap(",
            ".fetch_",
            ".compare_exchange",
            ".try_update(",
        ]
        .iter()
        .any(|write| rest.starts_with(write))
        {
            return false;
        }
    }
    added
}

/// Returns `true` if the file at `path` must be examined. The path starts at
/// the root of the workspace.
///
/// These are the Rust files of the app and its crates. Tests, benchmarks and
/// the crates for tests are not included.
pub fn is_read(path: &str) -> bool {
    let measures = path.split('/').any(|part| part == "bench");
    path.ends_with(".rs") && !is_test_file(path) && !path.starts_with("crates/test-") && !measures
}

/// Returns the flags in all files of the workspace at `root`, by path.
///
/// The function reads the folders `src` and `crates`. The paths start at
/// `root`. Files without flags are not included.
///
/// # Errors
///
/// Returns an error if a folder or a file cannot be read, or if a file is not
/// UTF-8 text.
pub fn scan(root: &Path) -> io::Result<BTreeMap<String, Found>> {
    scan_for(root, flags)
}

/// What `find` finds in each file read under `root`, files with none left
/// out.
fn scan_for(root: &Path, find: fn(&str) -> Found) -> io::Result<BTreeMap<String, Found>> {
    Ok(files(root, is_read)?
        .into_iter()
        .map(|(path, text)| (path, find(&text)))
        .filter(|(_, found)| !found.is_empty())
        .collect())
}

#[cfg(test)]
#[path = "tests/test_flags.rs"]
mod tests;
