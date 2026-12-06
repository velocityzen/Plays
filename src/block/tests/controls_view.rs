use gpui::{TestAppContext, VisualTestContext, px, size};

use super::{
    Chapter, Control, PRIORITY, behind_label, by_priority, clearance, fitting, height, row_width,
    time_label,
};
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture, shows};
use crate::ui::components::ComponentSize;
use crate::ui::theme::controls::HEIGHT;
use crate::ui::theme::player::{CONTROLS_GAP, TIME_MIN_WIDTH, VOLUME_WIDTH};

#[test]
fn subtitles_keep_clear_of_the_controls_only_while_they_show() {
    for live in [false, true] {
        assert_eq!(clearance(true, live), height(live));
        assert!(clearance(true, live) > px(0.));
        assert_eq!(clearance(false, live), px(0.));
    }
}

#[test]
fn the_time_says_which_chapter_it_is_in() {
    let chapter = |start: f64, title: &str| Chapter {
        start,
        end: start + 60.0,
        title: Some(title.to_owned()),
    };
    let chapters = [chapter(0.0, "Opening"), chapter(60.0, "Middle")];
    assert_eq!(
        time_label(75.0, Some(120.0), &chapters),
        "1:15 / 2:00 · Middle"
    );
    assert_eq!(
        time_label(75.0, Some(120.0), &chapters[..1]),
        "1:15 / 2:00",
        "not for a file of one part"
    );
    assert_eq!(time_label(5.0, None, &[]), "0:05");
}

#[test]
fn a_live_stream_behind_says_by_how_much() {
    assert_eq!(behind_label(30.4), "−0:30");
    assert_eq!(behind_label(3725.0), "−1:02:05");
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
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");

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
fn each_control_says_what_it_does_and_its_keys_as_settings_have_them(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-languages.mkv")], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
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
    assert_eq!(says(&mut cx, "mute"), ["Mute/Unmute", &secondary("/")]);
    assert_eq!(says(&mut cx, "loop"), ["Loop", "L"]);
    assert_eq!(says(&mut cx, "tracks"), ["Tracks"]);
    assert_eq!(says(&mut cx, "volume"), ["Volume"]);

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            let hotkeys = &mut settings.hotkeys;
            hotkeys.remove("block.playback.play_pause", "space");
            hotkeys.remove("block.playback.play_pause", "p");
            hotkeys.add("block.playback.play_pause", "k");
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
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    let view = (window.view())
        .read_with(&cx, |view, _| view.views()[0].clone())
        .unwrap();
    testing::says_nothing_over_its_menu(&mut cx, "tracks", "track-0", &["Tracks"], |cx, open| {
        view.update(cx, |view, cx| {
            view.controls.tracks_menu.set_open(open, cx);
            cx.notify();
        });
        cx.run_until_parked();
    });
}
