//! Video with alpha put in `ignore/`, drawn in a window.

use gpui::{
    Background, Bounds, Hsla, Pixels, TestAppContext, VisualTestContext,
    WindowBackgroundAppearance, black, rgb,
};

use crate::media::Source;
use crate::settings::{Rgb, Save, Settings, Transparency};
use crate::testing;

/// Where the window, as it last drew itself, filled black.
fn black_fills(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    let black = Background::from(black());
    cx.update(|window, _| window.painted_quads())
        .into_iter()
        .filter_map(|(bounds, background)| (background == black).then_some(bounds))
        .collect()
}

#[gpui::test]
fn video_with_alpha_is_drawn_scaled_up_as_the_block_says(cx: &mut TestAppContext) {
    use crate::settings::Upscaling;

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
    // Its frames are images, which keep their alpha, not surfaces.
    let images = |cx: &mut VisualTestContext| {
        draw(cx);
        let (surfaces, images) = cx.update(|window, _| window.painted_upscalings());
        assert_eq!(surfaces, [], "no surface");
        images
    };
    assert!(
        images(&mut cx)
            .iter()
            .all(|each| *each == gpui::Upscaling::Smooth)
    );
    for (picked, drawn) in [
        (Upscaling::Nearest, gpui::Upscaling::Nearest),
        (Upscaling::Sharp, gpui::Upscaling::Sharp),
    ] {
        block.update(&mut cx, |view, cx| view.set_upscaling(picked, cx));
        assert!(images(&mut cx).contains(&drawn), "{picked:?}");
    }
}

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
    let (picture, scene, holes, appearance) = painted(&mut cx);
    assert!(scene.contains("Checkerboard("), "by default");
    // Black around the picture, the block's and the window's.
    let fills = black_fills(&mut cx);
    assert!(
        fills.iter().any(|fill| fill.contains(&picture.origin)),
        "{fills:?}"
    );
    assert_eq!(
        (holes, appearance),
        (vec![], WindowBackgroundAppearance::Opaque)
    );

    let green = Rgb(0x00b140);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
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
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.transparency = Transparency::SeeThrough
        })
    });
    cx.run_until_parked();
    let told = cx.update(|window, _| window.background_appearance());
    assert_eq!(told, WindowBackgroundAppearance::Transparent, "told");
    let (picture, scene, holes, appearance) = painted(&mut cx);
    assert!(!scene.contains("Checkerboard("));
    assert_eq!(holes, [picture], "where the picture is");
    assert_eq!(appearance, WindowBackgroundAppearance::Transparent);
    // Clear all round it, not black.
    assert_eq!(black_fills(&mut cx), [], "around the picture");

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.transparency = Transparency::Checkerboard
        })
    });
    let (_, _, holes, appearance) = painted(&mut cx);
    assert_eq!(
        (holes, appearance),
        (vec![], WindowBackgroundAppearance::Opaque)
    );
    assert!(!black_fills(&mut cx).is_empty(), "black around it again");
}

#[gpui::test]
fn a_block_beside_a_see_through_one_keeps_its_black(cx: &mut TestAppContext) {
    let (Some(clear), Some(opaque)) = (
        testing::ignored("prores/prores4444_with_transparency.mov"),
        testing::ignored("prores/Sequence_1-Apple_ProRes_422.mov"),
    ) else {
        return;
    };
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![Source::File(clear), Source::File(opaque)], cx)
        })
        .unwrap();
    let players = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.players())
            .unwrap()
    };
    assert!(testing::wait_until(&mut cx, |cx| players(cx).len() == 2));
    let blocks: [_; 2] = players(&cx).try_into().expect("two blocks");
    // Each a frame or two long, one may end before the other starts.
    assert!(testing::wait_until(&mut cx, |cx| {
        testing::tick(window, cx);
        blocks
            .iter()
            .all(|block| block.read_with(cx, |view, _| view.player().frame().is_some()))
    }));
    let views = blocks.map(|block| testing::view_of(window, &block, &cx));
    let painted = |cx: &mut VisualTestContext| {
        draw(cx);
        let pictures = views.clone().map(|view| {
            view.read_with(cx, |view, _| view.picture_bounds.get())
                .expect("drawn")
        });
        let appearance = cx.update(|window, _| window.background_appearance());
        (pictures, black_fills(cx), appearance)
    };
    let under = |fills: &[Bounds<Pixels>], pictures: &[Bounds<Pixels>]| {
        fills.iter().any(|fill| {
            pictures
                .iter()
                .all(|picture| fill.contains(&picture.center()))
        })
    };

    // Black between the blocks, the window's, over a checkerboard.
    let ([clear, opaque], fills, appearance) = painted(&mut cx);
    assert_eq!(appearance, WindowBackgroundAppearance::Opaque);
    assert!(under(&fills, &[clear, opaque]), "the window: {fills:?}");

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.transparency = Transparency::SeeThrough
        })
    });
    let ([clear, opaque], fills, appearance) = painted(&mut cx);
    assert_eq!(appearance, WindowBackgroundAppearance::Transparent);
    assert!(under(&fills, &[opaque]), "the ordinary one: {fills:?}");
    assert!(!under(&fills, &[clear]), "the see-through one: {fills:?}");
}
