//! The summary of several runs.
//!
//! The runs of the same scenario on the same clip are combined to their
//! medians. The result is a set of Markdown tables.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::metrics::{Clicks, Drag, Hold, Memory, Playing};
use crate::plan::Scenario;
use crate::plan::{MEMORY_AFTER, PAUSED_SECONDS};
use crate::stats::{median, percentile};

/// The result of one run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The name of the test, which the user chooses. It normally names the
    /// player and its settings.
    pub label: String,
    /// The name of the clip.
    pub clip: String,
    /// The scenario of the run.
    pub scenario: Scenario,
    /// The number of the run among the repeats, starting at 1.
    pub repeat: usize,
    /// The numbers that the run measured.
    pub measured: Measured,
}

/// The numbers of a run, which depend on its scenario.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measured {
    /// The result of clicks on the seek bar.
    Clicks(Clicks),
    /// The result of drags along the seek bar.
    Drag(Drag),
    /// The result of a held key.
    Hold(Hold),
    /// The result of playback, with one entry for each speed.
    Play(Vec<Playing>),
    /// The memory that the player used.
    Memory(Memory),
}

/// Returns Markdown tables of `records`, with one table for each kind of
/// result.
///
/// The kinds are clicks, drags, held keys, playback and memory. Each row is
/// one label and clip, in the order of the first runs. The playback table has
/// a row for each speed.
pub fn tables(records: &[Record]) -> String {
    let mut out = String::new();
    clicks_table(records, &mut out);
    drags_table(records, &mut out);
    holds_table(records, &mut out);
    plays_table(records, &mut out);
    memory_table(records, &mut out);
    out
}

/// The table of clicks.
fn clicks_table(records: &[Record], out: &mut String) {
    let clicks = rows(records, |measured| match measured {
        Measured::Clicks(clicks) => Some(clicks),
        _ => None,
    });
    if !clicks.is_empty() {
        out.push_str(
            "| Run | Clip | Final p50 | Final p90 | First p50 | Missed | Unmatched | Frames past \
             keyframe |\n|---|---|--:|--:|--:|--:|--:|--:|\n",
        );
        for (label, clip, _, runs) in &clicks {
            let each = |of: &dyn Fn(&Clicks) -> Option<f64>| {
                median(&runs.iter().filter_map(|run| of(run)).collect::<Vec<_>>())
            };
            let _ = writeln!(
                out,
                "| {label} | {clip} | {} | {} | {} | {} | {} | {} |",
                ms(each(&|run| percentile(&run.final_ms, 50.0))),
                ms(each(&|run| percentile(&run.final_ms, 90.0))),
                ms(each(&|run| percentile(&run.first_ms, 50.0))),
                count(
                    each(&|run| Some(run.missed as f64)),
                    runs.first().map(|run| run.clicks)
                ),
                number(each(&|run| Some(run.unmatched as f64)), 0),
                number(each(&|run| percentile(&as_f64(&run.depth), 50.0)), 0),
            );
        }
        out.push('\n');
    }
}

/// The table of drags.
fn drags_table(records: &[Record], out: &mut String) {
    let drags = rows(records, |measured| match measured {
        Measured::Drag(drag) => Some(drag),
        _ => None,
    });
    if !drags.is_empty() {
        out.push_str(
            "| Run | Clip | Positions/s | Longest freeze | Settle p50 | Settle max |\n\
             |---|---|--:|--:|--:|--:|\n",
        );
        for (label, clip, _, runs) in &drags {
            let each = |of: &dyn Fn(&Drag) -> Option<f64>| {
                median(&runs.iter().filter_map(|run| of(run)).collect::<Vec<_>>())
            };
            let _ = writeln!(
                out,
                "| {label} | {clip} | {} | {} | {} | {} |",
                number(each(&|run| Some(run.positions_per_second)), 1),
                ms(each(&|run| Some(run.longest_freeze_ms))),
                ms(each(&|run| percentile(&run.settle_ms, 50.0))),
                ms(each(&|run| percentile(&run.settle_ms, 100.0))),
            );
        }
        out.push('\n');
    }
}

/// The table of keys held.
fn holds_table(records: &[Record], out: &mut String) {
    let holds = rows(records, |measured| match measured {
        Measured::Hold(hold) => Some(hold),
        _ => None,
    });
    if !holds.is_empty() {
        out.push_str(
            "| Run | Clip | Key | Updates/s | First response | Longest freeze | Settle | Advanced |\n\
             |---|---|---|--:|--:|--:|--:|--:|\n",
        );
        for (label, clip, scenario, runs) in &holds {
            let each = |of: &dyn Fn(&Hold) -> Option<f64>| {
                median(&runs.iter().filter_map(|run| of(run)).collect::<Vec<_>>())
            };
            let key = match scenario {
                Scenario::HoldStep => "step",
                Scenario::HoldBack => "back",
                _ => "seek",
            };
            let _ = writeln!(
                out,
                "| {label} | {clip} | {key} | {} | {} | {} | {} | {} |",
                number(each(&|run| Some(run.updates_per_second)), 1),
                ms(each(&|run| run.first_response_ms)),
                ms(each(&|run| Some(run.longest_freeze_ms))),
                ms(each(&|run| Some(run.settle_ms))),
                seconds(each(&|run| run.advanced_seconds)),
            );
        }
        out.push('\n');
    }
}

/// The table of playing, a row a speed.
fn plays_table(records: &[Record], out: &mut String) {
    let plays = rows(records, |measured| match measured {
        Measured::Play(playing) => Some(playing),
        _ => None,
    });
    if !plays.is_empty() {
        out.push_str(
            "| Run | Clip | Speed | Moved at | Shown/s | Due/s | Skipped | Jank/s | CPU | On P \
             cores | CPU power |\n|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|\n",
        );
        for (label, clip, scenario, runs) in &plays {
            let hovered = if *scenario == Scenario::Hover {
                ", hovering"
            } else {
                ""
            };
            let mut speeds: Vec<f64> = Vec::new();
            for played in runs.iter().flat_map(|run| run.iter()) {
                if !speeds.contains(&played.speed) {
                    speeds.push(played.speed);
                }
            }
            for speed in speeds {
                let each = |of: &dyn Fn(&Playing) -> f64| {
                    let values: Vec<f64> = runs
                        .iter()
                        .flat_map(|run| run.iter())
                        .filter(|played| played.speed == speed)
                        .map(of)
                        .collect();
                    median(&values)
                };
                let _ = writeln!(
                    out,
                    "| {label} | {clip} | {speed}×{hovered} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    times(each(&|played| played.moved_speed)),
                    number(each(&|played| played.shown_per_second), 1),
                    number(each(&|played| played.due_per_second), 0),
                    number(each(&|played| played.skipped as f64), 0),
                    number(each(&|played| played.jank_per_second), 1),
                    percent(each(&|played| played.cpu_percent)),
                    percent(each(&|played| played.performance_percent)),
                    watts(each(&|played| played.cpu_watts)),
                );
            }
        }
        out.push('\n');
    }
}

/// The table of memory.
fn memory_table(records: &[Record], out: &mut String) {
    let memories = rows(records, |measured| match measured {
        Measured::Memory(memory) => Some(memory),
        _ => None,
    });
    if !memories.is_empty() {
        let after = |what: &str| {
            MEMORY_AFTER
                .iter()
                .map(|seconds| format!(" {what} {seconds} s |"))
                .collect::<String>()
        };
        let _ = writeln!(
            out,
            "| Run | Clip |{}{}{} Paused {PAUSED_SECONDS} s | Paused CPU | Paused wakeups/s |",
            after("Opened"),
            after("Played"),
            after("Dragged"),
        );
        out.push_str("|---|---|");
        out.push_str(&"--:|".repeat(3 * MEMORY_AFTER.len() + 3));
        out.push('\n');
        for (label, clip, _, runs) in &memories {
            let each = |of: &dyn Fn(&Memory) -> Option<f64>| {
                median(&runs.iter().filter_map(|run| of(run)).collect::<Vec<_>>())
            };
            let _ = write!(out, "| {label} | {clip} |");
            for read in [
                (|memory: &Memory| &memory.opened_mib) as fn(&Memory) -> &Vec<f64>,
                |memory| &memory.played_mib,
                |memory| &memory.dragged_mib,
            ] {
                for index in 0..MEMORY_AFTER.len() {
                    let _ = write!(
                        out,
                        " {} |",
                        mib(each(&|memory| read(memory).get(index).copied()))
                    );
                }
            }
            let _ = writeln!(
                out,
                " {} | {} | {} |",
                mib(each(&|memory| memory.paused_mib)),
                percent(each(&|memory| memory.paused_cpu_percent)),
                number(each(&|memory| memory.paused_wakeups_per_second), 0),
            );
        }
        out.push('\n');
    }
}

/// `records` measured as `pick` takes, grouped by label, clip and
/// scenario, in the order each group was first run.
fn rows<'a, T>(
    records: &'a [Record],
    pick: impl Fn(&'a Measured) -> Option<&'a T>,
) -> Vec<(&'a str, &'a str, Scenario, Vec<&'a T>)> {
    let mut rows: Vec<(&str, &str, Scenario, Vec<&T>)> = Vec::new();
    for record in records {
        let Some(measured) = pick(&record.measured) else {
            continue;
        };
        let key = (record.label.as_str(), record.clip.as_str(), record.scenario);
        match rows
            .iter_mut()
            .find(|(label, clip, scenario, _)| (*label, *clip, *scenario) == key)
        {
            Some(row) => row.3.push(measured),
            None => rows.push((key.0, key.1, key.2, vec![measured])),
        }
    }
    rows
}

fn as_f64(values: &[usize]) -> Vec<f64> {
    values.iter().map(|&value| value as f64).collect()
}

fn ms(value: Option<f64>) -> String {
    value.map_or_else(|| "–".to_owned(), |value| format!("{value:.0} ms"))
}

fn seconds(value: Option<f64>) -> String {
    value.map_or_else(|| "–".to_owned(), |value| format!("{value:.1} s"))
}

fn times(value: Option<f64>) -> String {
    value.map_or_else(|| "–".to_owned(), |value| format!("{value:.1}×"))
}

fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "–".to_owned(), |value| format!("{value:.0} %"))
}

fn watts(value: Option<f64>) -> String {
    value.map_or_else(|| "–".to_owned(), |value| format!("{value:.2} W"))
}

fn mib(value: Option<f64>) -> String {
    value.map_or_else(|| "–".to_owned(), |value| format!("{value:.0} MiB"))
}

fn number(value: Option<f64>, decimals: usize) -> String {
    value.map_or_else(|| "–".to_owned(), |value| format!("{value:.decimals$}"))
}

fn count(value: Option<f64>, of: Option<usize>) -> String {
    match (value, of) {
        (Some(value), Some(of)) => format!("{value:.0} of {of}"),
        (Some(value), None) => format!("{value:.0}"),
        _ => "–".to_owned(),
    }
}

#[cfg(test)]
#[path = "tests/report.rs"]
mod tests;
