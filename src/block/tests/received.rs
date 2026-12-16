use gpui::TestAppContext;

use super::super::tests::opened;
use super::*;
use crate::media::Orientation;
use crate::media::fitting::speeds;
use crate::media::framing::{ASPECT_RATIOS, CROPS};
use crate::media::hdr::ToneCurve;
use crate::testing::{self, fixture};

#[gpui::test]
fn played_as_asked_a_block_takes_it_all_at_once_with_no_note(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    let speed = speeds()[1];
    let played = PlayedAs {
        picture: Adjustments {
            orientation: Orientation::new(1, true),
            aspect: Some(ASPECT_RATIOS[3]),
            crop: Some(CROPS[1]),
        },
        audio_delay: 0.2504,
        subtitle_delay: -1.0,
        subtitle_speed: speed,
        tone: Tone::Curve(ToneCurve::ALL[1]),
        deinterlace: true,
        deblocking: Deblocking::Strong,
    };
    block.update(&mut cx, |block, cx| block.play_as(played, cx));
    block.read_with(&cx, |block, _| {
        assert_eq!(block.adjustments(), played.picture);
        // To the millisecond, as the shortcuts set it.
        assert_eq!(block.player().audio_delay(), 0.25);
        assert_eq!(block.player().subtitle_delay(), -1.0);
        assert_eq!(block.player().subtitle_speed(), speed);
        assert_eq!(block.tone(), played.tone);
        assert!(block.deinterlaces());
        assert_eq!(block.deblocking(), Deblocking::Strong);
        assert!(block.osd().is_none(), "no note");
    });

    let plain = PlayedAs {
        picture: Adjustments::default(),
        audio_delay: 0.0,
        subtitle_delay: 0.0,
        subtitle_speed: Speed::AsTimed,
        tone: Tone::Auto,
        deinterlace: false,
        deblocking: Deblocking::Off,
    };
    block.update(&mut cx, |block, cx| block.play_as(plain, cx));
    block.read_with(&cx, |block, _| {
        assert_eq!(block.adjustments(), Adjustments::default());
        assert_eq!(block.player().audio_delay(), 0.0);
        assert_eq!(block.player().subtitle_speed(), Speed::AsTimed);
        assert_eq!(block.tone(), Tone::Auto);
        assert!(!block.deinterlaces());
        assert_eq!(block.deblocking(), Deblocking::Off);
    });
}
