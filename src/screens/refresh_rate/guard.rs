//! Changes the screens back when Plays ends, however that happens.
//!
//! X11 and Wayland keep the refresh rate that an app set after the app ends.
//! While a screen has a rate that Plays set, a second process of Plays
//! therefore waits. It reads what to change back from a pipe, one line of JSON
//! for each change. When the pipe closes, Plays ended, and the process changes
//! back what the last line says.

use std::env;
use std::ffi::OsStr;
use std::io::{self, BufRead, Write as _};
use std::os::unix::process::CommandExt as _;
use std::process::{Child, ChildStdin, Command, Stdio};

use super::linux::Screens;
use super::matching::{AllChanged, change_all_back};

/// The variable that makes a process of Plays this one.
const ASKED: &str = "PLAYS_CHANGES_SCREENS_BACK";

/// Waits for Plays to end and changes the screens back, if this process was
/// started for that. Returns `false` at once if it was not.
pub fn ran() -> bool {
    if env::var_os(ASKED).as_deref() != Some(OsStr::new("1")) {
        return false;
    }
    let changed = last_of(io::stdin().lock());
    if !changed.is_empty() {
        change_all_back(&changed, &mut Screens::here());
    }
    true
}

/// What the last whole line says, once there are no more. A line that was cut
/// off as Plays ended says nothing.
fn last_of(lines: impl BufRead) -> AllChanged {
    (lines.lines().map_while(Result::ok))
        .filter_map(|line| serde_json::from_str(&line).ok())
        .last()
        .unwrap_or_default()
}

/// The process, while there is something to change back.
pub struct Guard {
    started: Option<Started>,
    /// What starts it.
    plays: Command,
}

impl Default for Guard {
    /// The program of this process, also after an update replaced its file.
    fn default() -> Self {
        let mut plays = Command::new("/proc/self/exe");
        plays.arg0("plays");
        Self {
            started: None,
            plays,
        }
    }
}

struct Started {
    child: Child,
    pipe: ChildStdin,
}

impl Guard {
    /// Has the process know what to change back. It starts when there is
    /// something, and ends when there is nothing more.
    pub fn keep(&mut self, changed: &AllChanged) {
        if changed.is_empty() {
            self.end();
            return;
        }
        // One that ended early is started again.
        if self.tell(changed).is_ok() {
            return;
        }
        self.end();
        match start(&mut self.plays) {
            Ok(started) => {
                self.started = Some(started);
                if let Err(err) = self.tell(changed) {
                    log::warn!("nothing changes the screens back if Plays crashes: {err}");
                }
            }
            Err(err) => log::warn!("nothing changes the screens back if Plays crashes: {err}"),
        }
    }

    /// Ends the process, which changes nothing back: it was told so first, or
    /// it is ended by force.
    fn end(&mut self) {
        let told = self.tell(&AllChanged::new()).is_ok();
        if let Some(Started { mut child, pipe }) = self.started.take() {
            drop(pipe);
            if !told {
                child.kill().ok();
            }
            child.wait().ok();
        }
    }

    /// Sends a line, if the process runs.
    ///
    /// The pipe alone does not tell that the process ended. Another process
    /// that starts at that moment has a copy of its end, and the pipe then
    /// takes the line for nobody.
    fn tell(&mut self, changed: &AllChanged) -> io::Result<()> {
        let started = self.started.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        if started.child.try_wait()?.is_some() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let mut line = serde_json::to_string(changed)?;
        line.push('\n');
        started.pipe.write_all(line.as_bytes())
    }
}

/// Starts `plays` as the process that waits. In a group of its own, it stays
/// when ⌃C in a terminal ends Plays.
fn start(plays: &mut Command) -> io::Result<Started> {
    let mut child = plays
        .env(ASKED, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .process_group(0)
        .spawn()?;
    let pipe = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    Ok(Started { child, pipe })
}

#[cfg(test)]
#[path = "tests/guard.rs"]
mod tests;
