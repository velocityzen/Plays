//! A player window driven as someone at the screen would, on gpui's
//! test platform (see `crate::testing`).

mod blocks;
mod blocks_from_the_keyboard;
mod casting;
mod casting_to_airplay;
mod casting_to_chromecast;
mod casting_to_chromecast_hardware;
mod casting_to_dlna;
mod casting_to_roon;
mod commands;
mod controls;
mod cues;
mod dragging;
mod drawing;
mod events;
mod every_window;
mod inspect;
mod languages;
mod letting_go;
mod mouse_view;
mod over_video;
mod player_window;
pub(super) mod playlist;
mod sound_files;
mod sound_to_airplay;
mod sound_to_bluetooth;
mod windows;

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyWindowHandle, AppContext, Background, Bounds, Entity, EntityId, ExternalPaths,
    FileDropEvent, FullscreenStyle, Modifiers, MouseButton, Pixels, TestAppContext,
    VisualTestContext, linear_color_stop, linear_gradient, point, px, size,
};

use super::fit::FIT_POLL;
use super::place::Place;
use super::player_window_view::{Ticking, drop_glow_edges};
use super::{PlayerWindow, TOOLBAR_SPACE, toolbar_space};
use crate::api::Run;
use crate::api::commands::window::show_on_screen;
use crate::api::{self, Invocation};
use crate::block::Block;
use crate::pip::PipEvent;
use crate::player_window::PlayerWindowHandle;
use crate::screens::blackout::POLL as BLACKOUT_POLL;
use crate::screens::{self, blackout};
use crate::settings::{ControlsVisibility, FloatOnTop, FullScreen, PanelLook, Save, Settings};
use crate::settings_window::SettingsView;
use crate::testing::{
    self, click, double_click, find, fixture, hover, press, shows, view_of, wait_until,
};
use crate::time::Seconds;
use media::Source;
use media::tracks::TrackKind;
use ui::theme::layout::{
    AUDIO_WINDOW_SIZE, BLOCK_GAP, DROP_GLOW, LOGO_MAX, LOGO_SCALE, WINDOW_GAP, WINDOW_MIN_SIZE,
    WINDOW_SIZE,
};
use ui::theme::motion::QUICK;
use ui::theme::{Theme, backdrop};

/// The lines of text drawn in the element tagged `selector`.
pub(super) fn drawn_in(cx: &mut VisualTestContext, selector: &'static str) -> Vec<String> {
    let bounds = find(cx, selector);
    testing::painted(cx)
        .into_iter()
        .filter(|(_, at)| bounds.contains(&at.origin))
        .map(|(text, _)| text.to_string())
        .collect()
}

/// Open `files` into `window`, and wait until every one of them has
/// opened, and, with `playing`, is playing.
pub(super) fn open(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    files: &[&str],
    playing: bool,
) {
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    wait_until(cx, |cx| {
        let known = window
            .read_with(cx, |player_window, cx| {
                player_window.blocks().len() == files.len()
                    && player_window.blocks().iter().all(|block| {
                        let player = block.read(cx).player();
                        player.is_known() && player.subtitles_settled()
                    })
            })
            .unwrap();
        known && (!playing || testing::tick_and_check_started(window, files.len(), cx))
    });
}

/// Where the block in front is in the window's order.
pub(super) fn in_front(window: PlayerWindowHandle, cx: &VisualTestContext) -> Option<usize> {
    window
        .read_with(cx, |player_window, _| {
            let front = player_window.active_block().map(|block| block.entity_id());
            (player_window.blocks().iter()).position(|block| Some(block.entity_id()) == front)
        })
        .unwrap()
}

/// Maximize `block`, or put it back, as its maximize button does
/// (`block.zoom`).
fn zoom(block: &Entity<Block>, cx: &mut VisualTestContext) {
    let name = block.read_with(cx, |view, _| view.id().to_string());
    // Outside the window's update, as a deferred command runs.
    TestAppContext::update(cx, |cx| {
        api::run(Invocation::new("block.zoom").on_block(name), cx)
    })
    .unwrap();
}

/// The blocks' players, in order: (block, playing, muted).
fn players(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<(EntityId, bool, bool)> {
    window
        .read_with(cx, |player_window, cx| {
            player_window
                .blocks()
                .iter()
                .map(|block| {
                    let player = block.read(cx).player();
                    (block.entity_id(), player.is_playing(), player.is_muted())
                })
                .collect()
        })
        .unwrap()
}

#[gpui::test]
fn opens_a_file_in_a_block_and_fits_the_window_to_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let info = window
        .read_with(&cx, |player_window, cx| {
            player_window.blocks()[0].read(cx).player().info()
        })
        .unwrap()
        .unwrap();
    assert_eq!(info.video_size, Some((160, 120)));
    assert!(info.has_audio);

    // The window waits for the video's size, then fits it: at its
    // smallest here, as the video is smaller still.
    cx.executor().advance_clock(FIT_POLL);
    cx.run_until_parked();
    let fitted = cx.update(|window, _| window.bounds().size);
    assert_eq!(
        fitted,
        size(
            px(160.).max(WINDOW_MIN_SIZE.width),
            (px(120.) + TOOLBAR_SPACE).max(WINDOW_MIN_SIZE.height)
        )
    );
}

#[gpui::test]
fn the_window_takes_its_videos_size_again_from_the_keys_or_the_menu(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let size_now = |cx: &mut VisualTestContext| cx.update(|window, _| window.bounds().size);
    // Empty, it has no videos to match; only the menu reaches it.
    cx.dispatch_action(Run::command("window.match_video_size"));
    cx.run_until_parked();
    assert_eq!(size_now(&mut cx), WINDOW_SIZE, "empty as it was");

    // A video beside a song, in a cell the song's size, the bigger.
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    cx.executor().advance_clock(FIT_POLL);
    cx.run_until_parked();
    let fitted = size(
        AUDIO_WINDOW_SIZE.width * 2. + BLOCK_GAP,
        AUDIO_WINDOW_SIZE.height + TOOLBAR_SPACE,
    );
    assert_eq!(size_now(&mut cx), fitted, "as the files opened");

    // Resized, the window keeps its size, till asked to match its videos.
    let resized = size(px(1000.), px(700.));
    cx.simulate_resize(resized);
    cx.executor().advance_clock(FIT_POLL);
    cx.run_until_parked();
    assert_eq!(size_now(&mut cx), resized);
    press(&mut cx, "secondary-alt-0");
    cx.run_until_parked();
    assert_eq!(size_now(&mut cx), fitted, "from the keys");

    cx.simulate_resize(resized);
    cx.dispatch_action(Run::command("window.match_video_size"));
    cx.run_until_parked();
    assert_eq!(size_now(&mut cx), fitted, "from the menu");

    // Zoomed, files opening leave it be, but asked, it's sized.
    cx.simulate_resize(resized);
    cx.update(|window, _| window.zoom_window());
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx);
        })
        .unwrap();
    wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks().len() == 3
                    && player_window
                        .blocks()
                        .iter()
                        .all(|block| block.read(cx).player().is_known())
            })
            .unwrap()
    });
    cx.executor().advance_clock(FIT_POLL);
    cx.run_until_parked();
    assert_eq!(size_now(&mut cx), resized, "zoomed as it was");
    // Three in two rows.
    let three = size(
        AUDIO_WINDOW_SIZE.width * 2. + BLOCK_GAP,
        AUDIO_WINDOW_SIZE.height * 2. + BLOCK_GAP + TOOLBAR_SPACE,
    );
    press(&mut cx, "secondary-alt-0");
    cx.run_until_parked();
    assert_eq!(size_now(&mut cx), three, "zoomed, from the keys");
    cx.update(|window, _| window.zoom_window());

    // Not in full screen.
    cx.simulate_resize(resized);
    cx.update(|window, _| window.toggle_fullscreen());
    press(&mut cx, "secondary-alt-0");
    cx.run_until_parked();
    assert_eq!(size_now(&mut cx), resized, "full screen as it was");
}

#[gpui::test]
fn the_toolbar_takes_its_height_over_the_blocks_but_in_full_screen(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let space = |cx: &mut VisualTestContext| cx.update(|window, _| toolbar_space(window));
    assert_eq!(space(&mut cx), TOOLBAR_SPACE);
    cx.update(|window, _| window.toggle_fullscreen());
    assert_eq!(space(&mut cx), px(0.), "it shows over them there");
}

#[gpui::test]
fn a_click_picks_a_block_without_pausing_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], true);

    click(&mut cx, "block-1");
    let [_, (second, playing, _)] = players(window, &cx)[..] else {
        panic!("two blocks");
    };
    assert!(playing, "a single click mustn't pause the block");
    let active = window
        .read_with(&cx, |player_window, _| {
            player_window.active_block().map(|block| block.entity_id())
        })
        .unwrap();
    assert_eq!(
        active,
        Some(second),
        "the block clicked is the one shortcuts go to"
    );
}

#[gpui::test]
fn a_double_click_fills_the_window_with_a_block_and_another_puts_it_back(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], true);
    let viewport = cx.update(|window, _| window.viewport_size());
    let content = size(viewport.width, viewport.height - TOOLBAR_SPACE);

    double_click(&mut cx, "block-1");
    assert!(!shows(&mut cx, "block-0"), "the other block is hidden");
    assert_eq!(find(&mut cx, "block-1").size, content);
    assert!(
        players(window, &cx).iter().all(|&(_, playing, _)| playing),
        "double-clicking mustn't pause"
    );

    double_click(&mut cx, "block-1");
    assert!(shows(&mut cx, "block-0"));
    assert!(find(&mut cx, "block-1").size.width < content.width / 2.);
}

#[gpui::test]
fn shortcuts_go_to_the_block_last_clicked(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let muted = |cx: &VisualTestContext| {
        players(window, cx)
            .iter()
            .map(|&(_, _, muted)| muted)
            .collect::<Vec<_>>()
    };

    click(&mut cx, "block-1");
    press(&mut cx, "m");
    assert_eq!(muted(&cx), [false, true]);

    click(&mut cx, "block-0");
    press(&mut cx, "m");
    assert_eq!(muted(&cx), [true, true]);
}

/// The blocks' players, in order: (where each is, the frame it shows,
/// playing).
fn times(window: PlayerWindowHandle, cx: &impl AppContext) -> Vec<(f64, Option<f64>, bool)> {
    window
        .read_with(cx, |player_window, cx| {
            player_window
                .blocks()
                .iter()
                .map(|block| {
                    let player = block.read(cx).player();
                    (player.position(), player.frame_pts(), player.is_playing())
                })
                .collect()
        })
        .unwrap()
}

/// Wait until every block shows the frame at `pts`, paused, its seek's
/// own: one at that time shown before a seek, as a window ticked by a
/// player's nudge shows the frame it opens with, isn't. A skip while a
/// seek is on its way waits for a tick after it lands.
fn wait_for_frames(window: PlayerWindowHandle, cx: &mut VisualTestContext, pts: f64) {
    wait_until(cx, |cx| {
        // Frames show as the window draws.
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        let sought = window
            .read_with(cx, |player_window, cx| {
                (player_window.blocks().iter()).all(|block| !block.read(cx).player().is_seeking())
            })
            .unwrap();
        sought
            && times(window, cx).iter().all(|&(_, frame, playing)| {
                !playing && frame.is_some_and(|frame| (frame - pts).abs() < 1e-3)
            })
    });
}

#[gpui::test]
fn sync_all_puts_every_block_where_the_one_in_front_is_and_steps_them_together(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    // Two seconds at 25 frames a second each.
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let block = |index: usize, cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.blocks()[index].clone())
            .unwrap()
    };
    for (index, time) in [(0, 1.2), (1, 0.4)] {
        block(index, &cx).update(&mut cx, |view, _| {
            view.pause();
            view.seek(Seconds(time));
        });
    }

    click(&mut cx, "block-0");
    press(&mut cx, "j");
    wait_for_frames(window, &mut cx, 1.2);

    press(&mut cx, "alt-shift-right");
    wait_for_frames(window, &mut cx, 1.24);
    for pts in [1.2, 1.16] {
        press(&mut cx, "alt-shift-left");
        wait_for_frames(window, &mut cx, pts);
    }

    // The one in front playing: the others go back to it, and play.
    block(1, &cx).update(&mut cx, |view, _| {
        view.seek(Seconds(0.2));
        view.play();
    });
    click(&mut cx, "block-1");
    press(&mut cx, "j");
    let [(first, _, first_playing), (second, _, second_playing)] = times(window, &cx)[..] else {
        panic!("two blocks");
    };
    assert!(first_playing && second_playing, "both play, as it does");
    assert!(
        first < 1.0 && (first - second).abs() < 0.1,
        "together, where it was: {first} and {second}"
    );
}

#[gpui::test]
fn shortcuts_go_to_the_block_the_mouse_is_over(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let muted = |cx: &VisualTestContext| {
        players(window, cx)
            .iter()
            .map(|&(_, _, muted)| muted)
            .collect::<Vec<_>>()
    };

    hover(&mut cx, "block-1");
    press(&mut cx, "m");
    assert_eq!(muted(&cx), [false, true]);

    hover(&mut cx, "block-0");
    press(&mut cx, "m");
    assert_eq!(muted(&cx), [true, true]);

    // Dragging, as a slider of the block in front is, doesn't move them.
    let over = find(&mut cx, "block-1").center();
    cx.simulate_mouse_move(over, Some(MouseButton::Left), Modifiers::none());
    cx.run_until_parked();
    press(&mut cx, "m");
    assert_eq!(muted(&cx), [false, true], "still the block it came from");
}

#[gpui::test]
fn shift_up_and_down_change_every_blocks_volume_from_its_own(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let volumes = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, cx| {
                player_window
                    .blocks()
                    .iter()
                    .map(|block| (block.read(cx).player().volume() * 100.0).round())
                    .collect::<Vec<_>>()
            })
            .unwrap()
    };
    let quieter = window
        .read_with(&cx, |player_window, _| player_window.blocks()[1].clone())
        .unwrap();
    quieter.update(&mut cx, |view, _| view.set_volume(0.5));

    hover(&mut cx, "block-0");
    press(&mut cx, "shift-up");
    assert_eq!(volumes(&cx), [85.0, 55.0]);
    press(&mut cx, "shift-down shift-down");
    assert_eq!(volumes(&cx), [75.0, 45.0]);
}

#[gpui::test]
fn up_stops_at_the_maximum_volume_exactly_through_full(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.max_volume = 2.0));
    open(window, &mut cx, &["clip.mp4"], false);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    let volume = |cx: &VisualTestContext| block.read_with(cx, |block, _| block.player().volume());
    let slider = |cx: &mut VisualTestContext| testing::tooltip(cx, "volume");
    hover(&mut cx, "block-0");
    block.update(&mut cx, |block, _| block.set_volume(0.0));
    for _ in 0..20 {
        press(&mut cx, "up");
    }
    assert_eq!(volume(&cx), 1.0, "exactly, where nothing changes the sound");
    assert_eq!(slider(&mut cx), ["Volume 100%"]);
    press(&mut cx, "up");
    assert_eq!(volume(&cx), 1.05);
    assert_eq!(slider(&mut cx), ["Volume 105%"]);
    for _ in 0..25 {
        press(&mut cx, "up");
    }
    assert_eq!(volume(&cx), 2.0, "no higher");
    assert_eq!(slider(&mut cx), ["Volume 200%"]);
    press(&mut cx, "down");
    assert_eq!(volume(&cx), 1.95);
}

#[gpui::test]
fn a_file_with_chapters_goes_from_one_to_the_next_and_marks_them(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-chapters.mkv"], false);
    let view = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    view.update(&mut cx, |view, _| view.pause());
    let chapters = view.read_with(&cx, |view, _| view.chapters());
    let parts: Vec<_> = chapters
        .iter()
        .map(|chapter| (chapter.start, chapter.title.as_deref()))
        .collect();
    assert_eq!(
        parts,
        [
            (0.0, Some("Opening")),
            (0.8, Some("Middle")),
            (1.4, Some("End"))
        ]
    );
    let position = |cx: &VisualTestContext| view.read_with(cx, |view, _| view.position());

    hover(&mut cx, "block-0");
    for (key, expected) in [
        ("pagedown", 0.8),
        ("pagedown", 1.4),
        ("pagedown", 1.4),
        ("pageup", 0.8),
        ("pageup", 0.0),
    ] {
        press(&mut cx, key);
        cx.run_until_parked();
        let at = position(&cx);
        assert!(
            (at - expected).abs() < 1e-6,
            "{key} went to {at}, not {expected}"
        );
    }

    // Paused, its controls show, with the chapters after the first marked.
    assert!(shows(&mut cx, "notch-0") && shows(&mut cx, "notch-1"));
    assert!(!shows(&mut cx, "notch-2"));
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.chapter_marks = false));
    assert!(!shows(&mut cx, "notch-0"), "unless Settings say not to");
}

/// The backdrops the window draws now: where, and how they look.
fn backdrops(cx: &mut VisualTestContext) -> Vec<(gpui::Bounds<gpui::Pixels>, gpui::BackdropStyle)> {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.update(|window, _| window.painted_backdrops())
}

#[gpui::test]
fn panels_over_the_video_show_it_through_them_as_settings_say(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let view = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    // Its controls shown always, wherever the mouse is.
    view.update(&mut cx, |view, _| view.pause());
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.controls = ControlsVisibility::Always)
    });
    let seek = find(&mut cx, "seek");

    for look in [
        PanelLook::Frosted,
        PanelLook::Glass,
        PanelLook::Glow,
        PanelLook::Tint,
    ] {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.panels = look));
        let backdrops = backdrops(&mut cx);
        let dark = cx.update(|window, cx| Theme::get(window, cx).dark);
        assert!(
            backdrops
                .iter()
                .any(|(bounds, _)| bounds.contains(&seek.center())),
            "{look:?}: the controls show the video through them"
        );
        assert!(
            backdrops
                .iter()
                .all(|(_, style)| Some(*style) == backdrop::for_look(look, dark)),
            "{look:?}: {backdrops:?}"
        );
    }

    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.panels = PanelLook::Plain));
    assert_eq!(
        backdrops(&mut cx),
        [],
        "plain panels hide what's under them"
    );
    assert!(shows(&mut cx, "seek"), "and still show");
}

#[gpui::test]
fn command_w_closes_the_block_in_front_then_the_window(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let second = players(window, &cx)[1].0;

    click(&mut cx, "block-0");
    press(&mut cx, "secondary-w");
    let left: Vec<_> = players(window, &cx).iter().map(|&(id, ..)| id).collect();
    assert_eq!(left, [second], "only the block in front closes");

    press(&mut cx, "secondary-w");
    assert!(players(window, &cx).is_empty());
    assert!(
        cx.windows().contains(&window.into()),
        "the window stays, empty"
    );

    press(&mut cx, "secondary-w");
    assert!(
        !cx.windows().contains(&window.into()),
        "an empty window closes"
    );
}

#[gpui::test]
fn an_empty_window_shows_the_logo_with_the_open_buttons_alike_under_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let middle = find(&mut cx, "empty").center().x;
    let logo = find(&mut cx, "logo");
    let [open_file, open_url] =
        ["open-empty", "open-url-empty"].map(|button| find(&mut cx, button));
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(1.);

    assert!(near(logo.center().x, middle), "the logo in the middle");
    assert_eq!(logo.size, size(LOGO_MAX, LOGO_MAX), "at its largest");
    assert_eq!(open_file.size, open_url.size, "the buttons alike");
    assert_eq!(open_file.top(), open_url.top(), "on one line");
    assert!(open_url.left() > open_file.right());
    assert!(
        near((open_file.left() + open_url.right()) / 2., middle),
        "in the middle"
    );
    assert!(open_file.top() > logo.bottom(), "under the logo");

    // In the smallest window, smaller, and all of it fits.
    cx.simulate_resize(WINDOW_MIN_SIZE);
    let logo = find(&mut cx, "logo");
    assert!(logo.size.width < LOGO_MAX, "{:?}", logo.size);
    let viewport = cx.update(|window, _| window.viewport_size());
    assert!(logo.top() > px(0.));
    assert!(find(&mut cx, "open-url-empty").bottom() < viewport.height);
    // Its share of the height under the toolbar, all of it in full screen.
    let under_toolbar = viewport.height - TOOLBAR_SPACE;
    assert!(
        near(logo.size.width, under_toolbar * LOGO_SCALE),
        "{:?}",
        logo.size
    );
    cx.update(|window, _| window.toggle_fullscreen());
    let logo = find(&mut cx, "logo");
    assert!(
        near(logo.size.width, viewport.height * LOGO_SCALE),
        "{:?}",
        logo.size
    );
    cx.update(|window, _| window.toggle_fullscreen());

    open(window, &mut cx, &["clip.mp4"], false);
    assert!(!shows(&mut cx, "logo"), "a file opened, it goes");
}

/// Open URL says why what's typed won't open; moving the cursor keeps
/// that, and typing takes it away.
#[gpui::test]
fn open_urls_error_stays_till_something_is_typed(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.show_open_url(cx)
        })
        .unwrap();
    cx.simulate_input("not a url");
    press(&mut cx, "enter");
    assert!(shows(&mut cx, "addresses-error"), "it says why");
    press(&mut cx, "left right home end shift-right");
    assert!(
        shows(&mut cx, "addresses-error"),
        "moving the cursor keeps it"
    );
    cx.simulate_input("x");
    assert!(!shows(&mut cx, "addresses-error"), "typing takes it away");
}

#[gpui::test]
fn blocks_sit_in_the_grid(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    // Four blocks make two rows of two.
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "clip.mp4", "tone.m4a"],
        false,
    );
    let [a, b, c, d] =
        ["block-0", "block-1", "block-2", "block-3"].map(|block| find(&mut cx, block));

    assert_eq!((a.top(), c.top()), (b.top(), d.top()), "rows line up");
    assert_eq!(
        (a.left(), b.left()),
        (c.left(), d.left()),
        "columns line up"
    );
    assert!(b.left() > a.right() && c.top() > a.bottom());
    assert!(
        [b, c, d].iter().all(|block| block.size == a.size),
        "every block gets the same room"
    );
}

/// Whether the player window, and the Settings window, float above other
/// apps' windows.
fn on_top(cx: &mut VisualTestContext) -> (bool, bool) {
    cx.run_until_parked();
    let player = cx.update(|window, _| window.is_on_top());
    let settings = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<SettingsView>())
        .expect("a Settings window");
    let settings = settings
        .update(cx, |_, window, _| window.is_on_top())
        .unwrap();
    (player, settings)
}

#[gpui::test]
fn floats_on_top_always_or_while_playing(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    cx.update(|_, cx| SettingsView::open_window(cx));
    assert_eq!(on_top(&mut cx), (false, false), "not unless asked to");

    // From the Video menu, with Settings floating along so they don't
    // open under the player.
    cx.dispatch_action(Run::command("window.float_on_top_while_playing.toggle"));
    assert_eq!(
        cx.update(|_, cx| cx.global::<Settings>().float_on_top),
        FloatOnTop::WhilePlaying
    );
    assert_eq!(on_top(&mut cx), (true, true), "playing");

    click(&mut cx, "block-0");
    press(&mut cx, "space");
    wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                !player_window.blocks()[0].read(cx).player().is_playing()
            })
            .unwrap()
    });
    assert_eq!(on_top(&mut cx), (false, false), "paused");

    cx.dispatch_action(Run::command("window.float_on_top.toggle"));
    assert_eq!(on_top(&mut cx), (true, true), "always, though paused");

    cx.dispatch_action(Run::command("window.float_on_top.toggle"));
    assert_eq!(
        cx.update(|_, cx| cx.global::<Settings>().float_on_top),
        FloatOnTop::Off,
        "the same item again turns it off"
    );
    assert_eq!(on_top(&mut cx), (false, false));
}

#[gpui::test]
fn picture_in_picture_going_back_brings_the_app_and_its_window_forward(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    let view = view_of(window, &block, &cx);
    let pip_says = |cx: &mut VisualTestContext, event: PipEvent| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.on_pip_event(event, window, cx)));
        cx.run_until_parked();
    };
    let before = cx.app_activations();

    // Its button to go back, pressed while another app and Space are in
    // front: the window alone can't come forward from behind them.
    pip_says(&mut cx, PipEvent::Restore);
    assert_eq!(cx.app_activations(), before + 1, "the app comes forward");
    assert!(cx.update(|window, _| window.is_window_active()));

    // One that never showed, or that this block closed itself, leaves
    // everything where it is, full screen or not.
    cx.update(|window, _| window.toggle_fullscreen());
    pip_says(&mut cx, PipEvent::Stopped);
    assert_eq!(cx.app_activations(), before + 1);
}

/// The screen `window` is on.
fn screen_of(window: AnyWindowHandle, cx: &mut VisualTestContext) -> Option<u32> {
    window
        .update(cx, |_, window, cx| screens::of(window, cx))
        .unwrap()
}

#[gpui::test]
fn new_windows_open_on_the_screen_in_use(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    let main = screen_of(first.into(), &mut cx);
    let second = cx.add_display(size(px(2560.), px(1440.)));
    assert_ne!(main, Some(u32::from(second)));

    // A window on the second screen, in front.
    let there = cx
        .update(|_, cx| {
            let bounds = Bounds::centered(Some(second), WINDOW_SIZE, cx);
            PlayerWindow::open_window_at(Some(second), bounds, cx)
        })
        .unwrap();
    let mut there_cx = VisualTestContext::from_window(there.into(), &cx);
    there_cx.update(|window, _| window.activate_window());
    there_cx.run_until_parked();

    let next = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    assert_eq!(
        screen_of(next.into(), &mut cx),
        Some(u32::from(second)),
        "a new window opens where the one in front is"
    );

    cx.update(|_, cx| SettingsView::open_window(cx));
    cx.run_until_parked();
    let settings = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<SettingsView>())
        .expect("a Settings window");
    assert_eq!(
        screen_of(settings.into(), &mut cx),
        Some(u32::from(second)),
        "and Settings with it"
    );

    // A block popped out goes beside its window, on its screen.
    open(there, &mut there_cx, &["clip.mp4", "tone.m4a"], false);
    let from = there_cx.update(|window, _| window.bounds());
    let before = there_cx.windows();
    hover(&mut there_cx, "block-0");
    click(&mut there_cx, "pop-out");
    there_cx.run_until_parked();
    let popped = there_cx
        .windows()
        .into_iter()
        .find(|window| !before.contains(window))
        .expect("a window for the block");
    assert_eq!(screen_of(popped, &mut there_cx), Some(u32::from(second)));
    let bounds = popped
        .update(&mut there_cx, |_, window, _| window.bounds())
        .unwrap();
    assert_eq!(
        bounds.origin,
        point(from.right() + WINDOW_GAP, from.top()),
        "to its right, the tops level"
    );
}

/// A place on screen `screen`, by its id and name.
fn place_on(screen: u32, name: Option<&str>, at: (f32, f32), size: (f32, f32)) -> Place {
    Place {
        screen,
        name: name.map(str::to_owned),
        x: at.0,
        y: at.1,
        width: size.0,
        height: size.1,
    }
}

/// Open a window at `place`, in front, and where it went.
fn open_at(place: Option<Place>, cx: &mut VisualTestContext) -> (Option<u32>, Bounds<Pixels>) {
    let window = cx
        .update(|_, cx| PlayerWindow::open_window_where(place, cx))
        .unwrap();
    let mut window_cx = VisualTestContext::from_window(window.into(), cx);
    window_cx.update(|window, _| window.activate_window());
    window_cx.run_until_parked();
    window_cx.update(|window, cx| (screens::of(window, cx), window.bounds()))
}

#[gpui::test]
fn the_first_window_opens_where_the_last_one_closed(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let main = cx.update(|window, cx| screens::of(window, cx));
    let second = u32::from(cx.add_display(size(px(2560.), px(1440.))));
    let bounds = |x: f32, y: f32, width: f32, height: f32| {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    };

    let there = place_on(second, None, (100., 200.), (800., 600.));
    assert_eq!(
        open_at(Some(there), &mut cx),
        (Some(second), bounds(100., 200., 800., 600.)),
        "on its screen, at its place and size"
    );

    let renumbered = place_on(second + 7, Some("Screen 2"), (100., 200.), (800., 600.));
    assert_eq!(
        open_at(Some(renumbered), &mut cx).0,
        Some(second),
        "a screen numbered anew is known by its name"
    );

    let off_the_edge = place_on(second, None, (2400., 1300.), (800., 600.));
    assert_eq!(
        open_at(Some(off_the_edge), &mut cx).1,
        bounds(1760., 840., 800., 600.),
        "on the screen, as far as it fits"
    );

    // The window in front is on the second screen now; the main one is
    // where the next goes when its own is gone.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let gone = place_on(second + 7, Some("Gone"), (100., 200.), (800., 600.));
    let (screen, at) = open_at(Some(gone), &mut cx);
    assert_eq!(screen, main, "where a new window opens, when it is gone");
    assert_eq!(at.size, size(px(800.), px(600.)), "at its size");
}

#[gpui::test]
fn the_window_in_front_or_closed_last_is_where_the_next_launch_opens(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    let second = u32::from(cx.add_display(size(px(2560.), px(1440.))));
    let last = |cx: &mut VisualTestContext| cx.update(|_, cx| PlayerWindow::last_place(cx));
    let main = cx.update(|window, cx| screens::of(window, cx)).unwrap();
    assert_eq!(last(&mut cx).map(|place| place.screen), Some(main));

    let there = place_on(second, None, (100., 200.), (800., 600.));
    let window = cx
        .update(|_, cx| PlayerWindow::open_window_where(Some(there), cx))
        .unwrap();
    let mut there_cx = VisualTestContext::from_window(window.into(), &cx);
    there_cx.update(|window, _| window.activate_window());
    there_cx.run_until_parked();
    there_cx.simulate_resize(size(px(900.), px(700.)));
    there_cx.run_until_parked();
    assert_eq!(
        last(&mut cx),
        Some(place_on(second, None, (100., 200.), (900., 700.))),
        "the window in front, as it was resized"
    );

    first
        .update(&mut cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(last(&mut cx).map(|place| place.screen), Some(main));

    there_cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(
        last(&mut cx),
        Some(place_on(
            second,
            Some("Screen 2"),
            (100., 200.),
            (900., 700.)
        )),
        "the window closed last, with its screen's name"
    );
}

#[gpui::test]
fn leaving_full_screen_on_another_screen_goes_back_where_it_was(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let second = u32::from(cx.add_display(size(px(2560.), px(1440.))));
    let away = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        window
            .read_with(cx, |player_window, _| player_window.is_away())
            .unwrap()
    };
    let here = cx.update(|_, cx| PlayerWindow::last_place(cx));

    cx.dispatch_action(show_on_screen(second));
    assert!(away(&mut cx), "full screen on the other screen");
    assert!(cx.update(|window, _| window.is_fullscreen()));

    cx.update(|window, _| window.toggle_fullscreen());
    assert!(!away(&mut cx), "back, out of full screen");
    assert_eq!(cx.update(|_, cx| PlayerWindow::last_place(cx)), here);
}

#[gpui::test]
fn windows_go_full_screen_as_settings_say(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let style = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| window.fullscreen_style())
    };
    assert_eq!(style(&mut cx), FullscreenStyle::OwnSpace);

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.full_screen = FullScreen::OverScreen)
    });
    assert_eq!(style(&mut cx), FullscreenStyle::OverDisplay);
    let next = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let next = next
        .update(&mut cx, |_, window, _| window.fullscreen_style())
        .unwrap();
    assert_eq!(next, FullscreenStyle::OverDisplay, "a new window too");
}

/// Whether Black out goes by this window, as the app says it does.
fn is_player(window: AnyWindowHandle) -> bool {
    PlayerWindowHandle::of(window).is_some()
}

#[gpui::test]
fn other_screens_black_out_while_a_window_is_full_screen(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| blackout::watch(is_player, cx));
    let second = u32::from(cx.add_display(size(px(2560.), px(1440.))));
    // As the app does, outside any window's update.
    let covered = |cx: &mut VisualTestContext| -> Vec<u32> {
        cx.run_until_parked();
        let app: &TestAppContext = cx;
        app.update(|cx| {
            blackout::update(cx);
            blackout::hooks::covered(cx)
        })
        .iter()
        .map(|screen| screen.screen)
        .collect()
    };
    let full_screen =
        |cx: &mut VisualTestContext| cx.update(|window, _| window.toggle_fullscreen());

    full_screen(&mut cx);
    assert_eq!(covered(&mut cx), [0u32; 0], "not unless Settings say");
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.black_out_screens = true));
    assert_eq!(covered(&mut cx), [second], "the other screen");

    full_screen(&mut cx);
    assert_eq!(covered(&mut cx), [0u32; 0], "not out of full screen");

    full_screen(&mut cx);
    assert_eq!(covered(&mut cx), [second]);
    cx.deactivate_window();
    assert_eq!(covered(&mut cx), [0u32; 0], "nor with another app in front");
}

/// A window ticks often, to keep it going while hidden, only while
/// something in it plays.
#[gpui::test]
fn a_window_ticks_often_only_while_something_plays(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let busy = |cx: &mut TestAppContext| {
        window
            .read_with(cx, |player_window, cx| player_window.busy(cx))
            .unwrap()
    };
    assert!(!busy(&mut cx), "empty");
    open(window, &mut cx, &["clip.mp4"], true);
    assert!(busy(&mut cx), "playing");
    click(&mut cx, "block-0");
    press(&mut cx, "space");
    wait_until(&mut cx, |cx| !busy(cx));
    window
        .update(&mut cx, |player_window, _, _| {
            player_window.set_moving_to(Some(1))
        })
        .unwrap();
    assert!(busy(&mut cx), "on its way to another screen");
}

/// With nothing playing, a window ticks now and then while a block in it
/// waits for what it's to show, as one does on a stream saying nothing. A
/// block set to play that can't, as its file is broken, doesn't keep it
/// ticking.
#[gpui::test]
fn a_window_ticks_now_and_then_while_a_block_waits_but_not_for_one_failed(cx: &mut TestAppContext) {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/clip.mp4", silent.local_addr().unwrap());
    let (window, mut cx) = testing::start(cx);
    let ticking = |cx: &mut TestAppContext| {
        window
            .read_with(cx, |player_window, cx| player_window.ticking(cx))
            .unwrap()
    };
    let ticks = |cx: &VisualTestContext| {
        window
            .view()
            .read_with(cx, |view, _| view.hooks.ticks)
            .unwrap()
    };
    let first = |cx: &mut TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.blocks().first().cloned()
            })
            .unwrap()
    };
    cx.executor()
        .advance_clock(super::player_window_view::TICK_OFTEN);
    cx.run_until_parked();
    assert_eq!(ticking(&mut cx), Ticking::Not, "empty");
    let empty = ticks(&cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![Source::Url(url)], cx)
        })
        .unwrap();
    cx.run_until_parked();
    assert!(ticks(&cx) > empty, "a stream opening wakes it");
    let waiting = first(&mut cx).expect("the stream's block");
    waiting.update(&mut cx, |block, _| block.pause());
    assert_eq!(
        ticking(&mut cx),
        Ticking::NowAndThen,
        "a stream saying nothing"
    );

    let folder = crate::files::test_folder("ticking");
    std::fs::create_dir_all(&folder).unwrap();
    let broken = folder.join("broken.mp4");
    std::fs::write(&broken, b"not a video, nor anything else").unwrap();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.close_all(cx);
            player_window.open_paths(vec![broken], cx);
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        first(cx)
            .is_some_and(|block| block.read_with(cx, |block, _| block.player().error().is_some()))
    });
    let failed = first(&mut cx).unwrap();
    assert!(failed.read_with(&cx, |block, _| block.player().failed_playing()));
    assert_eq!(ticking(&mut cx), Ticking::Not, "failed");
    drop(silent);
}

/// Black out looks at what to cover only while it's on: off, nothing wakes
/// for it.
#[gpui::test]
fn black_out_looks_only_while_its_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| blackout::watch(is_player, cx));
    let watching = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|_, cx| blackout::hooks::watching(cx))
    };
    assert!(!watching(&mut cx));
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.black_out_screens = true));
    assert!(watching(&mut cx), "turned on");
    cx.executor().advance_clock(BLACKOUT_POLL * 3);
    assert!(watching(&mut cx));
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.black_out_screens = false));
    assert!(watching(&mut cx), "till it next looks");
    cx.executor().advance_clock(BLACKOUT_POLL);
    assert!(!watching(&mut cx), "turned off");
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.black_out_screens = true));
    assert!(watching(&mut cx), "and on again");
}

#[gpui::test]
fn black_out_covers_the_screens_as_last_looked_at(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| blackout::watch(is_player, cx));
    // Looked at as the system says they changed rather than each time
    // Black out looks, ten times a second, as asking is slow on X11: it
    // covers what was seen.
    let projector = screens::Screen {
        id: 7,
        name: "Projector".into(),
        bounds: Bounds::new(point(px(3000.), px(0.)), size(px(1280.), px(720.))),
        built_in: false,
    };
    cx.update(|window, cx| {
        let mut seen = screens::list(cx);
        seen.push(projector.clone());
        screens::hooks::remember(seen, cx);
        Settings::update(cx, Save::Later, |s| s.black_out_screens = true);
        window.toggle_fullscreen();
    });
    cx.run_until_parked();
    let app: &TestAppContext = &cx;
    let covered = app.update(|cx| {
        blackout::update(cx);
        blackout::hooks::covered(cx)
    });
    assert_eq!(
        covered,
        [blackout::Area {
            screen: 7,
            bounds: projector.bounds,
        }]
    );
}

/// A window with nothing changing in it, sent to another screen, ticks,
/// to keep it going there while it doesn't draw.
#[gpui::test]
fn a_window_sent_to_another_screen_ticks(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let ticks = |cx: &VisualTestContext| {
        window
            .view()
            .read_with(cx, |view, _| view.hooks.ticks)
            .unwrap()
    };
    cx.executor()
        .advance_clock(super::player_window_view::TICK_OFTEN * 300);
    cx.run_until_parked();
    let idle = ticks(&cx);
    let second = u32::from(cx.add_display(size(px(2560.), px(1440.))));
    cx.dispatch_action(show_on_screen(second));
    cx.run_until_parked();
    assert!(ticks(&cx) > idle, "sent to another screen");
}

#[gpui::test]
fn output_device_shows_the_window_full_screen_on_a_screen(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let here = cx
        .update(|window, cx| screens::of(window, cx))
        .expect("a screen");
    let full_screen = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| window.is_fullscreen())
    };

    cx.dispatch_action(show_on_screen(here));
    assert!(full_screen(&mut cx), "full screen on the screen it is on");
    cx.dispatch_action(show_on_screen(here));
    assert!(full_screen(&mut cx), "and still, picked again");

    // Another screen: out of full screen here, then in again there.
    let second = u32::from(cx.add_display(size(px(2560.), px(1440.))));
    cx.dispatch_action(show_on_screen(second));
    assert!(full_screen(&mut cx), "full screen again after the move");
    let (moving, on) = (
        window
            .read_with(&cx, |player_window, _| player_window.moving_to())
            .unwrap(),
        cx.update(|window, cx| screens::of(window, cx)),
    );
    assert_eq!(moving, None, "the move is done");
    assert_eq!(on, Some(second));
}

#[gpui::test]
fn a_file_opened_again_starts_where_it_was_left(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let position = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks()[0].read(cx).position()
            })
            .unwrap()
    };
    let leave_at = |time: f64, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, _, cx| {
                player_window.with_active(cx, move |player, _| {
                    player.pause();
                    player.seek(Seconds(time));
                })
            })
            .unwrap();
        cx.run_until_parked();
        // Outside the window's update, as a deferred command runs.
        TestAppContext::update(cx, |cx| api::run(Invocation::new("block.close"), cx)).unwrap();
    };

    // Paused where it opens, to read where that is.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = false));
    open(window, &mut cx, &["clip.mp4"], false);
    leave_at(1.0, &mut cx);
    open(window, &mut cx, &["clip.mp4"], false);
    assert_eq!(position(&mut cx), 1.0, "where it was left");
    let noted = |cx: &mut VisualTestContext| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks()[0].read(cx).noted()
            })
            .unwrap()
    };
    assert_eq!(noted(&mut cx).as_deref(), Some("Resumed at 0:01"));

    // Unsaid with notes hidden.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.over_video.notes = false));
    leave_at(1.0, &mut cx);
    open(window, &mut cx, &["clip.mp4"], false);
    assert_eq!(position(&mut cx), 1.0);
    assert_eq!(noted(&mut cx), None);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.over_video.notes = true));

    leave_at(0.02, &mut cx);
    open(window, &mut cx, &["clip.mp4"], false);
    assert!(position(&mut cx) < 0.5, "barely begun: from the start");

    leave_at(1.0, &mut cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.resume_files = false));
    open(window, &mut cx, &["clip.mp4"], false);
    assert!(position(&mut cx) < 0.5, "not as Settings say not to");
}

#[gpui::test]
fn a_screen_gone_on_the_way_leaves_the_window_where_it_was(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let here = cx.update(|window, cx| screens::of(window, cx));
    let second = cx.add_display(size(px(2560.), px(1440.)));
    cx.update(|window, _| window.toggle_fullscreen());
    cx.run_until_parked();

    // Picked from a menu that still had it, once it was unplugged: out of
    // full screen here, with nowhere to go on to.
    cx.remove_display(second);
    cx.dispatch_action(show_on_screen(u32::from(second)));
    cx.run_until_parked();

    let (full_screen, on) =
        cx.update(|window, cx| (window.is_fullscreen(), screens::of(window, cx)));
    assert!(!full_screen, "out of full screen");
    assert_eq!(on, here, "on its screen");
    let (moving, away) = window
        .read_with(&cx, |player_window, _| {
            (player_window.moving_to(), player_window.is_away())
        })
        .unwrap();
    assert_eq!((moving, away), (None, false), "home, the move given up");
}

#[gpui::test]
fn the_cast_menu_puts_the_window_full_screen_on_a_screen(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    assert!(
        !shows(&mut cx, "cast"),
        "nothing to pick, with one screen and no devices"
    );

    let second = u32::from(cx.add_display(size(px(2560.), px(1440.))));
    click(&mut cx, "cast");
    assert!(shows(&mut cx, "screen-0") && shows(&mut cx, "screen-1"));
    assert!(
        !shows(&mut cx, "cast-here"),
        "the screens stand for this computer"
    );

    click(&mut cx, "screen-1");
    cx.run_until_parked();
    let (full_screen, on) =
        cx.update(|window, cx| (window.is_fullscreen(), screens::of(window, cx)));
    assert!(full_screen, "full screen");
    assert_eq!(on, Some(second), "on the screen picked");
    assert!(!shows(&mut cx, "screen-0"), "the menu closed");
}

#[gpui::test]
fn a_block_alone_expands_to_full_screen_while_it_floats(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    cx.dispatch_action(Run::command("window.float_on_top_while_playing.toggle"));
    let full_screen = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| window.is_fullscreen())
    };
    assert!(cx.update(|window, _| window.is_on_top()), "floating");

    double_click(&mut cx, "block-0");
    assert!(full_screen(&mut cx), "a double click goes full screen");
    double_click(&mut cx, "block-0");
    assert!(!full_screen(&mut cx), "and another comes back");

    // A click on the picture put the mouse to rest: it moves back for the
    // controls.
    hover(&mut cx, "block-0");
    click(&mut cx, "maximize");
    assert!(full_screen(&mut cx), "so does the button");
    click(&mut cx, "maximize");
    assert!(!full_screen(&mut cx));
}

#[gpui::test]
fn files_opened_while_a_block_is_maximized_show_beside_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    let first = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    zoom(&first, &mut cx);
    cx.run_until_parked();
    assert!(!shows(&mut cx, "block-1"), "the maximized block alone");

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-subs.mkv")], cx)
        })
        .unwrap();
    wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.blocks().len() == 3)
            .unwrap()
    });
    for block in ["block-0", "block-1", "block-2"] {
        assert!(shows(&mut cx, block), "{block} shows");
    }
    let (maximized, flagged) = window
        .read_with(&cx, |player_window, cx| {
            let flagged = window
                .view()
                .read(cx)
                .unwrap()
                .grid
                .slots
                .iter()
                .any(|slot| slot.view.read(cx).layout().maximized);
            (player_window.maximized(), flagged)
        })
        .unwrap();
    assert_eq!(maximized, None);
    assert!(!flagged, "no block says it's maximized");
}

#[gpui::test]
fn a_block_redraws_as_it_is_maximized_and_put_back(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    // The first block is the one in front and in the top-left corner
    // either way, so only being maximized changes for it.
    let first = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    let drawn = view_of(window, &first, &cx);
    let redraws = Rc::new(Cell::new(0));
    let _observing = cx.update(|_, cx| {
        let redraws = redraws.clone();
        cx.observe(&drawn, move |_, _| redraws.set(redraws.get() + 1))
    });

    for maximized in [true, false] {
        cx.run_until_parked();
        redraws.set(0);
        zoom(&first, &mut cx);
        cx.run_until_parked();
        assert_eq!(
            drawn.read_with(&cx, |view, _| view.layout().maximized),
            maximized
        );
        assert!(
            redraws.get() > 0,
            "the block redraws as it is {}",
            if maximized { "maximized" } else { "put back" }
        );
    }
}

#[gpui::test]
fn bitmap_subtitles_leave_the_gpu_once_they_are_off_screen(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-dvdsub.mkv"], false);
    let view = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    let dropped = |cx: &mut TestAppContext| {
        window
            .view()
            .read_with(cx, |view, _| view.graveyard.dropped())
            .unwrap()
    };
    let showing = |cx: &mut TestAppContext| {
        view.read_with(cx, |view, _| {
            view.player()
                .subtitles()
                .iter()
                .flat_map(|cue| &cue.bitmaps)
                .map(|bitmap| bitmap.image.render_image().id)
                .collect::<Vec<_>>()
        })
    };
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx);
        view.play();
        cx.notify();
    });

    // Drawn as it plays, the app's clock a tenth of a second on each
    // time once it has what's due, then gone when it ends.
    let mut drawn = Vec::new();
    let ended = (0..100).any(|_| {
        let cx = &mut cx;
        testing::step_clock(cx, std::time::Duration::from_millis(100));
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
        let showing = showing(cx);
        for id in showing {
            if !drawn.contains(&id) {
                drawn.push(id);
            }
        }
        let dropped = dropped(cx);
        !drawn.is_empty() && drawn.iter().all(|id| dropped.contains(id))
    });
    assert!(!drawn.is_empty(), "a DVD subtitle showed");
    assert!(
        ended,
        "{drawn:?} drawn, but only {:?} dropped",
        dropped(&mut cx)
    );
}

/// Whether the window, drawing as a playing one does, lights up where
/// what's dragged over it would drop, once its glow has had time to fade
/// in or out.
fn lights_up(cx: &mut VisualTestContext) -> bool {
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    };
    draw(cx);
    cx.executor().advance_clock(QUICK);
    draw(cx);
    lit_up(cx)
}

/// Let the window's glow fade in or out, then the frame it asked for:
/// whether it asked for one.
fn frame_once_faded(cx: &mut VisualTestContext) -> bool {
    cx.executor().advance_clock(QUICK);
    next_frame(cx)
}

/// The frame the window asked for, as it draws it: whether it asked.
pub(super) fn next_frame(cx: &mut VisualTestContext) -> bool {
    let asked = cx.update(|window, cx| window.run_next_frame(cx));
    cx.run_until_parked();
    asked
}

/// Draw the frames the window asks for till `block` stops being rendered
/// for them, as its sound's speaker falls quiet: whether it did in 500.
/// Each is drawn once its player has the frame due, however long its
/// decoder takes.
pub(super) fn settle(
    window: PlayerWindowHandle,
    block: &Entity<Block>,
    cx: &mut VisualTestContext,
) -> bool {
    let view = view_of(window, block, cx);
    let rendered = |cx: &VisualTestContext| view.read_with(cx, |view, _| view.hooks.renders);
    let mut still = 0;
    for _ in 0..500 {
        testing::until(|| {
            block.read_with(cx, |block, _| {
                block.player().has_what_is_due(std::time::Duration::ZERO)
            })
        });
        let before = rendered(cx);
        next_frame(cx);
        still = if rendered(cx) == before { still + 1 } else { 0 };
        if still == 3 {
            return true;
        }
    }
    false
}

/// Run `command` on `block`, as its shortcut does.
pub(super) fn run_on_block(block: &Entity<Block>, command: &str, cx: &mut VisualTestContext) {
    let name = block.read_with(cx, |block, _| block.id().to_string());
    TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).on_block(name), cx)
    })
    .unwrap();
    cx.run_until_parked();
}

/// Whether the window, as it last drew itself, lit up where what's
/// dragged over it would drop: glowed in from its edges.
fn lit_up(cx: &mut VisualTestContext) -> bool {
    !glow(cx).is_empty()
}

/// Whether the window, as it last drew itself, lit up as a whole, or
/// between its blocks, as it did for files dragged over it.
fn highlighted(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let highlight = Background::from(Theme::get(window, cx).drop_highlight);
        window
            .painted_quads()
            .iter()
            .any(|&(_, background)| background == highlight)
    })
}

/// What the window, as it last drew itself, glowed with in from its
/// edges, and where.
fn glow(cx: &mut VisualTestContext) -> Vec<(Bounds<Pixels>, Background)> {
    cx.update(|window, cx| {
        let edges = drop_glow_edges(Theme::get(window, cx).drop_glow);
        window
            .painted_quads()
            .into_iter()
            .filter(|(_, background)| edges.contains(background))
            .collect()
    })
}

/// The glow all the way in from each of the window's edges, top, right,
/// bottom and left, and where: clear inside, the color at the edge, 0°
/// pointing up, then clockwise.
fn full_glow(cx: &mut VisualTestContext) -> [(Bounds<Pixels>, Background); 4] {
    let (gpui::Size { width, height }, color) =
        cx.update(|window, cx| (window.viewport_size(), Theme::get(window, cx).drop_glow));
    let toward = |angle| {
        linear_gradient(
            angle,
            linear_color_stop(color.opacity(0.), 0.),
            linear_color_stop(color, 1.),
        )
    };
    [
        (
            Bounds::new(point(px(0.), px(0.)), size(width, DROP_GLOW)),
            toward(0.),
        ),
        (
            Bounds::new(point(width - DROP_GLOW, px(0.)), size(DROP_GLOW, height)),
            toward(90.),
        ),
        (
            Bounds::new(point(px(0.), height - DROP_GLOW), size(width, DROP_GLOW)),
            toward(180.),
        ),
        (
            Bounds::new(point(px(0.), px(0.)), size(DROP_GLOW, height)),
            toward(270.),
        ),
    ]
}

/// A file dragged over a window lights up where it would drop there only:
/// another, drawing as it's dragged, as a playing one does every frame,
/// lit up too, where its own mouse was last.
#[gpui::test]
fn a_file_dragged_over_one_window_lights_up_no_other(cx: &mut TestAppContext) {
    let (playing, mut cx) = testing::start(cx);
    open(playing, &mut cx, &["clip.mp4", "clip.mp4"], true);
    let position = find(&mut cx, "block-0").center();
    let drag_in = |cx: &mut VisualTestContext| {
        let paths = ExternalPaths::for_test([fixture("clip-ip.mkv")]);
        cx.simulate_event(FileDropEvent::Entered { position, paths });
    };

    drag_in(&mut cx);
    assert!(lights_up(&mut cx), "where it's dragged");
    cx.simulate_event(FileDropEvent::Exited);
    assert!(!lights_up(&mut cx), "and not once it's gone");

    let other = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let mut other = VisualTestContext::from_window(other.into(), &cx);
    other.update(|window, _| window.activate_window());
    other.run_until_parked();
    drag_in(&mut other);
    assert!(lights_up(&mut other), "the other window, dragged over");
    assert!(
        !lights_up(&mut cx),
        "and not the one playing, its mouse last over its blocks"
    );
    other.simulate_event(FileDropEvent::Exited);
}

/// Files dragged over a window glow in from its edges, over its blocks,
/// which stay as they are, fading in and, once they're dragged out, out,
/// as the window draws itself: the blocks moved in for a frame, which gpui
/// only painted, and the window wasn't drawn again once they'd left it.
#[gpui::test]
fn files_dragged_over_blocks_glow_in_from_the_edges_till_dragged_out(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip.mp4"], false);
    let blocks =
        |cx: &mut VisualTestContext| [cx.debug_bounds("block-0"), cx.debug_bounds("block-1")];
    let before = [
        Some(find(&mut cx, "block-0")),
        Some(find(&mut cx, "block-1")),
    ];
    let full = full_glow(&mut cx);

    let paths = ExternalPaths::for_test([fixture("clip-ip.mkv")]);
    let position = find(&mut cx, "block-0").center();
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    next_frame(&mut cx);
    assert!(glow(&mut cx).is_empty(), "it fades in");
    assert!(frame_once_faded(&mut cx), "a frame at a time");
    assert_eq!(
        glow(&mut cx),
        full,
        "in from the top, right, bottom and left"
    );
    assert_eq!(blocks(&mut cx), before, "the blocks as they were");
    assert!(!highlighted(&mut cx), "nothing lit up between them");

    cx.simulate_event(FileDropEvent::Exited);
    assert_eq!(glow(&mut cx), full, "and out");
    assert!(frame_once_faded(&mut cx));
    assert!(!lit_up(&mut cx), "gone once they're dragged out");
    assert_eq!(blocks(&mut cx), before);
}

/// Where the system is set to reduce motion, the glow is all the way in, or
/// gone, at once, and the window asks for no frames.
#[gpui::test]
fn with_motion_reduced_files_dragged_over_a_window_glow_at_once(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| ui::motion::set_reduced(true, cx));
    let full = full_glow(&mut cx);
    let paths = ExternalPaths::for_test([fixture("clip.mp4")]);
    let position = point(WINDOW_SIZE.width / 2., WINDOW_SIZE.height / 2.);
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    assert_eq!(glow(&mut cx), full, "all the way in");
    assert!(!next_frame(&mut cx));
    cx.simulate_event(FileDropEvent::Exited);
    assert!(!lit_up(&mut cx), "gone");
    assert!(!next_frame(&mut cx));
}

/// Files dragged over an empty window glow in from its edges too, as over
/// blocks, where it lit up as a whole: one look for a drop. The window
/// asks for frames only as it fades, as nothing else in it moves.
#[gpui::test]
fn files_dragged_over_an_empty_window_glow_in_from_its_edges_too(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let full = full_glow(&mut cx);
    let paths = ExternalPaths::for_test([fixture("clip.mp4")]);
    let position = point(WINDOW_SIZE.width / 2., WINDOW_SIZE.height / 2.);
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    assert!(frame_once_faded(&mut cx), "a frame at a time");
    assert_eq!(glow(&mut cx), full);
    assert!(!next_frame(&mut cx), "till it's all the way in");
    assert!(!highlighted(&mut cx), "not lit up as a whole");
    cx.simulate_event(FileDropEvent::Exited);
    assert!(frame_once_faded(&mut cx), "and out");
    assert!(!lit_up(&mut cx));
    assert!(!next_frame(&mut cx), "till it's gone");
}
