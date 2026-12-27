//! The header's buttons and names, over blocks in a window of the test's
//! own, and how much of its names fits.

use gpui::{
    BackdropStyle, Bounds, Corners, Modifiers, MouseExitEvent, Pixels, TestAppContext,
    VisualTestContext, point, px, size,
};
use serde_json::json;

use super::{MARK_ROOM, Shown, Widths, fitting};
use crate::api::{self, Invocation};
use crate::player_window::PlayerWindowHandle;
use crate::settings::{ControlsVisibility, FileNames, Save, Settings};
use crate::testing::{self, fixture};
use media::Source;
use ui::theme::{Theme, backdrop};

#[gpui::test]
fn each_button_says_what_it_does_and_its_keys(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let clip = fixture("clip.mp4");
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![clip.clone(), clip], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 2, cx));

    let (close, zoom) = if cfg!(target_os = "macos") {
        ("⌘W", "⇧⌘↩")
    } else {
        ("Ctrl+W", "Ctrl+Shift+Enter")
    };
    let says = |cx: &mut VisualTestContext, button| testing::tooltip(cx, button);
    assert_eq!(says(&mut cx, "close"), ["Close Block", close]);
    assert_eq!(says(&mut cx, "pop-out"), ["Move Block to New Window"]);
    assert_eq!(says(&mut cx, "maximize"), ["Maximize Block", zoom]);

    testing::click(&mut cx, "maximize");
    assert_eq!(
        says(&mut cx, "maximize"),
        ["Restore Block", zoom],
        "maximized, the same keys give back what it took"
    );
}

#[gpui::test]
fn a_press_on_a_button_dragged_moves_the_window_and_is_no_click(cx: &mut TestAppContext) {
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
    let name = block.read_with(&cx, |block, _| block.id().to_string());
    cx.update(|_, cx| api::hooks::intercept(cx));
    let sent = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|_, cx| api::hooks::recorded(cx))
    };

    let view = testing::view_of(window, &block, &cx);
    let moves = |cx: &VisualTestContext| view.read_with(cx, |view, _| view.hooks.window_moves);

    // The window follows the mouse, which stays over the button, and is let
    // go there: the system's title bar no longer moves it first.
    testing::hover(&mut cx, "block-0");
    let (maximize, close) = (
        testing::find(&mut cx, "maximize"),
        testing::find(&mut cx, "close"),
    );
    let by = point(px(8.), px(0.));
    for button in [maximize, close] {
        assert!(button.contains(&(button.center() + by)), "{button:?}");
        testing::drag_from(&mut cx, button.center(), by);
    }
    assert_eq!(moves(&cx), 2);
    assert_eq!(sent(&mut cx), [], "let go over them, they aren't clicked");

    // The system kept the release, and the mouse moves on.
    testing::hold_from(&mut cx, close.center(), by);
    cx.simulate_mouse_move(close.center(), None, Modifiers::none());
    assert_eq!(moves(&cx), 3);
    assert_eq!(sent(&mut cx), []);

    testing::click(&mut cx, "close");
    assert_eq!(
        sent(&mut cx),
        [Invocation::new("block.close").on_block(name)]
    );
}

#[test]
fn what_the_file_is_goes_first_then_the_titles_extension() {
    let widths = Widths {
        title: Some(px(100.)),
        ellipsis: px(10.),
        counter: Some(px(30.)),
        details: Some(px(150.)),
        gap: px(8.),
    };
    assert_eq!(fitting(px(296.), &widths), Shown::All, "a gap between each");
    assert_eq!(fitting(px(295.), &widths), Shown::Title);
    assert_eq!(fitting(px(138.), &widths), Shown::Title);
    assert_eq!(fitting(px(137.), &widths), Shown::Stem);
    assert_eq!(fitting(px(48.), &widths), Shown::Stem, "an ellipsis");
    assert_eq!(fitting(px(47.), &widths), Shown::Untitled, "not that");
    assert_eq!(fitting(px(0.), &widths), Shown::Untitled);

    let alone = Widths {
        counter: None,
        details: None,
        ..widths
    };
    assert_eq!(fitting(px(100.), &alone), Shown::All, "no gap");
    assert_eq!(fitting(px(99.), &alone), Shown::Stem);
    assert_eq!(fitting(px(10.), &alone), Shown::Stem);
    assert_eq!(fitting(px(9.), &alone), Shown::Untitled);
    let untitled = Widths {
        title: None,
        counter: None,
        ..widths
    };
    assert_eq!(fitting(px(150.), &untitled), Shown::All);
    assert_eq!(
        fitting(px(149.), &untitled),
        Shown::Title,
        "no title to cut"
    );
}

/// What the header's names say at each width of its window, from wide to
/// narrow, as stages: 0 its title and what the file is, 1 its title, 2 its
/// title without its extension, 3 that cut short, 4 nothing; panics on
/// anything else, or anything drawn past the room for its names. It goes
/// as narrow as leaves no room for its names where there are no traffic
/// lights to keep clear of either, as on Linux.
fn stages(cx: &mut VisualTestContext, title: &str, stem: &str) -> Vec<usize> {
    let mut stages = Vec::new();
    for width in (20..=900).rev().step_by(4) {
        cx.simulate_resize(size(px(width as f32), px(400.)));
        let room = testing::find(cx, "block-names");
        let lines = testing::painted(cx);
        for (text, at) in lines.iter().filter(|(_, at)| room.contains(&at.origin)) {
            assert!(
                at.right() < room.right() + px(1.),
                "{text} runs past its room at {width}: {at:?} in {room:?}"
            );
        }
        let details = testing::shows(cx, "block-details");
        let shown = testing::shows(cx, "block-title").then(|| {
            let at = testing::find(cx, "block-title");
            lines
                .iter()
                .find(|(_, drawn)| at.contains(&drawn.origin))
                .map_or_else(String::new, |(text, _)| text.to_string())
        });
        let cut = |shown: &str| {
            shown
                .strip_suffix('…')
                .is_some_and(|start| stem.starts_with(start))
        };
        stages.push(match (shown.as_deref(), details) {
            (Some(shown), true) if shown == title => 0,
            (Some(shown), false) if shown == title => 1,
            (Some(shown), false) if shown == stem => 2,
            (Some(shown), false) if cut(shown) => 3,
            (None | Some(""), false) => 4,
            other => panic!("{other:?} at {width}"),
        });
    }
    stages
}

#[gpui::test]
fn its_names_give_way_what_the_file_is_first_then_the_extension(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));

    let each_in_turn = |seen: Vec<usize>| {
        assert!(seen.is_sorted(), "each in turn: {seen:?}");
        for stage in 0..=4 {
            assert!(seen.contains(&stage), "{stage} somewhere: {seen:?}");
        }
    };
    each_in_turn(stages(&mut cx, "clip.mp4", "clip"));

    // Another file played in it instead is called as that is.
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    block.update(&mut cx, |block, cx| {
        block.play_instead(fixture("tone.m4a"), cx)
    });
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| {
            block.header_title() == "tone.m4a" && block.player().is_known()
        })
    });
    each_in_turn(stages(&mut cx, "tone.m4a", "tone"));

    // A label has no extension to drop: it's cut short.
    let name = block.read_with(&cx, |block, _| block.id().to_string());
    TestAppContext::update(&cx, |cx| {
        api::run(
            Invocation::new("block.rename")
                .on_block(name)
                .with_args(json!({"label": "Intro"})),
            cx,
        )
    })
    .unwrap();
    let seen = stages(&mut cx, "Intro", "Intro");
    assert!(
        seen.is_sorted() && !seen.contains(&2) && seen.contains(&3) && seen.contains(&4),
        "as it was given, then cut short, then gone: {seen:?}"
    );
}

#[gpui::test]
fn its_names_show_as_settings_say_and_give_way_from_there(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let set = |cx: &mut VisualTestContext, names, details| {
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |settings| {
                settings.file_names = names;
                settings.file_details = details;
            });
        });
    };
    let in_turn = |seen: &[usize], stages: &[usize]| {
        seen.is_sorted() && stages.iter().all(|stage| seen.contains(stage))
    };

    // Without what the file is: the name, then without its extension.
    set(&mut cx, FileNames::Full, false);
    let seen = stages(&mut cx, "clip.mp4", "clip");
    assert!(
        in_turn(&seen, &[1, 2, 3, 4]) && !seen.contains(&0),
        "{seen:?}"
    );

    // Without its extension, what the file is going first: as stages see
    // it, the name shown whole is the one without its extension.
    set(&mut cx, FileNames::NoExtension, true);
    let seen = stages(&mut cx, "clip", "clip");
    assert!(in_turn(&seen, &[0, 1, 3, 4]), "{seen:?}");
    set(&mut cx, FileNames::NoExtension, false);
    let seen = stages(&mut cx, "clip", "clip");
    assert!(in_turn(&seen, &[1, 3, 4]) && !seen.contains(&0), "{seen:?}");

    // No name: what the file is alone, as long as it fits.
    set(&mut cx, FileNames::Off, true);
    cx.simulate_resize(size(px(900.), px(400.)));
    assert!(testing::shows(&mut cx, "block-details"), "what the file is");
    assert!(!testing::shows(&mut cx, "block-title"), "no name");
    set(&mut cx, FileNames::Off, false);
    let seen = stages(&mut cx, "clip.mp4", "clip");
    assert!(seen.iter().all(|&stage| stage == 4), "{seen:?}");
}

/// Two blocks, of the files `clip.mp4` and `clip-ip.mkv`, their headers
/// shown whatever the mouse does; and each block's name, to run commands
/// on.
fn two_blocks(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Vec<String> {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4"), fixture("clip-ip.mkv")], cx)
        })
        .unwrap();
    testing::wait_until(cx, |cx| testing::tick_and_check_started(window, 2, cx));
    set(cx, |settings| {
        settings.controls = ControlsVisibility::Always
    });
    window
        .read_with(cx, |player_window, cx| {
            player_window
                .all_blocks()
                .iter()
                .map(|block| block.read(cx).id().to_string())
                .collect()
        })
        .unwrap()
}

fn set(cx: &mut VisualTestContext, change: impl FnOnce(&mut Settings)) {
    cx.update(|_, cx| Settings::update(cx, Save::Later, change));
}

/// Run `command` on the block `name`.
fn run(cx: &mut VisualTestContext, command: &str, name: &str) {
    TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).on_block(name), cx)
    })
    .unwrap();
}

/// The names glowing in a color of their own, as drawn now, each as it
/// reads, and how it glows.
fn glowing(cx: &mut VisualTestContext) -> Vec<(String, BackdropStyle)> {
    let lines = testing::painted(cx);
    cx.update(|window, _| window.painted_backdrops())
        .into_iter()
        .filter(|(_, style)| style.glow_color.a > 0. && style.opacity > 0.)
        .map(|(bounds, style)| {
            let names: Vec<_> = lines
                .iter()
                .filter(|(_, at)| bounds.contains(&at.origin))
                .map(|(text, _)| text.to_string())
                .collect();
            (names.join(" "), style)
        })
        .collect()
}

#[gpui::test]
fn the_block_in_fronts_name_glows_in_the_accent_and_goes_with_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let names = two_blocks(window, &mut cx);
    let accent = cx.update(|window, cx| Theme::get(window, cx).accent);
    let glow = backdrop::front_name(accent);

    run(&mut cx, "block.focus", &names[0]);
    assert_eq!(glowing(&mut cx), [], "none till Settings say");
    set(&mut cx, |settings| settings.mark_block_in_front = true);
    assert_eq!(glowing(&mut cx), [("clip.mp4".to_owned(), glow)]);
    // All round it, not cut to the name, which is cut short where it's
    // too long, nor to the block.
    let (backdrops, clips) =
        cx.update(|window, _| (window.painted_backdrops(), window.painted_backdrop_clips()));
    let at = backdrops
        .iter()
        .position(|(_, style)| style.glow_color.a > 0.)
        .unwrap();
    let [shape, drawn, clip] = clips[at];
    assert!(
        drawn.left() < shape.left() && drawn.bottom() > shape.bottom(),
        "its halo: {drawn:?} round {shape:?}"
    );
    assert!(
        clip.contains(&drawn.origin) && clip.contains(&drawn.bottom_right()),
        "all of it drawn: {drawn:?} in {clip:?}"
    );
    run(&mut cx, "block.focus", &names[1]);
    assert_eq!(
        glowing(&mut cx),
        [("clip-ip.mkv".to_owned(), glow)],
        "the other's, in front now"
    );
    // Its name cut short, the name as it shows.
    set(&mut cx, |settings| {
        settings.file_names = FileNames::NoExtension
    });
    assert_eq!(glowing(&mut cx), [("clip-ip".to_owned(), glow)]);
}

#[gpui::test]
fn no_name_glows_off_alone_maximized_unseen_or_nameless(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let names = two_blocks(window, &mut cx);
    set(&mut cx, |settings| settings.mark_block_in_front = true);
    run(&mut cx, "block.focus", &names[1]);
    assert_eq!(glowing(&mut cx).len(), 1, "it glows");

    set(&mut cx, |settings| settings.mark_block_in_front = false);
    assert_eq!(glowing(&mut cx), [], "unless Settings say");
    set(&mut cx, |settings| settings.mark_block_in_front = true);

    set(&mut cx, |settings| settings.file_names = FileNames::Off);
    assert_eq!(glowing(&mut cx), [], "no name to glow");
    set(&mut cx, |settings| settings.file_names = FileNames::Full);

    // The others hidden, there's one block to see.
    run(&mut cx, "block.zoom", &names[1]);
    assert_eq!(glowing(&mut cx), [], "maximized");
    run(&mut cx, "block.zoom", &names[1]);
    assert_eq!(glowing(&mut cx).len(), 1, "back among the others");

    // Its header hidden with the controls, the mouse out of the window.
    set(&mut cx, |settings| {
        settings.controls = ControlsVisibility::OnHover
    });
    cx.simulate_event(MouseExitEvent {
        position: point(px(-4.), px(-4.)),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    testing::finish_quick_fades(&mut cx);
    assert!(!testing::shows(&mut cx, "block-title"), "its header hidden");
    assert_eq!(glowing(&mut cx), [], "with its header");
    set(&mut cx, |settings| {
        settings.controls = ControlsVisibility::Always
    });

    run(&mut cx, "block.close", &names[0]);
    testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks().len() == 1)
            .unwrap()
    });
    assert!(testing::shows(&mut cx, "block-title"), "its name shows");
    assert_eq!(glowing(&mut cx), [], "alone");
}

/// Where the line `text` is drawn now.
fn text_at(cx: &mut VisualTestContext, text: &str) -> Bounds<Pixels> {
    testing::painted(cx)
        .into_iter()
        .find(|(line, _)| line.as_ref() == text)
        .unwrap_or_else(|| panic!("{text:?} isn't drawn"))
        .1
}

/// How far right marking the block in front puts the name `name`: the
/// room round it.
fn room_round(cx: &mut VisualTestContext, name: &str) -> Pixels {
    set(cx, |settings| settings.mark_block_in_front = false);
    let unmarked = text_at(cx, name);
    set(cx, |settings| settings.mark_block_in_front = true);
    let marked = text_at(cx, name);
    assert_eq!(marked.top(), unmarked.top(), "{name} no higher or lower");
    marked.left() - unmarked.left()
}

/// The glow round the name of the block in front, drawn now, and the name
/// in it; panics unless it's a pill, its ends half as wide as it's high.
fn glow_round(cx: &mut VisualTestContext, name: &str) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let glows: Vec<(Bounds<Pixels>, Corners<Pixels>)> = cx.update(|window, _| {
        (window.painted_backdrops().into_iter())
            .zip(window.painted_backdrop_corners())
            .filter(|((_, style), _)| style.glow_color.a > 0.)
            .map(|((bounds, _), corners)| (bounds, corners))
            .collect()
    });
    assert_eq!(glows.len(), 1, "one name glows");
    let (pill, corners) = glows[0];
    let round = [
        corners.top_left,
        corners.top_right,
        corners.bottom_right,
        corners.bottom_left,
    ];
    assert!(
        (round.iter()).all(|radius| (*radius - pill.size.height / 2.).abs() < px(0.01)),
        "a pill: {corners:?} for {pill:?}"
    );
    (pill, text_at(cx, name))
}

#[gpui::test]
fn the_glow_is_a_pill_with_room_round_the_name_as_every_name_has(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let names = two_blocks(window, &mut cx);
    // The first a playlist's, where it is in it after its name.
    let first = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    first.update(&mut cx, |block, cx| {
        let files = [fixture("clip.mp4"), fixture("tone.m4a")];
        block.set_playlist(files.into_iter().map(Source::File).collect(), cx)
    });
    run(&mut cx, "block.focus", &names[0]);

    assert_eq!(room_round(&mut cx, "clip.mp4"), MARK_ROOM, "in front");
    assert_eq!(room_round(&mut cx, "clip-ip.mkv"), MARK_ROOM, "the other");
    let (pill, name) = glow_round(&mut cx, "clip.mp4");
    assert!(
        (name.left() - pill.left() - MARK_ROOM).abs() < px(0.5)
            && (pill.right() - name.right() - MARK_ROOM).abs() < px(1.),
        "room each side: {name:?} in {pill:?}"
    );
    assert!(
        (pill.center().y - name.center().y).abs() < px(0.5) && pill.size.height >= name.size.height,
        "as high as the name, round its middle: {name:?} in {pill:?}"
    );
    let counter = text_at(&mut cx, "1 of 2");
    assert!(
        counter.left() > pill.right(),
        "where it is in its playlist after it: {counter:?}, {pill:?}"
    );

    // Another in front, the names where they were, its name glowing.
    let unmoved =
        |cx: &mut VisualTestContext| ["clip.mp4", "clip-ip.mkv"].map(|name| text_at(cx, name));
    let before = unmoved(&mut cx);
    run(&mut cx, "block.focus", &names[1]);
    assert_eq!(unmoved(&mut cx), before, "the names where they were");
    let (pill, name) = glow_round(&mut cx, "clip-ip.mkv");
    assert!(
        (name.left() - pill.left() - MARK_ROOM).abs() < px(0.5)
            && (pill.right() - name.right() - MARK_ROOM).abs() < px(1.),
        "room each side: {name:?} in {pill:?}"
    );
}

#[gpui::test]
fn no_room_round_names_off_alone_or_maximized(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let names = two_blocks(window, &mut cx);
    run(&mut cx, "block.focus", &names[1]);
    assert_eq!(
        room_round(&mut cx, "clip-ip.mkv"),
        MARK_ROOM,
        "among others"
    );

    run(&mut cx, "block.zoom", &names[1]);
    assert_eq!(room_round(&mut cx, "clip-ip.mkv"), px(0.), "maximized");
    run(&mut cx, "block.zoom", &names[1]);

    run(&mut cx, "block.close", &names[0]);
    testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks().len() == 1)
            .unwrap()
    });
    assert_eq!(room_round(&mut cx, "clip-ip.mkv"), px(0.), "alone");
}

#[gpui::test]
fn names_with_room_round_them_give_way_as_names_do(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let names = two_blocks(window, &mut cx);
    set(&mut cx, |settings| settings.mark_block_in_front = true);
    for name in &names {
        run(&mut cx, "block.focus", name);
        let seen = stages(&mut cx, "clip-ip.mkv", "clip-ip");
        assert!(
            seen.is_sorted() && (1..=4).all(|stage| seen.contains(&stage)),
            "in turn, its name not cut short till its extension's gone: {seen:?}"
        );
    }
}
