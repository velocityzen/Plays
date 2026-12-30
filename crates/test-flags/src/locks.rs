//! Counts the locks in the library crates.
//!
//! A library crate does not own state. It gives methods, and the user of the
//! crate holds the state. A lock in a crate is usually a sign that the crate
//! keeps state itself. Only the threads that a crate starts need one.
//!
//! The file `locks` of this crate lists the files that still have locks, with
//! the number for each file. The tests of this crate fail if a file has more
//! locks than the list allows. They also fail if it has fewer, so that the
//! list gets shorter together with the code.
//!
//! The search counts each field, static, type alias and variable that holds a
//! `Mutex`, a `RwLock`, a `Condvar` or a `Watched`. A reference to a lock does
//! not count, because the lock is somewhere else. A variable with a new lock
//! does not count if something else in the file has its name, such as the
//! field that the lock is for. Code that only tests use does not count.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use test_timers::List;

use crate::{
    Found, enclosing, is_ident, is_in_library, is_made, last_name, line, places, scan_in, shipped,
};

/// The list of files in library crates that still have locks.
pub const LIST: List = List {
    path: "crates/test-flags/locks",
    what: "locks",
    why: "a crate gives methods, and its caller holds the state",
};

/// The types that count as a lock.
pub(crate) const TYPES: [&str; 4] = ["Mutex", "RwLock", "Condvar", "Watched"];

/// What holds a lock, by name.
struct Holder<'a> {
    at: usize,
    name: &'a str,
    /// Whether the lock is made there, for what may be kept elsewhere.
    is_new: bool,
}

/// Returns the locks in the source code `text`, each with its line and the
/// name of what holds it.
///
/// The first line has the number 1.
pub fn locks(text: &str) -> Found {
    let code = shipped(text);
    let (new, kept): (Vec<_>, Vec<_>) = TYPES
        .iter()
        .flat_map(|lock| places(&code, lock))
        .filter_map(|at| holder(&code, at))
        .partition(|holder| holder.is_new);
    let names: BTreeSet<&str> = kept.iter().map(|holder| holder.name).collect();
    let new = new.iter().filter(|holder| !names.contains(holder.name));
    // By its place, one that holds two locks, as a tuple does, counts once.
    let found: BTreeSet<(usize, &str)> = (kept.iter().chain(new))
        .map(|holder| (holder.at, holder.name))
        .collect();
    (found.into_iter())
        .map(|(at, name)| (line(&code, at), name.to_owned()))
        .collect()
}

/// What holds the lock whose type is named at `at`: a field, a static, a
/// variable, a type alias, or the struct or the variant whose fields have no
/// names. None for a reference, a parameter, what a function returns, and a
/// lock made for a field, which counts where the field is.
fn holder(code: &str, at: usize) -> Option<Holder<'_>> {
    let mut is_new = is_made(code, at);
    let mut closed = 0;
    for (from, c) in code[..at].char_indices().rev() {
        let before = &code[..from];
        match c {
            '>' if before.ends_with(['-', '=']) => return None,
            '>' | ')' | ']' => closed += 1,
            '<' | '(' | '[' if closed > 0 => closed -= 1,
            _ if closed > 0 => {}
            '&' | ';' | '{' | '}' => return None,
            // `Arc::<Mutex<State>>::default()` makes one.
            '<' if before.ends_with("::") => is_new = true,
            '(' if !is_new => {
                if let Some((at, name)) = unnamed(before) {
                    return Some(Holder { at, name, is_new });
                }
            }
            '=' => {
                let (at, name) = last_name(without_generics(before))?;
                let is_kept = matches!(word_before(code, at), "let" | "mut" | "type");
                return is_kept.then_some(Holder { at, name, is_new });
            }
            ':' if before.ends_with(':') || code[from + 1..].starts_with(':') => {}
            ':' => {
                let (at, name) = last_name(before)?;
                let is_kept = !is_new && matches!(enclosing(&code[..at]), None | Some((_, '{')));
                return is_kept.then_some(Holder { at, name, is_new });
            }
            _ => {}
        }
    }
    None
}

/// `code` without the generics at its end, as `<T>`.
fn without_generics(code: &str) -> &str {
    let code = code.trim_end();
    let Some(open) = code.ends_with('>').then(|| code.rfind('<')).flatten() else {
        return code;
    };
    &code[..open]
}

/// The word before the name at `at`.
fn word_before(code: &str, at: usize) -> &str {
    last_name(&code[..at]).map_or("", |(_, word)| word)
}

/// The struct or the variant of an enum that `code` ends with the name of,
/// before the fields with no names that open there.
fn unnamed(code: &str) -> Option<(usize, &str)> {
    let (at, name) = last_name(without_generics(code))?;
    let is_variant = || {
        let (open, bracket) = enclosing(&code[..at])?;
        let from = code[..open].rfind([';', '{', '}']).map_or(0, |end| end + 1);
        let of = &code[from..open];
        Some(bracket == '{' && of.split(|c| !is_ident(c)).any(|word| word == "enum"))
    };
    (word_before(code, at) == "struct" || is_variant() == Some(true)).then_some((at, name))
}

/// Returns the locks in all files of the library crates of the workspace at
/// `root`, by path.
///
/// The paths start at `root`. Files without locks are not included.
///
/// # Errors
///
/// Returns an error if a folder or a file cannot be read, or if a file is not
/// UTF-8 text.
pub fn scan(root: &Path) -> io::Result<BTreeMap<String, Found>> {
    scan_in(root, is_in_library, locks)
}

#[cfg(test)]
#[path = "tests/locks.rs"]
mod tests;
