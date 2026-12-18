//! What the tests share: JSON of any shape for properties (`values`),
//! and driving the app's windows in `#[gpui::test]`s, as someone at the
//! screen would: find what's shown by its `debug_selector`, click it,
//! press keys, and wait for files to open. gpui's test platform draws
//! nothing, so tests check what happens and where things are, not pixels.
//! Files decode on threads of their own, outside gpui's test executor: a
//! test waiting for them looks again each time one changes something
//! (`changes`), with no deadline. Media is made with the `ffmpeg` tool
//! (`ffmpeg`), as the stream server's tests make theirs.

mod changes;
mod keys;
pub mod sources;
mod tests;
mod values;

pub use changes::{
    Count, Ending, Gate, HoldingBack, Work, changed, changed_since, changes, changes_here,
    holds_back, until,
};

pub use keys::{lit, open_tabbed, ringed, tab_to};
pub use stream_server::testing::ffmpeg;
pub use values::{json, key, keys_in};

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::{Child, Output};
use std::sync::{Once, OnceLock};
use std::time::Duration;

use gpui::{
    Bounds, Entity, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    Pixels, Point, ScrollDelta, ScrollWheelEvent, SharedString, TestAppContext, VisualTestContext,
    point, px,
};

use crate::app;
use crate::app::about::AboutView;
use crate::block::{Block, BlockView};
use crate::media::tests::made::{made_from, media};
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::settings::window::SettingsView;
use crate::ui::fade::Fades;
use crate::ui::theme::layout::WINDOW_SIZE;

/// A file in `tests/fixtures`.
pub fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// A copy of tone.m4a in a folder of its own, `folder`, with a small
/// cover.png beside it, wider than tall: red on its left half and blue on
/// its right.
pub fn sound_with_a_cover(folder: &str) -> PathBuf {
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
        .flat_map(|x| {
            if x < width / 2 {
                [220, 40, 40]
            } else {
                [40, 40, 220]
            }
        })
        .collect();
    writer.write_image_data(&texels).unwrap();
    path
}

/// One of FFmpeg's samples of subtitles (`fate-suite.ffmpeg.org/sub`),
/// where it's been put in `ignore/subtitles`, as they're FFmpeg's to give
/// out; none, said so, where it hasn't.
pub fn sample(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("ignore/subtitles")
        .join(name);
    let there = path.is_file();
    if !there {
        skipped::skip(
            skipped::Need::Assets,
            &format!("{name} isn't in ignore/subtitles"),
        );
    }
    there.then_some(path)
}

/// A file put in `ignore/`, as big or someone else's to give out, where
/// it has been; none, said so, where it hasn't.
pub fn ignored(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("ignore")
        .join(name);
    let there = path.is_file();
    if !there {
        skipped::skip(skipped::Need::Assets, &format!("{name} isn't in ignore"));
    }
    there.then_some(path)
}

/// A video over a minute long, one of the Dolby Vision samples in
/// `ignore/`, where it's been put.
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

/// An episode, `1.mkv` in `folder` of the media made for tests, in the
/// chapters of `EPISODE_CHAPTERS`.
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

/// Two episodes in a folder of their own: the first, an `episode`, and the
/// second, without chapters.
pub fn episodes() -> (PathBuf, PathBuf) {
    let second = media(
        "episodes/2.mkv",
        &["-f", "lavfi", "-i", EPISODE_PICTURE, "-c:v", "libx264"],
    );
    (episode("episodes"), second)
}

/// The app as it starts (default settings, silent audio), and its first
/// window, empty and in front.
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

/// A window playing a sound with a cover beside it, made in `folder`
/// (`sound_with_a_cover`), once its cover shows, and its block.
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
                player_window.players().first().cloned()
            })
            .unwrap()
    };
    wait_until(&mut cx, |cx| {
        block(cx).is_some_and(|block| block.read_with(cx, |block, _| block.cover().is_some()))
    });
    let block = block(&cx).unwrap();
    (window, cx, block)
}

/// Open the Settings window and bring it to the front.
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

/// Open the About window and bring it to the front.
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

/// Run what's ready until `done`, looked at now and again after each
/// change (`changes`), however long the machine takes. What never comes
/// holds the test till its job runs out of time.
pub fn wait_until(cx: &mut TestAppContext, done: impl FnMut(&mut TestAppContext) -> bool) {
    wait(cx, done);
}

/// How `child` ended, and what it wrote, what's ready run meanwhile, so
/// the app answers what the child asks of it. Its end is a change
/// (`Ending`): the app's last may come before it.
pub fn ended(cx: &mut TestAppContext, child: Child) -> Output {
    let ending = Ending::of(child);
    let mut output = None;
    wait_until(cx, |_| {
        output = ending.output();
        output.is_some()
    });
    output.expect("ended")
}

/// As `wait_until`, given the window, to look at what it draws.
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
        changed_since(seen);
    }
}

/// Count a task of a test that another thread wakes, a socket's or a
/// channel's, as a change: the test runs it once it runs what's ready.
fn hear_tasks_woken() {
    static HEARD: Once = Once::new();
    HEARD.call_once(|| gpui::TestDispatcher::on_task_from_another_thread(changed));
}

/// Draw the window as it is now: what a file says once it opens, say,
/// doesn't draw it again by itself.
fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// Whether every block in `window` set to play has started, `count` of
/// them: ticking each, as the window does while it doesn't draw, which
/// the test platform does only when asked. One set to play starts once
/// what it plays from is there.
pub fn all_started(window: PlayerWindowHandle, count: usize, cx: &mut TestAppContext) -> bool {
    tick(window, cx);
    window
        .read_with(cx, |player_window, cx| {
            let players = player_window.players();
            players.len() == count && players.iter().all(|block| block.read(cx).has_started())
        })
        .unwrap()
}

/// The app's clock, a step on, as tests play: the app ticks its players,
/// which play on once they have what they need.
pub const STEP: Duration = Duration::from_millis(100);

/// What a test moves the app's clock in: the app, or a window of it.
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

/// Let what plays play on until `done`, the app's clock moving a `STEP`
/// at a time once what plays has what's due (`step_clock`); whether it
/// was done in 10 seconds of it.
pub fn play_until<C: Steps>(cx: &mut C, mut done: impl FnMut(&mut C) -> bool) -> bool {
    for _ in 0..100 {
        step_clock(cx.app(), STEP);
        if done(cx) {
            return true;
        }
    }
    false
}

/// Let what plays play on for `steps` of the app's clock, a second all
/// told for 10.
pub fn play_on(cx: &mut TestAppContext, steps: usize) {
    for _ in 0..steps {
        step_clock(cx, STEP);
    }
}

/// Move the app's clock on by `by`, as it moves between a display's
/// frames, once every player in its windows has what's due now
/// (`caught_up`): however long the machine takes to decode, none of it
/// shows in what plays. Their decoders look again at the time, and the
/// sound of `by` is mixed.
pub fn step_clock(cx: &mut TestAppContext, by: Duration) {
    caught_up(cx, by);
    cx.executor().advance_clock(by);
    crate::media::clock::executor_moved();
    // Heard meanwhile, as an output playing nowhere hears it.
    cx.update(|cx| crate::audio::AudioEngine::mix_for(by, cx));
    cx.run_until_parked();
}

/// Once every player in the app's windows, and each one a block opened
/// ahead, has what's due now and the sound of the `next` of the app's
/// time, or failed, their blocks ticked meanwhile as their windows tick
/// them.
pub fn caught_up(cx: &mut TestAppContext, next: Duration) {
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
                    (player_window.players().iter()).all(|block| {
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
        changed_since(seen);
    }
}

/// Tick every block in `window`, as the window does while it doesn't
/// draw, which the test platform does only when asked.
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

/// What draws `block` in `window`.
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

/// So long that a fade is still well on its way some while after it sets
/// off, and so short that it's done a moment later (`faded`).
pub const SLOWLY: Duration = Duration::from_secs(60);
pub const QUICKLY: Duration = Duration::from_millis(20);
/// A moment by the window's clock: what sets off `SLOWLY` gets a little of
/// the way in it.
pub const A_MOMENT: Duration = Duration::from_millis(100);

/// Fade the app's panels, menus and tooltips `over` that long each way,
/// from the next time each sets off.
pub fn fade_over(cx: &mut VisualTestContext, over: Duration) {
    cx.update(|_, cx| Fades::both(over).set(cx));
}

/// Fades set off `QUICKLY` done, as the window's clock moves on past them.
pub fn faded(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(QUICKLY * 3);
    draw(cx);
}

/// How far in what's drawn at `at` is: the opacity of the topmost backdrop
/// painted there (a Glass panel's), 0 where none is.
pub fn opacity_at(cx: &mut VisualTestContext, at: Point<Pixels>) -> f32 {
    draw(cx);
    cx.update(|window, _| window.painted_backdrops())
        .into_iter()
        .rev()
        .find(|(bounds, _)| bounds.contains(&at))
        .map_or(0., |(_, style)| style.opacity)
}

/// Where the element tagged `selector` is drawn.
pub fn find(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    draw(cx);
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("nothing on screen is tagged {selector:?}"))
}

/// Whether anything tagged `selector` is drawn.
pub fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    draw(cx);
    cx.debug_bounds(selector).is_some()
}

/// Whether `window` takes the keys, no sheet over it taking them.
pub fn takes_keys(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> bool {
    window
        .update(cx, |player_window, window, _| {
            player_window.takes_keys(window)
        })
        .unwrap()
}

/// Each line of text drawn, as it reads (cut short with "…" where it
/// didn't fit), and where.
pub fn painted(cx: &mut VisualTestContext) -> Vec<(SharedString, Bounds<Pixels>)> {
    draw(cx);
    cx.update(|window, _| window.painted_text())
}

/// What the tooltip of the element tagged `selector` says, a line each,
/// once the mouse has rested on it as long as gpui waits to show one;
/// nothing if it has none.
pub fn tooltip(cx: &mut VisualTestContext, selector: &'static str) -> Vec<String> {
    hover(cx, selector);
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    let Some(tooltip) = shows(cx, "tooltip").then(|| find(cx, "tooltip")) else {
        return Vec::new();
    };
    painted(cx)
        .into_iter()
        .filter(|(_, at)| tooltip.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect()
}

/// That the button tagged `button` says `says` but not over the menu it
/// opens, which shows `row`, however the menu opens: clicked before its
/// tooltip shows, which then never does, nor as the mouse rests on it
/// under the menu; or opened by `open` (`false` closes it) while its
/// tooltip shows, which takes it away till the menu closes.
pub fn says_nothing_over_its_menu(
    cx: &mut VisualTestContext,
    button: &'static str,
    row: &'static str,
    says: &[&str],
    open: impl Fn(&mut VisualTestContext, bool),
) {
    let wait = |cx: &mut VisualTestContext, ms| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    hover(cx, button);
    wait(cx, 500);
    let at = find(cx, button).center();
    cx.simulate_click(at, Modifiers::none());
    assert!(shows(cx, row), "{button}'s menu opens");
    wait(cx, 1100);
    assert!(
        !shows(cx, "tooltip"),
        "{button}: not once it would have shown"
    );
    cx.simulate_mouse_move(at + point(px(2.), px(0.)), None, Modifiers::none());
    wait(cx, 1100);
    assert!(!shows(cx, "tooltip"), "{button}: nor as the mouse rests");

    open(cx, false);
    assert_eq!(tooltip(cx, button), says, "{button}: closed, it says");
    open(cx, true);
    assert!(shows(cx, row));
    assert!(!shows(cx, "tooltip"), "{button}: gone as its menu opens");
    open(cx, false);
    cx.simulate_mouse_move(at + point(px(2.), px(0.)), None, Modifiers::none());
    assert_eq!(tooltip(cx, button), says, "{button}: back once it closes");
}

/// Whether the menu row tagged `selector` is checked: drawn with a ✓.
pub fn checked(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let row = find(cx, selector);
    painted(cx).into_iter().any(|(text, bounds)| {
        let middle = bounds.center().y;
        text == "✓" && row.origin.y <= middle && middle <= row.bottom()
    })
}

/// Scroll what's under the element tagged `selector` with the wheel, a
/// little at a time, until all of it is in the window.
pub fn scroll_to(cx: &mut VisualTestContext, selector: &'static str) {
    let height = cx.update(|window, _| window.viewport_size().height);
    for _ in 0..50 {
        let bounds = find(cx, selector);
        if bounds.bottom() <= height {
            return;
        }
        cx.simulate_event(ScrollWheelEvent {
            position: point(bounds.center().x, height / 2.0),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
            ..ScrollWheelEvent::default()
        });
        cx.run_until_parked();
    }
    panic!("{selector:?} doesn't scroll into the window");
}

/// Scroll what's in the middle of the window back to its top.
pub fn scroll_to_top(cx: &mut VisualTestContext) {
    let size = cx.update(|window, _| window.viewport_size());
    cx.simulate_event(ScrollWheelEvent {
        position: point(size.width / 2.0, size.height / 2.0),
        delta: ScrollDelta::Pixels(point(px(0.0), size.height * 100.0)),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
}

/// Move the mouse to the middle of the element tagged `selector`.
pub fn hover(cx: &mut VisualTestContext, selector: &'static str) {
    let at = find(cx, selector).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

/// Click the middle of the element tagged `selector`, the mouse moving
/// there first, as it does.
pub fn click(cx: &mut VisualTestContext, selector: &'static str) {
    hover(cx, selector);
    let at = find(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
}

/// Right-click the middle of the element tagged `selector`, the mouse
/// moving there first, as it does.
pub fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    hover(cx, selector);
    let at = find(cx, selector).center();
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Right,
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Right,
        click_count: 1,
    });
}

/// Double-click the middle of the element tagged `selector`: a click, then
/// one the system counts as the second.
pub fn double_click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = find(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
    });
}

/// Press the middle of the element tagged `selector` and, with the
/// button down, move the mouse by `by`, a few steps at a time as a mouse
/// goes, and let go there.
pub fn drag_by(cx: &mut VisualTestContext, selector: &'static str, by: Point<Pixels>) {
    let from = find(cx, selector).center();
    drag_from(cx, from, by);
}

/// Press at `from`, the mouse moving there first, and, with the button
/// down, move the mouse by `by`, a few steps at a time as a mouse goes,
/// and let go there.
pub fn drag_from(cx: &mut VisualTestContext, from: Point<Pixels>, by: Point<Pixels>) {
    let at = hold_from(cx, from, by);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}

/// As `drag_from`, but holding the button down at the end: where the
/// mouse is, to let go there.
pub fn hold_from(
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    by: Point<Pixels>,
) -> Point<Pixels> {
    const STEPS: u8 = 4;
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let mut at = from;
    for step in 1..=STEPS {
        let share = f32::from(step) / f32::from(STEPS);
        at = point(from.x + by.x * share, from.y + by.y * share);
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    cx.run_until_parked();
    at
}

/// Drag the middle of the element tagged `from` to the middle of the one
/// tagged `to`.
pub fn drag(cx: &mut VisualTestContext, from: &'static str, to: &'static str) {
    let by = find(cx, to).center() - find(cx, from).center();
    drag_by(cx, from, by);
}

/// Press keys, as gpui writes them: "secondary-w" is ⌘W on macOS and
/// Ctrl+W elsewhere; "m", then "space", is "m space". Each is let go
/// before the next is pressed, as a keyboard does.
pub fn press(cx: &mut VisualTestContext, keys: &str) {
    let window = cx.update(|window, _| window.window_handle());
    for key in keys.split_whitespace() {
        cx.simulate_keystrokes(key);
        // Unless it closed the window.
        if cx.windows().contains(&window) {
            let keystroke = Keystroke::parse(key).expect("a key as gpui writes it");
            cx.simulate_event(KeyUpEvent { keystroke });
        }
    }
}

/// Keep the errors logged on this thread from now on, for `errors_logged`
/// to return: a test's own, each test running on a thread of its own.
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

/// The errors logged on this thread since `keep_errors`.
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
