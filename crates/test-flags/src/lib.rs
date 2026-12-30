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
//! Other modules do the same for other things:
//!
//! - [`booleans`] for boolean fields under a lock
//! - [`locks`] for the locks in library crates
//! - [`statics`] for the statics with changing state in library crates

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::iter;
use std::path::Path;

use test_timers::{List, blanked, files, is_test_file};

pub mod booleans;
pub mod locks;
pub mod statics;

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
    let code = shipped(text);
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
    let compact = without_spaces(&code);
    let mut flags: Found = (kept.iter().copied().chain(made))
        .filter(|(_, name)| !tells_to_stop(name) && !only_counts(&compact, name))
        .map(|(at, name)| (line(&code, at), name.to_owned()))
        .collect();
    flags.sort();
    flags
}

/// The line of `at` in `code`, the first being 1.
fn line(code: &str, at: usize) -> usize {
    code[..at].matches('\n').count() + 1
}

fn without_spaces(code: &str) -> String {
    code.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The source code `text` as [`blanked`] leaves it, with spaces also in place
/// of what only tests have: each item, field and statement under a `cfg` that
/// holds only in tests.
fn shipped(text: &str) -> String {
    let code = blanked(text);
    let mut shipped = code.clone();
    for (at, cfg) in code.match_indices("#[cfg(") {
        let Some(end) = code[at..].find(']').map(|end| at + end) else {
            break;
        };
        // From the text, as the names of features are strings.
        let when = text[at + cfg.len()..end].trim_end().strip_suffix(')');
        if !when.is_some_and(only_in_tests) {
            continue;
        }
        let end = end + 1 + item_end(&code[end + 1..]);
        let blank: String = (code[at..end].chars())
            .flat_map(|c| iter::repeat_n(if c == '\n' { c } else { ' ' }, c.len_utf8()))
            .collect();
        shipped.replace_range(at..end, &blank);
    }
    shipped
}

/// Whether the condition of a `cfg` holds only in tests: `test`, the features
/// `testing` and `fake`, an `any(…)` of nothing else, and an `all(…)` with
/// one of these.
fn only_in_tests(when: &str) -> bool {
    let when = when.trim();
    let within = |name: &str| {
        when.strip_prefix(name)?
            .trim()
            .strip_prefix('(')?
            .strip_suffix(')')
    };
    if let Some(each) = within("any") {
        conditions(each).all(only_in_tests)
    } else if let Some(each) = within("all") {
        conditions(each).any(only_in_tests)
    } else {
        let compact = without_spaces(when);
        ["test", "feature=\"testing\"", "feature=\"fake\""].contains(&compact.as_str())
    }
}

/// The conditions in an `any(…)` or an `all(…)`, those within them whole.
fn conditions(each: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0;
    each.split(move |c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        c == ',' && depth == 0
    })
    .filter(|when| !when.trim().is_empty())
}

/// Where the item, field or statement that `code` starts with ends, after its
/// attributes: past its `;`, its `,` or its `}`, or before the bracket that
/// closes what it's in.
fn item_end(code: &str) -> usize {
    let (mut open, mut angles, mut before) = (Vec::new(), 0u32, ' ');
    for (at, c) in code.char_indices() {
        let past = at + c.len_utf8();
        match c {
            '(' | '[' | '{' => open.push(c),
            ')' | ']' | '}' => match open.pop() {
                None => return at,
                // With the `;` after the braces of a `use` or a value.
                Some('{') if open.is_empty() => {
                    return past + usize::from(code[past..].starts_with(';'));
                }
                Some(_) => {}
            },
            ';' if open.is_empty() => return past,
            ',' if open.is_empty() && angles == 0 => return past,
            '<' if open.is_empty() => angles += 1,
            // Not an arrow's.
            '>' if open.is_empty() && !matches!(before, '-' | '=') => {
                angles = angles.saturating_sub(1);
            }
            _ => {}
        }
        before = c;
    }
    code.len()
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
/// which is one kept elsewhere. One in a struct with no names for its fields
/// goes by the struct's.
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
    matches!(enclosing(&code[..at]), None | Some((_, '{'))).then_some((at, name))
}

/// The bracket that the end of `code` is in, and where it is.
fn enclosing(code: &str) -> Option<(usize, char)> {
    let mut open = Vec::new();
    for (at, c) in code.char_indices() {
        match c {
            '(' | '{' | '[' => open.push((at, c)),
            ')' | '}' | ']' => drop(open.pop()),
            _ => {}
        }
    }
    open.pop()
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

/// Returns `true` if the file at `path` is code of a library crate. The path
/// starts at the root of the workspace.
///
/// These are the files that [`is_read`] accepts in `crates/*/src`. PlayCast is
/// not included, because it is a program and holds its own state.
pub fn is_in_library(path: &str) -> bool {
    let mut parts = path.split('/');
    is_read(path)
        && parts.next() == Some("crates")
        && parts.next().is_some_and(|name| name != "playcast")
        && parts.next() == Some("src")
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
    scan_in(root, is_read, flags)
}

/// What `find` finds in each file under `root` that `wanted` accepts, files
/// with none left out.
fn scan_in(
    root: &Path,
    wanted: fn(&str) -> bool,
    find: fn(&str) -> Found,
) -> io::Result<BTreeMap<String, Found>> {
    Ok(files(root, wanted)?
        .into_iter()
        .map(|(path, text)| (path, find(&text)))
        .filter(|(_, found)| !found.is_empty())
        .collect())
}

#[cfg(test)]
#[path = "tests/test_flags.rs"]
mod tests;
