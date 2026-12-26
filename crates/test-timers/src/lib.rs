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

/// The list of the files that still have timers.
pub const LIST: List = List {
    path: "crates/test-timers/allowed",
    what: "timers",
    why: "a test waits for a state, not for time",
};

/// A list of the files that still have some of what's to go, each with how
/// many: none gains one, and the list goes down as they go.
#[derive(Clone, Copy, Debug)]
pub struct List {
    /// Where it is, from the workspace.
    pub path: &'static str,
    /// What the files have.
    pub what: &'static str,
    /// Why no file is to gain one.
    pub why: &'static str,
}

/// How a test waits on the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Sleeps, as `thread::sleep` and `sleep_until` do.
    Sleep,
    /// Times itself, with `.elapsed()`, or the clock read less a time
    /// before, as `Instant::now().duration_since(start)` or
    /// `Instant::now() - start`.
    Elapsed,
    /// Waits at most so long, or till a time, as `recv_timeout`,
    /// `set_read_timeout`, `wait_timeout_while` and `recv_deadline` do.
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

/// The timers in a file's text, in order. Comments and the text of
/// strings have none: a test script's `plays.sleep(1)` in a string isn't
/// this test's.
pub fn timers(text: &str) -> Vec<Timer> {
    let mut found = Vec::new();
    for (index, code) in blanked(text).lines().enumerate() {
        let kinds = [
            (Kind::Sleep, sleeps(code)),
            (
                Kind::Elapsed,
                code.matches(".elapsed()").count() + since(code),
            ),
            (Kind::Timeout, timeouts(code) + waits_till(code)),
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

/// `text` with its comments, strings and characters made spaces, so that
/// only code is left, on the lines it was on.
pub fn blanked(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut code = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let after = chars.get(at + 1).copied();
        let follows_name = at > 0 && is_ident(chars[at - 1]);
        let end = match chars[at] {
            '/' if after == Some('/') => Some(line_end(&chars, at)),
            '/' if after == Some('*') => Some(comment_end(&chars, at)),
            '"' => Some(string_end(&chars, at + 1, None)),
            '\'' => character_end(&chars, at),
            'b' | 'c' | 'r' if !follows_name => {
                raw_string(&chars, at).map(|(from, hashes)| string_end(&chars, from, Some(hashes)))
            }
            _ => None,
        };
        let Some(end) = end else {
            code.push(chars[at]);
            at += 1;
            continue;
        };
        let end = end.min(chars.len());
        let blank = |&c: &char| if c == '\n' { c } else { ' ' };
        code.extend(chars[at..end].iter().map(blank));
        at = end;
    }
    code
}

/// Where the `//` comment at `at` ends: at its line's end.
fn line_end(chars: &[char], at: usize) -> usize {
    (at..chars.len())
        .find(|&end| chars[end] == '\n')
        .unwrap_or(chars.len())
}

/// Past the end of the `/* */` comment at `at`, and those in it.
fn comment_end(chars: &[char], at: usize) -> usize {
    let (mut depth, mut end) = (0, at);
    while end + 1 < chars.len() {
        match (chars[end], chars[end + 1]) {
            ('/', '*') => depth += 1,
            ('*', '/') => depth -= 1,
            _ => {
                end += 1;
                continue;
            }
        }
        end += 2;
        if depth == 0 {
            return end;
        }
    }
    chars.len()
}

/// Where the text of a raw string opening at `at` starts, as `r#"`,
/// `br"` or `cr"`, and how many `#` close it; none where there's none.
fn raw_string(chars: &[char], at: usize) -> Option<(usize, usize)> {
    let mut from = at + usize::from(chars[at] != 'r');
    if chars.get(from) != Some(&'r') {
        return None;
    }
    from += 1;
    let hashes = chars[from..].iter().take_while(|&&c| c == '#').count();
    from += hashes;
    (chars.get(from) == Some(&'"')).then_some((from + 1, hashes))
}

/// Past the `"` that ends a string whose text starts at `from`: a raw
/// one's, with as many `#` as it opened with, `raw`, after it; another's
/// not escaped with `\\`.
fn string_end(chars: &[char], from: usize, raw: Option<usize>) -> usize {
    let mut end = from;
    while end < chars.len() {
        match (chars[end], raw) {
            ('\\', None) => end += 2,
            ('"', None) => return end + 1,
            ('"', Some(hashes)) if chars[end + 1..].starts_with(&vec!['#'; hashes]) => {
                return end + 1 + hashes;
            }
            _ => end += 1,
        }
    }
    chars.len()
}

/// Past the character at `at`, as `'"'` or `'\\''`; none for a lifetime,
/// as `'a`.
fn character_end(chars: &[char], at: usize) -> Option<usize> {
    if chars.get(at + 1) == Some(&'\\') {
        let close = (at + 3..chars.len()).find(|&end| chars[end] == '\'')?;
        return Some(close + 1);
    }
    (chars.get(at + 2) == Some(&'\'')).then_some(at + 3)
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

/// `sleep(…)`, as `thread::sleep` and an async runtime's sleep, and
/// `sleep_until(…)`.
fn sleeps(code: &str) -> usize {
    calls(code, "sleep(").count() + calls(code, "sleep_until(").count()
}

/// A wait till its condition holds or its time is up, as a condition
/// variable's `wait_timeout_while(…)`, and one till a time, as a channel's
/// `recv_deadline(…)`.
fn waits_till(code: &str) -> usize {
    ["wait_timeout_while(", "recv_deadline("]
        .into_iter()
        .map(|name| calls(code, name).count())
        .sum()
}

/// The clock read less a time before: `Instant::now().duration_since(…)`,
/// with `checked_` or `saturating_` too, and `Instant::now() - start`;
/// not the clock less a length of time, as `Instant::now() - WAIT` or
/// `- Duration::from_secs(1)`, which is a time, not one measured.
fn since(code: &str) -> usize {
    ["Instant::now()", "SystemTime::now()"]
        .into_iter()
        .flat_map(|now| code.match_indices(now))
        .filter(|&(at, now)| {
            let rest = &code[at + now.len()..];
            let measured = [
                "duration_since(",
                "checked_duration_since(",
                "saturating_duration_since(",
            ]
            .iter()
            .any(|name| {
                rest.strip_prefix('.')
                    .is_some_and(|rest| rest.starts_with(name))
            });
            // Less a name with no type in its path, as `start`, not
            // `WAIT` or `std::time::Duration::from_secs(1)`.
            let less = rest.trim_start().strip_prefix('-').map(str::trim_start);
            let less_a_time = less.is_some_and(|less| {
                let end = less
                    .find(|c: char| !(is_ident(c) || c == ':'))
                    .unwrap_or(less.len());
                let path = &less[..end];
                !path.is_empty()
                    && !path
                        .split("::")
                        .any(|part| part.starts_with(char::is_uppercase))
            });
            measured || less_a_time
        })
        .count()
}

/// A call to a name ending in `timeout`, given a time: `recv_timeout(…)`,
/// `set_read_timeout(…)`; not `read_timeout()`, which reads one, nor one
/// given `Duration::ZERO`, which waits for no time.
fn timeouts(code: &str) -> usize {
    code.match_indices("timeout(")
        .filter(|&(at, found)| {
            let start = code[..at].trim_end_matches(is_ident).len();
            let rest = &code[at + found.len()..];
            let given = !rest.starts_with(')');
            let zero = arguments(rest).any(|argument| {
                argument == "Duration::ZERO" || argument.ends_with("::Duration::ZERO")
            });
            given && !zero && !code[..start].trim_end().ends_with("fn")
        })
        .count()
}

/// The arguments of a call whose `(` is just before `rest`, each trimmed:
/// those up to its `)`, or to the line's end where it goes on past it.
fn arguments(rest: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0usize;
    let end = rest
        .char_indices()
        .find(|&(_, c)| match c {
            '(' | '[' | '{' => {
                depth += 1;
                false
            }
            ')' | ']' | '}' if depth == 0 => true,
            ')' | ']' | '}' => {
                depth -= 1;
                false
            }
            _ => false,
        })
        .map_or(rest.len(), |(at, _)| at);
    let mut depth = 0usize;
    rest[..end]
        .split(move |c| {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            c == ',' && depth == 0
        })
        .map(str::trim)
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
    Ok(files(root, is_test_file)?
        .into_iter()
        .map(|(path, text)| (path, timers(&text)))
        .filter(|(_, timers)| !timers.is_empty())
        .collect())
}

/// The text of each file in `src/` and `crates/` under `root` that's
/// `wanted`, by its path from there.
pub fn files(root: &Path, wanted: fn(&str) -> bool) -> io::Result<BTreeMap<String, String>> {
    let mut found = BTreeMap::new();
    for folder in ["src", "crates"] {
        files_into(root, folder, wanted, &mut found)?;
    }
    Ok(found)
}

fn files_into(
    root: &Path,
    folder: &str,
    wanted: fn(&str) -> bool,
    found: &mut BTreeMap<String, String>,
) -> io::Result<()> {
    for entry in fs::read_dir(root.join(folder))? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let path = format!("{folder}/{name}");
        if entry.file_type()?.is_dir() {
            if name != "target" && !name.starts_with('.') {
                files_into(root, &path, wanted, found)?;
            }
        } else if wanted(&path) {
            let text = fs::read_to_string(entry.path())?;
            found.insert(path, text);
        }
    }
    Ok(())
}

/// What's wrong with the timers found, against those `allowed`.
pub fn problems(
    found: &BTreeMap<String, Vec<Timer>>,
    allowed: &BTreeMap<String, usize>,
) -> Vec<String> {
    let found = (found.iter())
        .map(|(path, timers)| {
            let named = timers
                .iter()
                .map(|timer| (timer.line, format!("{:?}", timer.kind)));
            (path.clone(), named.collect())
        })
        .collect();
    LIST.problems(&found, allowed)
}

impl List {
    /// The files of the list whose text is `list`, each with how many it
    /// may have: a line each, `path count`; blank lines and `#` comments
    /// skipped.
    pub fn allowed(&self, list: &str) -> Result<BTreeMap<String, usize>, String> {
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
                let at = self.path;
                return Err(format!("{at}:{}: not `path count`: {line}", index + 1));
            };
            allowed.insert(path, count);
        }
        Ok(allowed)
    }

    /// What's wrong with what's `found` in each file, each by its line and
    /// its name, against how many are `allowed`: a file with more than it
    /// lists, each named; one with fewer, or none, whose line is to change.
    pub fn problems(
        &self,
        found: &BTreeMap<String, Vec<(usize, String)>>,
        allowed: &BTreeMap<String, usize>,
    ) -> Vec<String> {
        let Self {
            path: list,
            what,
            why,
        } = self;
        let mut problems = Vec::new();
        for (path, each) in found {
            let listed = allowed.get(path).copied().unwrap_or(0);
            let count = each.len();
            let wrong = format!("{path}: {count} {what}, where {list} allows {listed}");
            if count > listed {
                let named: String = (each.iter())
                    .map(|(line, name)| format!("\n  {path}:{line}: {name}"))
                    .collect();
                problems.push(format!("{wrong}: {why}{named}"));
            } else if count < listed {
                problems.push(format!("{wrong}: write {count}"));
            }
        }
        for (path, listed) in allowed {
            if !found.contains_key(path) {
                problems.push(format!(
                    "{path}: no {what}, where {list} allows {listed}: take its line out"
                ));
            }
        }
        problems
    }
}

#[cfg(test)]
#[path = "tests/test_timers.rs"]
mod tests;
