//! The numbers that a run measures.
//!
//! The functions compare three records of a run: the frames that the window
//! showed, the steps that were done, and the resources that the player used.
//! They measure the time from each step to the change of the picture that it
//! causes. For playback, they compare the shown frames with the due frames.
//!
//! All times are in seconds on the host clock of macOS, unless the name of a
//! field gives another unit.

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

/// A captured picture, matched to the clip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    /// The time at which the screen showed the picture.
    pub time: f64,
    /// The index of the frame in the clip, or `None` if the picture matches no
    /// frame.
    pub frame: Option<usize>,
}

/// A step that was done to the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// A click on the seek bar, which is a press and an immediate release.
    Click,
    /// A press on the seek bar at the start of a drag.
    Press,
    /// The moment in a drag when the mouse stops, with the button still
    /// pressed.
    Rest,
    /// The moment in a drag when the mouse moves again after a rest.
    Move,
    /// The release of the mouse button at the end of a drag.
    Release,
    /// The first press of a held key.
    KeyDown,
    /// A repeat of a held key.
    KeyRepeat,
    /// The release of a held key.
    KeyUp,
    /// A short press of a key that plays, pauses or changes the speed.
    Key,
    /// The end of the run, after the picture had time to settle.
    End,
}

/// A step with its time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Posted {
    /// The time at which the step was done.
    pub time: f64,
    /// The step.
    pub step: Step,
}

/// The result of clicks on the seek bar.
///
/// The lists have one value for each click after which the picture changed to
/// a known frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clicks {
    /// The number of clicks.
    pub clicks: usize,
    /// The number of clicks after which the picture did not change.
    pub missed: usize,
    /// The number of clicks after which only pictures without a matching frame
    /// followed. Their time cannot be measured.
    pub unmatched: usize,
    /// The times from a click to the first new frame, in milliseconds.
    pub first_ms: Vec<f64>,
    /// The times from a click to the last new frame before the next click, in
    /// milliseconds. This is the frame that the player settles on.
    pub final_ms: Vec<f64>,
    /// The distances from the final frame back to its keyframe, in frames. The
    /// player must decode this many frames to show the final one.
    pub depth: Vec<usize>,
}

/// The result of drags along the seek bar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drag {
    /// The number of new positions that the picture showed per second while
    /// the mouse moved.
    pub positions_per_second: f64,
    /// The longest time without a new position while the mouse moved, in
    /// milliseconds.
    pub longest_freeze_ms: f64,
    /// The time from each release to the last change of the picture before the
    /// next press, in milliseconds.
    pub settle_ms: Vec<f64>,
}

/// The result of a held key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hold {
    /// The number of picture changes per second while the key was held.
    pub updates_per_second: f64,
    /// The time from the press to the first change in milliseconds, or `None`
    /// if the picture did not change.
    pub first_response_ms: Option<f64>,
    /// The longest time without a change from the first repeat of the key to
    /// its release, in milliseconds.
    pub longest_freeze_ms: f64,
    /// The time from the release to the last change of the picture, in
    /// milliseconds.
    pub settle_ms: f64,
    /// The distance that the picture moved through the clip, in seconds.
    /// `None` if the first or the last frame is not known.
    pub advanced_seconds: Option<f64>,
}

/// The resources that a player and its decoder processes used from their start
/// to one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// The time of the reading.
    pub time: f64,
    /// The CPU time in seconds.
    pub cpu_seconds: f64,
    /// The part of the CPU time on performance cores, in seconds. The rest was
    /// on efficiency cores, which are slower and use less power.
    pub performance_seconds: f64,
    /// The energy that the CPU used in joules, as the kernel estimates it. It
    /// does not include the GPU and the display.
    pub energy_joules: f64,
    /// The memory in bytes, counted in the same way as by the `footprint` tool
    /// of macOS.
    pub footprint: u64,
    /// The number of times that the processes woke the CPU, from idle or by an
    /// interrupt.
    pub wakeups: u64,
    /// The number of processes, which are the player and its decoders.
    pub processes: usize,
}

/// The moment of a run at which the resources were read.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Read {
    /// The start of the measured playback at one speed.
    PlayStart {
        /// The playback speed. 1 is normal speed.
        speed: f64,
    },
    /// The end of the measured playback at one speed.
    PlayEnd,
    /// Some time after the clip opened and started to play.
    ///
    /// This moment, [`Read::Played`] and [`Read::Dragged`] are each read
    /// twice, after the delays in [`MEMORY_AFTER`](crate::plan::MEMORY_AFTER).
    Opened,
    /// Some time after the key that starts playback was pressed.
    Played,
    /// Some time after the release of a drag.
    Dragged,
    /// The start of the measured pause.
    PauseStart,
    /// The end of the measured pause.
    PauseEnd,
}

/// A reading of the used resources.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// The moment of the reading.
    pub read: Read,
    /// The resources used up to that moment.
    pub usage: Usage,
}

/// The result of playback at one speed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playing {
    /// The speed that was set. 1 is normal speed.
    pub speed: f64,
    /// The length of the measurement in seconds.
    pub seconds: f64,
    /// The speed at which the picture really moved through the clip. It equals
    /// `speed` if the player keeps up.
    pub moved_speed: f64,
    /// The number of new pictures per second.
    pub shown_per_second: f64,
    /// The number of pictures that were due per second.
    ///
    /// This is the frame rate of the clip at the speed, limited to the refresh
    /// rate of the display.
    pub due_per_second: f64,
    /// The number of frames that were skipped although the display had time to
    /// show them.
    ///
    /// If the clip has more frames at this speed than the display can show,
    /// the unavoidable gaps do not count.
    pub skipped: usize,
    /// The number of pictures per second that stayed at least one refresh of
    /// the display too long.
    pub jank_per_second: f64,
    /// The CPU time during the measurement, in percent of one core.
    pub cpu_percent: f64,
    /// The part of that CPU time on performance cores, in percent.
    pub performance_percent: f64,
    /// The average power of the CPU during the measurement, in watts.
    pub cpu_watts: f64,
}

/// The memory that the player and its decoders use, and the work that they do
/// during a pause.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    /// The memory in MiB at each reading after the clip opened.
    pub opened_mib: Vec<f64>,
    /// The memory in MiB at each reading after the start of playback.
    pub played_mib: Vec<f64>,
    /// The memory in MiB at each reading after a drag.
    pub dragged_mib: Vec<f64>,
    /// The memory in MiB at the end of the pause, or `None` if it was not
    /// read.
    pub paused_mib: Option<f64>,
    /// The CPU time during the pause, in percent of one core. `None` if the
    /// pause was not measured.
    pub paused_cpu_percent: Option<f64>,
    /// The number of CPU wakeups per second during the pause. `None` if the
    /// pause was not measured.
    pub paused_wakeups_per_second: Option<f64>,
}

/// Returns each change of the picture to another frame, with its time and the
/// index of the new frame.
///
/// Pictures that match no frame are ignored.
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

/// Measures how the picture followed clicks on the seek bar.
///
/// `keyframes` says for each frame of the clip whether it is a keyframe.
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

/// Measures how the picture followed drags along the seek bar.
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

/// Measures how the picture followed a held key.
///
/// `times` is the time of each frame in the clip, in seconds.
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

/// Measures how well the player played, with one result for each measured
/// speed.
///
/// The start and the end of each measurement come from `samples`. `frame_rate`
/// is the frame rate of the clip, and `refresh` is the refresh rate of the
/// display in Hz.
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

/// Returns the memory at each reading in `samples`, and the CPU use during the
/// pause.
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

/// Returns the share of pictures that match a frame, from 0 to 1, or `None` if
/// there are no pictures.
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
