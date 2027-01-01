use super::*;
use crate::settings::Save;
use media::details::VideoDetails;
use media::hdr::ToneCurve;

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
            "Tone Mapping Auto (Dolby Vision)",
            "Tone Mapping BT.2390",
            "Tone Mapping Dolby Static",
            "Tone Mapping Dolby Static 203",
            "Tone Mapping Reinhard"
        ]
    );
    assert_eq!((reel.at, reel.roll), (4, Roll::Back));
    assert!(reel.rows.iter().all(|row| row.detail.is_none()));
}

/// Where the video has no curves of its own, BT.2390's stands for them,
/// once, saying so.
#[test]
fn the_tone_reel_says_where_a_video_has_no_curves_of_its_own() {
    for tone in [Tone::Auto, Tone::Curve(ToneCurve::Bt2390)] {
        let reel = tone_reel(tone, Offered::Hdr, Roll::Forward).unwrap();
        assert_eq!(
            labels(&reel),
            [
                "Tone Mapping Auto (none, so BT.2390)",
                "Tone Mapping Dolby Static",
                "Tone Mapping Dolby Static 203",
                "Tone Mapping Reinhard"
            ]
        );
        assert_eq!(reel.at, 0, "{tone:?}");
    }
}

#[test]
fn sdr_has_no_tone_reel() {
    assert!(tone_reel(Tone::Auto, Offered::Sdr, Roll::Still).is_none());
}

/// X and C roll a reel of what they go round: as the file is, then each
/// shape, saying which it is.
#[test]
fn the_shape_reels_list_none_then_each_shape() {
    let reel = ratio_reel(Shape::Aspect, Some(ASPECT_RATIOS[3]), Roll::Forward);
    assert_eq!(
        labels(&reel),
        [
            "Aspect Ratio Original",
            "Aspect Ratio 1:1",
            "Aspect Ratio 4:3",
            "Aspect Ratio 16:10",
            "Aspect Ratio 16:9",
            "Aspect Ratio 1.85:1",
            "Aspect Ratio 2.35:1"
        ]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (4, Roll::Forward, false));
    let reel = ratio_reel(Shape::Crop, None, Roll::Back);
    assert_eq!(
        labels(&reel)[..3],
        ["Crop None", "Crop Black Bars", "Crop 1:1"]
    );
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
        ["Smooth Upscaling", "Sharp Upscaling", "Nearest Upscaling"]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (2, Roll::Forward, false));
    let reel = upscaling_reel(Upscaling::Smooth, Roll::Back);
    assert_eq!((reel.at, reel.roll), (0, Roll::Back));
}

/// The reel the projection shortcuts roll lists the file's, then each, at the
/// one picked, rolling the way it went.
#[test]
fn the_projection_reel_lists_the_files_then_each() {
    let reel = projection_reel(Some(Projection::Half), Roll::Forward);
    assert_eq!(
        labels(&reel),
        [
            "Projection Auto",
            "Projection Off",
            "Projection 360°",
            "Projection 180°",
            "Projection Cube Map",
            "Projection Fisheye"
        ]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (3, Roll::Forward, false));
    let reel = projection_reel(None, Roll::Back);
    assert_eq!((reel.at, reel.roll), (0, Roll::Back));
}

/// The reel of the color formats lists the label's, then each, at the one
/// picked, rolling the way it went.
#[test]
fn the_color_format_reel_lists_the_labels_then_each() {
    let reel = color_format_reel(Some(ColorFormat::HdrP3), Roll::Forward);
    assert_eq!(
        labels(&reel),
        [
            "Color Format Auto",
            "Color Format SDR",
            "Color Format HDR10",
            "Color Format HDR P3",
            "Color Format HLG"
        ]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (3, Roll::Forward, false));
    let reel = color_format_reel(None, Roll::Back);
    assert_eq!((reel.at, reel.roll), (0, Roll::Back));
}

/// The reel the deblocking shortcuts roll lists each way, at the one
/// picked, rolling the way it went.
#[test]
fn the_deblocking_reel_lists_off_then_light_then_strong() {
    let reel = deblocking_reel(Deblocking::Strong, Roll::Forward);
    assert_eq!(
        labels(&reel),
        ["Deblocking Off", "Deblocking Light", "Deblocking Strong"]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (2, Roll::Forward, false));
    let reel = deblocking_reel(Deblocking::Off, Roll::Back);
    assert_eq!((reel.at, reel.roll), (0, Roll::Back));
}

/// The reel the debanding shortcuts roll lists each way, at the one
/// picked, rolling the way it went.
#[test]
fn the_debanding_reel_lists_off_then_light_then_strong() {
    let reel = debanding_reel(Debanding::Strong, Roll::Forward);
    assert_eq!(
        labels(&reel),
        ["Debanding Off", "Debanding Light", "Debanding Strong"]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (2, Roll::Forward, false));
    let reel = debanding_reel(Debanding::Off, Roll::Back);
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
            .read_with(cx, |player_window, _| player_window.all_blocks())
            .unwrap()
    };
    crate::testing::wait_until(&mut cx, |cx| {
        let blocks = blocks(cx);
        blocks.len() == files.len()
            && blocks
                .iter()
                .all(|block| block.read_with(cx, |view, _| view.player().is_known()))
    });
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
    assert_eq!(
        fitting(video, &cx),
        (VideoFit::Fill, Some("Picture Fill".into()))
    );
    assert!(video.read_with(&cx, |view, _| view.fills()));
    fit(video, VideoFit::Fit, &mut cx);
    assert_eq!(
        fitting(video, &cx),
        (VideoFit::Fit, Some("Picture Fit".into()))
    );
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
    assert_eq!(upscaling(video, &cx), (Nearest, shown("Nearest Upscaling")));
    assert_eq!(rolled(&cx), Some(Roll::Still), "picked, not stepped to");
    video.update(&mut cx, |view, cx| view.next_upscaling(cx));
    assert_eq!(
        upscaling(video, &cx),
        (Smooth, shown("Smooth Upscaling")),
        "round"
    );
    assert_eq!(rolled(&cx), Some(Roll::Forward));
    video.update(&mut cx, |view, cx| view.next_upscaling(cx));
    assert_eq!(upscaling(video, &cx), (Sharp, shown("Sharp Upscaling")));
    video.update(&mut cx, |view, cx| view.previous_upscaling(cx));
    assert_eq!(upscaling(video, &cx), (Smooth, shown("Smooth Upscaling")));
    video.update(&mut cx, |view, cx| view.previous_upscaling(cx));
    assert_eq!(
        upscaling(video, &cx),
        (Nearest, shown("Nearest Upscaling")),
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
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    crate::testing::wait_until(&mut cx, |cx| {
        crate::testing::tick_and_check_started(window, 1, cx)
            && block(cx)
                .is_some_and(|view| view.read_with(cx, |view, _| view.player().frame().is_some()))
    });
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

/// How `block` filters its frames, and what shows over it: the row of
/// the reel at it, or a note.
fn filtering(
    block: &gpui::Entity<Block>,
    cx: &gpui::VisualTestContext,
) -> ((bool, Deblocking), Option<String>) {
    use crate::block::osd::Osd;

    block.read_with(cx, |view, _| {
        let shown = view.osd().map(|(osd, _)| match osd {
            Osd::Reel(reel) => reel.rows[reel.at].label.clone(),
            Osd::Text(text) => text.to_string(),
        });
        ((view.deinterlaces(), view.deblocking()), shown)
    })
}

#[gpui::test]
fn a_block_deinterlaces_and_deblocks_as_picked_saying_so_if_it_shows_video(
    cx: &mut gpui::TestAppContext,
) {
    use Deblocking::{Light, Off, Strong};

    let (blocks, mut cx) = opened(&["clip.mp4", "tone.m4a"], cx);
    let [video, sound] = &blocks[..] else {
        panic!("two blocks");
    };
    assert_eq!(
        filtering(video, &cx),
        ((false, Off), None),
        "as Settings say"
    );
    let shown = |label: &str| Some(label.to_owned());
    let rolled = |cx: &gpui::VisualTestContext| {
        video.read_with(cx, |view, _| match view.osd() {
            Some((crate::block::osd::Osd::Reel(reel), _)) => Some(reel.roll),
            _ => None,
        })
    };

    video.update(&mut cx, |view, cx| view.turn_deinterlace(|on| !on, cx));
    assert_eq!(
        filtering(video, &cx),
        ((true, Off), shown("Deinterlace On"))
    );
    video.update(&mut cx, |view, cx| view.turn_deinterlace(|_| true, cx));
    assert_eq!(
        filtering(video, &cx),
        ((true, Off), shown("Deinterlace On")),
        "on already"
    );
    video.update(&mut cx, |view, cx| view.set_deblocking(Strong, cx));
    assert_eq!(
        filtering(video, &cx),
        ((true, Strong), shown("Deblocking Strong"))
    );
    assert_eq!(rolled(&cx), Some(Roll::Still), "picked, not stepped to");
    video.update(&mut cx, |view, cx| view.next_deblocking(cx));
    assert_eq!(
        filtering(video, &cx),
        ((true, Off), shown("Deblocking Off")),
        "round"
    );
    assert_eq!(rolled(&cx), Some(Roll::Forward));
    video.update(&mut cx, |view, cx| view.next_deblocking(cx));
    assert_eq!(
        filtering(video, &cx),
        ((true, Light), shown("Deblocking Light"))
    );
    video.update(&mut cx, |view, cx| view.previous_deblocking(cx));
    assert_eq!(
        filtering(video, &cx),
        ((true, Off), shown("Deblocking Off"))
    );
    video.update(&mut cx, |view, cx| view.previous_deblocking(cx));
    assert_eq!(
        filtering(video, &cx),
        ((true, Strong), shown("Deblocking Strong")),
        "back round"
    );
    assert_eq!(rolled(&cx), Some(Roll::Back));
    video.update(&mut cx, |view, cx| view.turn_deinterlace(|on| !on, cx));
    assert_eq!(
        filtering(video, &cx),
        ((false, Strong), shown("Deinterlace Off"))
    );
    let asked = video.read_with(&cx, |view, _| view.filters());
    assert_eq!(
        asked,
        filters::Filters {
            deblock: filters::Deblock::Strong,
            ..filters::Filters::default()
        },
        "as its decoder is asked"
    );

    // Nothing to filter.
    sound.update(&mut cx, |view, cx| view.turn_deinterlace(|on| !on, cx));
    assert_eq!(filtering(sound, &cx), ((false, Off), shown("No video")));
    sound.update(&mut cx, |view, cx| view.set_deblocking(Light, cx));
    assert_eq!(filtering(sound, &cx), ((false, Off), shown("No video")));
    sound.update(&mut cx, |view, cx| view.next_deblocking(cx));
    assert_eq!(filtering(sound, &cx), ((false, Off), shown("No video")));
}

/// Debanding rolls its reel, and leaves the other filters alone. A block
/// that shows no video says so.
#[gpui::test]
fn a_block_debands_as_picked_saying_so_if_it_shows_video(cx: &mut gpui::TestAppContext) {
    use crate::block::osd::Osd;
    use Debanding::{Light, Off, Strong};

    let (blocks, mut cx) = opened(&["clip.mp4", "tone.m4a"], cx);
    let [video, sound] = &blocks[..] else {
        panic!("two blocks");
    };
    let shown = |block: &gpui::Entity<Block>, cx: &gpui::VisualTestContext| {
        block.read_with(cx, |view, _| {
            let (said, roll) = match view.osd() {
                Some((Osd::Reel(reel), _)) => {
                    (reel.rows[reel.at].label.to_string(), Some(reel.roll))
                }
                Some((Osd::Text(text), _)) => (text.to_string(), None),
                None => (String::new(), None),
            };
            (view.debanding(), said, roll)
        })
    };
    let said = |label: &str| label.to_owned();
    video.update(&mut cx, |view, cx| {
        view.set_deblocking(Deblocking::Light, cx);
        view.turn_deinterlace(|_| true, cx);
        view.set_debanding(Strong, cx);
    });
    assert_eq!(
        shown(video, &cx),
        (Strong, said("Debanding Strong"), Some(Roll::Still))
    );
    video.update(&mut cx, |view, cx| view.next_debanding(cx));
    assert_eq!(
        shown(video, &cx),
        (Off, said("Debanding Off"), Some(Roll::Forward)),
        "round"
    );
    video.update(&mut cx, |view, cx| view.previous_debanding(cx));
    assert_eq!(
        shown(video, &cx),
        (Strong, said("Debanding Strong"), Some(Roll::Back)),
        "back round"
    );
    assert_eq!(
        video.read_with(&cx, |view, _| view.filters()),
        filters::Filters {
            deinterlace: true,
            deblock: filters::Deblock::Light,
            deband: filters::Deband::Strong,
        },
        "as its decoder is asked"
    );

    // Nothing to filter.
    sound.update(&mut cx, |view, cx| view.set_debanding(Light, cx));
    assert_eq!(shown(sound, &cx), (Off, said("No video"), None));
    sound.update(&mut cx, |view, cx| view.next_debanding(cx));
    assert_eq!(shown(sound, &cx), (Off, said("No video"), None));
}

/// Its frames filtered otherwise, a paused block decodes the frame on
/// screen again, seeking to it, as it's to look now; one filtered as
/// before doesn't, nor one playing, whose frames from now on are.
#[gpui::test]
fn a_paused_block_decodes_its_picture_again_once_its_filtered_otherwise(
    cx: &mut gpui::TestAppContext,
) {
    let (window, mut cx) = crate::testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![crate::testing::fixture("clip.mp4")], cx)
        })
        .unwrap();
    let block = |cx: &gpui::TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    crate::testing::wait_until(&mut cx, |cx| {
        crate::testing::tick_and_check_started(window, 1, cx)
            && block(cx)
                .is_some_and(|view| view.read_with(cx, |view, _| view.player().frame().is_some()))
    });
    let video = &block(&cx).unwrap();
    let seeks =
        |cx: &gpui::VisualTestContext| video.read_with(cx, |view, _| view.player().serial());
    let playing = seeks(&cx);
    assert!(video.read_with(&cx, |view, _| view.is_playing()));
    video.update(&mut cx, |view, cx| view.set_deinterlace_quietly(true, cx));
    assert_eq!(
        seeks(&cx),
        playing,
        "playing on, its frames filtered from now"
    );
    video.update(&mut cx, |view, cx| view.set_deinterlace_quietly(false, cx));
    video.update(&mut cx, |view, _| view.pause());
    let before = seeks(&cx);
    video.update(&mut cx, |view, cx| {
        view.set_deblocking_quietly(Deblocking::Off, cx)
    });
    video.update(&mut cx, |view, cx| view.set_deinterlace_quietly(false, cx));
    assert_eq!(seeks(&cx), before, "as before");
    video.update(&mut cx, |view, cx| {
        view.set_deblocking_quietly(Deblocking::Light, cx)
    });
    assert_eq!(seeks(&cx), before + 1, "deblocked");
    video.update(&mut cx, |view, cx| view.set_deinterlace_quietly(true, cx));
    assert_eq!(seeks(&cx), before + 2, "deinterlaced");
    video.update(&mut cx, |view, cx| {
        view.set_debanding_quietly(Debanding::Off, cx)
    });
    assert_eq!(seeks(&cx), before + 2, "as before");
    video.update(&mut cx, |view, cx| {
        view.set_debanding_quietly(Debanding::Light, cx)
    });
    assert_eq!(seeks(&cx), before + 3, "debanded");
}

/// Deinterlaced video shows each of its fields as a frame, so a screen must
/// refresh for twice as many. Sound has no rate, nor has a file that can't
/// play.
#[gpui::test]
fn a_block_says_how_many_frames_a_screen_must_show(cx: &mut gpui::TestAppContext) {
    use crate::screens::refresh_rate::Shows;

    let (blocks, mut cx) = opened(&["clip.mp4", "tone.m4a"], cx);
    let [video, sound] = &blocks[..] else {
        panic!("two blocks");
    };
    let shows = |block: &gpui::Entity<Block>, cx: &gpui::VisualTestContext| {
        block.read_with(cx, |block, _| block.shows_on_screen())
    };
    assert_eq!(shows(video, &cx), Shows::Video(25.0));
    assert_eq!(shows(sound, &cx), Shows::Nothing);
    // Not interlaced, so there are no fields.
    video.update(&mut cx, |view, cx| view.set_deinterlace_quietly(true, cx));
    assert_eq!(shows(video, &cx), Shows::Video(25.0));
}

#[test]
fn deinterlaced_fields_count_as_frames() {
    let mut info = MediaInfo {
        has_video: true,
        frame_rate: Some(25.0),
        video_details: Some(VideoDetails::default()),
        ..MediaInfo::default()
    };
    assert_eq!(frames_shown(&info, true), Some(25.0));
    info.video_details.as_mut().unwrap().interlaced = true;
    assert_eq!(frames_shown(&info, true), Some(50.0));
    assert_eq!(frames_shown(&info, false), Some(25.0));
    info.frame_rate = None;
    assert_eq!(frames_shown(&info, true), None);
}

#[gpui::test]
fn a_block_steps_through_the_projections_if_it_shows_video(cx: &mut gpui::TestAppContext) {
    let (blocks, mut cx) = opened(&["clip.mp4", "tone.m4a"], cx);
    let [video, sound] = &blocks[..] else {
        panic!("two blocks");
    };
    let picked = |block: &gpui::Entity<Block>, cx: &gpui::VisualTestContext| {
        block.read_with(cx, |view, _| {
            (view.adjustments().projection, view.projection())
        })
    };
    let flat = Projection::Flat;
    assert_eq!(picked(video, &cx), (None, flat), "as its file says");
    video.update(&mut cx, |view, cx| view.next_projection(cx));
    assert_eq!(picked(video, &cx), (Some(flat), flat));
    video.update(&mut cx, |view, cx| view.next_projection(cx));
    let full = Projection::Full;
    assert_eq!(picked(video, &cx), (Some(full), full));
    for _ in 0..3 {
        video.update(&mut cx, |view, cx| view.previous_projection(cx));
    }
    let last = Projection::Fisheye;
    assert_eq!(picked(video, &cx), (Some(last), last), "back round");

    sound.update(&mut cx, |view, cx| view.next_projection(cx));
    assert_eq!(picked(sound, &cx), (None, flat));
    let noted = sound.read_with(&cx, |view, _| view.noted());
    assert_eq!(noted.as_deref(), Some("No video"));
}

#[gpui::test]
fn a_block_steps_through_the_color_formats_if_it_shows_video(cx: &mut gpui::TestAppContext) {
    let (blocks, mut cx) = opened(&["clip.mp4", "tone.m4a"], cx);
    let [video, sound] = &blocks[..] else {
        panic!("two blocks");
    };
    // As its decoder threads have it too.
    let picked = |block: &gpui::Entity<Block>, cx: &gpui::VisualTestContext| {
        block.read_with(cx, |view, _| {
            assert_eq!(view.tone.colors(), view.adjustments().colors);
            view.adjustments().colors
        })
    };
    assert_eq!(picked(video, &cx), None, "as its file says");
    for format in ColorFormat::ALL.map(Some).into_iter().chain([None]) {
        video.update(&mut cx, |view, cx| view.next_color_format(cx));
        assert_eq!(picked(video, &cx), format);
    }
    video.update(&mut cx, |view, cx| view.previous_color_format(cx));
    assert_eq!(picked(video, &cx), Some(ColorFormat::Hlg), "back round");
    video.update(&mut cx, |view, cx| view.reset_picture(cx));
    assert_eq!(picked(video, &cx), None);

    sound.update(&mut cx, |view, cx| view.next_color_format(cx));
    assert_eq!(picked(sound, &cx), None);
    let noted = sound.read_with(&cx, |view, _| view.noted());
    assert_eq!(noted.as_deref(), Some("No video"));
}

/// Paused, the picture on screen is read as the colors picked at once. They
/// are of one file: another is read as its label says, and the first as it was
/// set to be when it opens again.
#[gpui::test]
fn a_files_colors_are_read_as_picked_at_once_and_when_it_opens_again(
    cx: &mut gpui::TestAppContext,
) {
    let (blocks, mut cx) = opened(&["clip.mp4"], cx);
    let block = &blocks[0];
    block.update(&mut cx, |view, _| view.pause());
    let shows = |cx: &mut gpui::VisualTestContext, colors, offered| {
        crate::testing::wait_until(cx, |cx| {
            block.update(cx, |view, _| {
                view.playback.tick();
                view.playback.local().frame().is_some()
                    && view.playback.local().offered() == offered
            })
        });
        block.read_with(cx, |view, _| {
            assert_eq!(view.adjustments().colors, colors);
            assert_eq!(view.tone.colors(), colors);
        });
    };
    shows(&mut cx, None, Offered::Sdr);
    let hdr10 = Some(ColorFormat::Hdr10);
    block.update(&mut cx, |view, cx| view.set_color_format(hdr10, cx));
    shows(&mut cx, hdr10, Offered::Hdr);

    let switch = |cx: &mut gpui::VisualTestContext, file| {
        let source = media::source::Source::File(crate::testing::fixture(file));
        block.update(cx, |view, cx| {
            view.switch_to(source, false, cx);
            view.pause();
        });
    };
    switch(&mut cx, "clip-one-key.mp4");
    shows(&mut cx, None, Offered::Sdr);
    switch(&mut cx, "clip.mp4");
    shows(&mut cx, hdr10, Offered::Hdr);
    block.update(&mut cx, |view, cx| view.set_color_format(None, cx));
    shows(&mut cx, None, Offered::Sdr);
}
