//! The commands a window's controls send, run as the API runs them: what
//! each does to the block or window it's aimed at.

use std::slice;

use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point};
use serde_json::{Value, json};

use super::open;
use crate::api::{self, Error, Invocation};
use crate::block::Block;
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::recents;
use crate::settings::{Save, Settings};
use crate::testing::{self, find, fixture, hover, wait_until};
use media::tracks::TrackKind;
use ui::theme::layout::WINDOW_SIZE;

/// Run `invocation` as a deferred command does, outside any window's
/// update, and what it hands back.
fn run(cx: &mut VisualTestContext, invocation: Invocation) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| api::run(invocation, cx));
    cx.run_until_parked();
    done
}

/// Run `command`, given `args`, on `block`.
fn run_on(
    cx: &mut VisualTestContext,
    block: &Entity<Block>,
    command: &str,
    args: Value,
) -> Result<Value, Error> {
    let name = block.read_with(cx, |view, _| view.id().to_string());
    run(cx, Invocation::new(command).with_args(args).on_block(name))
}

/// `window`'s blocks.
fn blocks(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<Entity<Block>> {
    window
        .read_with(cx, |player_window, _| player_window.all_blocks())
        .unwrap()
}

/// The API's name for `window`.
fn name(window: PlayerWindowHandle, cx: &VisualTestContext) -> String {
    window
        .read_with(cx, |player_window, _| player_window.id().to_string())
        .unwrap()
}

/// Whether `window` is still open.
fn is_open(window: PlayerWindowHandle, cx: &VisualTestContext) -> bool {
    cx.windows().contains(&window.into())
}

/// The player window the API names `name`.
fn named(name: &str, cx: &VisualTestContext) -> PlayerWindowHandle {
    cx.windows()
        .into_iter()
        .filter_map(PlayerWindowHandle::of)
        .find(|window| {
            window
                .read_with(cx, |player_window, _| {
                    player_window.id().to_string() == name
                })
                .unwrap_or(false)
        })
        .unwrap_or_else(|| panic!("no window {name}"))
}

#[gpui::test]
fn seeking_plays_from_the_time_given_no_later_than_the_end(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = blocks(window, &cx)[0].clone();
    let duration = block.read_with(&cx, |view, _| view.duration()).unwrap();
    let position = |cx: &VisualTestContext| block.read_with(cx, |view, _| view.player().position());

    run_on(&mut cx, &block, "block.playback.seek", json!({"time": 1.0})).unwrap();
    assert!((position(&cx) - 1.0).abs() < 1e-9, "at {}", position(&cx));
    run_on(&mut cx, &block, "block.playback.seek", json!({"time": 1e6})).unwrap();
    assert!(
        position(&cx) <= duration,
        "no further than the end, {duration}: {}",
        position(&cx)
    );
    let before = run_on(&mut cx, &block, "block.playback.seek", json!({"time": -1}));
    assert_eq!(
        before,
        Err(Error::bad_args("block.playback.seek", "time is at least 0"))
    );
}

#[gpui::test]
fn the_seek_bar_dragged_holds_and_let_go_seeks_and_plays_on(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let block = blocks(window, &cx)[0].clone();
    let duration = block.read_with(&cx, |view, _| view.duration()).unwrap();
    let playing =
        |cx: &VisualTestContext| block.read_with(cx, |view, _| view.player().is_playing());
    cx.update(|_, cx| api::hooks::record(cx));
    hover(&mut cx, "block-0");
    let bar = find(&mut cx, "seek");
    let from = point(bar.left() + bar.size.width * 0.2, bar.center().y);
    let to = point(from.x + bar.size.width * 0.5, from.y);

    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!playing(&cx), "it holds while dragged");
    assert_eq!(
        cx.update(|_, cx| api::hooks::recorded(cx)),
        [],
        "it follows here, sending nothing"
    );

    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let sent = cx.update(|_, cx| api::hooks::recorded(cx));
    assert_eq!(sent.len(), 1, "one seek, once let go: {sent:?}");
    assert_eq!(sent[0].command, "block.playback.seek");
    let time = sent[0].args["time"].as_f64().unwrap();
    assert!((time / duration - 0.7).abs() < 0.1, "{time} of {duration}");
    let at = block.read_with(&cx, |view, _| view.player().position());
    assert!((at - time).abs() < 0.5, "at {at}, sent {time}");
    assert!(playing(&cx), "it plays on, as it played before the drag");

    // Played from there, the bar follows playback again.
    run_on(
        &mut cx,
        &block,
        "block.playback.seek",
        json!({"time": 0.25}),
    )
    .unwrap();
    let (bar, at) = block.read_with(&cx, |view, _| (view.bar_position(), view.position()));
    assert!(
        (at - 0.25).abs() < 0.2 && (bar - at).abs() < 1e-9,
        "the bar at {bar}, playing at {at}"
    );
}

#[gpui::test]
fn set_volume_sets_it_in_percent_and_unmutes_unless_none(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = blocks(window, &cx)[0].clone();
    let sound = |cx: &VisualTestContext| {
        block.read_with(cx, |view, _| {
            (view.player().volume(), view.player().is_muted())
        })
    };
    block.update(&mut cx, |view, _| view.set_muted(true));

    run_on(
        &mut cx,
        &block,
        "block.audio.set_volume",
        json!({"volume": 0}),
    )
    .unwrap();
    assert_eq!(sound(&cx), (0.0, true), "none leaves it muted");
    run_on(
        &mut cx,
        &block,
        "block.audio.set_volume",
        json!({"volume": 40}),
    )
    .unwrap();
    assert_eq!(sound(&cx), (0.4, false));
    let loud = run_on(
        &mut cx,
        &block,
        "block.audio.set_volume",
        json!({"volume": 101}),
    );
    assert_eq!(
        loud,
        Err(Error::bad_args(
            "block.audio.set_volume",
            "volume is at most 100"
        ))
    );
}

#[gpui::test]
fn play_file_instead_plays_another_in_the_block_as_this_one_was(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = blocks(window, &cx)[0].clone();
    block.update(&mut cx, |view, cx| {
        view.set_muted(true);
        view.turn_loop(|_| true, cx);
    });
    run_on(
        &mut cx,
        &block,
        "block.audio.set_volume",
        json!({"volume": 0}),
    )
    .unwrap();
    let opus = fixture("clip-opus.mkv");

    run_on(
        &mut cx,
        &block,
        "block.playback.play_file",
        json!({"path": opus}),
    )
    .unwrap();
    assert_eq!(
        blocks(window, &cx),
        slice::from_ref(&block),
        "in the same block"
    );
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| {
            view.file() == Some(opus.as_path()) && view.player().is_known()
        })
    });
    block.read_with(&cx, |view, _| {
        let player = view.player();
        assert_eq!(player.volume(), 0.0);
        assert!(player.is_muted() && player.is_looping(), "as the other was");
    });
    let noted = cx.update(|_, cx| recents::FILES.list(cx));
    assert_eq!(noted[0], opus.to_string_lossy(), "played lately, first");

    let relative = run_on(
        &mut cx,
        &block,
        "block.playback.play_file",
        json!({"path": "clip.mp4"}),
    );
    assert_eq!(
        relative,
        Err(Error::bad_args(
            "block.playback.play_file",
            "clip.mp4: give a file's full path"
        ))
    );
}

/// Play File Instead takes a file by its file:// URL, as Plays names one
/// whose name isn't UTF-8, and plays that file, by its name whole; a URL
/// of anything but a file it refuses, as a path that isn't full.
#[gpui::test]
fn play_file_instead_takes_a_file_by_its_url_its_name_whole(cx: &mut TestAppContext) {
    use std::os::unix::ffi::OsStrExt;
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = blocks(window, &cx)[0].clone();
    let plays = |cx: &mut VisualTestContext, file: &std::path::Path| {
        wait_until(cx, |cx| {
            block.read_with(cx, |view, _| view.file() == Some(file))
        });
    };

    let opus = fixture("clip-opus.mkv");
    let url = url::Url::from_file_path(&opus).unwrap().to_string();
    let run = run_on(
        &mut cx,
        &block,
        "block.playback.play_file",
        json!({"path": url}),
    );
    assert_eq!(run.map(|_| ()), Ok(()));
    plays(&mut cx, &opus);

    let odd = opus.with_file_name(std::ffi::OsStr::from_bytes(b"clip\xff.mkv"));
    let whole = media::source::address(&odd);
    assert!(whole.starts_with("file:///"), "{whole}");
    let run = run_on(
        &mut cx,
        &block,
        "block.playback.play_file",
        json!({"path": whole}),
    );
    assert_eq!(run.map(|_| ()), Ok(()));
    plays(&mut cx, &odd);
    let noted = cx.update(|_, cx| recents::FILES.list(cx));
    assert_eq!(noted[0], whole, "noted by it too");

    let elsewhere = run_on(
        &mut cx,
        &block,
        "block.playback.play_file",
        json!({"path": "https://example.com/a.mkv"}),
    );
    assert_eq!(
        elsewhere,
        Err(Error::bad_args(
            "block.playback.play_file",
            "https://example.com/a.mkv: give a file's full path"
        ))
    );
    // No file's path has a zero in it.
    for zero in ["/media/a\0.mkv", "file:///media/a%00.mkv"] {
        let refused = run_on(
            &mut cx,
            &block,
            "block.playback.play_file",
            json!({"path": zero}),
        );
        let why = format!("{zero}: give a file's full path");
        assert_eq!(
            refused,
            Err(Error::bad_args("block.playback.play_file", why))
        );
    }
    plays(&mut cx, &odd);
}

#[gpui::test]
fn tracks_are_picked_by_number_and_subtitles_by_none_too(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-subs.mkv"], false);
    let block = blocks(window, &cx)[0].clone();
    let selected = |cx: &VisualTestContext, kind| {
        block.read_with(cx, |view, _| {
            view.player().info().and_then(|info| info.selected(kind))
        })
    };
    // The decoder says what plays once it has switched: of two picked one
    // after the other, the first may show for a moment.
    let settles = |cx: &mut VisualTestContext, kind, track: Option<usize>| {
        wait_until(cx, |cx| {
            block.read_with(cx, |view, _| {
                view.player().info().and_then(|info| info.selected(kind))
            }) == track
        });
    };

    run_on(
        &mut cx,
        &block,
        "block.subtitles.select_track",
        json!({"number": 1}),
    )
    .unwrap();
    assert_eq!(
        selected(&cx, TrackKind::Subtitle),
        Some(2),
        "stream 2, its first"
    );
    run_on(&mut cx, &block, "block.subtitles.select_track", Value::Null).unwrap();
    settles(&mut cx, TrackKind::Subtitle, None);
    run_on(
        &mut cx,
        &block,
        "block.subtitles.select_track",
        json!({"number": 1}),
    )
    .unwrap();
    run_on(
        &mut cx,
        &block,
        "block.subtitles.select_track",
        json!({"number": null}),
    )
    .unwrap();
    settles(&mut cx, TrackKind::Subtitle, None);

    run_on(
        &mut cx,
        &block,
        "block.audio.select_track",
        json!({"number": 1}),
    )
    .unwrap();
    assert_eq!(selected(&cx, TrackKind::Audio), Some(1));
    for (command, number) in [
        ("block.audio.select_track", 2),
        ("block.video.select_track", 2),
        ("block.subtitles.select_track", 2),
    ] {
        let missing = run_on(&mut cx, &block, command, json!({"number": number}));
        assert_eq!(missing, Err(Error::not_found("track", "2")), "{command}");
    }
    let none = run_on(&mut cx, &block, "block.audio.select_track", Value::Null);
    assert!(
        matches!(none, Err(Error::BadArgs { .. })),
        "audio needs a number: {none:?}"
    );
}

#[gpui::test]
fn a_block_is_maximized_and_moved_about_its_grid(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "tone.m4a"],
        false,
    );
    let [a, b, c] = &blocks(window, &cx)[..] else {
        panic!("three blocks");
    };
    let maximized = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.maximized())
            .unwrap()
    };

    run_on(&mut cx, b, "block.zoom", Value::Null).unwrap();
    assert_eq!(maximized(&cx), Some(b.entity_id()));
    run_on(&mut cx, b, "block.zoom", Value::Null).unwrap();
    assert_eq!(maximized(&cx), None, "and back");
    assert!(
        !cx.update(|window, _| window.is_fullscreen()),
        "the window stays as it is among others"
    );

    run_on(&mut cx, a, "block.move", json!({"position": 3})).unwrap();
    assert_eq!(blocks(window, &cx), [b.clone(), c.clone(), a.clone()]);
    run_on(&mut cx, a, "block.move", json!({"position": 1})).unwrap();
    assert_eq!(blocks(window, &cx), [a.clone(), b.clone(), c.clone()]);
    let past = run_on(&mut cx, a, "block.move", json!({"position": 4}));
    assert_eq!(
        past,
        Err(Error::bad_args(
            "block.move",
            "position is at most 3, as many as the grid has blocks"
        ))
    );

    // Alone, it fills the screen.
    for block in [b, c] {
        run_on(&mut cx, block, "block.close", Value::Null).unwrap();
    }
    run_on(&mut cx, a, "block.zoom", Value::Null).unwrap();
    assert!(cx.update(|window, _| window.is_fullscreen()));
    assert_eq!(maximized(&cx), None);
}

#[gpui::test]
fn a_block_moves_to_another_window_or_one_of_its_own_and_plays_on(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    // The tone is a second long, the clip two: they play on as long as the
    // test does, so what stops them is moving them, as slow as the machine
    // is.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.loop_by_default = true));
    open(first, &mut cx, &["clip.mp4", "tone.m4a"], true);
    let [a, b] = &blocks(first, &cx)[..] else {
        panic!("two blocks");
    };
    let second = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let mut second_cx = VisualTestContext::from_window(second.into(), &cx);
    open(second, &mut second_cx, &["clip-ip.mkv"], false);
    let c = blocks(second, &cx)[0].clone();
    let playing = |block: &Entity<Block>, cx: &VisualTestContext| {
        block.read_with(cx, |view, _| view.player().is_playing())
    };
    let in_front = |cx: &VisualTestContext| {
        second
            .read_with(cx, |player_window, _| player_window.active_block())
            .unwrap()
    };

    let to = json!({"window": name(second, &cx)});
    run_on(&mut cx, a, "block.move_to_window", to.clone()).unwrap();
    assert_eq!(
        blocks(first, &cx),
        slice::from_ref(b),
        "open with the other"
    );
    assert_eq!(blocks(second, &cx), [c.clone(), a.clone()], "last there");
    assert!(playing(a, &cx), "it plays on");
    assert_eq!(in_front(&cx), Some(a.clone()), "keys go to it there");
    run_on(&mut cx, &c, "block.move_to_window", to.clone()).unwrap();
    assert_eq!(
        blocks(second, &cx),
        [c.clone(), a.clone()],
        "one there already stays where it is"
    );
    let nowhere = run_on(
        &mut cx,
        a,
        "block.move_to_window",
        json!({"window": "nowhere"}),
    );
    assert!(
        matches!(nowhere, Err(ref err) if err.is_not_found()),
        "{nowhere:?}"
    );

    let opened = run_on(&mut cx, b, "block.move_to_new_window", Value::Null).unwrap();
    let own = named(opened["window"].as_str().expect("its window"), &cx);
    assert_ne!(own, first);
    assert_ne!(own, second);
    assert_eq!(blocks(own, &cx), slice::from_ref(b));
    assert!(
        !is_open(first, &cx),
        "the window its last block left closes"
    );
    assert!(playing(b, &cx), "it plays on");

    // Its last block moved to a window there already.
    run_on(&mut cx, b, "block.move_to_window", to).unwrap();
    assert_eq!(blocks(second, &cx), [c.clone(), a.clone(), b.clone()]);
    assert!(!is_open(own, &cx), "that one closes too");
    assert!(playing(b, &cx), "it plays on");
}

#[gpui::test]
fn a_block_goes_beside_another_or_swaps_places_with_it_in_its_window_or_another(
    cx: &mut TestAppContext,
) {
    let (first, mut cx) = testing::start(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.loop_by_default = true));
    open(first, &mut cx, &["clip.mp4", "clip-ip.mkv"], true);
    let [a, b] = &blocks(first, &cx)[..] else {
        panic!("two blocks");
    };
    let second = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let mut second_cx = VisualTestContext::from_window(second.into(), &cx);
    open(second, &mut second_cx, &["tone.m4a"], true);
    let c = blocks(second, &cx)[0].clone();
    let id = |block: &Entity<Block>, cx: &VisualTestContext| {
        block.read_with(cx, |view, _| view.id().to_string())
    };
    let (a_id, b_id, c_id) = (id(a, &cx), id(b, &cx), id(&c, &cx));
    let arranged = |window: PlayerWindowHandle, cx: &mut VisualTestContext| {
        let inspect = Invocation::new("window.inspect").in_window(name(window, cx));
        run(cx, inspect).unwrap()["arranged"].clone()
    };
    let playing = |block: &Entity<Block>, cx: &VisualTestContext| {
        block.read_with(cx, |view, _| view.player().is_playing())
    };
    assert_eq!(arranged(first, &mut cx), Value::Null, "in rows");

    run_on(
        &mut cx,
        a,
        "block.place",
        json!({"beside": b_id, "side": "below"}),
    )
    .unwrap();
    assert_eq!(arranged(first, &mut cx), json!({"column": [b_id, a_id]}));
    assert_eq!(blocks(first, &cx), [b.clone(), a.clone()]);
    run_on(&mut cx, a, "block.swap", json!({"with": b_id})).unwrap();
    assert_eq!(arranged(first, &mut cx), json!({"column": [a_id, b_id]}));
    assert_eq!(blocks(first, &cx), [a.clone(), b.clone()]);

    let itself = run_on(
        &mut cx,
        a,
        "block.place",
        json!({"beside": a_id, "side": "left"}),
    );
    assert_eq!(
        itself,
        Err(Error::bad_args(
            "block.place",
            "a block can't go beside itself"
        ))
    );
    let nowhere = run_on(&mut cx, a, "block.swap", json!({"with": "nowhere"}));
    assert!(
        matches!(nowhere, Err(ref err) if err.is_not_found()),
        "{nowhere:?}"
    );

    // From another window, by its id.
    run_on(
        &mut cx,
        &c,
        "block.place",
        json!({"beside": a_id, "side": "right"}),
    )
    .unwrap();
    assert_eq!(
        arranged(first, &mut cx),
        json!({"column": [{"row": [a_id, c_id]}, b_id]})
    );
    assert!(!is_open(second, &cx), "the window it was alone in closes");
    assert!(playing(&c, &cx), "it plays on");
    let back = run_on(&mut cx, &c, "block.move_to_new_window", Value::Null).unwrap();
    let back = named(back["window"].as_str().expect("its window"), &cx);
    assert_eq!(arranged(first, &mut cx), json!({"column": [a_id, b_id]}));
    run_on(&mut cx, &c, "block.swap", json!({"with": b_id})).unwrap();
    assert_eq!(arranged(first, &mut cx), json!({"column": [a_id, c_id]}));
    assert_eq!(blocks(back, &cx), slice::from_ref(b), "in its place");
    assert!(is_open(back, &cx), "a window swapped out of stays open");
    assert!(playing(b, &cx) && playing(&c, &cx), "both play on");
}

#[gpui::test]
fn open_plays_paths_and_urls_in_the_window_named_or_in_front(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    let second = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    cx.run_until_parked();
    let clip = fixture("clip.mp4");
    let path = clip.display().to_string();
    let url = format!("file://{path}");

    let there = name(second, &cx);
    let open = Invocation::new("app.open")
        .with_args(json!({"urls": [path, url]}))
        .in_window(there.clone());
    let opened = run(&mut cx, open).unwrap();
    assert_eq!(opened, json!({"window": there}));
    // A path and a file:// URL, in the window named.
    wait_until(&mut cx, |cx| {
        second
            .read_with(cx, |player_window, _| player_window.all_blocks().len() == 2)
            .unwrap()
    });
    assert!(blocks(first, &cx).is_empty());

    for (url, why) in [
        ("clip.mp4", "clip.mp4: give a file's full path, or a URL"),
        (
            "gopher://192.0.2.1/clip.mp4",
            "gopher://192.0.2.1/clip.mp4: gopher:// streams aren't supported",
        ),
        (
            "/media/a\0.mkv",
            "/media/a\0.mkv: give a file's full path, or a URL",
        ),
        (
            "file:///media/a%00.mkv",
            "file:///media/a%00.mkv: file:// streams aren't supported",
        ),
    ] {
        let wrong = run(
            &mut cx,
            Invocation::new("app.open").with_args(json!({"urls": [url]})),
        );
        assert_eq!(wrong, Err(Error::bad_args("app.open", why)));
    }
    let none = run(
        &mut cx,
        Invocation::new("app.open").with_args(json!({"urls": []})),
    );
    assert!(matches!(none, Err(Error::BadArgs { .. })), "{none:?}");
}

#[gpui::test]
fn open_with_no_window_open_opens_one(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let path = fixture("clip.mp4").display().to_string();

    let opened = run(
        &mut cx,
        Invocation::new("app.open").with_args(json!({"urls": [path]})),
    )
    .unwrap();
    let new = named(opened["window"].as_str().expect("its window"), &cx);
    assert_ne!(new, window);
    wait_until(&mut cx, |cx| {
        new.read_with(cx, |player_window, _| player_window.all_blocks().len() == 1)
            .unwrap()
    });
}

/// What `invocation` answers over the socket, run, then `meanwhile`, once
/// it does.
fn answered(
    cx: &mut VisualTestContext,
    invocation: Invocation,
    meanwhile: impl FnOnce(&mut VisualTestContext),
) -> Option<Result<Value, Error>> {
    let checking = api::hooks::checking_later();
    let answer = TestAppContext::update(cx, |cx| api::run_answered(invocation, cx));
    let api::Answer::Later(answer) = answer else {
        panic!("an answer later")
    };
    assert_eq!(api::hooks::checking_later(), checking + 1, "unchecked");
    meanwhile(cx);
    let (send, mut done) = futures::channel::oneshot::channel();
    TestAppContext::update(cx, |cx| {
        cx.spawn(async move |_| send.send(answer.await)).detach();
    });
    cx.run_until_parked();
    done.try_recv().ok().flatten()
}

#[gpui::test]
fn open_answers_later_with_the_blocks_it_made_or_why_not_as_its_window_closes_first(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    let clip = fixture("clip.mp4").display().to_string();
    let open = Invocation::new("app.open").with_args(json!({"urls": [clip]}));
    let opened = answered(&mut cx, open.clone(), |_| {});
    let block = blocks(window, &cx)[0].read_with(&cx, |view, _| view.id().to_string());
    let id = name(window, &cx);
    assert_eq!(opened, Some(Ok(json!({"window": id, "blocks": [block]}))));

    let closed = answered(&mut cx, open, |cx| {
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    });
    let why = "the window closed before what it opened was";
    assert_eq!(closed, Some(Err(Error::failed(why))));
}

#[gpui::test]
fn open_plays_each_as_it_opens_or_opens_it_paused_whatever_settings_say(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let clip = fixture("clip.mp4").display().to_string();
    for (autoplay, settings_say, count) in [(false, true, 1), (true, false, 2)] {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = settings_say));
        let open =
            Invocation::new("app.open").with_args(json!({"urls": [clip], "autoplay": autoplay}));
        run(&mut cx, open).unwrap();
        wait_until(&mut cx, |cx| {
            window
                .update(cx, |player_window, _, cx| {
                    let players = player_window.all_blocks();
                    let last = players.last().filter(|_| players.len() == count);
                    last.is_some_and(|view| {
                        view.update(cx, |view, cx| {
                            view.background_tick(cx);
                            view.player().is_known() && view.has_started() == autoplay
                        })
                    })
                })
                .unwrap()
        });
        let last = blocks(window, &cx).pop().expect("the block opened");
        let playing = last.read_with(&cx, |view, _| view.is_playing());
        assert_eq!(playing, autoplay, "Settings say {settings_say}");
    }
    let wrong = run(
        &mut cx,
        Invocation::new("app.open").with_args(json!({"urls": [clip], "autoplay": "no"})),
    );
    assert_eq!(
        wrong,
        Err(Error::bad_args("app.open", "autoplay is true or false"))
    );
}

/// The blocks with both points turn on together, and off once all of them
/// are on; one without them says how to set them, and holds up none.
#[gpui::test]
fn the_ab_loop_of_every_block_is_turned_on_unless_all_are(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let paths = ["clip.mp4", "clip-ip.mkv", "clip-subs.mkv"].map(fixture);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths.to_vec(), cx)
        })
        .unwrap();
    wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 3, cx));
    let blocks = blocks(window, &cx);
    let toggle = |cx: &mut VisualTestContext| {
        let toggle = Invocation::new("window.playback.ab_loop.toggle");
        TestAppContext::update(cx, |cx| api::run(toggle, cx)).unwrap();
        blocks
            .iter()
            .map(|block| block.read_with(cx, |block, _| block.ab_loop().is_on()))
            .collect::<Vec<_>>()
    };
    // With no points anywhere, none can be on.
    assert_eq!(toggle(&mut cx), [false; 3]);
    for block in &blocks[..2] {
        for (command, time) in [("set_a", 0.5), ("set_b", 1.0)] {
            let command = format!("block.playback.ab_loop.{command}");
            run_on(&mut cx, block, &command, json!({"time": time})).unwrap();
        }
    }
    run_on(
        &mut cx,
        &blocks[0],
        "block.playback.ab_loop.on",
        Value::Null,
    )
    .unwrap();
    assert_eq!(toggle(&mut cx), [true, true, false], "one was on");
    let note = blocks[2].read_with(&cx, |block, _| block.noted());
    assert!(note.is_some_and(|note| note.starts_with("Set A")));
    assert_eq!(toggle(&mut cx), [false; 3], "all that could be were on");
}
