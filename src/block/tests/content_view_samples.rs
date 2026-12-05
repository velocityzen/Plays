//! Video with alpha put in `ignore/`, drawn in a window.

use gpui::{Hsla, TestAppContext, VisualTestContext, WindowBackgroundAppearance, rgb};

use crate::media::Source;
use crate::settings::{Rgb, Settings, Transparency};
use crate::testing;

/// Draw the window as it is now, and again for what drawing it told it.
fn draw(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn video_with_alpha_shows_over_a_checkerboard_a_color_or_whats_behind_the_window(
    cx: &mut TestAppContext,
) {
    let Some(path) = testing::ignored("prores/prores4444_with_transparency.mov") else {
        return;
    };
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![Source::File(path)], cx)
        })
        .unwrap();
    let players = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.players())
            .unwrap()
    };
    assert!(testing::wait_until(&mut cx, |cx| players(cx).len() == 1));
    let block = players(&cx).remove(0);
    assert!(testing::wait_until(&mut cx, |cx| {
        testing::all_started(window, 1, cx)
            && block.read_with(cx, |view, _| view.player().frame().is_some())
    }));
    let view = testing::view_of(window, &block, &cx);
    let painted = |cx: &mut VisualTestContext| {
        draw(cx);
        let picture = view.read_with(cx, |view, _| view.picture_bounds.get());
        let (scene, holes, appearance) = cx.update(|window, _| {
            let painted = (window.painted_scene(), window.painted_holes());
            (painted.0, painted.1, window.background_appearance())
        });
        (picture.expect("drawn"), scene, holes, appearance)
    };
    let (_, scene, holes, appearance) = painted(&mut cx);
    assert!(scene.contains("Checkerboard("), "by default");
    assert_eq!(
        (holes, appearance),
        (vec![], WindowBackgroundAppearance::Opaque)
    );

    let green = Rgb(0x00b140);
    cx.update(|_, cx| {
        Settings::update(cx, false, |s| {
            s.transparency = Transparency::Color;
            s.transparency_color = green;
        })
    });
    let (_, scene, holes, _) = painted(&mut cx);
    assert!(!scene.contains("Checkerboard("));
    assert!(scene.contains(&format!("Solid({:?})", Hsla::from(rgb(green.0)))));
    assert!(holes.is_empty());

    // Paused, the window is drawn again only for the setting, before the
    // block sees it, and for the block telling it it's now see-through.
    block.update(&mut cx, |block, _| block.pause());
    cx.run_until_parked();
    cx.update(|_, cx| Settings::update(cx, false, |s| s.transparency = Transparency::SeeThrough));
    cx.run_until_parked();
    let told = cx.update(|window, _| window.background_appearance());
    assert_eq!(told, WindowBackgroundAppearance::Transparent, "told");
    let (picture, scene, holes, appearance) = painted(&mut cx);
    assert!(!scene.contains("Checkerboard("));
    assert_eq!(holes, [picture], "where the picture is");
    assert_eq!(appearance, WindowBackgroundAppearance::Transparent);

    cx.update(|_, cx| Settings::update(cx, false, |s| s.transparency = Transparency::Checkerboard));
    let (_, _, holes, appearance) = painted(&mut cx);
    assert_eq!(
        (holes, appearance),
        (vec![], WindowBackgroundAppearance::Opaque)
    );
}
