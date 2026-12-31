//! Helpers for the tests of the app.
//!
//! They start the app, open windows and files in it, and play files. The
//! helpers of `ui::testing` find elements by their `debug_selector`, click
//! them and press keys, as a user does. The test platform of gpui draws
//! nothing, so tests examine what happens and where elements are, and not
//! pixels.
//!
//! # Waiting
//!
//! Files decode on their own threads, outside the test executor of gpui. A
//! test that waits for them ([`wait_until`]) tries again after each change
//! that a thread reports ([`changed`]). It has no deadline, so a slow machine
//! does not make it fail.
//!
//! # Test data
//!
//! Media for tests comes from `tests/fixtures` ([`fixture`]), from the folder
//! `ignore` ([`ignored`]), or from FFmpeg, which makes it (`media::testing`).
//! [`json`] generates JSON values for property tests.

pub mod sources;
mod tests;
mod values;

pub use test_hooks::testing::{
    Ending, Gate, changed, changes, changes_here, until, wait_for_change,
};
pub use ui::testing::{
    A_MOMENT, HANDLES, QUICKLY, SLOWLY, assert_buttons_in_place, assert_tooltip_hidden_over_menu,
    checked, click, decorated, double_click, drag, drag_by, drag_from, draw, fade_over, find,
    finish_quick_fades, handles_shown, hold_from, hover, lit, opacity_at, painted, press,
    right_click, ringed, scroll_to, scroll_to_top, shows, tab_to, tooltip,
};
pub use values::{json, key, keys_in};

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::{Child, Output};
use std::sync::{Arc, Once, OnceLock};
use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};

use crate::app;
use crate::app::about::AboutView;
use crate::block::{Block, BlockView};
use crate::cast::fake::FakeTarget;
use crate::cast::{Casting, Device, Shows};
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::settings_window::SettingsView;
use media::testing::made::{made_from, media};
use ui::theme::layout::WINDOW_SIZE;

/// Returns the path of a file in `tests/fixtures`.
pub fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Makes a video without sound, and returns its path.
pub fn silent_clip() -> PathBuf {
    let clip = fixture("clip.mp4");
    media(
        "clip-silent.mp4",
        &["-i", clip.to_str().unwrap(), "-an", "-c", "copy"],
    )
}

/// Makes a sound file of two seconds in 5.1, with a tone in its center channel,
/// and returns its path.
pub fn surround_sound() -> PathBuf {
    media(
        "surround.m4a",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-ac",
            "6",
            "-c:a",
            "aac",
        ],
    )
}

/// Makes a folder with a sound file and a cover image, and returns the path of
/// the sound file.
///
/// The sound is a copy of `tone.m4a`. The image is `cover.png`, 48 by 32
/// pixels, with a red left half and a blue right half.
pub fn sound_with_a_cover(folder: &str) -> PathBuf {
    sound_with_a_cover_of(folder, [[220, 40, 40], [40, 40, 220]])
}

/// Makes the same folder as [`sound_with_a_cover`], but with other colors.
///
/// The colors of the left and the right half of the cover are red, green and
/// blue, from 0 to 255.
pub fn sound_with_a_cover_of(folder: &str, [left, right]: [[u8; 3]; 2]) -> PathBuf {
    let folder = crate::files::test_folder(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("tone.m4a");
    std::fs::copy(fixture("tone.m4a"), &path).unwrap();
    let file = std::fs::File::create(folder.join("cover.png")).unwrap();
    let (width, height) = (48, 32);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let texels: Vec<u8> = (0..height)
        .flat_map(|_| 0..width)
        .flat_map(|x| if x < width / 2 { left } else { right })
        .collect();
    writer.write_image_data(&texels).unwrap();
    path
}

/// Returns the path of a file in the folder `ignore`, or `None` if it is not
/// there.
///
/// This folder is not in the repository. It holds files that are too large to
/// share, or that belong to others. If the file is missing, the call reports
/// that the test is skipped.
pub fn ignored(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("ignore")
        .join(name);
    let there = path.is_file();
    if !there {
        test_skipped::skip(
            test_skipped::Need::Assets,
            &format!("{name} isn't in ignore"),
        );
    }
    there.then_some(path)
}

/// Returns the path of a video that is longer than a minute, or `None` if it
/// is not in the folder `ignore`.
pub fn long_video() -> Option<PathBuf> {
    ignored("DV FEL Test DT DL P7 CMV4.0 4000nits v3.mp4")
}

/// An episode's chapters: an intro to 1 s, its story, and credits from 2 s
/// to its end at 6 s.
const EPISODE_CHAPTERS: &str = ";FFMETADATA1\n\
    [CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=Intro\n\
    [CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=2000\ntitle=Story\n\
    [CHAPTER]\nTIMEBASE=1/1000\nSTART=2000\nEND=6000\ntitle=Credits\n";

const EPISODE_PICTURE: &str = "testsrc=size=160x120:rate=25:duration=6";

/// Makes an episode, a video of 6 seconds with chapters, and returns its path.
///
/// The chapters are Intro from 0 seconds, Story from 1 second, and Credits
/// from 2 seconds. The file is `1.mkv` in `folder`, in the folder for media
/// that tests make.
pub fn episode(folder: &str) -> PathBuf {
    made_from(
        "ffmpeg",
        &format!("{folder}/1.mkv"),
        &[("chapters.txt", EPISODE_CHAPTERS)],
        &[
            "-f",
            "lavfi",
            "-i",
            EPISODE_PICTURE,
            "-i",
            "chapters.txt",
            "-map",
            "0",
            "-map_chapters",
            "1",
            "-c:v",
            "libx264",
        ],
    )
}

/// Makes two episodes in the same folder, and returns their paths. Only the
/// first has chapters.
pub fn episodes() -> (PathBuf, PathBuf) {
    let second = media(
        "episodes/2.mkv",
        &["-f", "lavfi", "-i", EPISODE_PICTURE, "-c:v", "libx264"],
    );
    (episode("episodes"), second)
}

/// Starts the app with default settings and without sound output, and opens an
/// empty window in front.
pub fn start(cx: &mut TestAppContext) -> (PlayerWindowHandle, VisualTestContext) {
    cx.update(app::set_up_for_tests);
    let window = cx
        .update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .expect("opening a window");
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    // The test platform doesn't bring new windows to the front.
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    (window, visual)
}

/// Opens a window with `clip.mp4`, and casts it to a fake TV. Returns after
/// the TV gets its first call.
///
/// The values are the window, its context, the block, the fake target and the
/// TV.
pub fn casting_a_clip(
    cx: &mut TestAppContext,
) -> (
    PlayerWindowHandle,
    VisualTestContext,
    Entity<Block>,
    FakeTarget,
    Device,
) {
    let (window, mut cx) = start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    wait_until(&mut cx, |cx| tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    wait_until(&mut cx, |_| !fake.screen(&tv).lock().calls.is_empty());
    (window, cx, block, fake, tv)
}

/// Opens a window that plays a sound file with a cover image beside it.
/// Returns after the block has its cover.
///
/// `folder` is the folder to make for the files, as [`sound_with_a_cover`]
/// does.
pub fn playing_with_a_cover(
    cx: &mut TestAppContext,
    folder: &str,
) -> (PlayerWindowHandle, VisualTestContext, Entity<Block>) {
    let (window, mut cx) = start(cx);
    let path = sound_with_a_cover(folder);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![path], cx)
        })
        .unwrap();
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    wait_until(&mut cx, |cx| {
        block(cx).is_some_and(|block| block.read_with(cx, |block, _| block.cover().is_some()))
    });
    let block = block(&cx).unwrap();
    (window, cx, block)
}

/// Opens the Settings window, and brings it to the front.
pub fn open_settings(cx: &mut VisualTestContext) -> VisualTestContext {
    cx.update(|_, cx| SettingsView::open_window(cx));
    cx.run_until_parked();
    let handle = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<SettingsView>())
        .expect("a Settings window");
    let mut settings = VisualTestContext::from_window(handle.into(), cx);
    settings.update(|window, _| window.activate_window());
    settings.run_until_parked();
    settings
}

/// Opens the About window, and brings it to the front.
pub fn open_about(cx: &mut VisualTestContext) -> VisualTestContext {
    cx.update(|_, cx| AboutView::open_window(cx));
    cx.run_until_parked();
    let handle = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<AboutView>())
        .expect("an About window");
    let mut about = VisualTestContext::from_window(handle.into(), cx);
    about.update(|window, _| window.activate_window());
    about.run_until_parked();
    about
}

/// Runs the app until `done` returns `true`.
///
/// It calls `done` at once, and again after each change that a thread reports.
/// There is no deadline. If the change never comes, the test does not end.
pub fn wait_until(cx: &mut TestAppContext, done: impl FnMut(&mut TestAppContext) -> bool) {
    wait(cx, done);
}

/// Runs the app until the process `child` ends, and returns its exit status
/// and output.
///
/// The app can answer requests of the process in the meantime.
pub fn wait_for_exit(cx: &mut TestAppContext, child: Child) -> Output {
    let ending = Ending::of(child);
    let mut output = None;
    wait_until(cx, |_| {
        output = ending.output();
        output.is_some()
    });
    output.expect("ended")
}

/// Runs the app in the same way as [`wait_until`], but gives `done` the
/// context of a window.
pub fn wait_in_window(
    cx: &mut VisualTestContext,
    done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    wait(cx, done);
}

fn wait<C: Steps>(cx: &mut C, mut done: impl FnMut(&mut C) -> bool) {
    hear_tasks_woken();
    loop {
        let seen = changes();
        cx.app().run_until_parked();
        if done(cx) {
            return;
        }
        wait_for_change(seen);
    }
}

/// Count a task of a test that another thread wakes, a socket's or a
/// channel's, as a change: the test runs it once it runs what's ready.
fn hear_tasks_woken() {
    static HEARD: Once = Once::new();
    HEARD.call_once(|| gpui::TestDispatcher::on_task_from_another_thread(changed));
}

/// Ticks the blocks of `window`, and returns `true` if there are `count`
/// blocks and all of them started to play.
///
/// A block starts to play when it has the first data from its file. A window
/// ticks its blocks when it draws, but the test platform draws only on
/// request.
pub fn tick_and_check_started(
    window: PlayerWindowHandle,
    count: usize,
    cx: &mut TestAppContext,
) -> bool {
    tick(window, cx);
    window
        .read_with(cx, |player_window, cx| {
            let players = player_window.all_blocks();
            players.len() == count && players.iter().all(|block| block.read(cx).has_started())
        })
        .unwrap()
}

/// The time by which [`play_until`] and [`play_on`] move the clock of the app
/// in each step.
pub const STEP: Duration = Duration::from_millis(100);

/// A context whose app clock a test can move: that of the app, or that of a
/// window.
pub trait Steps {
    fn app(&mut self) -> &mut TestAppContext;
}

impl Steps for TestAppContext {
    fn app(&mut self) -> &mut TestAppContext {
        self
    }
}

impl Steps for VisualTestContext {
    fn app(&mut self) -> &mut TestAppContext {
        self
    }
}

/// Plays until `done` returns `true`, for at most 10 seconds of the app clock.
///
/// It moves the clock in steps of [`STEP`], and calls `done` after each.
/// Returns `false` if the 10 seconds passed.
pub fn play_until<C: Steps>(cx: &mut C, mut done: impl FnMut(&mut C) -> bool) -> bool {
    for _ in 0..100 {
        step_clock(cx.app(), STEP);
        if done(cx) {
            return true;
        }
    }
    false
}

/// Plays like [`play_until`], but calls `done` as soon as the sound of a step
/// is mixed, before the app runs anything.
///
/// Use it for a state that ends when a block ticks. A thread of a player can
/// make a block tick after each step.
pub fn mix_until<C: Steps>(cx: &mut C, mut done: impl FnMut(&mut C) -> bool) -> bool {
    for _ in 0..100 {
        mix_step(cx.app(), STEP);
        if done(cx) {
            return true;
        }
        cx.app().run_until_parked();
    }
    false
}

/// Plays for a number of steps of [`STEP`]. Ten steps are one second.
pub fn play_on(cx: &mut TestAppContext, steps: usize) {
    for _ in 0..steps {
        step_clock(cx, STEP);
    }
}

/// Moves the clock of the app by `by`, after every player has the frames and
/// the sound for that time.
///
/// The speed of the machine therefore does not change what plays. The call
/// also mixes the sound for that time.
pub fn step_clock(cx: &mut TestAppContext, by: Duration) {
    mix_step(cx, by);
    cx.run_until_parked();
}

/// Moves the clock like [`step_clock`], but runs nothing of the app once the
/// sound is mixed.
fn mix_step(cx: &mut TestAppContext, by: Duration) {
    wait_until_caught_up(cx, by);
    cx.executor().advance_clock(by);
    media::clock::executor_moved();
    // Heard meanwhile, as an output playing nowhere hears it.
    cx.update(|cx| crate::audio::AudioEngine::mix_for(by, cx));
}

/// Waits until every player has the frame that is due now, and the sound for
/// the duration `next`.
///
/// It ticks the blocks while it waits. It also waits for the files that blocks
/// opened in advance. A player that failed does not count.
pub fn wait_until_caught_up(cx: &mut TestAppContext, next: Duration) {
    hear_tasks_woken();
    loop {
        let seen = changes();
        cx.run_until_parked();
        let windows: Vec<_> = (cx.windows().into_iter())
            .filter_map(PlayerWindowHandle::of)
            .collect();
        for window in &windows {
            tick(*window, cx);
        }
        let due = windows.iter().all(|window| {
            window
                .read_with(cx, |player_window, cx| {
                    (player_window.all_blocks().iter()).all(|block| {
                        let block = block.read(cx);
                        // And what it opened ahead, to go on to.
                        block.player().has_what_is_due(next)
                            && (block.opened_ahead())
                                .is_none_or(|(_, ahead, _)| ahead.has_what_is_due(next))
                    })
                })
                .unwrap()
        });
        if due {
            return;
        }
        wait_for_change(seen);
    }
}

/// Ticks every block in `window`, as a window does while it is hidden.
///
/// Tests need this, because the test platform draws only on request.
pub fn tick(window: PlayerWindowHandle, cx: &mut TestAppContext) {
    window
        .view()
        .update(cx, |view, _, cx| {
            for view in view.views() {
                view.update(cx, |view, cx| view.background_tick(cx));
            }
        })
        .unwrap();
}

/// Returns the view that draws `block` in `window`.
pub fn view_of(
    window: PlayerWindowHandle,
    block: &Entity<Block>,
    cx: &VisualTestContext,
) -> Entity<BlockView> {
    window
        .view()
        .read_with(cx, |view, _| view.view_of(block))
        .unwrap()
        .expect("the block is in the window")
}

/// Returns `true` if `window` gets the keys, and no sheet over it takes them.
pub fn takes_keys(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> bool {
    window
        .update(cx, |player_window, window, _| {
            player_window.takes_keys(window)
        })
        .unwrap()
}

/// Starts to keep the errors that this thread logs, for [`errors_logged`]. It
/// removes those from before.
///
/// Each test runs on its own thread, so a test sees only its own errors.
///
/// # Panics
///
/// Panics if another logger is set.
pub fn keep_errors() {
    static KEEPS: OnceLock<bool> = OnceLock::new();
    let keeps = KEEPS.get_or_init(|| {
        let set = log::set_logger(&ErrorKeeper).is_ok();
        log::set_max_level(log::LevelFilter::Error);
        set
    });
    assert!(keeps, "another logger was set");
    KEPT.with_borrow_mut(|kept| *kept = Some(Vec::new()));
}

/// Returns the errors that this thread logged since [`keep_errors`].
pub fn errors_logged() -> Vec<String> {
    KEPT.with_borrow(|kept| kept.clone().unwrap_or_default())
}

thread_local! {
    /// The errors logged on this thread, while they're kept.
    static KEPT: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

struct ErrorKeeper;

impl log::Log for ErrorKeeper {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Error
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            KEPT.with_borrow_mut(|kept| {
                if let Some(kept) = kept {
                    kept.push(record.args().to_string());
                }
            });
        }
    }

    fn flush(&self) {}
}
