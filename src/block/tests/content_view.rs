use super::*;

#[cfg(target_os = "macos")]
#[path = "content_view+macos.rs"]
mod macos;

#[test]
fn video_with_alpha_shows_over_what_settings_say() {
    let mut settings = Settings::default();
    assert_eq!(Under::of(&settings), Under::Checkerboard);
    settings.transparency = Transparency::Color;
    settings.transparency_color = Rgb(0x00b140);
    assert_eq!(Under::of(&settings), Under::Color(Rgb(0x00b140)));
    settings.transparency = Transparency::SeeThrough;
    assert_eq!(Under::of(&settings), Under::Nothing);
}

#[test]
fn what_video_with_alpha_shows_over_is_painted_under_it_but_for_nothing() {
    let [first, second] = CHECKER_GRAYS.map(rgb);
    assert_eq!(
        Under::Checkerboard.background(),
        Some(checkerboard(first, second, CHECKER_SQUARE))
    );
    assert_eq!(
        Under::Color(Rgb(0x00b140)).background(),
        Some(Background::from(rgb(0x00b140)))
    );
    assert_eq!(Under::Nothing.background(), None, "what's behind shows");
}

/// A blur of a sound file's cover fills its block, while Settings say.
#[gpui::test]
fn a_blur_of_a_sounds_cover_fills_its_block(cx: &mut gpui::TestAppContext) {
    use crate::settings::Save;
    use crate::testing::{find, shows};

    let (_, mut cx, _) = crate::testing::playing_with_a_cover(cx, "cover-blur-drawn");
    for (width, height) in [(900., 400.), (300., 800.)] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        assert_eq!(
            find(&mut cx, "sound-cover-background"),
            find(&mut cx, "block-0"),
            "{width}×{height}"
        );
    }
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.music_mode.cover_background = false);
    });
    assert!(!shows(&mut cx, "sound-cover-background"));
    assert!(shows(&mut cx, "sound-cover-art"), "the cover stays");
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.music_mode.cover_background = true);
    });
    assert!(shows(&mut cx, "sound-cover-background"));
}

/// How much of each image the window draws now, from the bottom up.
fn images_opacities(cx: &mut gpui::VisualTestContext) -> Vec<f32> {
    crate::testing::find(cx, "block-0");
    let painted = cx.update(|window, _| window.painted_scene());
    let opacities = painted
        .lines()
        .filter_map(|line| line.trim().strip_prefix("opacity: "));
    opacities
        .map(|opacity| opacity.trim_end_matches(',').parse().unwrap())
        .collect()
}

/// As one cover's blur fades into the next's, the next's is drawn over the
/// one before's, as much of it as the time says, under the cover; and
/// before no cover, the last one's fades out.
#[gpui::test]
fn the_blurs_of_covers_are_drawn_as_far_in_as_they_are(cx: &mut gpui::TestAppContext) {
    use crate::testing::{self, fixture, step_clock, wait_until};
    use ui::theme::motion::COVER_TURN;

    let (_, mut cx, block) = testing::playing_with_a_cover(cx, "cover-blurs-1");
    assert_eq!(
        images_opacities(&mut cx),
        [1., 1.],
        "the blur and the cover"
    );
    let next = testing::sound_with_a_cover_of("cover-blurs-2", [[20, 200, 30]; 2]);
    let near = |drawn: Vec<f32>, expected: &[f32]| {
        assert_eq!(drawn.len(), expected.len(), "{drawn:?}");
        for (drawn, expected) in drawn.iter().zip(expected) {
            assert!((drawn - expected).abs() < 1e-3, "{drawn} {expected}");
        }
    };
    let quarters: [(_, [&[f32]; 3]); 2] = [
        (next, [&[1., 0.25, 1.], &[1., 0.75, 1.], &[1., 1.]]),
        (fixture("tone.m4a"), [&[0.75, 1.], &[0.25], &[]]),
    ];
    for (path, [first, third, done]) in quarters {
        block.update(&mut cx, |block, cx| block.play_instead(path, cx));
        wait_until(&mut cx, |cx| {
            block.read_with(cx, |block, _| block.player().cover_known())
        });
        images_opacities(&mut cx);
        step_clock(&mut cx, COVER_TURN / 4);
        near(images_opacities(&mut cx), first);
        step_clock(&mut cx, COVER_TURN / 2);
        near(images_opacities(&mut cx), third);
        step_clock(&mut cx, COVER_TURN / 4);
        near(images_opacities(&mut cx), done);
    }
}

#[gpui::test]
fn a_sound_with_no_cover_has_no_blur_of_one(cx: &mut gpui::TestAppContext) {
    let (window, mut cx) = crate::testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![crate::testing::fixture("tone.m4a")], cx)
        })
        .unwrap();
    crate::testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                (player_window.all_blocks().first())
                    .is_some_and(|block| block.read(cx).player().cover_known())
            })
            .unwrap()
    });
    assert!(crate::testing::shows(&mut cx, "sound-no-cover"));
    assert!(!crate::testing::shows(&mut cx, "sound-cover-background"));
}

/// How the window drew its video frames scaled up, as it last drew itself,
/// drawn as it is now and again for what drawing it told it.
fn painted_upscalings(cx: &mut gpui::VisualTestContext) -> Vec<Upscaling> {
    for _ in 0..2 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    cx.update(|window, _| window.painted_upscalings()).0
}

#[gpui::test]
fn a_blocks_frame_is_drawn_scaled_up_as_the_block_says(cx: &mut gpui::TestAppContext) {
    use crate::settings::Upscaling::{Nearest, Sharp};

    let (window, mut cx) = crate::testing::start(cx);
    let paths = ["clip.mp4", "tone.m4a"]
        .map(crate::testing::fixture)
        .to_vec();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let blocks = |cx: &gpui::TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks())
            .unwrap()
    };
    crate::testing::wait_until(&mut cx, |cx| {
        crate::testing::tick_and_check_started(window, 2, cx)
            && blocks(cx)
                .first()
                .is_some_and(|view| view.read_with(cx, |view, _| view.player().frame().is_some()))
    });
    let [video, sound] = &blocks(&cx)[..] else {
        panic!("two blocks");
    };
    // The sound's block draws no frame.
    assert_eq!(
        painted_upscalings(&mut cx),
        [Upscaling::Smooth],
        "as Settings say"
    );

    video.update(&mut cx, |view, cx| view.set_upscaling(Nearest, cx));
    assert_eq!(painted_upscalings(&mut cx), [Upscaling::Nearest]);
    video.update(&mut cx, |view, cx| view.set_upscaling(Sharp, cx));
    assert_eq!(painted_upscalings(&mut cx), [Upscaling::Sharp]);
    sound.update(&mut cx, |view, cx| view.set_upscaling(Nearest, cx));
    assert_eq!(
        painted_upscalings(&mut cx),
        [Upscaling::Sharp],
        "the sound's has no frame to scale up"
    );
}

/// An image `width` texels wide and one high, black in its first two, then
/// white, drawn `drawn` pixels wide and one high, scaled up as `upscaling`
/// says, as a window paints it but off screen: how far each pixel is from
/// black to white, a part of the way; or none, skipping, with no GPU here.
fn black_then_white(
    (width, drawn): (u32, u32),
    upscaling: Upscaling,
    text_system: &std::sync::Arc<gpui::TextSystem>,
) -> Option<Vec<f32>> {
    use gpui::{Corners, DevicePixels, RenderImage, point, px, size};

    let mut renderer = match gpui::OffscreenRenderer::new() {
        Ok(renderer) => renderer,
        Err(err) => {
            test_skipped::skip(test_skipped::Need::Gpu, &format!("no GPU here ({err:#})"));
            return None;
        }
    };
    let bgra = (0..width)
        .flat_map(|x| if x < 2 { [0, 0, 0, 255] } else { [255; 4] })
        .collect();
    let texels = image::RgbaImage::from_raw(width, 1, bgra).unwrap();
    let image = std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(texels)]));
    let at = size(DevicePixels(drawn as i32), DevicePixels(1));
    let mut painter = renderer.painter(text_system.clone(), at, 1.);
    let bounds = gpui::Bounds::new(point(px(0.), px(0.)), size(px(drawn as f32), px(1.)));
    painter
        .paint_image_upscaled(
            bounds,
            Corners::default(),
            0.,
            image.clone(),
            0,
            false,
            ContentTransform::IDENTITY,
            upscaling,
        )
        .unwrap();
    renderer.render(painter).unwrap();
    renderer.drop_image(&image);
    let mut pixels = Vec::new();
    renderer.read(&mut pixels);
    Some(pixels.iter().map(|[red, ..]| *red).collect())
}

/// How many of `parts` are black, then between, then white, in that
/// order, or none if they're not.
fn black_between_white(parts: &[f32]) -> Option<(usize, usize, usize)> {
    let black = parts.iter().take_while(|part| part.abs() < 0.01).count();
    let white = parts
        .iter()
        .rev()
        .take_while(|part| (*part - 1.).abs() < 0.01)
        .count();
    let between = parts.len().checked_sub(black + white)?;
    parts[black..black + between]
        .iter()
        .all(|part| (0.01..0.99).contains(part))
        .then_some((black, between, white))
}

/// An image of eight texels 25 pixels wide, 3.125 each, as video with
/// alpha is drawn, the edge between black and white a quarter of the way
/// into the seventh pixel: nearest, black to there, white from there;
/// sharp, that pixel between; smooth, the three about the edge between.
/// Its first 20 pixels: smooth, its last mix with what's past it in the
/// atlas. Drawn smaller, each the same.
#[gpui::test]
fn an_image_scaled_up_shows_its_texels_as_blocks_sharp_or_nearest_and_mixed_smooth(
    cx: &mut gpui::TestAppContext,
) {
    use Upscaling::{Nearest, Sharp, Smooth};

    let text_system = cx.update(|cx| cx.text_system().clone());
    let drawn = |width, upscaling| black_then_white((8, width), upscaling, &text_system);
    let Some(smaller) = drawn(5, Smooth) else {
        return;
    };
    assert!(
        smaller.iter().any(|part| (0.01..0.99).contains(part)),
        "{smaller:?}"
    );
    for upscaling in [Sharp, Nearest] {
        assert_eq!(drawn(5, upscaling), Some(smaller.clone()), "{upscaling:?}");
    }
    for (upscaling, expected) in [
        (Nearest, (6, 0, 14)),
        (Sharp, (6, 1, 13)),
        (Smooth, (5, 3, 12)),
    ] {
        let parts = &drawn(25, upscaling).unwrap()[..20];
        assert_eq!(
            black_between_white(parts),
            Some(expected),
            "{upscaling:?}: {parts:?}"
        );
    }
}

/// A block's frame is painted as a video its player's feed draws, off the
/// main thread where the window can, with alpha over what it shows over;
/// a sound's block paints none.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_blocks_frame_is_painted_as_a_video_its_players_feed_draws(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;

    use gpui::px;

    let (window, mut cx) = crate::testing::start(cx);
    let paths = ["clip.mp4", "tone.m4a"]
        .map(crate::testing::fixture)
        .to_vec();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let blocks = |cx: &gpui::TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks())
            .unwrap()
    };
    crate::testing::wait_until(&mut cx, |cx| {
        crate::testing::tick_and_check_started(window, 2, cx)
            && blocks(cx)
                .first()
                .is_some_and(|view| view.read_with(cx, |view, _| view.player().frame().is_some()))
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let videos = cx.update(|window, _| window.painted_videos());
    let [(bounds, key, under)] = &videos[..] else {
        panic!("one video, the sound's block none: {videos:?}");
    };
    let feed = blocks(&cx)[0].read_with(&cx, |view, _| view.player().feed());
    assert_eq!(
        *key,
        Arc::as_ptr(&feed) as *const () as usize,
        "its player's feed"
    );
    assert_eq!(*under, None, "it has no alpha: nothing under it");
    assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));

    blocks(&cx)[0].read_with(&cx, |view, _| view.player().set_alpha());
    // The checkerboard, as settings have it by default, in the window's
    // pixels, as its layer draws it.
    let scale = cx.update(|window, _| window.scale_factor());
    let [first, second] = CHECKER_GRAYS.map(rgb);
    let shows_over = Some(checkerboard(first, second, CHECKER_SQUARE * scale));
    let unders = |cx: &mut gpui::TestAppContext| {
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
        let videos = window.update(cx, |_, window, _| window.painted_videos());
        let videos = videos.unwrap().into_iter();
        videos.map(|(_, _, under)| under).collect::<Vec<_>>()
    };
    crate::testing::wait_until(&mut cx, |cx| unders(cx) == [shows_over]);
}
