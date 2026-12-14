//! The timers in the workspace's test files. A test waits for a state,
//! not for an amount of time: one that sleeps, times itself, waits at most
//! so long or loops until a deadline fails when the machine is busy. The
//! files that still have timers are listed in `allowed`, each with how
//! many it has, and this crate's tests fail where a file has more, so no
//! test gains a timer, or fewer, so the list goes down as timers go.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

/// The list of the files that still have timers, from the workspace.
pub const LIST: &str = "crates/test-timers/allowed";

/// How a test waits on the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Sleeps, as `thread::sleep` does.
    Sleep,
    /// Times itself, with `.elapsed()`.
    Elapsed,
    /// Waits at most so long, as `recv_timeout` and `set_read_timeout` do.
    Timeout,
    /// Compares the clock with a deadline, as `Instant::now() < deadline`.
    Deadline,
}

/// A timer in a file: its line, counted from 1, and how it waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timer {
    pub line: usize,
    pub kind: Kind,
}

/// The timers in a file's text, in order. Comments have none.
pub fn timers(text: &str) -> Vec<Timer> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let code = code(line);
        let kinds = [
            (Kind::Sleep, sleeps(code)),
            (Kind::Elapsed, code.matches(".elapsed()").count()),
            (Kind::Timeout, timeouts(code)),
            (Kind::Deadline, deadlines(code)),
        ];
        for (kind, count) in kinds {
            found.extend((0..count).map(|_| Timer {
                line: index + 1,
                kind,
            }));
        }
    }
    found
}

/// A line without its comment: from the first `//` that doesn't follow a
/// `:`, as a URL's does.
fn code(line: &str) -> &str {
    let mut from = 0;
    while let Some(at) = line[from..].find("//") {
        let at = from + at;
        if !line[..at].ends_with(':') {
            return &line[..at];
        }
        from = at + 2;
    }
    line
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where `name` is in `code` as a whole name called, not defined: not part
/// of a longer name, nor after `fn`.
fn calls<'a>(code: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    code.match_indices(name)
        .map(|(at, _)| at)
        .filter(move |&at| {
            let before = &code[..at];
            !before.ends_with(is_ident) && !before.trim_end().ends_with("fn")
        })
}

/// `sleep(…)`, as `thread::sleep` and an async runtime's sleep.
fn sleeps(code: &str) -> usize {
    calls(code, "sleep(").count()
}

/// A call to a name ending in `timeout`, given a time: `recv_timeout(…)`,
/// `set_read_timeout(…)`; not `read_timeout()`, which reads one.
fn timeouts(code: &str) -> usize {
    code.match_indices("timeout(")
        .filter(|&(at, found)| {
            let start = code[..at].trim_end_matches(is_ident).len();
            let given = !code[at + found.len()..].starts_with(')');
            given && !code[..start].trim_end().ends_with("fn")
        })
        .count()
}

/// The clock read and compared: `Instant::now() < deadline`,
/// `until >= SystemTime::now()`.
fn deadlines(code: &str) -> usize {
    let compares_after = |rest: &str| rest.trim_start().starts_with(['<', '>']);
    let compares_before = |before: &str| {
        // Without its path, as `std::time::`.
        let before = before
            .trim_end_matches(|c| is_ident(c) || c == ':')
            .trim_end();
        let before = before.strip_suffix('=').unwrap_or(before);
        before.ends_with(['<', '>']) && !before.ends_with("->") && !before.ends_with("=>")
    };
    ["Instant::now()", "SystemTime::now()"]
        .into_iter()
        .flat_map(|now| code.match_indices(now))
        .filter(|&(at, now)| {
            compares_after(&code[at + now.len()..]) || compares_before(&code[..at])
        })
        .count()
}

/// Whether a file, by its path in the workspace, is tests' code: in a
/// `tests` or `testing` folder, or a `testing.rs` or `fake.rs`.
pub fn is_test_file(path: &str) -> bool {
    let Some(file) = path.strip_suffix(".rs") else {
        return false;
    };
    let mut parts = file.split('/');
    let name = parts.next_back().unwrap_or_default();
    name == "testing" || name == "fake" || parts.any(|part| part == "tests" || part == "testing")
}

/// The timers in each test file in `src/` and `crates/` under `root`, by
/// its path from there; files with none left out.
pub fn scan(root: &Path) -> io::Result<BTreeMap<String, Vec<Timer>>> {
    let mut found = BTreeMap::new();
    for folder in ["src", "crates"] {
        scan_into(root, folder, &mut found)?;
    }
    Ok(found)
}

fn scan_into(
    root: &Path,
    folder: &str,
    found: &mut BTreeMap<String, Vec<Timer>>,
) -> io::Result<()> {
    for entry in fs::read_dir(root.join(folder))? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let path = format!("{folder}/{name}");
        if entry.file_type()?.is_dir() {
            if name != "target" && !name.starts_with('.') {
                scan_into(root, &path, found)?;
            }
        } else if is_test_file(&path) {
            let timers = timers(&fs::read_to_string(entry.path())?);
            if !timers.is_empty() {
                found.insert(path, timers);
            }
        }
    }
    Ok(())
}

/// The list's files, each with how many timers it may have: a line each,
/// `path count`; blank lines and `#` comments skipped.
pub fn allowed(list: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut allowed = BTreeMap::new();
    for (index, line) in list.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let entry = line
            .split_once(' ')
            .and_then(|(path, count)| Some((path.to_owned(), count.trim().parse().ok()?)));
        let Some((path, count)) = entry else {
            return Err(format!("{LIST}:{}: not `path count`: {line}", index + 1));
        };
        allowed.insert(path, count);
    }
    Ok(allowed)
}

/// What's wrong with the timers found, against the list: a file with
/// more timers than it lists, each timer named; one with fewer, or none,
/// whose line is to change.
pub fn problems(
    found: &BTreeMap<String, Vec<Timer>>,
    allowed: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, timers) in found {
        let listed = allowed.get(path).copied().unwrap_or(0);
        let count = timers.len();
        if count > listed {
            let named: String = timers
                .iter()
                .map(|timer| format!("\n  {path}:{}: {:?}", timer.line, timer.kind))
                .collect();
            problems.push(format!(
                "{path}: {count} timers, where {LIST} allows {listed}: a test waits for a state, not for time{named}"
            ));
        } else if count < listed {
            problems.push(format!(
                "{path}: {count} timers, where {LIST} allows {listed}: write {count}"
            ));
        }
    }
    for (path, listed) in allowed {
        if !found.contains_key(path) {
            problems.push(format!(
                "{path}: no timers, where {LIST} allows {listed}: take its line out"
            ));
        }
    }
    problems
}

#[cfg(test)]
#[path = "tests/test_timers.rs"]
mod tests;
