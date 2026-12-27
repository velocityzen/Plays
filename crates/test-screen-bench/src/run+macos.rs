//! One run of the benchmark.
//!
//! A run starts the player with the clip, places its window and brings it to
//! the front. It then does the steps of a scenario while it captures the
//! window and reads the used resources. At the end, it matches the captured
//! pictures to the frames of the clip.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crate::capture::{Capture, Screen, Window};
use crate::input::{Input, Mouse, now, wait};
use crate::matching::{self, Expected, Matcher};
use crate::metrics::{self, Posted, Read, Sample, Shown, Step};
use crate::plan::{self, Scenario, Speed, Stretch};
use crate::player::{self, Started};
use crate::reference::Clip;
use crate::thumb::Rect;
use crate::usage::{self, Watched};

/// Where the window goes, in points from the top left of the main display.
const AT: (f64, f64) = (40.0, 60.0);
/// How long the player has to show its window, and the window its first
/// frame of the clip, in seconds.
const SHOW: f64 = 30.0;
/// How long the picture may stand still once the clip shows, in seconds,
/// before the player is taken to have opened paused.
const STILL_START: f64 = 10.0;
/// The share of pictures that must match a frame for a run to count: below
/// it, what showed can't be told.
const MATCHED_SHARE: f64 = 0.5;
/// What the system's video encoders run as.
const ENCODER: &str = "VTEncoderXPCService";
/// The CPU share, in percent, an encoder over which is taken for encoding.
const ENCODING: f64 = 5.0;
/// Seconds between looks at whether the player's in front and uncovered.
const LOOK_EVERY: f64 = 1.0;
/// How far left of the window the pointer rests while it plays or waits
/// paused, in points: off it, so its controls hide as they do unused.
const AWAY: f64 = 20.0;

/// The player, with everything that is needed to control it.
pub struct Setup {
    /// The path of the executable.
    pub program: PathBuf,
    /// The arguments before the path of the clip.
    pub args: Vec<OsString>,
    /// Environment variables to add, as pairs of a name and a value.
    pub env: Vec<(OsString, OsString)>,
    /// The width and height of the window, in points.
    pub window: (f64, f64),
    /// The position of the seek bar in the window.
    pub bar: Bar,
    /// The keys of the player.
    pub keys: Keys,
    /// The speeds to play at.
    pub speeds: Vec<Speed>,
    /// The file for the output of the player. Each run overwrites it.
    pub log: PathBuf,
}

/// The position of the seek bar in the window, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// The distance from the left edge of the window to the start of the bar.
    pub left: f64,
    /// The distance from the end of the bar to the right edge of the window.
    pub right: f64,
    /// The distance from the middle of the bar to the bottom edge of the
    /// window.
    pub above_bottom: f64,
}

/// The keys of the player, as virtual key codes of macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    /// The key that pauses and resumes playback.
    pub pause: u16,
    /// The key that seeks forward.
    pub seek: u16,
    /// The key that steps one frame forward.
    pub step: u16,
    /// The key that steps one frame back.
    pub back: u16,
    /// The key that makes playback one step faster.
    pub faster: u16,
    /// The key that returns to normal speed.
    pub normal_speed: u16,
}

/// The records of a run.
pub struct Ran {
    /// The captured pictures, matched to the frames of the clip.
    pub shown: Vec<Shown>,
    /// The steps that were done, with their times.
    pub posted: Vec<Posted>,
    /// The readings of the resources that the player used.
    pub samples: Vec<Sample>,
    /// The refresh rate of the display, in Hz.
    pub refresh: f64,
}

/// The outcome of a run.
pub enum Outcome {
    /// The run is valid.
    Measured(Ran),
    /// The run was disturbed and must be done again. The text is the reason.
    Redo(String),
}

/// Does `scenario` once with the clip at `path`.
///
/// `clip` holds the frames of that clip, and `matcher` must be made from them.
/// The function starts the player and quits it at the end.
///
/// The outcome is [`Outcome::Redo`] in these cases:
///
/// - another program encodes video at the same time
/// - the player is not in front, or another app covers its window
/// - the picture never moves
///
/// # Errors
///
/// Returns an error if the player does not start or does not pause, or if its
/// window cannot be placed or captured. Also returns an error if the window
/// never shows a frame of the clip.
///
/// The last error is that fewer than half of the captured pictures match a
/// frame. The video is then probably not where it is expected in the window.
pub fn once(
    setup: &Setup,
    path: &Path,
    clip: &Clip,
    matcher: &Matcher,
    scenario: Scenario,
) -> Result<Outcome, String> {
    if let Some(busy) = encoding() {
        return Ok(Outcome::Redo(busy));
    }
    let before = usage::decoders();
    let mut started = Started::new(&setup.program, &setup.args, &setup.env, path, &setup.log)?;
    let watched = Watched::new(started.pid, before);
    let outcome = drive(setup, &mut started, &watched, clip, matcher, scenario);
    started.quit();
    let ran = match outcome? {
        Outcome::Measured(ran) => ran,
        redo @ Outcome::Redo(_) => return Ok(redo),
    };
    if let Some(busy) = encoding() {
        return Ok(Outcome::Redo(busy));
    }
    let from = ran
        .posted
        .first()
        .map_or(f64::NEG_INFINITY, |posted| posted.time);
    let during: Vec<Shown> = ran
        .shown
        .iter()
        .copied()
        .filter(|shown| shown.time >= from)
        .collect();
    let share = metrics::matched_share(&during).unwrap_or(0.0);
    if share < MATCHED_SHARE {
        return Err(format!(
            "{:.0}% of the {} pictures shown matched a frame of the clip, too few to tell what \
             showed: is the window's video where it's taken to be?",
            share * 100.0,
            during.len()
        ));
    }
    if metrics::changes(&during).is_empty() {
        return Ok(Outcome::Redo("the picture never moved".to_owned()));
    }
    Ok(Outcome::Measured(ran))
}

/// The player's window placed, found playing, paused, and the scenario
/// done while it's captured: to be done again if, before or meanwhile,
/// another app's window was over the player's or the player wasn't in
/// front: clicks there and keys would go to the other, and macOS slows an
/// app it hides or puts behind another.
fn drive(
    setup: &Setup,
    started: &mut Started,
    watched: &Watched,
    clip: &Clip,
    matcher: &Matcher,
    scenario: Scenario,
) -> Result<Outcome, String> {
    let (screen, window) = placed(started, setup)?;
    let refresh = screen
        .refresh_rate(&window)
        .ok_or("the window isn't on a display")?;
    let bar = OnScreen::of(&window, setup.bar);
    if let Some(why) = disturbed(started.pid) {
        return Ok(Outcome::Redo(why));
    }
    let guard = Guard::start(started.pid);
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        width: window.frame.width,
        height: window.frame.height,
    };
    let capture = Capture::start(&screen, &window, Rect::fitted(whole, clip.aspect))?;
    let ran = if scenario == Scenario::Memory {
        memory(&capture, matcher, setup.keys, &bar, watched)
    } else {
        paused(&capture, matcher, setup.keys.pause).and_then(|input| {
            let speeds = match scenario {
                Scenario::Hover => &[plan::HOVERED][..],
                _ => &setup.speeds,
            };
            let stretches = plan::stretches(speeds, clip);
            perform(input, &bar, setup.keys, scenario, &stretches, watched)
        })
    };
    let taken = capture.stop();
    let disturbed = guard.stop();
    let (posted, samples) = ran?;
    if let Some(why) = disturbed {
        return Ok(Outcome::Redo(why));
    }
    // Each click is expected to show the frame where it landed.
    let clicked: Vec<(f64, usize)> = if scenario == Scenario::Click {
        let times = posted.iter().filter(|posted| posted.step == Step::Click);
        let frames = plan::CLICKS.iter().map(|&part| clip.frame_at(part));
        times.map(|posted| posted.time).zip(frames).collect()
    } else {
        Vec::new()
    };
    // Playing, measured, it's expected to move on at the clip's frame rate
    // at the speed.
    let frame_rate = clip.frame_rate().unwrap_or(0.0);
    let playing: Vec<(f64, f64, f64)> = measured_stretches(&samples)
        .map(|(speed, from, to)| (from, to, speed * frame_rate))
        .collect();
    let expected = |time: f64| {
        if let Some(&(_, _, rate)) = playing
            .iter()
            .find(|&&(from, to, _)| from <= time && time <= to)
        {
            return Some(Expected::Moving(rate));
        }
        let last = clicked.iter().rev().find(|(at, _)| *at <= time);
        last.map(|&(_, frame)| Expected::Frame(frame))
    };
    let shown = matching::follow(&taken, matcher, expected);
    Ok(Outcome::Measured(Ran {
        shown,
        posted,
        samples,
        refresh,
    }))
}

/// Each stretch `samples` says was measured playing: its speed, and from
/// when to when.
fn measured_stretches(samples: &[Sample]) -> impl Iterator<Item = (f64, f64, f64)> + '_ {
    samples
        .iter()
        .scan(None, |start, sample| {
            Some(match sample.read {
                Read::PlayStart { speed } => {
                    *start = Some((speed, sample.usage.time));
                    None
                }
                Read::PlayEnd => start
                    .take()
                    .map(|(speed, from)| (speed, from, sample.usage.time)),
                _ => None,
            })
        })
        .flatten()
}

/// What's in the way of the player showing as it would to a person using
/// it, if anything: it isn't in front, or another app's window is over
/// its.
fn disturbed(pid: i32) -> Option<String> {
    if !player::is_in_front(pid) {
        return Some("the player wasn't in front".to_owned());
    }
    let Some(window) = Screen::now().ok()?.window_of(pid, 200.0) else {
        return Some("the player's window went".to_owned());
    };
    let app = Screen::covering_app(&window, window.frame).ok()??;
    Some(format!("{app}'s window was over the player's"))
}

/// A thread looking at whether the player's in front and uncovered while
/// a run goes on, as `disturbed` does.
struct Guard {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Option<String>>,
}

impl Guard {
    fn start(pid: i32) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                if let Some(why) = disturbed(pid) {
                    return Some(why);
                }
                wait(LOOK_EVERY);
            }
            None
        });
        Self { stop, thread }
    }

    /// Stopped, and what was in the way, if anything was.
    fn stop(self) -> Option<String> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().ok().flatten()
    }
}

/// The player's window put where and as big as asked, and in front, once
/// it stays so: Accessibility lists a window a moment after it shows, and a
/// player may size its window to the video once it has opened it.
fn placed(started: &mut Started, setup: &Setup) -> Result<(Screen, Window), String> {
    shown_window(started)?;
    let mut held = 0;
    let mut why = Unplaced::Gone;
    let mut waited = 0.0;
    while waited < SHOW {
        let placing = player::place(started.pid, AT, setup.window);
        if placing.is_ok() {
            let _ = player::bring_to_front(started.pid);
        }
        wait(0.5);
        waited += 0.5;
        let screen = Screen::now()?;
        let window = screen.window_of(started.pid, 200.0);
        let frame = window.as_ref().map(|window| window.frame);
        let in_front = || player::is_in_front(started.pid);
        match (unplaced(placing, frame, setup.window, in_front), window) {
            // Twice running, half a second apart.
            (None, Some(window)) => {
                held += 1;
                if held == 2 {
                    return Ok((screen, window));
                }
            }
            (unplaced, _) => {
                why = unplaced.unwrap_or(Unplaced::Gone);
                held = 0;
            }
        }
    }
    Err(why.said(setup.window))
}

/// Why the player's window isn't where and as big as asked, in front.
#[derive(Debug, PartialEq)]
enum Unplaced {
    Gone,
    /// It couldn't be put there, Accessibility says why: with the screen
    /// locked, say.
    Failed(String),
    /// It was put there, but is another size: one the screen can't hold,
    /// or that the player gave it.
    Sized(f64, f64),
    Behind,
}

impl Unplaced {
    /// It said, the window asked for `size`.
    fn said(&self, (width, height): (f64, f64)) -> String {
        let asked = format!("the player's window couldn't be put in front at {width}×{height}");
        match self {
            Self::Gone => format!("{asked}: it went"),
            Self::Failed(why) => format!("{asked}: it couldn't be placed: {why}"),
            Self::Sized(width, height) => {
                format!("{asked} (it's {width}×{height}): is the screen big enough?")
            }
            Self::Behind => format!("{asked}: it isn't in front"),
        }
    }
}

/// Why the player's window isn't placed, from a look at it: what placing
/// it said, the window's frame if there's one, the size asked for and
/// whether the player is in front. None once it's placed: the window
/// there as asked, whatever placing it said.
fn unplaced(
    placing: Result<(), String>,
    frame: Option<Rect>,
    (width, height): (f64, f64),
    in_front: impl FnOnce() -> bool,
) -> Option<Unplaced> {
    let Some(frame) = frame else {
        return Some(Unplaced::Gone);
    };
    let sized = (frame.width - width).abs() <= 1.0 && (frame.height - height).abs() <= 1.0;
    match placing {
        Err(why) if !sized => Some(Unplaced::Failed(why)),
        _ if !sized => Some(Unplaced::Sized(frame.width, frame.height)),
        _ if !in_front() => Some(Unplaced::Behind),
        _ => None,
    }
}

/// The player's window, once it shows one.
fn shown_window(started: &mut Started) -> Result<Window, String> {
    let mut waited = 0.0;
    loop {
        if started.has_quit() {
            return Err("the player quit before showing a window".to_owned());
        }
        if let Some(window) = Screen::now()?.window_of(started.pid, 200.0) {
            return Ok(window);
        }
        if waited > SHOW {
            return Err("the player showed no window".to_owned());
        }
        wait(0.2);
        waited += 0.2;
    }
}

/// Input to the player, once its window shows a frame of the clip and it's
/// paused there. Playing shows as the picture moving, so it's seen moving
/// before it's paused, lest a still stretch of the clip be taken for a
/// pause; one that doesn't move for a while is taken to have opened paused.
fn paused(capture: &Capture, matcher: &Matcher, pause: u16) -> Result<Input, String> {
    shown_first(capture, matcher)?;
    let mut input = Input::new()?;
    pause_if_playing(capture, matcher, &mut input, pause, STILL_START)?;
    // What's done to it starts here.
    input.posted.clear();
    Ok(input)
}

/// When the window first shows a frame of the clip, on the host clock.
fn shown_first(capture: &Capture, matcher: &Matcher) -> Result<f64, String> {
    let mut waited = 0.0;
    while shown(capture, matcher, None).is_none() {
        if waited > SHOW {
            return Err(
                "the window never showed a frame of the clip: is its video where it's taken to be?"
                    .to_owned(),
            );
        }
        wait(0.1);
        waited += 0.1;
    }
    Ok(now())
}

/// The frame the window shows now, told from the `last`, if it shows one.
fn shown(capture: &Capture, matcher: &Matcher, last: Option<usize>) -> Option<usize> {
    capture
        .latest()
        .and_then(|thumb| matcher.frame_near(&thumb, last, None))
}

/// The player paused, where it's seen to play within `seconds`: the pause
/// key tapped until the picture stops.
fn pause_if_playing(
    capture: &Capture,
    matcher: &Matcher,
    input: &mut Input,
    pause: u16,
    seconds: f64,
) -> Result<(), String> {
    let shown = |last| shown(capture, matcher, last);
    if !moves_within(&shown, seconds) {
        return Ok(());
    }
    for _ in 0..3 {
        input.log(Step::Key);
        input.tap(pause);
        if !moves_within(&shown, 1.0) {
            return Ok(());
        }
    }
    Err("the player couldn't be paused".to_owned())
}

/// Whether the frame `shown` says shows changes within `seconds`: to one
/// that doesn't look like it, as `shown` tells from the last.
fn moves_within(shown: &impl Fn(Option<usize>) -> Option<usize>, seconds: f64) -> bool {
    let first = shown(None);
    let mut waited = 0.0;
    while waited < seconds {
        wait(0.05);
        waited += 0.05;
        let now = shown(first);
        if now.is_some() && now != first {
            return true;
        }
    }
    false
}

/// The seek bar, on the screen, and where the pointer rests off the window.
struct OnScreen {
    from: f64,
    to: f64,
    y: f64,
    away: (f64, f64),
}

impl OnScreen {
    fn of(window: &Window, bar: Bar) -> Self {
        let frame = window.frame;
        Self {
            from: frame.x + bar.left,
            to: frame.x + frame.width - bar.right,
            y: frame.y + frame.height - bar.above_bottom,
            away: (frame.x - AWAY, frame.y + frame.height / 2.0),
        }
    }

    /// The point `part` of the way along it.
    fn at(&self, part: f64) -> (f64, f64) {
        (self.from + (self.to - self.from) * part, self.y)
    }
}

/// `scenario` done, what was done when, and what the player used when:
/// each of `stretches` played.
fn perform(
    mut input: Input,
    bar: &OnScreen,
    keys: Keys,
    scenario: Scenario,
    stretches: &[Stretch],
    watched: &Watched,
) -> Result<(Vec<Posted>, Vec<Sample>), String> {
    // The pointer over the bar shows the player's controls, as it would be
    // before using them.
    input.mouse(Mouse::Move, bar.at(0.5));
    wait(1.0);
    if let Some(from) = scenario.held_from() {
        click(&mut input, bar.at(from));
        wait(plan::AFTER_RELEASE);
    }
    let mut samples = Vec::new();
    match scenario {
        Scenario::Click => clicks(&mut input, bar),
        Scenario::Drag => drags(&mut input, bar),
        Scenario::HoldSeek => hold(&mut input, keys.seek),
        Scenario::HoldStep => hold(&mut input, keys.step),
        Scenario::HoldBack => hold(&mut input, keys.back),
        Scenario::Play => samples = play(&mut input, bar, keys, stretches, watched, false),
        Scenario::Hover => samples = play(&mut input, bar, keys, stretches, watched, true),
        Scenario::Memory => return Err("memory is measured from the clip opening".to_owned()),
    }
    input.log(Step::End);
    Ok((std::mem::take(&mut input.posted), samples))
}

/// Each stretch played from where it starts at its speed, measured once
/// under way, and paused: the pointer off the window meanwhile, or, where
/// `hovering`, moving along the seek bar.
fn play(
    input: &mut Input,
    bar: &OnScreen,
    keys: Keys,
    stretches: &[Stretch],
    watched: &Watched,
    hovering: bool,
) -> Vec<Sample> {
    let mut samples = Vec::new();
    for &Stretch {
        speed,
        seconds,
        from,
    } in stretches
    {
        let at = bar.at(from);
        input.mouse(Mouse::Move, at);
        wait(0.05);
        input.log(Step::Click);
        input.mouse(Mouse::Down, at);
        wait(0.05);
        input.mouse(Mouse::Up, at);
        wait(0.5);
        let rests = if hovering {
            bar.at(plan::HOVER_SWEEP.0)
        } else {
            bar.away
        };
        input.mouse(Mouse::Move, rests);
        wait(0.5);
        input.log(Step::Key);
        input.tap(keys.normal_speed);
        for _ in 0..speed.presses {
            wait(0.1);
            input.tap(keys.faster);
        }
        wait(0.3);
        input.tap(keys.pause);
        wait(plan::PLAY_SETTLE);
        let from = sampled(
            &mut samples,
            Read::PlayStart { speed: speed.speed },
            watched,
        );
        if hovering {
            hover(input, bar, from + seconds);
        } else {
            until(from + seconds);
        }
        sampled(&mut samples, Read::PlayEnd, watched);
        input.log(Step::Key);
        input.tap(keys.pause);
        wait(1.0);
    }
    input.tap(keys.normal_speed);
    samples
}

/// What the player uses read, as `read` says, and kept in `samples`; when.
fn sampled(samples: &mut Vec<Sample>, read: Read, watched: &Watched) -> f64 {
    let usage = watched.usage();
    samples.push(Sample { read, usage });
    usage.time
}

/// What the player holds in memory a while after the clip opens, playing;
/// paused a while, and what it uses meanwhile; a while after play's
/// pressed; and a while after a drag's let go of.
fn memory(
    capture: &Capture,
    matcher: &Matcher,
    keys: Keys,
    bar: &OnScreen,
    watched: &Watched,
) -> Result<(Vec<Posted>, Vec<Sample>), String> {
    let opened = shown_first(capture, matcher)?;
    let mut input = Input::new()?;
    let mut samples = Vec::new();
    let after = |samples: &mut Vec<Sample>, from: f64, read: Read| {
        for seconds in plan::MEMORY_AFTER {
            until(from + seconds);
            sampled(samples, read, watched);
        }
    };
    input.mouse(Mouse::Move, bar.away);
    after(&mut samples, opened, Read::Opened);
    pause_if_playing(capture, matcher, &mut input, keys.pause, 2.0)?;
    let paused = sampled(&mut samples, Read::PauseStart, watched);
    until(paused + plan::PAUSED_SECONDS);
    sampled(&mut samples, Read::PauseEnd, watched);
    input.log(Step::Key);
    input.tap(keys.pause);
    let played = now();
    after(&mut samples, played, Read::Played);
    pause_if_playing(capture, matcher, &mut input, keys.pause, 2.0)?;
    let (from, to, seconds) = plan::MEMORY_DRAG;
    input.mouse(Mouse::Move, bar.at(from));
    wait(0.1);
    input.log(Step::Press);
    input.mouse(Mouse::Down, bar.at(from));
    sweep(&input, bar, from, to, seconds);
    input.log(Step::Release);
    input.mouse(Mouse::Up, bar.at(to));
    let released = now();
    input.mouse(Mouse::Move, bar.away);
    after(&mut samples, released, Read::Dragged);
    input.log(Step::End);
    Ok((std::mem::take(&mut input.posted), samples))
}

/// Wait until the host clock reads `time`.
fn until(time: f64) {
    let left = time - now();
    if left > 0.0 {
        wait(left);
    }
}

fn clicks(input: &mut Input, bar: &OnScreen) {
    let start = now() + 0.2;
    for (index, &part) in plan::CLICKS.iter().enumerate() {
        let at = bar.at(part);
        let time = start + index as f64 * plan::CLICK_EVERY;
        until(time - 0.05);
        input.mouse(Mouse::Move, at);
        until(time);
        input.log(Step::Click);
        input.mouse(Mouse::Down, at);
        wait(0.05);
        input.mouse(Mouse::Up, at);
    }
    until(start + plan::CLICKS.len() as f64 * plan::CLICK_EVERY);
}

/// A click at `at`, not one measured.
fn click(input: &mut Input, at: (f64, f64)) {
    input.mouse(Mouse::Move, at);
    wait(0.05);
    input.mouse(Mouse::Down, at);
    wait(0.05);
    input.mouse(Mouse::Up, at);
}

fn drags(input: &mut Input, bar: &OnScreen) {
    let (from, to, seconds) = plan::SWEEP;
    input.mouse(Mouse::Move, bar.at(from));
    wait(0.1);
    input.log(Step::Press);
    input.mouse(Mouse::Down, bar.at(from));
    sweep(input, bar, from, to, seconds);
    input.log(Step::Rest);
    wait(plan::SWEEP_REST);
    let (back, seconds) = plan::SWEEP_BACK;
    input.log(Step::Move);
    sweep(input, bar, to, back, seconds);
    input.log(Step::Release);
    input.mouse(Mouse::Up, bar.at(back));
    wait(plan::AFTER_RELEASE);
    let mut at = back;
    for &to in &plan::DRAGS {
        input.log(Step::Press);
        input.mouse(Mouse::Down, bar.at(at));
        sweep(input, bar, at, to, plan::DRAG_SECONDS);
        input.log(Step::Release);
        input.mouse(Mouse::Up, bar.at(to));
        wait(plan::AFTER_RELEASE);
        at = to;
    }
}

/// The mouse moved along the bar, not pressed, back and forth as
/// `HOVER_SWEEP` says, till the host clock reads `time`.
fn hover(input: &Input, bar: &OnScreen, time: f64) {
    let (from, to, seconds) = plan::HOVER_SWEEP;
    let start = now();
    while now() < time {
        let along = plan::back_and_forth(from, to, now() - start, seconds);
        input.mouse(Mouse::Move, bar.at(along));
        wait(plan::MOVE_EVERY);
    }
}

/// The pressed mouse moved along the bar from `from` to `to` in `seconds`.
fn sweep(input: &Input, bar: &OnScreen, from: f64, to: f64, seconds: f64) {
    let start = now();
    loop {
        let elapsed = now() - start;
        input.mouse(Mouse::Drag, bar.at(plan::along(from, to, elapsed, seconds)));
        if elapsed >= seconds {
            break;
        }
        wait(plan::MOVE_EVERY);
    }
}

fn hold(input: &mut Input, key: u16) {
    input.log(Step::KeyDown);
    let down = now();
    input.key(key, true, false);
    wait(plan::REPEAT_DELAY);
    input.log(Step::KeyRepeat);
    while now() < down + plan::HOLD_SECONDS {
        input.key(key, true, true);
        wait(plan::REPEAT_EVERY);
    }
    input.log(Step::KeyUp);
    input.key(key, false, false);
    wait(plan::AFTER_HOLD);
}

/// What's encoding video, if anything is: a system video encoder busy
/// takes the GPU's media engine and CPU from the player.
fn encoding() -> Option<String> {
    let output = Command::new("ps")
        .args(["-A", "-o", "%cpu=,comm="])
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (cpu, command) = line.trim().split_once(' ')?;
            let cpu: f64 = cpu.parse().ok()?;
            (command.trim().ends_with(ENCODER) && cpu > ENCODING).then_some(cpu)
        })
        .next()
        .map(|cpu| format!("something else was encoding video ({ENCODER} at {cpu:.0}% CPU)"))
}

#[cfg(test)]
#[path = "tests/run+macos.rs"]
mod tests;
