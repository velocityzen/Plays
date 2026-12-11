//! Runs' numbers put together: each clip's and scenario's repeats reduced to
//! their medians, in Markdown tables.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::metrics::{Clicks, Drag, Hold};
use crate::plan::Scenario;
use crate::stats::{median, percentile};

/// What one run measured.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// What was run, as the person running it names it: the player and
    /// how it was set.
    pub label: String,
    pub clip: String,
    pub scenario: Scenario,
    pub repeat: usize,
    pub measured: Measured,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measured {
    Clicks(Clicks),
    Drag(Drag),
    Hold(Hold),
}

/// The tables of `records`: one for clicks, one for drags, one for keys
/// held, each a row a label and clip, in the order they were first run.
pub fn tables(records: &[Record]) -> String {
    let mut out = String::new();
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
            let key = if *scenario == Scenario::HoldStep {
                "step"
            } else {
                "seek"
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
    out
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
