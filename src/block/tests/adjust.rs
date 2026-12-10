use super::*;
use crate::media::hdr::ToneCurve;
use crate::settings::Save;

fn labels(reel: &Reel) -> Vec<&str> {
    reel.rows.iter().map(|row| row.label.as_str()).collect()
}

/// The reel H rolls shows the video's own first, saying whose they are,
/// then Plays' curves, at the one picked, rolling the way it went.
#[test]
fn the_tone_reel_lists_the_videos_own_then_plays_curves() {
    let reinhard = Tone::Curve(ToneCurve::Reinhard);
    let reel = tone_reel(reinhard, Offered::DolbyVision, Roll::Back).unwrap();
    assert_eq!(
        labels(&reel),
        [
            "Video (Dolby Vision)",
            "BT.2390",
            "Dolby static",
            "Dolby static, 203 nits",
            "Reinhard"
        ]
    );
    assert_eq!((reel.at, reel.roll), (4, Roll::Back));
    assert!(reel.rows.iter().all(|row| row.detail.is_none()));
}

/// Where the video has no curves of its own, BT.2390's stands for them,
/// once, saying so.
#[test]
fn the_tone_reel_says_where_a_video_has_no_curves_of_its_own() {
    for tone in [Tone::Own, Tone::Curve(ToneCurve::Bt2390)] {
        let reel = tone_reel(tone, Offered::Hdr, Roll::Forward).unwrap();
        assert_eq!(
            labels(&reel),
            [
                "Video (none, so BT.2390)",
                "Dolby static",
                "Dolby static, 203 nits",
                "Reinhard"
            ]
        );
        assert_eq!(reel.at, 0, "{tone:?}");
    }
}

#[test]
fn sdr_has_no_tone_reel() {
    assert!(tone_reel(Tone::Own, Offered::Sdr, Roll::Still).is_none());
}

/// X and C roll a reel of what they go round: as the file is, then each
/// shape, saying which it is.
#[test]
fn the_shape_reels_list_none_then_each_shape() {
    let reel = ratio_reel(Shape::Aspect, Some(ASPECT_RATIOS[3]), Roll::Forward);
    assert_eq!(
        labels(&reel),
        [
            "Aspect as the file is",
            "Aspect 1:1",
            "Aspect 4:3",
            "Aspect 16:10",
            "Aspect 16:9",
            "Aspect 1.85:1",
            "Aspect 2.35:1"
        ]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (4, Roll::Forward, false));
    let reel = ratio_reel(Shape::Crop, None, Roll::Back);
    assert_eq!(labels(&reel)[..2], ["No crop", "Crop 1:1"]);
    assert_eq!(reel.rows.len(), CROPS.len() + 1);
    assert_eq!((reel.at, reel.roll), (0, Roll::Back));
}

/// The reel the upscaling shortcuts roll lists each way, at the one
/// picked, rolling the way it went.
#[test]
fn the_upscaling_reel_lists_smooth_then_sharp_then_nearest() {
    let reel = upscaling_reel(Upscaling::Nearest, Roll::Forward);
    assert_eq!(
        labels(&reel),
        ["Smooth upscaling", "Sharp upscaling", "Nearest upscaling"]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (2, Roll::Forward, false));
    let reel = upscaling_reel(Upscaling::Smooth, Roll::Back);
    assert_eq!((reel.at, reel.roll), (0, Roll::Back));
}

/// The blocks of a window with `files` open in it, in order, once each
/// has opened.
fn opened(
    files: &[&str],
    cx: &mut gpui::TestAppContext,
) -> (Vec<gpui::Entity<Block>>, gpui::VisualTestContext) {
    let (window, mut cx) = crate::testing::start(cx);
    let paths = files
        .iter()
        .map(|file| crate::testing::fixture(file))
        .collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let blocks = |cx: &gpui::TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.players())
            .unwrap()
    };
    let known = crate::testing::wait_until(&mut cx, |cx| {
        let blocks = blocks(cx);
        blocks.len() == files.len()
            && blocks
                .iter()
                .all(|block| block.read_with(cx, |view, _| view.player().is_known()))
    });
    assert!(known, "{files:?} open");
    (blocks(&cx), cx)
}

/// How `block` fits its picture, and what it last said.
fn fitting(
    block: &gpui::Entity<Block>,
    cx: &gpui::VisualTestContext,
) -> (VideoFit, Option<String>) {
    block.read_with(cx, |view, _| (view.fit(), view.noted()))
}

#[gpui::test]
fn a_block_fits_or_fills_as_picked_saying_so_if_it_shows_video(cx: &mut gpui::TestAppContext) {
    let (blocks, mut cx) = opened(&["clip.mp4", "tone.m4a"], cx);
    let [video, sound] = &blocks[..] else {
        panic!("two blocks");
    };
    let fit = |block: &gpui::Entity<Block>, fit, cx: &mut gpui::VisualTestContext| {
        block.update(cx, |view, cx| view.set_fit(fit, cx));
    };
    assert_eq!(fitting(video, &cx).0, VideoFit::Fit, "as Settings say");

    fit(video, VideoFit::Fill, &mut cx);
    assert_eq!(fitting(video, &cx), (VideoFit::Fill, Some("Fill".into())));
    assert!(video.read_with(&cx, |view, _| view.fills()));
    fit(video, VideoFit::Fit, &mut cx);
    assert_eq!(fitting(video, &cx), (VideoFit::Fit, Some("Fit".into())));
    assert!(!video.read_with(&cx, |view, _| view.fills()));

    fit(sound, VideoFit::Fill, &mut cx);
    assert_eq!(
        fitting(sound, &cx),
        (VideoFit::Fit, Some("No video".into())),
        "nothing to fill with"
    );
}

/// How `block` scales its picture up, and what shows over it: the row of
/// the reel at it, or a note.
fn upscaling(
    block: &gpui::Entity<Block>,
    cx: &gpui::VisualTestContext,
) -> (Upscaling, Option<String>) {
    use crate::block::osd::Osd;

    block.read_with(cx, |view, _| {
        let shown = view.osd().map(|(osd, _)| match osd {
            Osd::Reel(reel) => reel.rows[reel.at].label.clone(),
            Osd::Text(text) => text.to_string(),
        });
        (view.upscaling(), shown)
    })
}

#[gpui::test]
fn a_block_scales_its_picture_up_as_picked_rolling_the_reel_if_it_shows_video(
    cx: &mut gpui::TestAppContext,
) {
    use Upscaling::{Nearest, Sharp, Smooth};

    let (blocks, mut cx) = opened(&["clip.mp4", "tone.m4a"], cx);
    let [video, sound] = &blocks[..] else {
        panic!("two blocks");
    };
    assert_eq!(upscaling(video, &cx), (Smooth, None), "as Settings say");
    let shown = |label: &str| Some(label.to_owned());
    let rolled = |cx: &gpui::VisualTestContext| {
        video.read_with(cx, |view, _| match view.osd() {
            Some((crate::block::osd::Osd::Reel(reel), _)) => Some(reel.roll),
            _ => None,
        })
    };

    video.update(&mut cx, |view, cx| view.set_upscaling(Nearest, cx));
    assert_eq!(upscaling(video, &cx), (Nearest, shown("Nearest upscaling")));
    assert_eq!(rolled(&cx), Some(Roll::Still), "picked, not stepped to");
    video.update(&mut cx, |view, cx| view.next_upscaling(cx));
    assert_eq!(
        upscaling(video, &cx),
        (Smooth, shown("Smooth upscaling")),
        "round"
    );
    assert_eq!(rolled(&cx), Some(Roll::Forward));
    video.update(&mut cx, |view, cx| view.next_upscaling(cx));
    assert_eq!(upscaling(video, &cx), (Sharp, shown("Sharp upscaling")));
    video.update(&mut cx, |view, cx| view.previous_upscaling(cx));
    assert_eq!(upscaling(video, &cx), (Smooth, shown("Smooth upscaling")));
    video.update(&mut cx, |view, cx| view.previous_upscaling(cx));
    assert_eq!(
        upscaling(video, &cx),
        (Nearest, shown("Nearest upscaling")),
        "back round"
    );
    assert_eq!(rolled(&cx), Some(Roll::Back));

    // Nothing to scale up.
    sound.update(&mut cx, |view, cx| view.set_upscaling(Nearest, cx));
    assert_eq!(upscaling(sound, &cx), (Smooth, shown("No video")));
    sound.update(&mut cx, |view, cx| view.next_upscaling(cx));
    assert_eq!(upscaling(sound, &cx), (Smooth, shown("No video")));
}

#[gpui::test]
fn reset_picture_fits_the_picture_as_settings_say(cx: &mut gpui::TestAppContext) {
    let (blocks, mut cx) = opened(&["clip.mp4", "tone.m4a"], cx);
    let [video, sound] = &blocks[..] else {
        panic!("two blocks");
    };
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.video_fit = VideoFit::Fill));
    video.update(&mut cx, |view, cx| {
        view.set_fit(VideoFit::Fit, cx);
        view.rotate(1, cx);
    });
    video.update(&mut cx, |view, cx| view.reset_picture(cx));
    assert_eq!(
        fitting(video, &cx),
        (VideoFit::Fill, Some("Picture reset".into()))
    );
    assert_eq!(
        video.read_with(&cx, |view, _| view.adjustments()),
        Adjustments::default()
    );

    // Without a picture, nothing to reset.
    sound.update(&mut cx, |view, cx| view.set_fit_quietly(VideoFit::Fit, cx));
    sound.update(&mut cx, |view, cx| view.reset_picture(cx));
    assert_eq!(
        fitting(sound, &cx),
        (VideoFit::Fit, Some("No video".into()))
    );
}

#[gpui::test]
fn settings_fit_a_block_quietly_drawing_it_so(cx: &mut gpui::TestAppContext) {
    let (window, mut cx) = crate::testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![crate::testing::fixture("clip.mp4")], cx)
        })
        .unwrap();
    let block = |cx: &gpui::TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.players().first().cloned()
            })
            .unwrap()
    };
    let framed = crate::testing::wait_until(&mut cx, |cx| {
        crate::testing::all_started(window, 1, cx)
            && block(cx)
                .is_some_and(|view| view.read_with(cx, |view, _| view.player().frame().is_some()))
    });
    assert!(framed, "a frame to draw");
    let block = block(&cx).unwrap();
    let view = crate::testing::view_of(window, &block, &cx);
    let bounds = crate::testing::find(&mut cx, "block-0");
    let drawn =
        |cx: &gpui::VisualTestContext| view.read_with(cx, |view, _| view.picture_bounds.get());
    assert_ne!(drawn(&cx).map(|at| at.size), Some(bounds.size), "whole");

    block.update(&mut cx, |view, cx| view.set_fit_quietly(VideoFit::Fill, cx));
    // Drawn again as it asks, without the window asked to be.
    cx.run_until_parked();
    assert_eq!(fitting(&block, &cx), (VideoFit::Fill, None), "unsaid");
    assert_eq!(
        drawn(&cx).map(|at| at.size),
        Some(bounds.size),
        "filling it"
    );
}
