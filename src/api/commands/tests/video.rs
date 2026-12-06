use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::{self, Error, Invocation};
use crate::block::Block;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::settings::VideoFit;
use crate::testing::{self, fixture};
use crate::ui::theme::layout::WINDOW_SIZE;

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
            .read_with(cx, |player_window, _| player_window.players())
            .unwrap()
    };
    let known = testing::wait_until(cx, |cx| {
        let blocks = blocks(cx);
        blocks.len() == files.len()
            && blocks
                .iter()
                .all(|block| block.read_with(cx, |view, _| view.player().is_known()))
    });
    assert!(known, "{files:?} open");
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
    use VideoFit::{Contain, Cover};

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
    assert_eq!(all(&cx), (vec![Contain, Cover], vec![Contain]), "the block");
    run(&mut cx, on_block("fit")).unwrap();
    assert_eq!(all(&cx), (vec![Contain, Contain], vec![Contain]));

    let in_window = Invocation::new("window.fit")
        .with_args(fit("fill"))
        .in_window(window);
    run(&mut cx, in_window).unwrap();
    assert_eq!(all(&cx), (vec![Cover, Cover], vec![Contain]), "the window");

    run(&mut cx, Invocation::new("app.fit").with_args(fit("fill"))).unwrap();
    assert_eq!(all(&cx), (vec![Cover, Cover], vec![Cover]), "every window");
    run(&mut cx, Invocation::new("app.fit").with_args(fit("fit"))).unwrap();
    assert_eq!(all(&cx), (vec![Contain, Contain], vec![Contain]));

    let neither = Invocation::new("app.fit").with_args(fit("zoom"));
    assert!(run(&mut cx, neither).is_err(), "fit or fill");
    assert_eq!(all(&cx), (vec![Contain, Contain], vec![Contain]));
}

#[gpui::test]
fn fit_and_fill_toggle_a_block_each_in_a_window_or_each_in_every_window(cx: &mut TestAppContext) {
    use VideoFit::{Contain, Cover};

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
    assert_eq!(all(&cx), (vec![Cover, Contain], vec![Contain]), "the block");
    run(&mut cx, on_block()).unwrap();
    assert_eq!(
        all(&cx),
        (vec![Contain, Contain], vec![Contain]),
        "and back"
    );

    // The sound alone has nothing to fill with.
    run(&mut cx, in_window()).unwrap();
    assert_eq!(
        all(&cx),
        (vec![Cover, Contain], vec![Contain]),
        "the window"
    );
    run(&mut cx, in_window()).unwrap();
    assert_eq!(
        all(&cx),
        (vec![Contain, Contain], vec![Contain]),
        "all filled"
    );

    run(&mut cx, on_block()).unwrap();
    run(&mut cx, everywhere()).unwrap();
    assert_eq!(all(&cx), (vec![Cover, Contain], vec![Cover]), "some filled");
    run(&mut cx, everywhere()).unwrap();
    assert_eq!(
        all(&cx),
        (vec![Contain, Contain], vec![Contain]),
        "all filled"
    );
}

#[gpui::test]
fn control_backslash_fits_or_fills_the_block_and_with_shift_the_window(cx: &mut TestAppContext) {
    use VideoFit::{Contain, Cover};

    let (window, mut cx) = testing::start(cx);
    let blocks = opened(window, &["clip.mp4", "clip-subs.mkv"], &mut cx);
    // Shift and \ type |.
    testing::press(&mut cx, "ctrl-|");
    cx.run_until_parked();
    assert_eq!(fits(&blocks, &cx), [Cover, Cover], "the window");
    testing::press(&mut cx, "ctrl-\\");
    cx.run_until_parked();
    let mut fits = fits(&blocks, &cx);
    fits.sort_by_key(|fit| *fit == Cover);
    assert_eq!(fits, [Contain, Cover], "the block in front");
}
