//! The log of PlayCast.
//!
//! The environment variable `RUST_LOG` selects what is logged. The messages go
//! to the output of `env_logger`. The last [`KEPT`] lines are also kept in
//! memory for the log in the window.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use futures::channel::mpsc;
use gpui::SharedString;
use log::{Level, Log, Metadata, Record};

/// The number of lines that the log keeps. Older lines are removed.
pub const KEPT: usize = 2000;

/// A line of the log.
#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    /// The time since the start of PlayCast.
    pub at: Duration,
    /// The severity of the message.
    pub level: Level,
    /// The source of the message, which is normally a module path.
    pub target: SharedString,
    /// The message.
    pub text: SharedString,
}

impl Line {
    /// Returns the line as text for the clipboard, with its time, level,
    /// source and message.
    pub fn to_text(&self) -> String {
        format!(
            "{:9.3} {:<5} {}: {}",
            self.at.as_secs_f64(),
            self.level,
            self.target,
            self.text
        )
    }
}

/// The lines that the log keeps, with the newest last.
#[derive(Default)]
pub struct Logged {
    kept: Mutex<Kept>,
    told: Mutex<Option<mpsc::UnboundedSender<()>>>,
}

#[derive(Default)]
struct Kept {
    lines: VecDeque<Line>,
    /// How many times they've changed.
    changes: u64,
}

impl Logged {
    /// Adds `line`. If there are already [`KEPT`] lines, the oldest line is
    /// removed.
    pub fn push(&self, line: Line) {
        {
            let mut kept = lock(&self.kept);
            if kept.lines.len() == KEPT {
                kept.lines.pop_front();
            }
            kept.lines.push_back(line);
            kept.changes += 1;
        }
        self.tell();
    }

    /// Removes all lines.
    pub fn clear(&self) {
        {
            let mut kept = lock(&self.kept);
            kept.lines.clear();
            kept.changes += 1;
        }
        self.tell();
    }

    /// Returns the number of changes so far and all lines, if the log changed
    /// after `changes`.
    ///
    /// Pass the number that the last call returned, or 0 at first. Returns
    /// `None` if nothing changed.
    pub fn since(&self, changes: u64) -> Option<(u64, Vec<Line>)> {
        let kept = lock(&self.kept);
        (kept.changes != changes).then(|| (kept.changes, kept.lines.iter().cloned().collect()))
    }

    /// Sends a message to `nudge` after each change from now on. This replaces
    /// the channel of an earlier call.
    pub fn watch(&self, nudge: mpsc::UnboundedSender<()>) {
        *lock(&self.told) = Some(nudge);
    }

    fn tell(&self) {
        if let Some(nudge) = lock(&self.told).as_ref() {
            let _ = nudge.unbounded_send(());
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A logger that writes through `env_logger` and also keeps the lines in a
/// [`Logged`].
pub struct Tee {
    logger: env_logger::Logger,
    logged: Arc<Logged>,
    start: Instant,
}

impl Tee {
    /// Creates a logger that writes through `logger` and adds the lines to
    /// `logged`.
    ///
    /// The times of the lines count from `start`.
    pub fn new(logger: env_logger::Logger, logged: Arc<Logged>, start: Instant) -> Self {
        Self {
            logger,
            logged,
            start,
        }
    }
}

impl Log for Tee {
    fn enabled(&self, metadata: &Metadata) -> bool {
        self.logger.enabled(metadata)
    }

    fn log(&self, record: &Record) {
        if !self.logger.matches(record) {
            return;
        }
        self.logger.log(record);
        self.logged.push(Line {
            at: self.start.elapsed(),
            level: record.level(),
            target: record.target().to_owned().into(),
            text: record.args().to_string().into(),
        });
    }

    fn flush(&self) {
        self.logger.flush();
    }
}

/// Installs the logger of the program, and returns the log that keeps the
/// lines.
///
/// The filter comes from `RUST_LOG`, or from `default` if the variable is not
/// set. If the program already has a logger, that logger stays, and the
/// returned log stays empty.
pub fn init(default: &str) -> Arc<Logged> {
    let logger =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(default))
            .build();
    let logged = Arc::new(Logged::default());
    let max = logger.filter();
    let tee = Tee::new(logger, Arc::clone(&logged), Instant::now());
    if log::set_boxed_logger(Box::new(tee)).is_ok() {
        log::set_max_level(max);
    }
    logged
}

#[cfg(test)]
#[path = "tests/logged.rs"]
mod tests;
