use gpui::{
    Entity, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, point, px, size,
};

use super::{
    Control, PRIORITY, VOLUME_SNAP, by_priority, clearance, compact_width, fitting, height,
    row_width,
};
use crate::block::block_view::BlockView;
use crate::block::{Block, LoopPoint};
use crate::settings::{ControlsSize, ControlsVisibility, Save, Settings};
use crate::testing::{self, find, fixture, shows};
use crate::time::Seconds;
use ui::components::ComponentSize;
use ui::theme::controls::HEIGHT;
use ui::theme::panel;
use ui::theme::player::{CONTROLS_GAP, TIME_MIN_WIDTH, TRANSPORT_GAP, VOLUME_WIDTH};

#[test]
fn subtitles_keep_clear_of_the_controls_only_while_they_show() {
    for live in [false, true] {
        assert_eq!(clearance(true, live), height(live));
        assert!(clearance(true, live) > px(0.));
        assert_eq!(clearance(false, live), px(0.));
    }
}

#[test]
fn the_transport_stays_in_the_middle_of_its_row() {
    let (button, gap) = (ComponentSize::Medium.pick(HEIGHT), CONTROLS_GAP);
    let right = button + gap + VOLUME_WIDTH;
    let row = [Control::Play, Control::Time, Control::Mute, Control::Volume];
    assert!(right > TIME_MIN_WIDTH);
    assert_eq!(
        row_width(&row),
        button + right * 2. + gap * 2.,
        "the time takes as much room as the buttons on the right"
    );
    assert_eq!(row_width(&[Control::Play]), button + gap * 2.);
}

#[test]
fn a_narrowing_row_keeps_the_controls_wanted_most() {
    let all: Vec<Control> = by_priority().collect();
    assert_eq!(fitting(&all, row_width(&all)), all, "all, just");
    // Where each group ends in the list.
    let ends: Vec<usize> = PRIORITY
        .iter()
        .scan(0, |end, group| {
            *end += group.len();
            Some(*end)
        })
        .collect();
    let mut kept = all.len();
    for width in (0..=600).rev() {
        let shown = fitting(&all, px(width as f32));
        assert!(shown.len() <= kept, "{width}: none comes back");
        assert_eq!(shown, all[..shown.len()], "{width}: the first wanted");
        assert!(ends.contains(&shown.len()), "{width}: whole groups");
        assert!(row_width(&shown) <= px(width as f32) || shown == [Control::Play]);
        kept = shown.len();
    }
    assert_eq!(
        fitting(&all, px(0.)),
        [Control::Play],
        "play, however narrow"
    );
    assert_eq!(fitting(&[], px(600.)), []);
}

#[test]
fn the_skips_go_together() {
    let all: Vec<Control> = by_priority().collect();
    let back = all.iter().position(|&c| c == Control::SkipBack).unwrap();
    let forward = all.iter().position(|&c| c == Control::SkipForward).unwrap();
    // Room for the first of them, but not both.
    let first = row_width(&all[..=back.min(forward)]);
    let both = row_width(&all[..=back.max(forward)]);
    assert!(first < both);
    let shown = fitting(&all, first);
    assert!(
        !shown.contains(&Control::SkipBack) && !shown.contains(&Control::SkipForward),
        "neither, where there's room for one: {shown:?}"
    );
    let shown = fitting(&all, both);
    assert!(shown.contains(&Control::SkipBack) && shown.contains(&Control::SkipForward));
    let one = [Control::Play, Control::SkipBack];
    assert_eq!(
        fitting(&one, row_width(&one)),
        one,
        "one of them, if the block has only that one"
    );
}

#[test]
fn controls_a_block_has_no_use_for_take_no_room() {
    let all: Vec<Control> = by_priority().collect();
    let silent: Vec<_> = by_priority()
        .filter(|control| !matches!(control, Control::Mute | Control::Volume))
        .collect();
    assert!(row_width(&silent) < row_width(&all));
    assert_eq!(fitting(&silent, row_width(&silent)), silent);
    let last = PRIORITY
        .iter()
        .rev()
        .find(|group| group.iter().any(|control| silent.contains(control)))
        .unwrap();
    let rest: Vec<_> = silent
        .iter()
        .copied()
        .filter(|control| !last.contains(control))
        .collect();
    assert_eq!(
        fitting(&silent, row_width(&silent) - px(1.)),
        rest,
        "the last wanted of those it has goes first"
    );
}

/// The controls `cx`'s block shows under its seek bar.
fn shown(cx: &mut VisualTestContext) -> Vec<&'static str> {
    const ALL: [&str; 10] = [
        "play",
        "time",
        "mute",
        "next",
        "tracks",
        "previous",
        "volume",
        "skip-forward",
        "skip-back",
        "loop",
    ];
    // Once to measure the row, once to fit it.
    shows(cx, "play");
    ALL.into_iter()
        .filter(|control| shows(cx, control))
        .collect()
}

#[gpui::test]
fn a_narrow_block_shows_the_controls_wanted_most(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-languages.mkv")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));

    cx.simulate_resize(size(px(900.), px(600.)));
    assert_eq!(shown(&mut cx).len(), 10, "all, where there's room");
    cx.simulate_resize(size(px(340.), px(400.)));
    assert_eq!(
        shown(&mut cx),
        [
            "play",
            "time",
            "mute",
            "next",
            "previous",
            "skip-forward",
            "skip-back"
        ],
        "the least wanted gone"
    );
    cx.simulate_resize(size(px(160.), px(300.)));
    assert_eq!(
        shown(&mut cx),
        ["play", "next", "previous"],
        "play and the files either side"
    );
    cx.simulate_resize(size(px(110.), px(300.)));
    assert_eq!(shown(&mut cx), ["play"], "play alone");
    cx.simulate_resize(size(px(900.), px(600.)));
    assert_eq!(shown(&mut cx).len(), 10, "and back");
}

#[gpui::test]
fn compact_the_controls_sit_in_the_middle_with_all_of_them_showing(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-languages.mkv")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let set = |cx: &mut VisualTestContext, size| {
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |settings| {
                settings.controls = ControlsVisibility::Always;
                settings.controls_size = size;
            })
        });
        cx.run_until_parked();
    };
    let places = |cx: &mut VisualTestContext| (find(cx, "controls-panel"), find(cx, "block-0"));

    cx.simulate_resize(size(px(1200.), px(700.)));
    set(&mut cx, ControlsSize::Full);
    let (full, block) = places(&mut cx);
    assert_eq!(full.left(), block.left() + panel::INSET);
    assert_eq!(full.right(), block.right() - panel::INSET);

    set(&mut cx, ControlsSize::Compact);
    let (compact, block) = places(&mut cx);
    assert_eq!(compact.size.width, compact_width());
    assert!(
        (compact.center().x - block.center().x).abs() < px(1.),
        "in the middle: {compact:?} in {block:?}"
    );
    assert_eq!(
        (compact.top(), compact.bottom()),
        (full.top(), full.bottom()),
        "as high"
    );
    assert_eq!(shown(&mut cx).len(), 10, "every control");

    // Beside them is the picture's, not theirs.
    let view = (window.view())
        .read_with(&cx, |view, _| view.views()[0].clone())
        .unwrap();
    let over_them = |cx: &mut VisualTestContext, x| {
        cx.simulate_mouse_move(point(x, compact.center().y), None, Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |view, _| view.controls.hovered)
    };
    assert!(over_them(&mut cx, compact.left() + px(3.)));
    assert!(!over_them(&mut cx, compact.left() - px(3.)));
    assert!(over_them(&mut cx, compact.right() - px(3.)));
    assert!(!over_them(&mut cx, compact.right() + px(3.)));

    // A block with no room for it has them as wide as it is, fewer of them.
    cx.simulate_resize(size(px(340.), px(400.)));
    let (compact, block) = places(&mut cx);
    assert_eq!(compact.left(), block.left() + panel::INSET);
    assert_eq!(compact.right(), block.right() - panel::INSET);
    assert_eq!(shown(&mut cx).len(), 7);

    cx.simulate_resize(size(px(1200.), px(700.)));
    set(&mut cx, ControlsSize::Full);
    assert_eq!(places(&mut cx).0, full, "and back");
}

#[gpui::test]
fn each_control_says_what_it_does_and_its_keys_as_settings_have_them(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-languages.mkv")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    cx.simulate_resize(size(px(900.), px(600.)));
    assert_eq!(shown(&mut cx).len(), 10, "all");

    let secondary = |key: &str| {
        if cfg!(target_os = "macos") {
            format!("⌘{key}")
        } else {
            format!("Ctrl+{key}")
        }
    };
    let says = |cx: &mut VisualTestContext, control| testing::tooltip(cx, control);
    assert_eq!(says(&mut cx, "play"), ["Play/Pause", "Space"]);
    assert_eq!(says(&mut cx, "skip-back"), ["Seek Backward", "←"]);
    assert_eq!(says(&mut cx, "skip-forward"), ["Seek Forward", "→"]);
    assert_eq!(
        says(&mut cx, "previous"),
        ["Previous File", &secondary("←")],
        "though there's none to go to"
    );
    assert_eq!(says(&mut cx, "next"), ["Next File", &secondary("→")]);
    assert_eq!(says(&mut cx, "mute"), ["Mute/Unmute", "M"]);
    assert_eq!(says(&mut cx, "loop"), ["Loop", "L"]);
    assert_eq!(says(&mut cx, "tracks"), ["Tracks"]);
    assert_eq!(says(&mut cx, "volume"), ["Volume 80%"]);

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            crate::hotkeys::change(settings, |hotkeys| {
                hotkeys.remove("block.playback.play_pause", "space");
                hotkeys.remove("block.playback.play_pause", "p");
                hotkeys.add("block.playback.play_pause", "k");
            });
        });
    });
    assert_eq!(says(&mut cx, "play"), ["Play/Pause", "K"], "changed");
}

#[gpui::test]
fn the_tracks_button_says_nothing_over_its_menu(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-languages.mkv")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let view = (window.view())
        .read_with(&cx, |view, _| view.views()[0].clone())
        .unwrap();
    testing::assert_tooltip_hidden_over_menu(
        &mut cx,
        "tracks",
        "track-0",
        &["Tracks"],
        |cx, open| {
            view.update(cx, |view, cx| {
                view.controls.tracks_menu.set_open(open, cx);
                cx.notify();
            });
            cx.run_until_parked();
        },
    );
}

/// With every control there is, so none leaves room.
#[gpui::test]
fn compact_the_transport_stands_apart_from_the_buttons_after_it(cx: &mut TestAppContext) {
    let (_, mut cx, ..) = testing::casting_a_clip(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.controls = ControlsVisibility::Always;
            settings.controls_size = ControlsSize::Compact;
        })
    });
    cx.simulate_resize(size(px(1200.), px(700.)));
    let [forward, next, cast] =
        ["skip-forward", "next", "cast"].map(|button| find(&mut cx, button));
    assert_eq!(next.left() - forward.right(), CONTROLS_GAP);
    let gap = cast.left() - next.right();
    assert_eq!(gap, TRANSPORT_GAP);
    let [panel, play] = ["controls-panel", "play"].map(|name| find(&mut cx, name));
    assert_eq!(play.center().x, panel.center().x, "in the middle");

    // Too narrow for that, they stay as close as they were.
    let least = compact_width() - px(4.) + panel::INSET * 2.;
    cx.simulate_resize(size(least, px(700.)));
    assert!(shows(&mut cx, "volume"), "all of them still");
    let [next, cast] = ["next", "cast"].map(|button| find(&mut cx, button));
    assert!(cast.left() - next.right() < gap);
}

#[gpui::test]
fn the_seek_bar_marks_the_part_that_repeats(cx: &mut TestAppContext) {
    let (_, mut cx, block, ..) = testing::casting_a_clip(cx);
    let set = |a: Option<f64>, b: Option<f64>, cx: &mut VisualTestContext| {
        block.update(cx, |block, cx| {
            block.clear_ab_loop(cx);
            for (point, at) in [(LoopPoint::A, a), (LoopPoint::B, b)] {
                if let Some(at) = at {
                    block.set_loop_point(point, Some(Seconds(at)), cx).unwrap();
                }
            }
        });
    };
    let marks = ["part-start", "part-end", "part"];
    let marked = |cx: &mut VisualTestContext| marks.map(|mark| shows(cx, mark));
    assert_eq!(marked(&mut cx), [false; 3]);
    set(Some(0.5), None, &mut cx);
    assert_eq!(marked(&mut cx), [true, false, false]);
    set(None, Some(0.5), &mut cx);
    assert_eq!(marked(&mut cx), [false, true, false]);
    // Of its 2 s: its points alone, until it repeats.
    set(Some(0.5), Some(1.0), &mut cx);
    assert_eq!(marked(&mut cx), [true, true, false]);
    let turn = |on, cx: &mut VisualTestContext| {
        block
            .update(cx, |block, cx| block.turn_ab_loop(|_| on, cx))
            .unwrap();
    };
    turn(true, &mut cx);
    assert_eq!(marked(&mut cx), [true; 3]);
    turn(false, &mut cx);
    assert_eq!(marked(&mut cx), [true, true, false]);
    let [seek, start, end] = ["seek", "part-start", "part-end"].map(|name| find(&mut cx, name));
    let along = (end.center().x - seek.left()) / seek.size.width;
    assert!((along - 0.5).abs() < 0.01, "halfway: {along}");
    assert!(start.center().x < end.center().x);
    block.update(&mut cx, |block, cx| block.clear_ab_loop(cx));
    assert_eq!(marked(&mut cx), [false; 3]);
}

/// A block of 6 s, paused at `at`, with its part from `a` to `b` set to
/// repeat, and the view that draws it.
fn with_a_part(
    (a, b): (f64, f64),
    at: f64,
    cx: &mut TestAppContext,
) -> (Entity<Block>, Entity<BlockView>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-one-key.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    block.update(&mut cx, |block, cx| {
        block.pause();
        block.seek(Seconds(at));
        for (point, at) in [(LoopPoint::A, a), (LoopPoint::B, b)] {
            block.set_loop_point(point, Some(Seconds(at)), cx).unwrap();
        }
        block.turn_ab_loop(|_| true, cx).unwrap();
    });
    let view = testing::view_of(window, &block, &cx);
    (block, view, cx)
}

fn points(block: &Entity<Block>, cx: &VisualTestContext) -> (f64, f64) {
    match block.read_with(cx, |block, _| block.ab_loop().points()) {
        (Some(a), Some(b)) => (a, b),
        points => panic!("both set: {points:?}"),
    }
}

/// Whether anything on the seek bar moves.
fn sparkles(view: &Entity<BlockView>, cx: &mut VisualTestContext) -> bool {
    find(cx, "seek");
    view.read_with(cx, |view, cx| view.controls.effects.is_running(ui::now(cx)))
}

fn right_by(by: Pixels) -> gpui::Point<Pixels> {
    point(by, px(0.))
}

#[gpui::test]
fn a_point_of_the_loop_is_dragged_along_the_seek_bar(cx: &mut TestAppContext) {
    let (block, view, mut cx) = with_a_part((1.0, 3.0), 2.0, cx);
    assert!(!sparkles(&view, &mut cx));
    let bar = find(&mut cx, "seek").size.width;
    let second = bar / block.read_with(&cx, |block, _| block.duration().unwrap()) as f32;
    let from = find(&mut cx, "part-end").center();
    let at = testing::hold_from(&mut cx, from, right_by(second));
    assert!(sparkles(&view, &mut cx), "it throws sparkles as it moves");
    let shows = view.read_with(&cx, |view, cx| view.controls.in_use(cx));
    assert!(shows, "the controls stay meanwhile");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    let (a, b) = points(&block, &cx);
    assert_eq!(a, 1.0);
    assert!((b - 4.0).abs() < 0.1, "a second further: {b}");
    let (position, note) = block.read_with(&cx, |block, _| (block.bar_position(), block.noted()));
    assert_eq!(position, 2.0, "playback stays where it is");
    assert_eq!(note.as_deref(), Some("A at 0:01, B at 0:04"));

    // A dragged past B is B from there on, and B is A, and back again
    // without a new press.
    let from = find(&mut cx, "part-start").center();
    let at = testing::hold_from(&mut cx, from, right_by(second * 4.));
    let (a, further) = points(&block, &cx);
    assert_eq!(a, b, "what was B");
    assert!((further - 5.0).abs() < 0.1, "{further}");
    let held = ["part-start", "part-end"].map(|dot| find(&mut cx, dot).size.width);
    assert!(held[1] > held[0], "it holds the dot that is B now");
    let back = from + right_by(second);
    cx.simulate_mouse_move(back, MouseButton::Left, Modifiers::none());
    let (a, still) = points(&block, &cx);
    assert_eq!(still, b);
    assert!((a - 2.0).abs() < 0.1, "{a}");
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(points(&block, &cx).0, b);
    assert!(!view.read_with(&cx, |view, _| view.controls.point_drag.is_dragging()));
    assert!(
        block.read_with(&cx, |block, _| block.ab_loop().is_on()),
        "still on"
    );
}

#[gpui::test]
fn the_seek_handle_snaps_to_both_points(cx: &mut TestAppContext) {
    let (block, view, mut cx) = with_a_part((1.1, 3.3), 2.0, cx);
    let position = |cx: &VisualTestContext| block.read_with(cx, |block, _| block.bar_position());
    let near = super::controls::SEEK_SNAP - px(1.);
    for (dot, by, on) in [("part-start", -near, 1.1), ("part-end", near, 3.3)] {
        let to = find(&mut cx, dot).center() + right_by(by);
        let from = find(&mut cx, "seek-knob").center();
        let at = testing::hold_from(&mut cx, from, to - from);
        assert_eq!(position(&cx), on, "{dot}, to the last digit");
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        assert_eq!(position(&cx), on, "{dot}");
        // A is only passed, B holds it.
        assert_eq!(sparkles(&view, &mut cx), dot == "part-end", "{dot}");
    }
    assert!(
        block.read_with(&cx, |block, _| block.ab_loop().repeats()),
        "B is in it"
    );

    // A click on one is on it too.
    testing::click(&mut cx, "part-start");
    assert_eq!(position(&cx), 1.1);
    testing::click(&mut cx, "part-end");
    assert_eq!(position(&cx), 3.3);
    assert!(block.read_with(&cx, |block, _| block.ab_loop().repeats()));

    // Further away, it's where the mouse is.
    let from = find(&mut cx, "seek-knob").center();
    testing::drag_from(&mut cx, from, right_by(px(12.)));
    assert!(position(&cx) > 3.3);
}

#[gpui::test]
fn while_the_loop_is_on_the_seek_bar_is_filled_from_a(cx: &mut TestAppContext) {
    let (block, _, mut cx) = with_a_part((1.0, 3.0), 2.0, cx);
    let from_a = |cx: &mut VisualTestContext| {
        let [a, knob] = ["part-start", "seek-knob"].map(|name| find(cx, name).center().x);
        let filled = find(cx, "filled");
        let near = |edge: Pixels, at: Pixels| (edge - at).abs() <= px(1.);
        near(filled.left(), a) && near(filled.right(), knob)
    };
    let seek = |to: f64, cx: &mut VisualTestContext| {
        block.update(cx, |block, cx| {
            block.seek(Seconds(to));
            cx.notify();
        });
        cx.run_until_parked();
    };
    assert!(from_a(&mut cx));
    // Past B, the loop is still on.
    seek(5.0, &mut cx);
    assert!(from_a(&mut cx));
    // Before A, nothing is left to fill.
    seek(0.5, &mut cx);
    assert!(!shows(&mut cx, "filled"));

    // Off, it's filled from its left end again, with A still marked.
    seek(2.0, &mut cx);
    block.update(&mut cx, |block, cx| {
        block.turn_ab_loop(|_| false, cx).unwrap()
    });
    assert!(shows(&mut cx, "part-start"));
    assert!(!shows(&mut cx, "filled"));
}

#[gpui::test]
fn each_time_a_part_repeats_the_seek_bar_shows_it(cx: &mut TestAppContext) {
    let (block, view, mut cx) = with_a_part((1.0, 1.5), 1.0, cx);
    let repeats = |cx: &VisualTestContext| block.read_with(cx, |block, _| block.loop_repeats());
    assert!(!sparkles(&view, &mut cx), "a loop set hits nothing yet");
    block.update(&mut cx, |block, _| block.play());
    for round in 1..=2 {
        let went_back = testing::play_until(&mut cx, |cx| {
            // Drawn, it plays on, so whether it went back is looked at after.
            let moves = sparkles(&view, cx);
            let back = repeats(cx) >= round;
            assert!(back || !moves || round > 1, "not before B");
            back
        });
        assert!(went_back);
        assert!(sparkles(&view, &mut cx), "round {round}");
    }

    // With motion reduced, it goes back to A and nothing else moves.
    cx.update(|_, cx| ui::motion::set_reduced(true, cx));
    block.update(&mut cx, |block, _| block.pause());
    cx.executor().advance_clock(ui::theme::motion::TRACK_WAVE);
    assert!(!sparkles(&view, &mut cx));
    block.update(&mut cx, |block, _| block.play());
    let round = repeats(&cx) + 1;
    assert!(testing::play_until(&mut cx, |cx| repeats(cx) >= round));
    assert!(!sparkles(&view, &mut cx));
}

/// A block that plays, its volume and what its slider's tooltip says.
fn volumes(
    cx: &mut TestAppContext,
) -> (
    VisualTestContext,
    impl Fn(&mut VisualTestContext) -> (f32, Vec<String>),
) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    let now = move |cx: &mut VisualTestContext| {
        testing::hover(cx, "block-0");
        let says = testing::tooltip(cx, "volume");
        let volume = block.read_with(cx, |block, _| block.player().volume());
        (volume, says.iter().map(ToString::to_string).collect())
    };
    (cx, now)
}

fn set_max(max: f32, cx: &mut VisualTestContext) {
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.max_volume = max));
    cx.run_until_parked();
}

/// Its right end is the maximum, its left none, its knob is where the volume
/// is between them, and it says the volume that the block has.
#[gpui::test]
fn the_volume_slider_goes_from_none_to_the_maximum(cx: &mut TestAppContext) {
    let (mut cx, now) = volumes(cx);
    let knob = |cx: &mut VisualTestContext| find(cx, "volume-knob").center().x;
    for (max, percent) in [(1.0, 100), (2.0, 200), (0.3, 30), (1.25, 125)] {
        set_max(max, &mut cx);
        testing::hover(&mut cx, "block-0");
        testing::drag_by(&mut cx, "volume", point(px(500.), px(0.)));
        assert_eq!(now(&mut cx), (max, vec![format!("Volume {percent}%")]));
        let right = knob(&mut cx);
        testing::drag_by(&mut cx, "volume", point(px(-500.), px(0.)));
        assert_eq!(now(&mut cx), (0.0, vec!["Volume 0%".to_owned()]));
        let left = knob(&mut cx);
        // Half way it's half the maximum, to a whole percent.
        testing::click(&mut cx, "volume");
        let (volume, _) = now(&mut cx);
        assert!((volume - max / 2.).abs() <= 0.02 * max.max(1.), "{volume}");
        assert_eq!((volume * 100.).round() / 100., volume);
        let between = left + (right - left) * (volume / max);
        let off = (knob(&mut cx) - between).abs();
        assert!(right > left && off <= px(1.), "{off} off at {max}");
    }
}

/// Where a slider goes on above it, 100% has a notch, and the mouse near it
/// lands on it.
#[gpui::test]
fn the_volume_slider_has_a_notch_at_full_only_where_it_goes_on(cx: &mut TestAppContext) {
    let (mut cx, now) = volumes(cx);
    for max in [1.0, 0.5] {
        set_max(max, &mut cx);
        testing::hover(&mut cx, "block-0");
        assert!(!shows(&mut cx, "notch-0"), "{max}");
    }
    set_max(1.6, &mut cx);
    testing::hover(&mut cx, "block-0");
    let notch = find(&mut cx, "notch-0").center();
    let knob = find(&mut cx, "volume-knob").center();
    for (beside, lands) in [(VOLUME_SNAP, true), (-VOLUME_SNAP, true), (px(8.), false)] {
        // The notch is drawn at a whole pixel.
        let beside = beside * 0.7;
        testing::hover(&mut cx, "block-0");
        let from = find(&mut cx, "volume-knob").center();
        let at = testing::hold_from(&mut cx, from, notch - from + right_by(beside));
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        let (volume, _) = now(&mut cx);
        assert_eq!(volume == 1.0, lands, "{beside}: {volume}");
    }
    assert_eq!(knob.y, notch.y);
}
