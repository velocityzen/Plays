//! The header's buttons and names, over blocks in a window of the test's
//! own, and how much of its names fits.

use gpui::{TestAppContext, VisualTestContext, px, size};
use serde_json::json;

use super::{Shown, Widths, fitting};
use crate::api::{self, Invocation};
use crate::settings::{FileNames, Save, Settings};
use crate::testing::{self, fixture};

#[gpui::test]
fn each_button_says_what_it_does_and_its_keys(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let clip = fixture("clip.mp4");
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![clip.clone(), clip], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 2, cx));
    assert!(started, "they open");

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
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");

    let each_in_turn = |seen: Vec<usize>| {
        assert!(seen.is_sorted(), "each in turn: {seen:?}");
        for stage in 0..=4 {
            assert!(seen.contains(&stage), "{stage} somewhere: {seen:?}");
        }
    };
    each_in_turn(stages(&mut cx, "clip.mp4", "clip"));

    // Another file played in it instead is called as that is.
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    block.update(&mut cx, |block, cx| {
        block.play_instead(fixture("tone.m4a"), cx)
    });
    let opened = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| {
            block.header_title() == "tone.m4a" && block.player().is_known()
        })
    });
    assert!(opened, "the other opens");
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
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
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
