//! Smoke runs: short scenarios in the real app, with real windows, a GPU and
//! sound.
//!
//! They check what headless tests cannot check, because the windows of those
//! tests have no native window. For example, a window must have its real size
//! after it fits its files. A playing block must show frames, and the sound
//! must have an output device. No crate can log an error, not even an error
//! that `RUST_LOG` hides.
//!
//! The feature `smoke` adds them to the build. Such a build uses the default
//! settings and never saves them. Each process runs one scenario, such as
//! `plays --smoke first-open`. It prints what failed and exits with 1, or
//! exits with 0 after a success. `plays --smoke list` prints the names, and
//! `script/smoke` runs all scenarios.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, App, AsyncApp, Entity, Global, Keystroke, Pixels, Size, px, size};
#[cfg(target_os = "macos")]
use gpui::{Point, Window};
use serde_json::Value;

use crate::api;
use crate::audio::{AudioEngine, Route};
use crate::block::Block;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::{PlayerWindow, TOOLBAR_SPACE};
use crate::progress;
use crate::screens::{self, refresh_rate::Rates};
#[cfg(target_os = "macos")]
use crate::settings::ControlsVisibility;
use crate::settings::{FloatOnTop, Save, Settings};
use crate::settings_window::SettingsView;
use crate::time::Seconds;
use media::Source;
use media::tracks::TrackKind;
use ui::motion;
#[cfg(target_os = "macos")]
use ui::theme::layout::PLAYER_TRAFFIC_LIGHTS;
use ui::theme::layout::{WINDOW_MIN_SIZE, WINDOW_SIZE};
#[cfg(target_os = "macos")]
use ui::traffic_lights;

#[cfg(target_os = "macos")]
#[path = "smoke+macos.rs"]
mod system;

/// How long a whole scenario may take.
const SCENARIO_WAIT: Duration = Duration::from_secs(60);
/// How long to wait for any one thing to happen.
const WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(50);
/// How long a window's size must hold still to have finished resizing.
const SETTLED: Duration = Duration::from_millis(500);
/// How long frames are counted for, the fixtures looping once in it.
const WATCH: Duration = Duration::from_secs(2);
/// The fixtures play at 25 frames a second, and a window drawing shows
/// each. One that doesn't, as when it is covered, moves on about 5 a
/// second (`PlayerWindow`'s background ticks).
const MIN_FPS: f64 = 15.0;
/// How far apart two frame times may be and still be the same frame.
const SAME_FRAME: f64 = 0.001;
/// One frame of the fixtures.
const FRAME: f64 = 1.0 / 25.0;
/// How long the main thread is held up for, longer than a menu holds it
/// up as it opens.
#[cfg(target_os = "macos")]
const HELD_UP: Duration = Duration::from_millis(600);

/// The time when the process started. Scenarios measure from it.
pub static LAUNCHED: OnceLock<Instant> = OnceLock::new();
/// How often a scenario timing something looks.
const TIMING: Duration = Duration::from_millis(2);
/// The longest the main thread may go without looking while a file opens
/// and its window fits it, a few frames: on macOS, where the window grows
/// animated, and Xvfb's drawing, done on the CPU, isn't timed.
const OPENING_HELD_UP: Duration = Duration::from_millis(100);
/// How many frames must be on time on a screen that fits the video, in
/// percent. The fixtures loop once meanwhile, which takes a frame or two.
const EVEN_PERCENT: f64 = 85.0;
/// How far from its time a frame may come, in seconds. Shown for one refresh
/// less at 120 Hz, it is further off.
const ON_TIME: f64 = 0.004;
/// Where a file is left to resume, as a share of it: clip.mp4's 2 s at
/// 1.5, between its keyframes.
const LEFT_AT: f64 = 0.75;

/// Whether this run fails on what it times, on an idle machine: video
/// under `MIN_FPS`, the main thread held up as a file opens, and frames
/// passed over as it is held up. `script/smoke --timed` sets
/// `PLAYS_SMOKE_TIMED`. Other runs say the times, and check only that
/// video plays.
fn is_timed() -> bool {
    std::env::var_os("PLAYS_SMOKE_TIMED").is_some()
}

/// Error records logged so far, from any crate.
static ERRORS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Errors gpui logs about the machine rather than the app, which aren't
/// counted: Xvfb's pointer has no scroll wheel.
const MACHINE_ERRORS: &[(&str, &str)] = if cfg!(target_os = "linux") {
    &[(
        "gpui::platform::linux::x11::client",
        "Found no xinput mouse pointers.",
    )]
} else {
    &[]
};

/// A scenario of a smoke run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scenario {
    /// Opens a video in the empty window. The window fits the video, the first
    /// picture shows during the resize, and the main thread stays responsive.
    FirstOpen,
    /// Plays two videos and a sound file in one window.
    Several,
    /// Closes the blocks and then the window with ⌘W, after which the app
    /// quits.
    Close,
    /// Turns the subtitles from a file beside the video off and on.
    Subtitles,
    /// Turns subtitles off and on with an ASS test file of libass.
    SubtitlesAss,
    /// Turns subtitles off and on with a WebVTT test file of
    /// web-platform-tests, whose cue settings define its position.
    SubtitlesWebvttLine,
    /// Turns subtitles off and on with a WebVTT test file of
    /// web-platform-tests that has no blank lines between its blocks.
    SubtitlesWebvttStyle,
    /// Turns subtitles off and on with a PGS test file of libpgs-js.
    SubtitlesPgs,
    /// Steps one frame forward and back in a video with B-frames, which are
    /// frames that depend on later frames.
    StepBack,
    /// Keeps the windows above other windows during playback, and checks this
    /// with the system.
    FloatOnTop,
    /// Brings player windows to the front with ⌥⌘1 and Ctrl+Tab.
    Windows,
    /// Runs the command line in another process, which sends requests to this
    /// app over its socket.
    Cli,
    /// Skips the intro of an episode, and plays the next episode at the end.
    NextEpisode,
    /// Checks that macOS adds its search field to the Help menu. macOS only.
    HelpMenu,
    /// Checks the menu that the Dock gets from the app, and runs an item of
    /// it. macOS only.
    DockMenu,
    /// Selects all text with ⌘A in a native text field of macOS, such as the
    /// search field of the Help menu. Plays has no Edit menu that provides
    /// this key. macOS only.
    EditingKeys,
    /// Checks that a video continues while the main thread is blocked, as it
    /// is when a menu opens. macOS only.
    HeldUp,
    /// Checks that a video continues while each dialog that adds something to
    /// a block opens and closes. These dialogs block the main thread. macOS
    /// only.
    AddDialogs,
    /// Closes a video partway and opens it again. The first frame must be the
    /// one where it was closed. The run prints how long each step took.
    Resume,
    /// Checks that the traffic lights, which are the window buttons of macOS,
    /// keep their position while they fade out and in. macOS only.
    TrafficLights,
    /// Drags the sides and a corner of a window that is locked to its media.
    /// The window must keep the shape of the video. macOS only.
    Locked,
    /// Goes to full screen and back with "Match refresh rate" on. The screen
    /// must fit the video there, and have its own rate again afterward.
    RefreshRate,
    /// Goes to full screen and back with double clicks while the pointer is
    /// hidden. The pointer must stay hidden until the mouse moves. This run
    /// moves the pointer on the screen, and puts it back. macOS only.
    Pointer,
}

impl Scenario {
    /// All scenarios, in the order in which `plays --smoke list` prints them.
    pub const ALL: [Self; 23] = [
        Self::FirstOpen,
        Self::Several,
        Self::Close,
        Self::Subtitles,
        Self::SubtitlesAss,
        Self::SubtitlesWebvttLine,
        Self::SubtitlesWebvttStyle,
        Self::SubtitlesPgs,
        Self::StepBack,
        Self::FloatOnTop,
        Self::Windows,
        Self::Cli,
        Self::NextEpisode,
        Self::HelpMenu,
        Self::DockMenu,
        Self::EditingKeys,
        Self::HeldUp,
        Self::AddDialogs,
        Self::Resume,
        Self::TrafficLights,
        Self::Locked,
        Self::RefreshRate,
        Self::Pointer,
    ];

    /// Returns the name of the scenario on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Self::FirstOpen => "first-open",
            Self::Several => "several",
            Self::Close => "close",
            Self::Subtitles => "subtitles",
            Self::SubtitlesAss => "subtitles-ass",
            Self::SubtitlesWebvttLine => "subtitles-webvtt-line",
            Self::SubtitlesWebvttStyle => "subtitles-webvtt-style",
            Self::SubtitlesPgs => "subtitles-pgs",
            Self::StepBack => "step-back",
            Self::FloatOnTop => "float-on-top",
            Self::Windows => "windows",
            Self::Cli => "cli",
            Self::NextEpisode => "next-episode",
            Self::HelpMenu => "help-menu",
            Self::DockMenu => "dock-menu",
            Self::EditingKeys => "editing-keys",
            Self::HeldUp => "held-up",
            Self::AddDialogs => "add-dialogs",
            Self::Resume => "resume",
            Self::TrafficLights => "traffic-lights",
            Self::Locked => "locked",
            Self::RefreshRate => "refresh-rate",
            Self::Pointer => "pointer",
        }
    }

    /// The test file of another project's it plays, if it's one that does.
    fn sample(self) -> Option<Sample> {
        let (file, at, shows): (_, _, &[_]) = match self {
            // A rotating A from 0 to 4 s, in a font of its own.
            Self::SubtitlesAss => ("libass/sub1.ass", 0.5, &["A (styled)"]),
            Self::SubtitlesWebvttLine => {
                ("wpt/line_0.vtt", 0.5, &["This is a test subtitle (placed)"])
            }
            // Two cues from 0 to 5 s, after a NOTE and a STYLE.
            Self::SubtitlesWebvttStyle => (
                "wpt/embedded_style_selectors.vtt",
                0.5,
                &["This is a test subtitle", "Here is a second subtitle"],
            ),
            // "Hello World!" from 1 to 2 s, on a canvas of 128×64.
            Self::SubtitlesPgs => ("libpgs-js/test.sup", 1.5, &["a picture at 3%, 50%"]),
            _ => return None,
        };
        Some(Sample { file, at, shows })
    }
}

/// Another project's own subtitles test file, in `ignore/subtitles` as it's
/// theirs to give out, played beside clip.mp4, and what it shows when.
#[derive(Clone, Copy)]
struct Sample {
    file: &'static str,
    /// When to look, within clip.mp4's 2 seconds.
    at: f64,
    /// What shows then, as `showing` has it.
    shows: &'static [&'static str],
}

impl Sample {
    fn path(self) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("ignore/subtitles")
            .join(self.file)
    }
}

/// Reads the scenario from the arguments, and returns it with the arguments
/// that follow it.
///
/// If the first argument is not `--smoke`, this returns `None` and all
/// arguments. The process exits here for `--smoke list` and for an unknown
/// name, after it printed the names. It also exits, with status 0, if the
/// scenario cannot run on this system or its test file is missing.
pub fn from_args(args: Vec<OsString>) -> (Option<Scenario>, Vec<OsString>) {
    if args.first().is_none_or(|arg| arg != "--smoke") {
        return (None, args);
    }
    let name = args.get(1).and_then(|name| name.to_str()).unwrap_or("");
    if name == "list" {
        for scenario in Scenario::ALL {
            println!("{}", scenario.name());
        }
        std::process::exit(0);
    }
    let Some(scenario) = Scenario::ALL.into_iter().find(|s| s.name() == name) else {
        let names: Vec<_> = Scenario::ALL.iter().map(|s| s.name()).collect();
        eprintln!("usage: plays --smoke <{}>", names.join("|"));
        std::process::exit(2);
    };
    if let Some(sample) = scenario.sample()
        && !sample.path().is_file()
    {
        println!(
            "smoke {}: skipped, no ignore/subtitles/{}",
            scenario.name(),
            sample.file
        );
        std::process::exit(0);
    }
    if matches!(
        scenario,
        Scenario::HelpMenu
            | Scenario::DockMenu
            | Scenario::EditingKeys
            | Scenario::HeldUp
            | Scenario::AddDialogs
            | Scenario::TrafficLights
            | Scenario::Locked
    ) && !cfg!(target_os = "macos")
    {
        println!("smoke {}: skipped, macOS only", scenario.name());
        std::process::exit(0);
    }
    if scenario == Scenario::Cli {
        // Smoke builds have no socket of their own: this one answers where
        // the command line's processes, inheriting it, ask.
        let socket = run_folder().join("plays.sock");
        // SAFETY: at start, before any other thread runs.
        unsafe { std::env::set_var(api::socket::VARIABLE, socket) };
    }
    (Some(scenario), args.into_iter().skip(2).collect())
}

/// This run's own folder, for the `cli` scenario's socket and the files a
/// sample plays beside: in this user's runtime folder, on Linux, not the
/// temporary folder everyone shares; macOS's is theirs.
fn run_folder() -> PathBuf {
    dirs::runtime_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("plays-smoke-{}", std::process::id()))
}

/// Starts the logger, which also collects each error for the result of the
/// run.
///
/// `RUST_LOG` selects what is printed. The default is the level `info` for
/// Plays. Errors from any crate are always printed and collected.
pub fn init_logging() {
    let inner =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("plays=info"))
            .build();
    let level = inner.filter().max(log::LevelFilter::Error);
    log::set_boxed_logger(Box::new(Logger(inner))).expect("setting the logger");
    log::set_max_level(level);
}

struct Logger(env_logger::Logger);

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() == log::Level::Error || self.0.enabled(metadata)
    }

    fn log(&self, record: &log::Record) {
        if record.level() == log::Level::Error {
            let message = record.args().to_string();
            let machine = MACHINE_ERRORS
                .iter()
                .any(|&(target, error)| record.target() == target && message == error);
            if !machine {
                let error = match (record.target(), record.file(), record.line()) {
                    // gpui's `log_err` gives none outside a `crates` folder.
                    ("", Some(file), Some(line)) => format!("{file}:{line}: {message}"),
                    (target, ..) => format!("{target}: {message}"),
                };
                if !self.0.enabled(record.metadata()) {
                    eprintln!("ERROR {error}");
                }
                ERRORS.lock().unwrap().push(error);
            }
        }
        self.0.log(record);
    }

    fn flush(&self) {
        self.0.flush();
    }
}

/// Set while the app is expected to quit, its last window closed.
struct QuitExpected;
impl Global for QuitExpected {}

/// Runs `scenario` and exits the process with the result.
///
/// Call this after `app::run`. The run fails if it takes longer than 60
/// seconds.
pub fn start(scenario: Scenario, cx: &mut App) {
    // The tiny fixtures run out in 2 seconds: keep them playing. The sound
    // goes to the device all the same, but at no volume.
    Settings::update(cx, Save::Later, |settings| {
        settings.loop_by_default = true;
        settings.default_volume = 0.0;
    });
    let started = Instant::now();
    cx.on_app_quit(move |cx| {
        let result = if cx.has_global::<QuitExpected>() {
            Ok(())
        } else {
            Err("the app quit".to_string())
        };
        finish(scenario, started, result);
        #[allow(unreachable_code)]
        async {}
    })
    .detach();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SCENARIO_WAIT).await;
        finish(
            scenario,
            started,
            Err(format!("didn't finish in {SCENARIO_WAIT:?}")),
        )
    })
    .detach();
    cx.spawn(async move |cx| {
        let result = match scenario {
            Scenario::FirstOpen => first_open(cx).await,
            Scenario::Several => several(cx).await,
            Scenario::Close => close(cx).await,
            Scenario::Subtitles => subtitles(cx, fixture("clip.mp4"), 0.5, &["First"]).await,
            Scenario::SubtitlesAss
            | Scenario::SubtitlesWebvttLine
            | Scenario::SubtitlesWebvttStyle
            | Scenario::SubtitlesPgs => match scenario.sample() {
                Some(sample) => sample_subtitles(cx, sample).await,
                None => Err("no test file to play".into()),
            },
            Scenario::StepBack => step_back(cx).await,
            Scenario::FloatOnTop => float_on_top(cx).await,
            Scenario::Windows => windows(cx).await,
            Scenario::Cli => cli(cx).await,
            Scenario::NextEpisode => next_episode(cx).await,
            Scenario::Resume => resume(cx).await,
            Scenario::RefreshRate => refresh_rate(cx).await,
            #[cfg(target_os = "macos")]
            Scenario::HelpMenu => help_menu(cx).await,
            #[cfg(target_os = "macos")]
            Scenario::DockMenu => dock_menu(cx).await,
            #[cfg(target_os = "macos")]
            Scenario::EditingKeys => editing_keys(cx).await,
            #[cfg(target_os = "macos")]
            Scenario::HeldUp => held_up(cx).await,
            #[cfg(target_os = "macos")]
            Scenario::AddDialogs => add_dialogs(cx).await,
            #[cfg(target_os = "macos")]
            Scenario::TrafficLights => traffic_lights(cx).await,
            #[cfg(target_os = "macos")]
            Scenario::Locked => locked(cx).await,
            #[cfg(target_os = "macos")]
            Scenario::Pointer => pointer(cx).await,
            #[cfg(not(target_os = "macos"))]
            Scenario::HelpMenu
            | Scenario::DockMenu
            | Scenario::EditingKeys
            | Scenario::HeldUp
            | Scenario::AddDialogs
            | Scenario::TrafficLights
            | Scenario::Locked
            | Scenario::Pointer => Ok(()),
        };
        finish(scenario, started, result)
    })
    .detach();
}

/// Report how `scenario` went, with any errors logged, and exit.
fn finish(scenario: Scenario, started: Instant, result: Result<(), String>) -> ! {
    log::logger().flush();
    // Exiting here, the app doesn't remove its socket as it quits.
    std::fs::remove_dir_all(run_folder()).ok();
    let mut failures: Vec<String> = result.err().into_iter().collect();
    failures.extend(
        ERRORS
            .lock()
            .unwrap()
            .iter()
            .map(|error| format!("logged an error: {error}")),
    );
    let name = scenario.name();
    let took = started.elapsed().as_secs_f64();
    if failures.is_empty() {
        println!("smoke {name}: ok in {took:.1}s");
        std::process::exit(0);
    }
    eprintln!("smoke {name}: FAILED after {took:.1}s");
    for failure in failures {
        eprintln!("  {failure}");
    }
    std::process::exit(1);
}

async fn first_open(cx: &mut AsyncApp) -> Result<(), String> {
    let opened = open_watched(cx, &fixture("clip.mp4")).await?;
    let ms = |took: Duration| took.as_secs_f64() * 1000.0;
    println!(
        "smoke first-open: first picture {:.0} ms after opening, the window resized till {:.0} \
         ms, the main thread held up {:.0} ms at most",
        ms(opened.shown),
        ms(opened.resized),
        ms(opened.held_up),
    );
    if is_timed() && cfg!(target_os = "macos") && opened.held_up > OPENING_HELD_UP {
        return Err(format!(
            "the main thread was held up {:.0} ms as the window fitted the video",
            ms(opened.held_up)
        ));
    }
    // On Linux gpui resizes it at once, as macOS does with motion reduced.
    let reduced = cx
        .update(|cx| motion::reduced(cx))
        .map_err(|_| "the app went away")?;
    let animated = cfg!(target_os = "macos") && !reduced;
    if animated && opened.shown > opened.resized {
        return Err(format!(
            "its first picture showed {:.0} ms after opening, once the window had resized, at \
             {:.0} ms",
            ms(opened.shown),
            ms(opened.resized)
        ));
    }
    let fitted = settle(cx).await?;
    // At its smallest, as the 160×120 video is smaller still.
    let expected = size(
        px(160.).max(WINDOW_MIN_SIZE.width),
        (px(120.) + TOOLBAR_SPACE).max(WINDOW_MIN_SIZE.height),
    );
    if fitted != expected {
        return Err(format!(
            "the window is {fitted:?} after fitting, not {expected:?}"
        ));
    }
    check_playing(cx).await?;
    check_route(cx)
}

/// `PLAYS_SMOKE_FILE`, to time it, or clip.mp4, opened into the window,
/// closed `LEFT_AT` of the way in and opened again, which shows the frame
/// there first. Says how long after the process started the window was
/// made, and how long after each was asked to open its first picture
/// showed.
async fn resume(cx: &mut AsyncApp) -> Result<(), String> {
    let path =
        std::env::var_os("PLAYS_SMOKE_FILE").map_or_else(|| fixture("clip.mp4"), PathBuf::from);
    cx.update(|cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.resume_files = true;
            settings.loop_by_default = false;
            // Paused, the frame shown first stays to be seen.
            settings.autoplay = false;
        })
    })
    .map_err(|_| "the app went away")?;
    let launched = LAUNCHED.get().copied().unwrap_or_else(Instant::now);
    timed(cx, "the window", |cx| in_front(cx).is_ok()).await?;
    let window = launched.elapsed();

    let (first, _, duration, frame) = open_timed(cx, &path).await?;
    let at = duration * LEFT_AT;
    press(cx, "secondary-w")?;
    wait_for(cx, "⌘W to close the block", |cx| players(cx).is_empty()).await?;
    let note = progress::Note {
        file: path.clone(),
        position: at,
        duration,
        kept: progress::Kept::default(),
    };
    cx.update(|cx| progress::note([note], false, cx))
        .map_err(|_| "the app went away")?;

    let (resumed, shown, ..) = open_timed(cx, &path).await?;
    let ms = |took: Duration| took.as_secs_f64() * 1000.0;
    println!(
        "smoke resume: {}: window {:.0} ms in; first picture {:.0} ms after opening; resumed at \
         {at:.3}s, its first picture {:.0} ms after opening, at {shown:.3}s",
        path.display(),
        ms(window),
        ms(first),
        ms(resumed),
    );
    // The frame there, not one before it, nor any after.
    if shown > at + SAME_FRAME || at - shown >= frame - SAME_FRAME {
        return Err(format!("resumed at {at:.3}s, it first showed {shown:.3}s"));
    }
    Ok(())
}

/// How opening a file into the window went, from when it was asked to.
struct Opened {
    /// When its first picture showed.
    shown: Duration,
    /// When the window last changed size, fitting it; none if it didn't.
    resized: Duration,
    /// The longest the main thread went without looking.
    held_up: Duration,
}

/// Open `path` into the window, looking every `TIMING` till its first
/// picture shows and the window has fitted it and held still `SETTLED`.
async fn open_watched(cx: &mut AsyncApp, path: &Path) -> Result<Opened, String> {
    let (mut size, _) = sizes(cx)?;
    let asked = Instant::now();
    let source = Source::from_arg(path.to_path_buf());
    cx.update(|cx| {
        in_front(cx)?
            .update(cx, |player_window, _, cx| {
                player_window.open_sources(vec![source], cx)
            })
            .map_err(|_| "the window went away".to_string())
    })
    .map_err(|_| "the app went away")??;
    let mut opened = Opened {
        shown: Duration::ZERO,
        resized: Duration::ZERO,
        held_up: Duration::ZERO,
    };
    let (mut shown, mut looked) = (false, Instant::now());
    loop {
        sleep(cx, TIMING).await;
        let now = Instant::now();
        opened.held_up = opened.held_up.max(now - looked);
        looked = now;
        let (fitting, showing) = cx
            .update(|cx| {
                let fitting =
                    in_front(cx).is_ok_and(|window| window.read(cx).is_ok_and(|w| w.is_fitting()));
                (fitting, frame_time(cx).is_some())
            })
            .map_err(|_| "the app went away")?;
        if showing && !shown {
            shown = true;
            opened.shown = now - asked;
        }
        let (now_size, _) = sizes(cx)?;
        if now_size != size {
            size = now_size;
            opened.resized = now - asked;
        }
        let still = now - asked - opened.resized;
        if shown && !fitting && still >= SETTLED {
            return Ok(opened);
        }
        if now - asked > WAIT {
            return Err(format!(
                "waited {WAIT:?} for its first picture and the window to fit it"
            ));
        }
    }
}

/// Open `path` into the window, and wait for its first picture: how long
/// after it was asked to that showed, when it shows, how long it is and
/// how long a frame of it is.
async fn open_timed(cx: &mut AsyncApp, path: &Path) -> Result<(Duration, f64, f64, f64), String> {
    let asked = Instant::now();
    let source = Source::from_arg(path.to_path_buf());
    cx.update(|cx| {
        in_front(cx)?
            .update(cx, |player_window, _, cx| {
                player_window.open_sources(vec![source], cx)
            })
            .map_err(|_| "the window went away".to_string())
    })
    .map_err(|_| "the app went away")??;
    let shows = |cx: &mut App| players(cx).first()?.read(cx).player().frame_pts();
    timed(cx, "its first picture", |cx| shows(cx).is_some()).await?;
    let took = asked.elapsed();
    let (shown, duration, rate) = cx
        .update(|cx| {
            let player = players(cx).first()?.read(cx).player();
            let info = player.info()?;
            Some((shows(cx)?, info.duration?, info.frame_rate?))
        })
        .map_err(|_| "the app went away")?
        .ok_or("it has no picture, length or frame rate")?;
    Ok((took, shown, duration, 1.0 / rate))
}

/// Wait for `done`, looking every `TIMING`.
async fn timed(
    cx: &mut AsyncApp,
    what: &str,
    mut done: impl FnMut(&mut App) -> bool,
) -> Result<(), String> {
    let deadline = Instant::now() + WAIT;
    while !cx.update(&mut done).map_err(|_| "the app went away")? {
        if Instant::now() > deadline {
            return Err(format!("waited {WAIT:?} for {what}"));
        }
        sleep(cx, TIMING).await;
    }
    Ok(())
}

async fn several(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4", "clip-ip.mkv", "tone.m4a"]).await?;
    let fitted = settle(cx).await?;
    if fitted == WINDOW_SIZE {
        return Err(format!("the window kept its size, {fitted:?}"));
    }
    check_playing(cx).await?;
    check_route(cx)
}

async fn close(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4", "clip-ip.mkv"]).await?;
    settle(cx).await?;
    let close = "secondary-w";

    press(cx, close)?;
    wait_for(cx, "⌘W to close a block", |cx| players(cx).len() == 1).await?;
    settle(cx).await?;
    check_playing(cx).await?;

    press(cx, close)?;
    wait_for(cx, "⌘W to close the last block", |cx| {
        players(cx).is_empty()
    })
    .await?;
    settle(cx).await?;

    // The empty window closes, and with it the app.
    cx.update(|cx| cx.set_global(QuitExpected))
        .map_err(|_| "the app went away")?;
    press(cx, close)?;
    sleep(cx, WAIT).await;
    Err("the app didn't quit after its last window closed".into())
}

/// `video`, whose one subtitles file beside it `shows` at `at` seconds,
/// paused there, its subtitles turned off and on again. clip.srt, beside
/// clip.mp4, has "First" from 0.2 to 1.0s.
async fn subtitles(
    cx: &mut AsyncApp,
    video: PathBuf,
    at: f64,
    shows: &[&str],
) -> Result<(), String> {
    open_paths(cx, vec![video]).await?;
    settle(cx).await?;
    check_playing(cx).await?;
    let listed = with_player(cx, |view, _| {
        view.player()
            .info()
            .is_some_and(|info| info.tracks(TrackKind::Subtitle).count() == 1)
    })?;
    if !listed {
        return Err("the subtitles beside the video aren't listed".into());
    }
    press_for(cx, "block.playback.play_pause")?;
    wait_for(cx, "the video to pause", |cx| {
        player_state(cx, |view, _| !view.player().is_playing())
    })
    .await?;
    with_player(cx, |view, cx| {
        view.seek(Seconds(at));
        cx.notify();
    })?;
    let shown = |cx: &mut App| showing(cx) == shows;
    wait_for_showing(cx, &format!("{shows:?} to show at {at}s"), shown).await?;

    press_for(cx, "block.subtitles.next_track")?;
    wait_for_showing(cx, "the subtitles to turn off", |cx| {
        selected_subtitles(cx).is_none() && showing(cx).is_empty()
    })
    .await?;
    press_for(cx, "block.subtitles.next_track")?;
    wait_for_showing(cx, "the subtitles to come back", |cx| {
        selected_subtitles(cx).is_some() && shown(cx)
    })
    .await?;
    check_route(cx)
}

/// `sample` beside a copy of clip.mp4, named as it is, in this run's
/// folder, as `subtitles` plays them.
async fn sample_subtitles(cx: &mut AsyncApp, sample: Sample) -> Result<(), String> {
    let folder = run_folder();
    let video = folder.join("clip.mp4");
    let from = sample.path();
    let extension = from.extension().ok_or("the test file has no extension")?;
    let beside = video.with_extension(extension);
    let copied = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::copy(fixture("clip.mp4"), &video))
        .and_then(|_| std::fs::copy(&from, &beside));
    copied.map_err(|err| format!("copying the clip and {}: {err}", sample.file))?;
    subtitles(cx, video, sample.at, sample.shows).await
}

/// Wait until `done`, saying what shows if it never is.
async fn wait_for_showing(
    cx: &mut AsyncApp,
    what: &str,
    done: impl FnMut(&mut App) -> bool,
) -> Result<(), String> {
    let result = wait_for(cx, what, done).await;
    result.map_err(|err| {
        let shown = cx.update(showing).unwrap_or_default();
        format!("{err}, showing {shown:?}")
    })
}

/// Copies of clip-chapters.mkv, whose Opening is an intro, and clip.mp4,
/// in this run's folder as episodes 01 and 02: the first's intro skipped,
/// and the second playing in its place once it has played to its end,
/// looping no more.
async fn next_episode(cx: &mut AsyncApp) -> Result<(), String> {
    let folder = run_folder();
    let first = folder.join("Show 01.mkv");
    let copied = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::copy(fixture("clip-chapters.mkv"), &first))
        .and_then(|_| std::fs::copy(fixture("clip.mp4"), folder.join("Show 02.mp4")));
    copied.map_err(|err| format!("copying the episodes: {err}"))?;
    open_paths(cx, vec![first]).await?;
    settle(cx).await?;
    check_playing(cx).await?;
    with_player(cx, |view, cx| {
        view.pause();
        view.set_looping(false);
        view.seek(Seconds(0.3));
        cx.notify();
    })?;
    wait_for(cx, "Skip Intro to show in the Opening", |cx| {
        player_state(cx, |view, cx| {
            view.skip_now(cx).map(|skip| skip.label()) == Some("Skip Intro")
        })
    })
    .await?;
    with_player(cx, |view, cx| view.skip(cx))?;
    wait_for(cx, "the Opening to be skipped", |cx| {
        player_state(cx, |view, cx| {
            view.position() > 0.75 && view.skip_now(cx).is_none()
        })
    })
    .await?;
    with_player(cx, |view, cx| {
        view.play();
        cx.notify();
    })?;
    wait_for(cx, "Show 02.mp4 to play once Show 01.mkv ends", |cx| {
        player_state(cx, |view, _| {
            view.is_playing()
                && view.file().and_then(|file| file.file_name()) == Some("Show 02.mp4".as_ref())
        })
    })
    .await?;
    // Looping again, to count its frames.
    with_player(cx, |view, _| view.set_looping(true))?;
    check_playing(cx).await?;
    check_route(cx)
}

async fn step_back(cx: &mut AsyncApp) -> Result<(), String> {
    // clip.mp4 has B-frames, so a frame back is decoded from the keyframe
    // before it.
    open(cx, &["clip.mp4"]).await?;
    settle(cx).await?;
    check_playing(cx).await?;
    press_for(cx, "block.playback.play_pause")?;
    wait_for(cx, "the video to pause", |cx| {
        player_state(cx, |view, _| !view.player().is_playing())
    })
    .await?;
    with_player(cx, |view, cx| {
        view.seek(Seconds(1.0));
        cx.notify();
    })?;
    let mut at = wait_for_frame(cx, 1.0).await?;
    for (command, step) in [
        ("block.playback.next_frame", 1.0),
        ("block.playback.previous_frame", -1.0),
        ("block.playback.previous_frame", -1.0),
    ] {
        press_for(cx, command)?;
        at = wait_for_frame(cx, at + step * FRAME).await?;
    }
    check_route(cx)
}

async fn refresh_rate(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4"]).await?;
    settle(cx).await?;
    check_playing(cx).await?;
    let own = rates(cx)?;
    if !own.all.iter().any(|&rate| shows_evenly(rate)) {
        println!("the screen has no rate for 25 frames a second: not checked");
        return Ok(());
    }
    if shows_evenly(own.now) {
        println!("the screen fits 25 frames a second as it is: only the way there is checked");
    }
    let uneven = evenness(cx).await?;
    cx.update(|cx| Settings::update(cx, Save::Later, |to| to.match_refresh_rate = true))
        .map_err(|_| "the app went away")?;
    press_for(cx, "window.full_screen.toggle")?;
    wait_for(cx, "the screen to fit the video", |cx| {
        rates_now(cx).is_some_and(|rates| shows_evenly(rates.now))
    })
    .await?;
    // The zoom to full screen passes frames over.
    sleep(cx, SETTLED * 2).await;
    check_playing(cx).await?;
    let even = evenness(cx).await?;
    println!(
        "frames on time: {uneven:.0}% at {:.2} Hz, {even:.0}% at {:.2} Hz",
        own.now,
        rates(cx)?.now
    );
    if is_timed() && even < EVEN_PERCENT {
        return Err(format!("only {even:.0}% of the frames were on time"));
    }
    press_for(cx, "window.full_screen.toggle")?;
    wait_for(cx, "the screen to have its own rate again", |cx| {
        rates_now(cx).is_some_and(|rates| rates.now == own.now)
    })
    .await?;
    check_route(cx)
}

/// Whether a screen with this `rate` shows each frame of the fixtures for
/// the same time.
fn shows_evenly(rate: f64) -> bool {
    let refreshes = rate * FRAME;
    refreshes > 0.9 && (refreshes - refreshes.round()).abs() < 0.001 * refreshes
}

/// The refresh rates of the screen with the player window.
fn rates(cx: &mut AsyncApp) -> Result<Rates, String> {
    cx.update(rates_now)
        .map_err(|_| "the app went away")?
        .ok_or_else(|| "the screen says no refresh rate".into())
}

fn rates_now(cx: &mut App) -> Option<Rates> {
    let window = player_window(cx)?;
    let id = window
        .update(cx, |_, window, cx| screens::of(window, cx))
        .ok()??;
    let mut connected = screens::connected(cx).into_iter();
    screens::refresh_rate::rates(&connected.find(|screen| screen.id == id)?)
}

/// How many frames of the video in front came one frame's time after the
/// one before, in percent, over `WATCH`.
async fn evenness(cx: &mut AsyncApp) -> Result<f64, String> {
    let (mut on_time, mut all) = (0, 0);
    for _ in 0..2 {
        sleep(cx, WATCH / 2).await;
        let shown = with_player(cx, |view, _| view.player().shown_at())?;
        let gaps = shown.windows(2).map(|pair| pair[1] - pair[0]);
        let late = gaps.map(|gap| (gap.as_secs_f64() - FRAME).abs());
        on_time += late.clone().filter(|&late| late < ON_TIME).count();
        all += late.count();
    }
    Ok(100.0 * on_time as f64 / all.max(1) as f64)
}

async fn float_on_top(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4"]).await?;
    settle(cx).await?;
    check_playing(cx).await?;
    if on_top(cx, player_window)? {
        return Err("the window floats before it is asked to".into());
    }
    set_float_on_top(cx, FloatOnTop::WhilePlaying)?;
    wait_for(cx, "the window to float while it plays", |cx| {
        is_on_top(cx, player_window)
    })
    .await?;
    if !in_mission_control(cx, player_window)? {
        return Err("the window floating is missing from Mission Control".into());
    }
    press_for(cx, "block.playback.play_pause")?;
    wait_for(cx, "the window to come down when paused", |cx| {
        !is_on_top(cx, player_window)
    })
    .await?;
    press_for(cx, "block.playback.play_pause")?;
    wait_for(cx, "the window to float again when playing", |cx| {
        is_on_top(cx, player_window)
    })
    .await?;
    #[cfg(target_os = "macos")]
    dialog_floats(cx).await?;

    // Settings open over the window, floating with it.
    cx.update(SettingsView::open_window)
        .map_err(|_| "the app went away")?;
    wait_for(cx, "Settings to float with the window", |cx| {
        is_on_top(cx, settings_window)
    })
    .await?;
    if !in_mission_control(cx, settings_window)? {
        return Err("Settings floating is missing from Mission Control".into());
    }
    set_float_on_top(cx, FloatOnTop::Off)?;
    wait_for(cx, "both windows to come down", |cx| {
        !is_on_top(cx, player_window) && !is_on_top(cx, settings_window)
    })
    .await?;
    check_route(cx)
}

/// The Open dialog opens over the window floating, floating with it; and,
/// up as it comes down, comes down with it and floats again with it. A
/// Save dialog, as Settings export with, floats with it too.
#[cfg(target_os = "macos")]
async fn dialog_floats(cx: &mut AsyncApp) -> Result<(), String> {
    press_for(cx, "window.open_files")?;
    wait_for(cx, "the Open dialog to float over the window", |_| {
        system::dialog_in_front(true)
    })
    .await?;

    press_for(cx, "block.playback.play_pause")?;
    wait_for(cx, "the Open dialog to come down with the window", |cx| {
        !is_on_top(cx, player_window) && system::dialog_in_front(false)
    })
    .await?;
    press_for(cx, "block.playback.play_pause")?;
    wait_for(cx, "the Open dialog to float again over the window", |cx| {
        is_on_top(cx, player_window) && system::dialog_in_front(true)
    })
    .await?;

    // AppKit, on the main thread this runs on, not in an update: the window
    // it gives the keys back to drawn meanwhile.
    system::cancel_dialog();
    wait_for(cx, "the Open dialog to close", |_| !system::dialog_up()).await?;

    let _saved = cx
        .update(|cx| cx.prompt_for_new_path(&run_folder(), Some("settings.json")))
        .map_err(|_| "the app went away")?;
    wait_for(cx, "the Save dialog to float over the window", |_| {
        system::dialog_in_front(true)
    })
    .await?;
    system::cancel_dialog();
    wait_for(cx, "the Save dialog to close", |_| !system::dialog_up()).await
}

/// The Help menu is the one macOS is told is, for its own search of the
/// menus' items to show in.
#[cfg(target_os = "macos")]
async fn help_menu(cx: &mut AsyncApp) -> Result<(), String> {
    wait_for(cx, "macOS to have the Help menu as its own", |_| {
        system::help_menu().as_deref() == Some("Help")
    })
    .await
}

/// The Dock is given a menu of what plays, whose items macOS finds can run,
/// and Pause, then Play picked in it do so, the menu following. Asked for
/// and picked outside the app's updates, as macOS does.
#[cfg(target_os = "macos")]
async fn dock_menu(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4"]).await?;
    settle(cx).await?;
    check_playing(cx).await?;
    for (pick, then) in [("Pause", "Play"), ("Play", "Pause")] {
        let menu = system::DockMenu::request().ok_or("the Dock is given no menu")?;
        let listed = menu.listed();
        let first: Vec<_> = (listed.iter().take(2))
            .map(|(title, enabled)| (title.as_str(), *enabled))
            .collect();
        if first != [("clip.mp4", true), (pick, true)] {
            return Err(format!("the Dock menu lists {listed:?}"));
        }
        menu.pick(1);
        wait_for(cx, &format!("the Dock menu to list {then}"), |_| {
            system::DockMenu::request().is_some_and(|menu| menu.title(1).as_deref() == Some(then))
        })
        .await?;
    }
    check_playing(cx).await
}

/// The picture moves on while the main thread is held up, as it is while
/// a menu opens: drawn off it, as each frame comes due, about one in two
/// at least; and plays on after.
#[cfg(target_os = "macos")]
async fn held_up(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4"]).await?;
    settle(cx).await?;
    check_playing(cx).await?;
    let moved_on = cx
        .update(|cx| {
            let feed = players(cx)
                .first()
                .map(|view| view.read(cx).player().feed());
            let feed = feed.ok_or("no block")?;
            let before = feed.moved_on();
            std::thread::sleep(HELD_UP);
            Ok::<_, String>(feed.moved_on() - before)
        })
        .map_err(|_| "the app went away")??;
    let due = HELD_UP.as_secs_f64() / FRAME;
    if moved_on == 0 || (is_timed() && (moved_on as f64) < due / 2.0) {
        return Err(format!(
            "the picture moved on {moved_on} frames while the main thread was held up \
             for {HELD_UP:?}, of {due:.0} due"
        ));
    }
    check_playing(cx).await
}

/// The traffic lights stay where a player window puts them
/// (`PLAYER_TRAFFIC_LIGHTS`) as they fade out, the window showing its video
/// only, and in again: AppKit lays them out where it puts them itself as
/// they fade.
#[cfg(target_os = "macos")]
async fn traffic_lights(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4"]).await?;
    settle(cx).await?;
    // Showing wherever the mouse is, but for video only.
    cx.update(|cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.controls = ControlsVisibility::Always;
        });
    })
    .map_err(|_| "the app went away")?;
    check_traffic_lights(cx, "as the window opened")?;
    for shown in [false, true, false, true] {
        cx.update(|cx| {
            in_front(cx)?
                .update(cx, |player_window, window, cx| {
                    player_window.set_video_only(!shown, window, cx);
                })
                .map_err(|_| "the window went away".to_string())
        })
        .map_err(|_| "the app went away")??;
        let (to, once) = if shown {
            ("show again", "once shown again")
        } else {
            ("hide", "once hidden")
        };
        wait_for(cx, &format!("the traffic lights to {to}"), |cx| {
            traffic_lights_placed(cx).is_some_and(|(_, showing)| showing == shown)
        })
        .await?;
        check_traffic_lights(cx, once)?;
    }
    Ok(())
}

/// The traffic lights where a player window puts them
/// (`PLAYER_TRAFFIC_LIGHTS`), `when` says.
#[cfg(target_os = "macos")]
fn check_traffic_lights(cx: &mut AsyncApp, when: &str) -> Result<(), String> {
    let at = cx
        .update(traffic_lights_placed)
        .map_err(|_| "the app went away")?
        .ok_or("no traffic lights")?
        .0;
    let off = (at.x - PLAYER_TRAFFIC_LIGHTS.x)
        .abs()
        .max((at.y - PLAYER_TRAFFIC_LIGHTS.y).abs());
    if off > px(0.5) {
        return Err(format!(
            "the traffic lights are at {at:?} {when}, not {PLAYER_TRAFFIC_LIGHTS:?}"
        ));
    }
    Ok(())
}

/// Where the window in front's close button's top-left corner is, and
/// whether the traffic lights show.
#[cfg(target_os = "macos")]
fn traffic_lights_placed(cx: &mut App) -> Option<(Point<Pixels>, bool)> {
    let window = in_front(cx).ok()?;
    window
        .update(cx, |_, window, _| {
            traffic_lights::close_button_position(window)
        })
        .ok()
        .flatten()
}

/// A window locked to its media keeps its 4:3 video's shape, whichever side
/// or corner of it is dragged: AppKit asks how big it goes to only as it
/// follows the mouse.
#[cfg(target_os = "macos")]
async fn locked(cx: &mut AsyncApp) -> Result<(), String> {
    cx.update(|cx| {
        Settings::update(cx, Save::Later, |settings| settings.lock_to_media = true);
    })
    .map_err(|_| "the app went away")?;
    open(cx, &["clip.mp4"]).await?;
    let mut before = settle(cx).await?;
    for (side, from, by) in [
        ("right side", (1., 0.5), (240., 0.)),
        ("bottom", (0.5, 0.), (0., -90.)),
        ("left side", (0., 0.5), (90., 0.)),
        ("bottom right corner", (1., 0.), (120., -30.)),
    ] {
        cx.update(|cx| {
            in_front(cx)?
                .update(cx, |_, window, _| system::drag(window, from, by))
                .map_err(|_| "the window went away".to_string())
        })
        .map_err(|_| "the app went away")??;
        wait_for(
            cx,
            &format!("the window to be resized by its {side}"),
            |cx| {
                in_front(cx)
                    .and_then(|window| {
                        window
                            .update(cx, |_, window, _| window.bounds().size != before)
                            .map_err(|_| "the window went away".to_string())
                    })
                    .unwrap_or(false)
            },
        )
        .await?;
        let after = settle(cx).await?;
        if (after.width - after.height * (4. / 3.)).abs() > px(1.) {
            return Err(format!(
                "dragged by its {side}, the window is {after:?}, not 4:3"
            ));
        }
        before = after;
    }
    Ok(())
}

/// The pointer, hidden as the mouse rests on a video, stays so through the
/// double clicks that take the window to full screen and back, looked at
/// every few milliseconds, and shows as the mouse moves.
#[cfg(target_os = "macos")]
async fn pointer(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4"]).await?;
    settle(cx).await?;
    // The pointer is the app's only while it has the keys.
    cx.update(|cx| cx.activate(true))
        .map_err(|_| "the app went away")?;
    wait_for(cx, "the window to have the keys", |cx| {
        in_front(cx).is_ok_and(|window| {
            window
                .update(cx, |_, window, _| window.is_window_active())
                .unwrap_or(false)
        })
    })
    .await?;
    let put_back = system::PointerPutBack::new();
    in_window(cx, system::rest_pointer)?;
    wait_for(cx, "the pointer to hide", |_| system::pointer_hidden()).await?;
    for full_screen in [true, false] {
        let way = if full_screen {
            "to full screen"
        } else {
            "back"
        };
        let before = in_window(cx, |window| window.viewport_size())?;
        in_window(cx, system::double_click)?;
        // On its way, there, and until macOS is done with the zoom, which
        // the next click must wait for.
        let mut arrived = None;
        let started = Instant::now();
        while arrived.is_none_or(|at: Instant| at.elapsed() < WATCH) {
            if started.elapsed() > WAIT {
                return Err(format!("the window didn't go {way}"));
            }
            sleep(cx, TIMING).await;
            if !system::pointer_hidden() {
                let after = started.elapsed();
                return Err(format!(
                    "the pointer showed on the way {way}, after {after:?}"
                ));
            }
            let there = in_window(cx, |window| {
                window.is_fullscreen() == full_screen && window.viewport_size() != before
            })?;
            if there && arrived.is_none() {
                arrived = Some(Instant::now());
            }
        }
    }
    in_window(cx, system::nudge_pointer)?;
    wait_for(cx, "the pointer to show", |_| !system::pointer_hidden()).await?;
    drop(put_back);
    Ok(())
}

/// What `ask` says of the window in front.
#[cfg(target_os = "macos")]
fn in_window<T>(cx: &mut AsyncApp, ask: impl FnOnce(&Window) -> T) -> Result<T, String> {
    cx.update(|cx| {
        in_front(cx)?
            .update(cx, |_, window, _| ask(window))
            .map_err(|_| "the window went away".to_string())
    })
    .map_err(|_| "the app went away")?
}

/// Each dialog that adds to a block, a file of tracks or files to its
/// playlist, opens and closes with its video playing on, no frame passed
/// over, though AppKit holds the main thread up as it opens one.
#[cfg(target_os = "macos")]
async fn add_dialogs(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4"]).await?;
    settle(cx).await?;
    check_playing(cx).await?;
    for command in [
        "block.audio.add_file",
        "block.subtitles.add_file",
        "block.playlist.add",
    ] {
        let before = passed_over(cx)?;
        let asked = Instant::now();
        cx.update(|cx| api::run(api::Invocation::new(command), cx))
            .map_err(|_| "the app went away".to_owned())?
            .map_err(|err| format!("{command}: {err}"))?;
        wait_for(cx, &format!("{command}'s dialog to open"), |_| {
            system::dialog_up()
        })
        .await?;
        let opened = asked.elapsed();
        // AppKit, on the main thread this runs on, not in an update.
        system::cancel_dialog();
        wait_for(cx, &format!("{command}'s dialog to close"), |_| {
            !system::dialog_up()
        })
        .await?;
        // Those shown between ticks are counted at the next.
        sleep(cx, Duration::from_millis(200)).await;
        let passed = passed_over(cx)? - before;
        if is_timed() && passed > 0 {
            return Err(format!(
                "{passed} frames passed over as {command}'s dialog opened, in {opened:?}, \
                 and closed"
            ));
        }
    }
    check_playing(cx).await
}

/// How many frames the first block's player has passed over, not shown.
#[cfg(target_os = "macos")]
fn passed_over(cx: &mut AsyncApp) -> Result<u64, String> {
    cx.update(|cx| {
        let player = players(cx)
            .first()
            .map(|view| view.read(cx).player().stats());
        player.map(|stats| stats.dropped)
    })
    .map_err(|_| "the app went away")?
    .ok_or_else(|| "no block".into())
}

/// ⌘A, typed in a text field of macOS's own, selects all of it, as Plays
/// does it there itself; ⇧⌘A and ⌘B leave the cursor where it was.
#[cfg(target_os = "macos")]
async fn editing_keys(cx: &mut AsyncApp) -> Result<(), String> {
    use objc2_app_kit::NSEventModifierFlags as Held;

    // AppKit, on the main thread this runs on, not in an update: its window
    // shown, gpui's draw meanwhile.
    let field = system::TextField::open("Plays").ok_or("no text field to type in")?;
    if field.selected() != Some((5, 0)) {
        return Err(format!("the cursor at {:?}, not its end", field.selected()));
    }
    field.press("a", Held::Command | Held::Shift);
    field.press("b", Held::Command);
    sleep(cx, SETTLED).await;
    if field.selected() != Some((5, 0)) {
        return Err(format!(
            "⇧⌘A and ⌘B moved the cursor: {:?}",
            field.selected()
        ));
    }
    field.press("a", Held::Command);
    let deadline = Instant::now() + WAIT;
    let all = loop {
        if field.selected() == Some((0, 5)) {
            break Ok(());
        }
        if Instant::now() > deadline {
            break Err(format!(
                "waited {WAIT:?} for ⌘A to select all the field holds"
            ));
        }
        sleep(cx, POLL).await;
    };
    field.close();
    all
}

async fn windows(cx: &mut AsyncApp) -> Result<(), String> {
    open(cx, &["clip.mp4"]).await?;
    settle(cx).await?;
    let first = cx
        .update(|cx| in_front(cx))
        .map_err(|_| "the app went away")??
        .window_id();
    let second = cx
        .update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .map_err(|_| "the app went away")?
        .map_err(|err| format!("can't open a second window: {err:#}"))?
        .window_id();
    let front_is = |id| move |cx: &mut App| cx.active_window().map(|w| w.window_id()) == Some(id);
    wait_for(cx, "the second window to open in front", front_is(second)).await?;

    press_in_front(cx, "secondary-alt-1")?;
    wait_for(
        cx,
        "⌥⌘1 to bring the first window to the front",
        front_is(first),
    )
    .await?;
    press_in_front(cx, "ctrl-tab")?;
    wait_for(
        cx,
        "Ctrl+Tab to bring the second to the front",
        front_is(second),
    )
    .await?;
    press_in_front(cx, "ctrl-shift-tab")?;
    wait_for(
        cx,
        "Ctrl+Shift+Tab to bring the first back",
        front_is(first),
    )
    .await?;
    check_playing(cx).await?;
    check_route(cx)
}

/// `plays` in a terminal, a process of its own: refused until Settings
/// turns control from the command line on, the socket taken from the start
/// for files handed over; then opening a file in this Plays' window,
/// listing it, turning its looping off and waiting for it to end, which
/// takes playing for real.
async fn cli(cx: &mut AsyncApp) -> Result<(), String> {
    if !run_folder().join("plays.sock").exists() {
        return Err("no socket with control off, for another Plays to hand files to".into());
    }
    match command_line(cx, &["ls"]).await? {
        (Some(5), _, said) if said.contains("Settings → Command Line") => {}
        ran => return Err(format!("plays ls with control off came to {ran:?}")),
    }
    // As the switch in Settings sets it.
    let on = api::Invocation::new("app.settings.set")
        .with_args(serde_json::json!({"key": "command_line_control", "value": true}));
    cx.update(|cx| api::run(on, cx))
        .map_err(|_| "the app went away".to_owned())?
        .map_err(|err| format!("turning control on: {err}"))?;

    let clip = fixture("clip.mp4");
    let clip = clip.to_str().ok_or("the fixture's path isn't UTF-8")?;
    succeeds(cx, &["open", clip]).await?;
    wait_for(cx, "the file the command line opened", |cx| {
        players(cx).len() == 1
    })
    .await?;
    let blocks = json(&succeeds(cx, &["--json", "block", "ls"]).await?)?;
    if blocks[0]["file"] != clip {
        return Err(format!("plays block ls listed {blocks}"));
    }

    succeeds(cx, &["do", "block.playback.loop.toggle"]).await?;
    let block = json(&succeeds(cx, &["--json", "block", "inspect"]).await?)?;
    if block["looping"] != false {
        return Err(format!("the block still loops: {block}"));
    }
    let ended = succeeds(
        cx,
        &["wait", "block.playback.ended", "-b", "1", "--timeout", "10"],
    )
    .await?;
    // Where it ended: how far through, in seconds and by frame.
    let said = |field| ended.contains(&format!(" {field}="));
    if !ended.starts_with("block.playback.ended window_id=")
        || !["position", "time", "frame"].iter().all(said)
    {
        return Err(format!("plays wait block.playback.ended printed {ended:?}"));
    }
    let block = json(&succeeds(cx, &["--json", "block", "inspect"]).await?)?;
    if block["ended"] != true {
        return Err(format!("the block hasn't ended: {block}"));
    }
    // Over already: no waiting.
    let again = succeeds(
        cx,
        &[
            "--json",
            "wait",
            "block.playback.ended",
            "--timeout",
            "0.5",
            "-b",
            "1",
        ],
    )
    .await?;
    let again = json(&again)?;
    // As the event said it, from what the block says of itself.
    let through = again["payload"]["position"].as_f64().unwrap_or_default();
    if again["type"] != "block.playback.ended"
        || through < 0.9
        || !again["payload"]["frame"].is_u64()
    {
        return Err(format!("waiting again printed {again}"));
    }

    let version = succeeds(cx, &["version"]).await?;
    let process = format!("process {}", std::process::id());
    if !version.contains(&process) {
        return Err(format!("plays version printed {version:?}"));
    }
    let (status, _, said) = command_line(cx, &["block", "inspect", "Attic"]).await?;
    if status != Some(3) {
        return Err(format!(
            "plays block inspect Attic exited {status:?}: {said}"
        ));
    }
    Ok(())
}

/// Run `plays ARGS` as another process, never starting a Plays of its
/// own: its exit status, and what it printed and said was wrong.
async fn command_line(
    cx: &AsyncApp,
    args: &[&str],
) -> Result<(Option<i32>, String, String), String> {
    let program = std::env::current_exe().map_err(|err| format!("where Plays is: {err}"))?;
    let args: Vec<String> = std::iter::once("--no-autostart")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect();
    let shown = format!("plays {}", args.join(" "));
    let output = cx
        .background_executor()
        .spawn(async move { Command::new(program).args(args).output() })
        .await
        .map_err(|err| format!("{shown}: {err}"))?;
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    Ok((
        output.status.code(),
        text(output.stdout),
        text(output.stderr),
    ))
}

/// What `plays ARGS` printed, as long as it succeeded.
async fn succeeds(cx: &AsyncApp, args: &[&str]) -> Result<String, String> {
    match command_line(cx, args).await? {
        (Some(0), out, _) => Ok(out),
        (status, _, said) => Err(format!(
            "plays {} exited {status:?}: {}",
            args.join(" "),
            said.trim_end()
        )),
    }
}

fn json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|err| format!("{err}: {text:?}"))
}

/// A file in `tests/fixtures`.
fn fixture(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(file)
}

fn set_float_on_top(cx: &mut AsyncApp, mode: FloatOnTop) -> Result<(), String> {
    cx.update(|cx| Settings::update(cx, Save::Later, |s| s.float_on_top = mode))
        .map_err(|_| "the app went away".into())
}

/// Finds a window: `player_window` or `settings_window`.
type Find = fn(&App) -> Option<AnyWindowHandle>;

/// Whether the window `find` finds floats above other apps' windows, as
/// the system has it.
fn on_top(cx: &mut AsyncApp, find: Find) -> Result<bool, String> {
    cx.update(|cx| is_on_top(cx, find))
        .map_err(|_| "the app went away".into())
}

/// Whether Mission Control shows the window `find` finds, and ⌘` goes to
/// it, as the system has it.
fn in_mission_control(cx: &mut AsyncApp, find: Find) -> Result<bool, String> {
    cx.update(|cx| {
        find(cx).is_some_and(|window| {
            window
                .update(cx, |_, window, _| window.is_in_mission_control())
                .unwrap_or(false)
        })
    })
    .map_err(|_| "the app went away".into())
}

fn is_on_top(cx: &mut App, find: Find) -> bool {
    find(cx).is_some_and(|window| {
        window
            .update(cx, |_, window, _| window.is_on_top())
            .unwrap_or(false)
    })
}

/// The player window.
fn player_window(cx: &App) -> Option<AnyWindowHandle> {
    in_front(cx).ok().map(AnyWindowHandle::from)
}

/// The Settings window.
fn settings_window(cx: &App) -> Option<AnyWindowHandle> {
    cx.windows()
        .into_iter()
        .find(|window| window.downcast::<SettingsView>().is_some())
}

/// Open the fixtures `files` into the window, as Finder does, and wait
/// until they have.
async fn open(cx: &mut AsyncApp, files: &[&str]) -> Result<(), String> {
    open_paths(cx, files.iter().map(|file| fixture(file)).collect()).await
}

/// Open `files` into the window, as Finder does, and wait until they have.
async fn open_paths(cx: &mut AsyncApp, files: Vec<PathBuf>) -> Result<(), String> {
    let count = files.len();
    let sources = files.into_iter().map(Source::from_arg).collect();
    cx.update(|cx| {
        in_front(cx)?
            .update(cx, |player_window, _, cx| {
                player_window.open_sources(sources, cx)
            })
            .map_err(|_| "the window went away".to_string())
    })
    .map_err(|_| "the app went away")??;
    wait_for(cx, "the files to open", |cx| {
        let players = players(cx);
        players.len() == count
            && players.iter().all(|view| {
                let player = view.read(cx).player();
                player.is_known() || player.error().is_some()
            })
    })
    .await?;
    let errors = cx
        .update(|cx| {
            players(cx)
                .iter()
                .filter_map(|view| view.read(cx).player().error())
                .collect::<Vec<_>>()
        })
        .map_err(|_| "the app went away")?;
    match errors.first() {
        Some(error) => Err(format!("a file didn't open: {error}")),
        None => Ok(()),
    }
}

/// Wait for the window to fit what it shows and its size to hold still,
/// then check that gpui lays it out at that size; its size.
async fn settle(cx: &mut AsyncApp) -> Result<Size<Pixels>, String> {
    wait_for(cx, "the window to fit its files", |cx| {
        in_front(cx).is_ok_and(|window| window.read(cx).is_ok_and(|w| !w.is_fitting()))
    })
    .await?;
    let deadline = Instant::now() + WAIT;
    let mut last = sizes(cx)?;
    let mut still_since = Instant::now();
    while still_since.elapsed() < SETTLED {
        if Instant::now() > deadline {
            return Err(format!("the window kept resizing for {WAIT:?}"));
        }
        sleep(cx, POLL).await;
        let now = sizes(cx)?;
        if now.0 != last.0 {
            still_since = Instant::now();
        }
        last = now;
    }
    let (native, laid_out) = last;
    let off = (native.width - laid_out.width)
        .abs()
        .max((native.height - laid_out.height).abs());
    if off > px(0.5) {
        return Err(format!(
            "the window is {native:?}, but gpui lays it out at {laid_out:?}"
        ));
    }
    Ok(native)
}

/// The window's size as the system has it, and as gpui lays it out.
fn sizes(cx: &mut AsyncApp) -> Result<(Size<Pixels>, Size<Pixels>), String> {
    cx.update(|cx| {
        in_front(cx)?
            .update(cx, |_, window, _| {
                (window.bounds().size, window.viewport_size())
            })
            .map_err(|_| "the window went away".to_string())
    })
    .map_err(|_| "the app went away")?
}

/// Check that every block with video plays, and that the window draws
/// each of its frames.
async fn check_playing(cx: &mut AsyncApp) -> Result<(), String> {
    let start = video_blocks(cx)?;
    sleep(cx, WATCH).await;
    let end = video_blocks(cx)?;
    for (before, after) in start.into_iter().zip(end) {
        let name = after.name;
        if !after.playing {
            return Err(format!("{name} isn't playing"));
        }
        let shown = after.shown - before.shown;
        if shown == 0 {
            return Err(format!("{name} showed no frame in {WATCH:?}"));
        }
        let fps = shown as f64 / WATCH.as_secs_f64();
        if is_timed() && fps < MIN_FPS {
            return Err(format!(
                "{name} showed {fps:.1} frames a second, under {MIN_FPS}: \
                 the window doesn't draw (is it covered?)"
            ));
        }
    }
    Ok(())
}

/// How a block with video plays.
struct VideoBlock {
    name: String,
    playing: bool,
    /// Frames shown since it opened.
    shown: u64,
}

fn video_blocks(cx: &mut AsyncApp) -> Result<Vec<VideoBlock>, String> {
    cx.update(|cx| {
        players(cx)
            .iter()
            .map(|view| view.read(cx).player())
            .filter(|player| player.has_video())
            .map(|player| VideoBlock {
                name: player.source().name(),
                playing: player.is_playing(),
                shown: player.stats().shown,
            })
            .collect()
    })
    .map_err(|_| "the app went away".to_string())
}

/// Check that the sound goes to a device.
fn check_route(cx: &mut AsyncApp) -> Result<(), String> {
    let route = cx
        .update(|cx| AudioEngine::route(cx).cloned())
        .map_err(|_| "the app went away")?;
    match route {
        Some(Route::Device { .. }) => Ok(()),
        other => Err(format!("the sound has nowhere to go: {other:?}")),
    }
}

/// Wait for the frame showing `time`, and return its time.
async fn wait_for_frame(cx: &mut AsyncApp, time: f64) -> Result<f64, String> {
    let what = format!("the frame at {time:.3}s");
    let result = wait_for(cx, &what, |cx| {
        frame_time(cx).is_some_and(|at| (at - time).abs() < SAME_FRAME)
    })
    .await;
    let at = cx.update(frame_time).ok().flatten();
    result
        .map_err(|err| format!("{err}, showing {at:?}"))
        .map(|_| at.unwrap_or(time))
}

fn frame_time(cx: &mut App) -> Option<f64> {
    players(cx).first()?.read(cx).player().frame_pts()
}

fn selected_subtitles(cx: &mut App) -> Option<usize> {
    let info = players(cx).first()?.read(cx).player().info()?;
    info.selected(TrackKind::Subtitle)
}

/// What the subtitles showing in the first block show: each line's words,
/// `(styled)` where an ASS script lays them out and `(placed)` where
/// WebVTT cue settings do, and where each picture is, in percent.
fn showing(cx: &mut App) -> Vec<String> {
    let Some(view) = players(cx).into_iter().next() else {
        return Vec::new();
    };
    let showing = view.read(cx).player().subtitles();
    let mut shown = Vec::new();
    for cue in showing.iter() {
        shown.extend(cue.texts.iter().map(|text| {
            let how = if text.styled.is_some() {
                " (styled)"
            } else if text.cue_box.is_some() {
                " (placed)"
            } else {
                ""
            };
            format!("{}{how}", text.text)
        }));
        shown.extend(cue.bitmaps.iter().map(|bitmap| {
            let [left, top, ..] = bitmap.rect.map(|at| (at * 100.0).round());
            format!("a picture at {left}%, {top}%")
        }));
    }
    shown
}

fn player_state(cx: &mut App, state: impl Fn(&Block, &App) -> bool) -> bool {
    players(cx)
        .first()
        .is_some_and(|view| state(view.read(cx), cx))
}

/// Change the first block's player.
fn with_player<R>(
    cx: &mut AsyncApp,
    change: impl FnOnce(&mut Block, &mut gpui::Context<Block>) -> R,
) -> Result<R, String> {
    cx.update(|cx| {
        let view = players(cx).into_iter().next().ok_or("no block")?;
        Ok(view.update(cx, change))
    })
    .map_err(|_| "the app went away".to_string())?
}

fn in_front(cx: &App) -> Result<PlayerWindowHandle, String> {
    api::front_window(cx).ok_or_else(|| "no window".to_string())
}

/// The window's blocks' players, in order.
fn players(cx: &App) -> Vec<Entity<Block>> {
    in_front(cx)
        .ok()
        .and_then(|window| window.read(cx).ok())
        .map_or(Vec::new(), |player_window| player_window.all_blocks())
}

/// Press `key` in the window, as typed on the keyboard. Through the
/// window, not its root view, which the key's action may update.
fn press(cx: &mut AsyncApp, key: &str) -> Result<(), String> {
    let window = cx
        .update(|cx| in_front(cx))
        .map_err(|_| "the app went away")??;
    press_in(cx, window.into(), key)
}

/// Press `key` in the window in front, which may not be the player's.
fn press_in_front(cx: &mut AsyncApp, key: &str) -> Result<(), String> {
    let window = cx
        .update(|cx| cx.active_window())
        .map_err(|_| "the app went away")?
        .ok_or("no window is in front")?;
    press_in(cx, window, key)
}

fn press_in(cx: &mut AsyncApp, window: AnyWindowHandle, key: &str) -> Result<(), String> {
    let keystroke = Keystroke::parse(key).map_err(|err| format!("the key {key}: {err}"))?;
    window
        .update(cx, |_, window, cx| {
            window.dispatch_keystroke(keystroke, cx);
        })
        .map_err(|_| "the window went away".to_string())
}

/// Press the first key Settings give `command`, by its id.
fn press_for(cx: &mut AsyncApp, command: &str) -> Result<(), String> {
    let key = cx
        .update(|cx| crate::hotkeys::keys(command, cx).first().cloned())
        .map_err(|_| "the app went away")?
        .ok_or_else(|| format!("{command} has no key"))?;
    press(cx, &key)
}

/// Wait until `done`, for up to `WAIT`.
async fn wait_for(
    cx: &mut AsyncApp,
    what: &str,
    mut done: impl FnMut(&mut App) -> bool,
) -> Result<(), String> {
    let deadline = Instant::now() + WAIT;
    loop {
        if cx.update(&mut done).map_err(|_| "the app went away")? {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!("waited {WAIT:?} for {what}"));
        }
        sleep(cx, POLL).await;
    }
}

async fn sleep(cx: &AsyncApp, duration: Duration) {
    cx.background_executor().timer(duration).await;
}
