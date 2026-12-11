//! One run: the player started with the clip, its window placed and brought
//! to the front, paused, a scenario done to it while its window is
//! captured, and what showed matched to the clip's frames.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::capture::{Capture, Screen, Window};
use crate::input::{Input, Mouse, now, wait};
use crate::matching::{self, Matcher};
use crate::metrics::{self, Posted, Shown, Step};
use crate::plan::{self, Scenario};
use crate::player::{self, Started};
use crate::reference::Clip;
use crate::thumb::Rect;

/// Where the window goes, in points from the top left of the main display.
const AT: (f64, f64) = (40.0, 60.0);
/// How long the player has to show its window, and the window its first
/// frame of the clip, in seconds.
const SHOW: f64 = 30.0;
/// How long the picture may stand still once the clip shows, in seconds,
/// before the player is taken to have opened paused.
const STILL_START: f64 = 10.0;
/// How far above and below the seek bar's middle it's kept clear, in points.
const BAR_REACH: f64 = 12.0;
/// The share of pictures that must match a frame for a run to count: below
/// it, what showed can't be told.
const MATCHED_SHARE: f64 = 0.5;
/// What the system's video encoders run as.
const ENCODER: &str = "VTEncoderXPCService";
/// The CPU share, in percent, an encoder over which is taken for encoding.
const ENCODING: f64 = 5.0;

/// The player and how it's driven.
pub struct Setup {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    /// The window's size, in points.
    pub window: (f64, f64),
    pub bar: Bar,
    pub keys: Keys,
    /// Where what the player writes goes.
    pub log: PathBuf,
}

/// Where the seek bar is in the window, in points: from its left edge to
/// where it starts, from its right edge to where it ends, and from its
/// bottom edge up to its middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub left: f64,
    pub right: f64,
    pub above_bottom: f64,
}

/// The player's keys, as macOS's virtual key codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub pause: u16,
    pub seek: u16,
    pub step: u16,
}

/// What a run saw, and what it did.
pub struct Ran {
    pub shown: Vec<Shown>,
    pub posted: Vec<Posted>,
}

/// How a run went: measured, or to be done again, and why.
pub enum Outcome {
    Measured(Ran),
    Redo(String),
}

/// `scenario` done to the player playing `path`, whose frames are `clip`.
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
    let mut started = Started::new(&setup.program, &setup.args, &setup.env, path, &setup.log)?;
    let outcome = drive(setup, &mut started, clip, matcher, scenario);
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
/// done while it's captured: to be done again if another app's window is
/// over its seek bar, before or after, as clicks there would go to it.
fn drive(
    setup: &Setup,
    started: &mut Started,
    clip: &Clip,
    matcher: &Matcher,
    scenario: Scenario,
) -> Result<Outcome, String> {
    let (screen, window) = placed(started, setup)?;
    let bar = OnScreen::of(&window, setup.bar);
    let over = || {
        Screen::over(&window, bar.area()).map(|app| {
            app.map(|app| Outcome::Redo(format!("{app}'s window is over the player's seek bar")))
        })
    };
    if let Some(redo) = over()? {
        return Ok(redo);
    }
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        width: window.frame.width,
        height: window.frame.height,
    };
    let capture = Capture::start(&screen, &window, Rect::fitted(whole, clip.aspect))?;
    let ran = paused(&capture, matcher, setup.keys.pause)
        .and_then(|input| perform(input, &bar, setup.keys, scenario));
    let taken = capture.stop();
    let posted = ran?;
    if let Some(redo) = over()? {
        return Ok(redo);
    }
    // Each click is expected to show the frame where it landed.
    let clicked: Vec<(f64, usize)> = if scenario == Scenario::Click {
        let times = posted.iter().filter(|posted| posted.step == Step::Click);
        let frames = plan::CLICKS.iter().map(|&part| clip.frame_at(part));
        times.map(|posted| posted.time).zip(frames).collect()
    } else {
        Vec::new()
    };
    let expected = |time: f64| {
        let last = clicked.iter().rev().find(|(at, _)| *at <= time);
        last.map(|&(_, frame)| frame)
    };
    let shown = matching::follow(&taken, matcher, expected);
    Ok(Outcome::Measured(Ran { shown, posted }))
}

/// The player's window put where and as big as asked, and in front, once
/// it stays so: Accessibility lists a window a moment after it shows, and a
/// player may size its window to the video once it has opened it.
fn placed(started: &mut Started, setup: &Setup) -> Result<(Screen, Window), String> {
    shown_window(started)?;
    let (width, height) = setup.window;
    let mut held = 0;
    let mut why = String::new();
    let mut waited = 0.0;
    while waited < SHOW {
        if let Err(err) = player::place(started.pid, AT, setup.window) {
            why = format!("it couldn't be placed: {err}");
        } else {
            let _ = player::bring_to_front(started.pid);
        }
        wait(0.5);
        waited += 0.5;
        let screen = Screen::now()?;
        match screen.window_of(started.pid, 200.0) {
            None => why = "it went".to_owned(),
            Some(window)
                if (window.frame.width - width).abs() > 1.0
                    || (window.frame.height - height).abs() > 1.0 =>
            {
                why = format!("it's {}×{}", window.frame.width, window.frame.height);
            }
            Some(_) if !player::is_in_front(started.pid) => why = "it isn't in front".to_owned(),
            // Twice running, half a second apart.
            Some(window) => {
                held += 1;
                if held == 2 {
                    return Ok((screen, window));
                }
                continue;
            }
        }
        held = 0;
    }
    Err(format!(
        "the player's window couldn't be put in front at {width}×{height} ({why}): is the screen \
         big enough?"
    ))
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
    let shown = |last| {
        capture
            .latest()
            .and_then(|thumb| matcher.frame_near(&thumb, last, None))
    };
    let mut waited = 0.0;
    while shown(None).is_none() {
        if waited > SHOW {
            return Err(
                "the window never showed a frame of the clip: is its video where it's taken to be?"
                    .to_owned(),
            );
        }
        wait(0.1);
        waited += 0.1;
    }
    let input = Input::new()?;
    if !moves_within(&shown, STILL_START) {
        return Ok(input);
    }
    for _ in 0..3 {
        input.tap(pause);
        if !moves_within(&shown, 1.0) {
            return Ok(input);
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

/// The seek bar, on the screen.
struct OnScreen {
    from: f64,
    to: f64,
    y: f64,
}

impl OnScreen {
    fn of(window: &Window, bar: Bar) -> Self {
        let frame = window.frame;
        Self {
            from: frame.x + bar.left,
            to: frame.x + frame.width - bar.right,
            y: frame.y + frame.height - bar.above_bottom,
        }
    }

    /// The point `part` of the way along it.
    fn at(&self, part: f64) -> (f64, f64) {
        (self.from + (self.to - self.from) * part, self.y)
    }

    /// Where the pointer goes on it, a little either side of its middle.
    fn area(&self) -> Rect {
        Rect {
            x: self.from,
            y: self.y - BAR_REACH,
            width: self.to - self.from,
            height: 2.0 * BAR_REACH,
        }
    }
}

/// `scenario` done, and what was done when.
fn perform(
    mut input: Input,
    bar: &OnScreen,
    keys: Keys,
    scenario: Scenario,
) -> Result<Vec<Posted>, String> {
    // The pointer over the bar shows the player's controls, as it would be
    // before using them.
    input.mouse(Mouse::Move, bar.at(0.5));
    wait(1.0);
    match scenario {
        Scenario::Click => clicks(&mut input, bar),
        Scenario::Drag => drags(&mut input, bar),
        Scenario::HoldSeek => hold(&mut input, keys.seek),
        Scenario::HoldStep => hold(&mut input, keys.step),
    }
    input.log(Step::End);
    Ok(std::mem::take(&mut input.posted))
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
