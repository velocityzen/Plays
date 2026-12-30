use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::{self, Error, Invocation};
use crate::block::Block;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::settings::{Debanding, Deblocking, Upscaling, VideoFit};
use crate::testing::{self, fixture};
use ui::theme::layout::WINDOW_SIZE;

/// The blocks of `window` once `files` have opened in it.
fn opened(
    window: PlayerWindowHandle,
    files: &[&str],
    cx: &mut VisualTestContext,
) -> Vec<Entity<Block>> {
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let blocks = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks())
            .unwrap()
    };
    testing::wait_until(cx, |cx| {
        let blocks = blocks(cx);
        blocks.len() == files.len()
            && blocks
                .iter()
                .all(|block| block.read_with(cx, |view, _| view.player().is_known()))
    });
    blocks(cx)
}

fn run(cx: &mut VisualTestContext, invocation: Invocation) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| api::run(invocation, cx));
    cx.run_until_parked();
    done
}

fn fits(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<VideoFit> {
    blocks
        .iter()
        .map(|block| block.read_with(cx, |view, _| view.fit()))
        .collect()
}

#[gpui::test]
fn fit_or_fill_a_block_each_in_a_window_or_each_in_every_window(cx: &mut TestAppContext) {
    use VideoFit::{Fill, Fit};

    let (first, mut cx) = testing::start(cx);
    let two = opened(first, &["clip.mp4", "clip-subs.mkv"], &mut cx);
    let second =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    let one = opened(second, &["clip.mp4"], &mut cx);
    let all = |cx: &VisualTestContext| (fits(&two, cx), fits(&one, cx));
    let fit = |fit: &str| json!({ "fit": fit });
    let name = |block: &Entity<Block>, cx: &VisualTestContext| {
        block.read_with(cx, |view, _| view.id().to_string())
    };
    let window = first
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();

    let block = name(&two[1], &cx);
    let on_block = |how: &str| {
        Invocation::new("block.fit")
            .with_args(fit(how))
            .on_block(block.clone())
    };
    run(&mut cx, on_block("fill")).unwrap();
    assert_eq!(all(&cx), (vec![Fit, Fill], vec![Fit]), "the block");
    run(&mut cx, on_block("fit")).unwrap();
    assert_eq!(all(&cx), (vec![Fit, Fit], vec![Fit]));

    let in_window = Invocation::new("window.fit")
        .with_args(fit("fill"))
        .in_window(window);
    run(&mut cx, in_window).unwrap();
    assert_eq!(all(&cx), (vec![Fill, Fill], vec![Fit]), "the window");

    run(&mut cx, Invocation::new("app.fit").with_args(fit("fill"))).unwrap();
    assert_eq!(all(&cx), (vec![Fill, Fill], vec![Fill]), "every window");
    run(&mut cx, Invocation::new("app.fit").with_args(fit("fit"))).unwrap();
    assert_eq!(all(&cx), (vec![Fit, Fit], vec![Fit]));

    let neither = Invocation::new("app.fit").with_args(fit("zoom"));
    assert!(run(&mut cx, neither).is_err(), "fit or fill");
    assert_eq!(all(&cx), (vec![Fit, Fit], vec![Fit]));
}

fn upscalings(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<Upscaling> {
    blocks
        .iter()
        .map(|block| block.read_with(cx, |view, _| view.upscaling()))
        .collect()
}

#[gpui::test]
fn upscaling_is_picked_or_stepped_for_a_block_or_each_in_a_window_or_in_every_window(
    cx: &mut TestAppContext,
) {
    use Upscaling::{Nearest, Sharp, Smooth};

    let (first, mut cx) = testing::start(cx);
    let two = opened(first, &["clip.mp4", "clip-subs.mkv"], &mut cx);
    let second =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    let one = opened(second, &["clip.mp4"], &mut cx);
    let all = |cx: &VisualTestContext| (upscalings(&two, cx), upscalings(&one, cx));
    let block = two[1].read_with(&cx, |view, _| view.id().to_string());
    let window = first
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    // `command` on the block, in the window or everywhere, as its first
    // word says, given `upscaling` if any.
    let ask = |command: &str, upscaling: Option<Value>| {
        let invocation = Invocation::new(command)
            .with_args(upscaling.map_or(Value::Null, |way| json!({ "upscaling": way })));
        match command.split('.').next() {
            Some("block") => invocation.on_block(block.clone()),
            Some("window") => invocation.in_window(window.clone()),
            _ => invocation,
        }
    };
    let way = |word: &str| Some(json!(word));

    run(&mut cx, ask("block.video.set_upscaling", way("nearest"))).unwrap();
    assert_eq!(all(&cx), (vec![Smooth, Nearest], vec![Smooth]), "the block");
    let target = ask("block.video.set_upscaling", None).target;
    let state = TestAppContext::update(&cx, |cx| {
        api::state("block.video.set_upscaling", &target, cx)
    });
    assert_eq!(state.unwrap(), json!("nearest"), "as it says it");
    run(&mut cx, ask("block.video.next_upscaling", None)).unwrap();
    assert_eq!(all(&cx).0, [Smooth, Smooth], "round to the first");
    run(&mut cx, ask("block.video.previous_upscaling", None)).unwrap();
    assert_eq!(all(&cx).0, [Smooth, Nearest], "back round to the last");
    run(&mut cx, ask("block.video.set_upscaling", way("sharp"))).unwrap();
    assert_eq!(all(&cx).0, [Smooth, Sharp], "as it's asked each time");

    run(&mut cx, ask("window.video.set_upscaling", way("sharp"))).unwrap();
    assert_eq!(all(&cx), (vec![Sharp, Sharp], vec![Smooth]), "the window");
    run(&mut cx, ask("window.video.next_upscaling", None)).unwrap();
    assert_eq!(all(&cx), (vec![Nearest, Nearest], vec![Smooth]));
    run(&mut cx, ask("window.video.previous_upscaling", None)).unwrap();
    assert_eq!(all(&cx), (vec![Sharp, Sharp], vec![Smooth]));

    run(&mut cx, ask("app.video.set_upscaling", way("nearest"))).unwrap();
    let everywhere = (vec![Nearest, Nearest], vec![Nearest]);
    assert_eq!(all(&cx), everywhere, "every window");
    run(&mut cx, ask("app.video.next_upscaling", None)).unwrap();
    assert_eq!(all(&cx), (vec![Smooth, Smooth], vec![Smooth]));
    run(&mut cx, ask("app.video.previous_upscaling", None)).unwrap();
    assert_eq!(all(&cx), everywhere);

    let commands = [
        "block.video.set_upscaling",
        "window.video.set_upscaling",
        "app.video.set_upscaling",
    ];
    for wrong in [way("bicubic"), way(""), Some(json!(2)), None] {
        for command in commands {
            let refused = run(&mut cx, ask(command, wrong.clone())).is_err();
            assert!(refused, "{command} {wrong:?}");
        }
    }
    assert_eq!(all(&cx), everywhere, "left as they were");
}

#[gpui::test]
fn fit_and_fill_toggle_a_block_each_in_a_window_or_each_in_every_window(cx: &mut TestAppContext) {
    use VideoFit::{Fill, Fit};

    let (first, mut cx) = testing::start(cx);
    let two = opened(first, &["clip.mp4", "tone.m4a"], &mut cx);
    let second =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    let one = opened(second, &["clip.mp4"], &mut cx);
    let all = |cx: &VisualTestContext| (fits(&two, cx), fits(&one, cx));
    let block = two[0].read_with(&cx, |view, _| view.id().to_string());
    let window = first
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    let on_block = || Invocation::new("block.fit.toggle").on_block(block.clone());
    let in_window = || Invocation::new("window.fit.toggle").in_window(window.clone());
    let everywhere = || Invocation::new("app.fit.toggle");

    run(&mut cx, on_block()).unwrap();
    assert_eq!(all(&cx), (vec![Fill, Fit], vec![Fit]), "the block");
    run(&mut cx, on_block()).unwrap();
    assert_eq!(all(&cx), (vec![Fit, Fit], vec![Fit]), "and back");

    // The sound alone has nothing to fill with.
    run(&mut cx, in_window()).unwrap();
    assert_eq!(all(&cx), (vec![Fill, Fit], vec![Fit]), "the window");
    run(&mut cx, in_window()).unwrap();
    assert_eq!(all(&cx), (vec![Fit, Fit], vec![Fit]), "all filled");

    run(&mut cx, on_block()).unwrap();
    run(&mut cx, everywhere()).unwrap();
    assert_eq!(all(&cx), (vec![Fill, Fit], vec![Fill]), "some filled");
    run(&mut cx, everywhere()).unwrap();
    assert_eq!(all(&cx), (vec![Fit, Fit], vec![Fit]), "all filled");
}

#[gpui::test]
fn control_backslash_fits_or_fills_the_block_and_with_shift_the_window(cx: &mut TestAppContext) {
    use VideoFit::{Fill, Fit};

    let (window, mut cx) = testing::start(cx);
    let blocks = opened(window, &["clip.mp4", "clip-subs.mkv"], &mut cx);
    // Shift and \ type |.
    testing::press(&mut cx, "ctrl-|");
    cx.run_until_parked();
    assert_eq!(fits(&blocks, &cx), [Fill, Fill], "the window");
    testing::press(&mut cx, "ctrl-\\");
    cx.run_until_parked();
    let mut fits = fits(&blocks, &cx);
    fits.sort_by_key(|fit| *fit == Fill);
    assert_eq!(fits, [Fit, Fill], "the block in front");
}

/// Whether each block deinterlaces, and how it deblocks.
fn filtering(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<(bool, Deblocking)> {
    blocks
        .iter()
        .map(|block| block.read_with(cx, |view, _| (view.deinterlaces(), view.deblocking())))
        .collect()
}

#[gpui::test]
fn deinterlacing_and_deblocking_are_asked_of_a_block_or_each_in_a_window_or_in_every_window(
    cx: &mut TestAppContext,
) {
    use Deblocking::{Light, Off, Strong};

    let (first, mut cx) = testing::start(cx);
    let two = opened(first, &["clip.mp4", "clip-subs.mkv"], &mut cx);
    let second =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    let one = opened(second, &["clip.mp4"], &mut cx);
    let all = |cx: &VisualTestContext| (filtering(&two, cx), filtering(&one, cx));
    let block = two[1].read_with(&cx, |view, _| view.id().to_string());
    let window = first
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    // `command` on the block, in the window or everywhere, as its first
    // word says, given `deblocking` if any.
    let ask = |command: &str, deblocking: Option<Value>| {
        let invocation = Invocation::new(command)
            .with_args(deblocking.map_or(Value::Null, |way| json!({ "deblocking": way })));
        match command.split('.').next() {
            Some("block") => invocation.on_block(block.clone()),
            Some("window") => invocation.in_window(window.clone()),
            _ => invocation,
        }
    };
    let state = |command: &str, cx: &VisualTestContext| {
        let target = ask(command, None).target;
        TestAppContext::update(cx, |cx| api::state(command, &target, cx)).unwrap()
    };
    let way = |word: &str| Some(json!(word));
    let none = (false, Off);

    run(&mut cx, ask("block.video.deinterlace.toggle", None)).unwrap();
    assert_eq!(all(&cx), (vec![none, (true, Off)], vec![none]), "the block");
    assert_eq!(state("block.video.deinterlace.toggle", &cx), json!(true));
    run(&mut cx, ask("block.video.deinterlace.on", None)).unwrap();
    assert_eq!(all(&cx).0, [none, (true, Off)], "on already");
    run(&mut cx, ask("block.video.deinterlace.off", None)).unwrap();
    run(&mut cx, ask("block.video.deinterlace.off", None)).unwrap();
    assert_eq!(all(&cx).0, [none, none], "off, and off already");
    assert_eq!(state("block.video.deinterlace.toggle", &cx), json!(false));
    run(&mut cx, ask("block.video.deinterlace.toggle", None)).unwrap();

    run(&mut cx, ask("block.video.set_deblocking", way("strong"))).unwrap();
    assert_eq!(all(&cx).0, [none, (true, Strong)]);
    assert_eq!(
        state("block.video.set_deblocking", &cx),
        json!("strong"),
        "as it says it"
    );
    run(&mut cx, ask("block.video.next_deblocking", None)).unwrap();
    assert_eq!(all(&cx).0, [none, (true, Off)], "round to the first");
    run(&mut cx, ask("block.video.previous_deblocking", None)).unwrap();
    assert_eq!(all(&cx).0, [none, (true, Strong)], "back round to the last");
    run(&mut cx, ask("block.video.set_deblocking", way("light"))).unwrap();
    assert_eq!(all(&cx).0, [none, (true, Light)], "as it's asked each time");

    // Not all deinterlace, so all do; then all do, so none does.
    run(&mut cx, ask("window.video.deinterlace.toggle", None)).unwrap();
    assert_eq!(
        all(&cx),
        (vec![(true, Off), (true, Light)], vec![none]),
        "the window"
    );
    run(&mut cx, ask("window.video.deinterlace.toggle", None)).unwrap();
    assert_eq!(all(&cx), (vec![none, (false, Light)], vec![none]));
    run(&mut cx, ask("window.video.deinterlace.on", None)).unwrap();
    run(&mut cx, ask("window.video.set_deblocking", way("strong"))).unwrap();
    assert_eq!(all(&cx), (vec![(true, Strong), (true, Strong)], vec![none]));
    run(&mut cx, ask("window.video.next_deblocking", None)).unwrap();
    assert_eq!(all(&cx), (vec![(true, Off), (true, Off)], vec![none]));
    run(&mut cx, ask("window.video.previous_deblocking", None)).unwrap();
    run(&mut cx, ask("window.video.deinterlace.off", None)).unwrap();
    assert_eq!(
        all(&cx),
        (vec![(false, Strong), (false, Strong)], vec![none])
    );

    run(&mut cx, ask("app.video.deinterlace.on", None)).unwrap();
    run(&mut cx, ask("app.video.set_deblocking", way("light"))).unwrap();
    let everywhere = (vec![(true, Light), (true, Light)], vec![(true, Light)]);
    assert_eq!(all(&cx), everywhere, "every window");
    run(&mut cx, ask("app.video.next_deblocking", None)).unwrap();
    run(&mut cx, ask("app.video.deinterlace.toggle", None)).unwrap();
    let strong = (false, Strong);
    assert_eq!(all(&cx), (vec![strong, strong], vec![strong]));
    run(&mut cx, ask("app.video.previous_deblocking", None)).unwrap();
    run(&mut cx, ask("app.video.deinterlace.off", None)).unwrap();
    run(&mut cx, ask("app.video.deinterlace.toggle", None)).unwrap();
    assert_eq!(all(&cx), everywhere);

    let commands = [
        "block.video.set_deblocking",
        "window.video.set_deblocking",
        "app.video.set_deblocking",
    ];
    for wrong in [way("medium"), way(""), Some(json!(2)), None] {
        for command in commands {
            let refused = run(&mut cx, ask(command, wrong.clone())).is_err();
            assert!(refused, "{command} {wrong:?}");
        }
    }
    assert_eq!(all(&cx), everywhere, "left as they were");
}

#[gpui::test]
fn debanding_is_asked_of_a_block_or_each_in_a_window_or_in_every_window(cx: &mut TestAppContext) {
    use Debanding::{Light, Off, Strong};

    let (first, mut cx) = testing::start(cx);
    let two = opened(first, &["clip.mp4", "clip-subs.mkv"], &mut cx);
    let second =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    let one = opened(second, &["clip.mp4"], &mut cx);
    let all = |cx: &VisualTestContext| {
        [&two[0], &two[1], &one[0]].map(|block| block.read_with(cx, |view, _| view.debanding()))
    };
    let block = two[1].read_with(&cx, |view, _| view.id().to_string());
    let window = first
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    // `command` on the block, in the window or everywhere, as its first
    // word says.
    let ask = |command: &str, args: Value| {
        let invocation = Invocation::new(command).with_args(args);
        match command.split('.').next() {
            Some("block") => invocation.on_block(block.clone()),
            Some("window") => invocation.in_window(window.clone()),
            _ => invocation,
        }
    };
    let way = |word: &str| json!({ "debanding": word });
    for (command, args, expected) in [
        ("block.video.next_debanding", Value::Null, [Off, Light, Off]),
        (
            "block.video.set_debanding",
            way("strong"),
            [Off, Strong, Off],
        ),
        ("block.video.next_debanding", Value::Null, [Off, Off, Off]),
        (
            "block.video.previous_debanding",
            Value::Null,
            [Off, Strong, Off],
        ),
        (
            "window.video.set_debanding",
            way("light"),
            [Light, Light, Off],
        ),
        (
            "window.video.next_debanding",
            Value::Null,
            [Strong, Strong, Off],
        ),
        (
            "window.video.previous_debanding",
            Value::Null,
            [Light, Light, Off],
        ),
        (
            "app.video.set_debanding",
            way("strong"),
            [Strong, Strong, Strong],
        ),
        (
            "app.video.previous_debanding",
            Value::Null,
            [Light, Light, Light],
        ),
        (
            "app.video.next_debanding",
            Value::Null,
            [Strong, Strong, Strong],
        ),
    ] {
        run(&mut cx, ask(command, args.clone())).unwrap();
        assert_eq!(all(&cx), expected, "{command} {args}");
        let told = TestAppContext::update(&cx, |cx| {
            let target = ask("block.video.set_debanding", Value::Null).target;
            api::state("block.video.set_debanding", &target, cx)
        });
        assert_eq!(told.unwrap(), json!(expected[1].key()));
    }
    for command in ["block", "window", "app"].map(|scope| format!("{scope}.video.set_debanding")) {
        for wrong in [way("medium"), way(""), json!({"debanding": 2}), Value::Null] {
            let refused = run(&mut cx, ask(&command, wrong.clone())).is_err();
            assert!(refused, "{command} {wrong}");
        }
    }
    assert_eq!(all(&cx), [Strong; 3], "left as they were");
}
