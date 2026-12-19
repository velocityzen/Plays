//! What PlayCast and the AirPlay crate log, as `RUST_LOG` lets it
//! through: written where env_logger writes, and the last `KEPT` lines
//! kept for the window's log.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use futures::channel::mpsc;
use gpui::SharedString;
use log::{Level, Log, Metadata, Record};

/// How many lines it keeps: those before go.
pub const KEPT: usize = 2000;

/// A line logged.
#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    /// How long after PlayCast started.
    pub at: Duration,
    pub level: Level,
    /// What logged it: its module's path.
    pub target: SharedString,
    pub text: SharedString,
}

impl Line {
    /// As it's copied: when, how bad, what logged it, and what it said.
    pub fn said(&self) -> String {
        format!(
            "{:9.3} {:<5} {}: {}",
            self.at.as_secs_f64(),
            self.level,
            self.target,
            self.text
        )
    }
}

/// The lines kept, the newest last, and what's told of each change.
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
    /// Keep `line`, letting the oldest go past `KEPT`.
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

    /// Let every line go.
    pub fn clear(&self) {
        {
            let mut kept = lock(&self.kept);
            kept.lines.clear();
            kept.changes += 1;
        }
        self.tell();
    }

    /// The lines, if they changed after `changes`, and how many times they
    /// have.
    pub fn since(&self, changes: u64) -> Option<(u64, Vec<Line>)> {
        let kept = lock(&self.kept);
        (kept.changes != changes).then(|| (kept.changes, kept.lines.iter().cloned().collect()))
    }

    /// Tell `nudge` of each change from now on.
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

/// A logger that writes as env_logger does, and keeps what it writes.
pub struct Tee {
    logger: env_logger::Logger,
    logged: Arc<Logged>,
    start: Instant,
}

impl Tee {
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

/// Log as env_logger does, as `RUST_LOG` says, or `default` where it
/// doesn't, keeping what's logged.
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
