//! The flags kept beside a lock in files that start threads. What a thread
//! does is part of the state it works on, kept under that state's lock
//! (`crates/threads`): where a flag beside the lock says it, whoever reads
//! both can find one changed and the other not yet. The files that still
//! have such flags are listed in `allowed`, each with how many it has, and
//! this crate's tests fail where a file has more, so no file gains one, or
//! fewer, so the list goes down as flags go.
//!
//! A flag that only tells a thread to stop, called `stop` or `stopping`,
//! isn't counted, nor is a number only ever added to, as one for the next
//! id. Nor is one in a file that starts no thread or has no lock: the
//! threads and the state are looked for in the same file.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use test_timers::{List, blanked, files, is_test_file};

pub mod booleans;

/// What a state is kept under.
const LOCKS: [&str; 3] = ["Mutex", "RwLock", "Watched"];

/// What's found in a file: each by its line and its name.
type Found = Vec<(usize, String)>;

/// The list of the files that still have flags beside a lock.
pub const LIST: List = List {
    path: "crates/test-flags/allowed",
    what: "flags beside a lock",
    why: "what a thread does is kept under the lock of what it works on (crates/threads)",
};

/// The flags in a file's text, each by its line, counted from 1, and its
/// name: those kept beside a lock, where it starts threads.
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

/// Whether a file, by its path in the workspace, is read: Plays' own code
/// and its crates', not tests' or what measures it.
pub fn is_read(path: &str) -> bool {
    let measures = path.split('/').any(|part| part == "bench");
    path.ends_with(".rs") && !is_test_file(path) && !path.starts_with("crates/test-") && !measures
}

/// The flags beside a lock in each file in `src/` and `crates/` under
/// `root`, by its path from there; files with none left out.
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
