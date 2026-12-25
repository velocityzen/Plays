//! What a run measured, from what the window showed when, what was done
//! to it when, and what the player used of the machine: each picture
//! change timed from the input that caused it, playing's pictures counted
//! against those due, and what it used read off as it went.

use serde::{Deserialize, Serialize};

/// How long before the next click a click's changes stop being counted,
/// in seconds: by then the pointer has moved to the next click's place,
/// and a change may be its doing.
const BEFORE_NEXT_CLICK: f64 = 0.15;
/// How many frames a picture must be from the last counted to count as a
/// new position during a drag: neighbouring frames match each other too
/// closely to tell apart.
const MOVED: usize = 3;
/// Bytes in a MiB.
const MIB: f64 = 1024.0 * 1024.0;

/// What the window showed at a moment: the frame of the clip it was,
/// where its picture matched one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub time: f64,
    pub frame: Option<usize>,
}

/// What was done to the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// The mouse pressed on the seek bar and let go at once.
    Click,
    /// The mouse pressed on the seek bar, starting to move along it.
    Press,
    /// Still pressed, the mouse stops moving.
    Rest,
    /// Still pressed, it moves again.
    Move,
    /// The mouse let go of.
    Release,
    /// A key pressed.
    KeyDown,
    /// The key held, repeating.
    KeyRepeat,
    /// The key let go of.
    KeyUp,
    /// A key tapped: to play, to pause or to change the speed.
    Key,
    /// The run's end, the picture given time to settle.
    End,
}

/// A step and when it was posted.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Posted {
    pub time: f64,
    pub step: Step,
}

/// Clicks on the seek bar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clicks {
    pub clicks: usize,
    /// Clicks the picture didn't change after.
    pub missed: usize,
    /// Clicks the picture changed after only to pictures that match no
    /// frame: how long they took can't be told.
    pub unmatched: usize,
    /// For each click it changed after, milliseconds to the first new
    /// picture, and to the last before the next click: the one it settled on.
    pub first_ms: Vec<f64>,
    pub final_ms: Vec<f64>,
    /// For each, how many frames past a keyframe the picture it settled on
    /// was: how far the player had to decode to show it.
    pub depth: Vec<usize>,
}

/// Drags along the seek bar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drag {
    /// New positions shown a second while the mouse moved.
    pub positions_per_second: f64,
    /// The longest the picture stood still while the mouse moved, in
    /// milliseconds.
    pub longest_freeze_ms: f64,
    /// For each release, milliseconds to the last picture change before the
    /// next press.
    pub settle_ms: Vec<f64>,
}

/// A key held.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hold {
    /// Picture changes a second while it was held.
    pub updates_per_second: f64,
    /// Milliseconds from pressing it to the first change.
    pub first_response_ms: Option<f64>,
    /// The longest the picture stood still from its first repeat to its
    /// release, in milliseconds.
    pub longest_freeze_ms: f64,
    /// Milliseconds from its release to the last change.
    pub settle_ms: f64,
    /// How far into the clip the picture went, in seconds.
    pub advanced_seconds: Option<f64>,
}

/// What a player and the decoders started for it had used of the machine
/// by a moment, all added up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// When it was read, on the host clock.
    pub time: f64,
    /// CPU time, in seconds.
    pub cpu_seconds: f64,
    /// The part of it on the CPU's performance cores, the rest being on
    /// its efficiency cores, slower and drawing less.
    pub performance_seconds: f64,
    /// The CPU's energy, in joules, as the kernel reckons it: not the
    /// GPU's, nor the display's.
    pub energy_joules: f64,
    /// Their memory footprint, in bytes, as `footprint` reports it.
    pub footprint: u64,
    /// The times the CPU was woken for them, from idle or by an interrupt.
    pub wakeups: u64,
    /// How many processes there were: the player, and its decoders.
    pub processes: usize,
}

/// When what's used was read.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Read {
    /// Playing at `speed`, as it starts being measured, and as it stops.
    PlayStart {
        speed: f64,
    },
    PlayEnd,
    /// After the clip opened, playing as it opens; after play was pressed;
    /// after a drag was let go of: each read a while after, and again later.
    Opened,
    Played,
    Dragged,
    /// Paused, as it starts being measured, and as it stops.
    PauseStart,
    PauseEnd,
}

/// What was used, read when.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub read: Read,
    pub usage: Usage,
}

/// Playing at a speed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playing {
    pub speed: f64,
    /// How long it was measured, in seconds.
    pub seconds: f64,
    /// How fast the picture moved through the clip, as a speed: the speed
    /// played at, where it keeps up.
    pub moved_speed: f64,
    /// New pictures a second.
    pub shown_per_second: f64,
    /// Pictures due a second: the clip's frames at the speed, or as many
    /// as the display shows, if fewer.
    pub due_per_second: f64,
    /// Frames passed over that the display had room for: gaps in the
    /// frames shown, beyond those it must leave where the clip at the
    /// speed has more frames than it refreshes.
    pub skipped: usize,
    /// Pictures that stayed up a refresh or more longer than due, a second.
    pub jank_per_second: f64,
    /// CPU time over the time measured, in percent of one core.
    pub cpu_percent: f64,
    /// The part of that CPU time on performance cores, in percent.
    pub performance_percent: f64,
    /// The CPU's energy over it, in watts.
    pub cpu_watts: f64,
}

/// What the player and its decoders hold in memory, and use paused.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    /// Their footprint in MiB, each time it was read after the clip
    /// opened, playing; after play was pressed; after a drag was let go.
    pub opened_mib: Vec<f64>,
    pub played_mib: Vec<f64>,
    pub dragged_mib: Vec<f64>,
    /// Their footprint in MiB once paused a while.
    pub paused_mib: Option<f64>,
    /// While paused: CPU time, in percent of one core, and wakeups a
    /// second.
    pub paused_cpu_percent: Option<f64>,
    pub paused_wakeups_per_second: Option<f64>,
}

/// When the picture became another frame, and which: each picture that
/// matched a frame other than the last one matched. One that matched none
/// changes nothing.
pub fn changes(shown: &[Shown]) -> Vec<(f64, usize)> {
    let mut last = None;
    let mut changes = Vec::new();
    for &Shown { time, frame } in shown {
        let Some(frame) = frame else { continue };
        if last.is_some_and(|last| last != frame) {
            changes.push((time, frame));
        }
        last = Some(frame);
    }
    changes
}

/// How the picture followed clicks on the seek bar. `keyframes` says of
/// each frame whether it's one.
pub fn clicks(shown: &[Shown], posted: &[Posted], keyframes: &[bool]) -> Clicks {
    let presses = times_of(posted, Step::Click);
    let end = end_of(posted);
    let changes = changes(shown);
    let mut clicks = Clicks {
        clicks: presses.len(),
        ..Clicks::default()
    };
    for (index, &press) in presses.iter().enumerate() {
        let until = presses
            .get(index + 1)
            .map_or(end, |next| next - BEFORE_NEXT_CLICK);
        let after = within(&changes, press, until);
        let (Some(first), Some(last)) = (after.first(), after.last()) else {
            let unmatched = shown
                .iter()
                .any(|shown| press < shown.time && shown.time <= until && shown.frame.is_none());
            if unmatched {
                clicks.unmatched += 1;
            } else {
                clicks.missed += 1;
            }
            continue;
        };
        clicks.first_ms.push((first.0 - press) * 1000.0);
        clicks.final_ms.push((last.0 - press) * 1000.0);
        clicks.depth.push(depth(keyframes, last.1));
    }
    clicks
}

/// How the picture followed drags along the seek bar.
pub fn drag(shown: &[Shown], posted: &[Posted]) -> Drag {
    let mut moving = Vec::new();
    let mut from = None;
    for &Posted { time, step } in posted {
        match step {
            Step::Press | Step::Move => from = Some(time),
            Step::Rest | Step::Release => moving.extend(from.take().map(|from| (from, time))),
            _ => {}
        }
    }
    let first = moving.first().map_or(f64::NEG_INFINITY, |&(from, _)| from);
    let mut last = frame_at(shown, first);
    let mut positions = Vec::new();
    for (time, frame) in changes(shown) {
        if last.is_some_and(|last: usize| last.abs_diff(frame) < MOVED) {
            continue;
        }
        last = Some(frame);
        if moving.iter().any(|&(from, to)| from < time && time <= to) {
            positions.push(time);
        }
    }
    let moved: f64 = moving.iter().map(|(from, to)| to - from).sum();
    let longest_freeze = moving
        .iter()
        .map(|&(from, to)| longest_gap(&positions, from, to))
        .fold(0.0, f64::max);
    Drag {
        positions_per_second: if moved > 0.0 {
            positions.len() as f64 / moved
        } else {
            0.0
        },
        longest_freeze_ms: longest_freeze * 1000.0,
        settle_ms: settles(shown, posted),
    }
}

/// For each release, how long the picture went on changing before the
/// next press, in milliseconds.
fn settles(shown: &[Shown], posted: &[Posted]) -> Vec<f64> {
    let changes = changes(shown);
    let presses = times_of(posted, Step::Press);
    let end = end_of(posted);
    times_of(posted, Step::Release)
        .into_iter()
        .map(|release| {
            let next = presses
                .iter()
                .copied()
                .find(|&press| press > release)
                .unwrap_or(end);
            within(&changes, release, next)
                .last()
                .map_or(0.0, |&(time, _)| (time - release) * 1000.0)
        })
        .collect()
}

/// How the picture followed a key held. `times` is each frame's time in
/// the clip.
pub fn hold(shown: &[Shown], posted: &[Posted], times: &[f64]) -> Hold {
    let Some(down) = times_of(posted, Step::KeyDown).first().copied() else {
        return Hold::default();
    };
    let end = end_of(posted);
    let up = times_of(posted, Step::KeyUp)
        .into_iter()
        .find(|&up| up > down)
        .unwrap_or(end);
    let repeating = times_of(posted, Step::KeyRepeat)
        .into_iter()
        .find(|&repeat| repeat > down)
        .unwrap_or(down);
    let changes = changes(shown);
    let held = within(&changes, down, up);
    let after_repeat: Vec<f64> = held
        .iter()
        .map(|&(time, _)| time)
        .filter(|&time| time > repeating)
        .collect();
    let time_of = |frame: Option<usize>| frame.and_then(|frame| times.get(frame).copied());
    let advanced = time_of(frame_at(shown, end))
        .zip(time_of(frame_at(shown, down)))
        .map(|(to, from)| to - from);
    Hold {
        updates_per_second: held.len() as f64 / (up - down),
        first_response_ms: held.first().map(|&(time, _)| (time - down) * 1000.0),
        longest_freeze_ms: longest_gap(&after_repeat, repeating, up) * 1000.0,
        settle_ms: within(&changes, up, end)
            .last()
            .map_or(0.0, |&(time, _)| (time - up) * 1000.0),
        advanced_seconds: advanced,
    }
}

/// How the picture followed playing, each stretch `samples` says was
/// measured: the clip `frame_rate` frames a second, the display refreshing
/// `refresh` times a second.
pub fn playing(shown: &[Shown], samples: &[Sample], frame_rate: f64, refresh: f64) -> Vec<Playing> {
    let mut playing = Vec::new();
    let mut from = None;
    for sample in samples {
        match sample.read {
            Read::PlayStart { speed } => from = Some((speed, sample.usage)),
            Read::PlayEnd => {
                if let Some((speed, from)) = from.take() {
                    playing.push(played(
                        shown,
                        speed,
                        (&from, &sample.usage),
                        frame_rate,
                        refresh,
                    ));
                }
            }
            _ => {}
        }
    }
    playing
}

/// Playing at `speed` from one reading of what was used to another.
fn played(
    shown: &[Shown],
    speed: f64,
    (from, to): (&Usage, &Usage),
    frame_rate: f64,
    refresh: f64,
) -> Playing {
    let seconds = to.time - from.time;
    if seconds <= 0.0 || frame_rate <= 0.0 || refresh <= 0.0 {
        return Playing {
            speed,
            ..Playing::default()
        };
    }
    let rate = speed * frame_rate;
    let due = rate.min(refresh);
    // How far a picture moves on from the last at most, as due: past one
    // frame where the clip has more than the display refreshes.
    let step = ((rate / refresh) - 1e-9).ceil().max(1.0) as usize;
    let changes = within(&changes(shown), from.time, to.time);
    let mut frames: Vec<usize> = frame_at(shown, from.time).into_iter().collect();
    frames.extend(changes.iter().map(|&(_, frame)| frame));
    let skipped = frames
        .windows(2)
        .map(|pair| pair[1].saturating_sub(pair[0]).saturating_sub(step))
        .sum();
    // Going back, the picture is taken for frames like it elsewhere in a
    // clip that loops: no way it moved.
    let moved: usize = frames
        .windows(2)
        .map(|pair| pair[1].saturating_sub(pair[0]))
        .sum();
    let cpu = (to.cpu_seconds - from.cpu_seconds).max(0.0);
    // Up a refresh longer than due, give or take half of one.
    let late = 1.0 / due + 0.5 / refresh;
    let jank = changes
        .windows(2)
        .filter(|pair| pair[1].0 - pair[0].0 > late)
        .count();
    Playing {
        speed,
        seconds,
        moved_speed: moved as f64 / seconds / frame_rate,
        shown_per_second: changes.len() as f64 / seconds,
        due_per_second: due,
        skipped,
        jank_per_second: jank as f64 / seconds,
        cpu_percent: cpu / seconds * 100.0,
        performance_percent: if cpu > 0.0 {
            (to.performance_seconds - from.performance_seconds).clamp(0.0, cpu) / cpu * 100.0
        } else {
            0.0
        },
        cpu_watts: (to.energy_joules - from.energy_joules).max(0.0) / seconds,
    }
}

/// What the player held in memory each time `samples` read it, and what it
/// used paused.
pub fn memory(samples: &[Sample]) -> Memory {
    let footprints = |read: Read| -> Vec<f64> {
        samples
            .iter()
            .filter(|sample| sample.read == read)
            .map(|sample| sample.usage.footprint as f64 / MIB)
            .collect()
    };
    let start = samples
        .iter()
        .find(|sample| sample.read == Read::PauseStart);
    let end = samples.iter().find(|sample| sample.read == Read::PauseEnd);
    let paused = start
        .zip(end)
        .map(|(start, end)| (start.usage, end.usage))
        .filter(|(start, end)| end.time > start.time);
    Memory {
        opened_mib: footprints(Read::Opened),
        played_mib: footprints(Read::Played),
        dragged_mib: footprints(Read::Dragged),
        paused_mib: end.map(|end| end.usage.footprint as f64 / MIB),
        paused_cpu_percent: paused.map(|(start, end)| {
            (end.cpu_seconds - start.cpu_seconds).max(0.0) / (end.time - start.time) * 100.0
        }),
        paused_wakeups_per_second: paused.map(|(start, end)| {
            end.wakeups.saturating_sub(start.wakeups) as f64 / (end.time - start.time)
        }),
    }
}

/// The share of pictures that matched a frame; none of none.
pub fn matched_share(shown: &[Shown]) -> Option<f64> {
    let matched = shown.iter().filter(|shown| shown.frame.is_some()).count();
    (!shown.is_empty()).then_some(matched as f64 / shown.len() as f64)
}

/// When `step` was posted, each time.
fn times_of(posted: &[Posted], step: Step) -> Vec<f64> {
    posted
        .iter()
        .filter(|posted| posted.step == step)
        .map(|posted| posted.time)
        .collect()
}

/// When the run ended; never, where it didn't say.
fn end_of(posted: &[Posted]) -> f64 {
    times_of(posted, Step::End)
        .first()
        .copied()
        .unwrap_or(f64::INFINITY)
}

/// The changes after `from`, up to and at `to`.
fn within(changes: &[(f64, usize)], from: f64, to: f64) -> Vec<(f64, usize)> {
    changes
        .iter()
        .copied()
        .filter(|&(time, _)| from < time && time <= to)
        .collect()
}

/// The frame the window showed at `time`: the last matched then or before.
fn frame_at(shown: &[Shown], time: f64) -> Option<usize> {
    shown
        .iter()
        .take_while(|shown| shown.time <= time)
        .filter_map(|shown| shown.frame)
        .last()
}

/// The longest stretch from `from` to `to` with none of `at` in it.
fn longest_gap(at: &[f64], from: f64, to: f64) -> f64 {
    let mut edges = vec![from];
    edges.extend(at.iter().copied().filter(|&time| from < time && time < to));
    edges.push(to);
    edges
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .fold(0.0, f64::max)
}

/// How many frames `frame` is past the keyframe at or before it.
fn depth(keyframes: &[bool], frame: usize) -> usize {
    let key = (0..=frame.min(keyframes.len().saturating_sub(1)))
        .rev()
        .find(|&index| keyframes[index])
        .unwrap_or(0);
    frame - key
}

#[cfg(test)]
#[path = "tests/metrics.rs"]
mod tests;
