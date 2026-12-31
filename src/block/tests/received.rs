use gpui::TestAppContext;

use super::super::loudness::tests::tone;
use super::super::tests::opened;
use super::*;
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture};
use media::fitting::speeds;
use media::framing::{ASPECT_RATIOS, CROPS};
use media::hdr::{ColorFormat, ToneCurve};
use media::testing::held_media;
use media::{Bands, Equalizer, Orientation};

/// The file as it is.
fn plain() -> PlayedAs {
    PlayedAs {
        picture: Adjustments::default(),
        audio_delay: 0.0,
        subtitle_delay: 0.0,
        subtitle_speed: Speed::AsTimed,
        tone: Tone::Auto,
        deinterlace: false,
        deblocking: Deblocking::Off,
        debanding: Debanding::Off,
        effects: Effects::default(),
        loudness: None,
    }
}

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
            crop: Some(CROPS[2]),
            projection: None,
            colors: Some(ColorFormat::Sdr),
        },
        audio_delay: 0.2504,
        subtitle_delay: -1.0,
        subtitle_speed: speed,
        tone: Tone::Curve(ToneCurve::ALL[1]),
        deinterlace: true,
        deblocking: Deblocking::Strong,
        debanding: Debanding::Light,
        effects: Effects {
            night_mode: true,
            ..Effects::default()
        },
        loudness: None,
    };
    block.update(&mut cx, |block, cx| block.play_as(played, cx));
    block.read_with(&cx, |block, _| {
        assert_eq!(block.adjustments(), played.picture);
        assert_eq!(block.tone.colors(), played.picture.colors);
        // To the millisecond, as the shortcuts set it.
        assert_eq!(block.player().audio_delay(), 0.25);
        assert_eq!(block.player().subtitle_delay(), -1.0);
        assert_eq!(block.player().subtitle_speed(), speed);
        assert_eq!(block.tone(), played.tone);
        assert!(block.deinterlaces());
        assert_eq!(block.deblocking(), Deblocking::Strong);
        assert_eq!(block.debanding(), Debanding::Light);
        assert_eq!(block.effects(), played.effects);
        assert!(block.osd().is_none(), "no note");
    });

    block.update(&mut cx, |block, cx| block.play_as(plain(), cx));
    block.read_with(&cx, |block, _| {
        assert_eq!(block.adjustments(), Adjustments::default());
        assert_eq!(block.player().audio_delay(), 0.0);
        assert_eq!(block.player().subtitle_speed(), Speed::AsTimed);
        assert_eq!(block.tone(), Tone::Auto);
        assert!(!block.deinterlaces());
        assert_eq!(block.deblocking(), Deblocking::Off);
        assert_eq!(block.debanding(), Debanding::Off);
        assert_eq!(block.effects(), Effects::default());
    });
}

/// The equalizer is as the other Plays has it, on or off. The one in Settings
/// here is not for its files, also once the user changes it.
#[gpui::test]
fn the_equalizer_is_that_of_the_other_plays(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("tone.m4a")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    let [bass, treble] = [0, 9].map(|band| Bands::FLAT.with_gain(band, 6.0));
    for on in [true, false] {
        let equalizer = Equalizer { on, bands: bass };
        let effects = Effects {
            equalizer,
            ..Effects::default()
        };
        let played = PlayedAs { effects, ..plain() };
        block.update(&mut cx, |block, cx| block.play_as(played, cx));
        for here in [false, true] {
            cx.update(|_, cx| {
                Settings::update(cx, Save::Later, |s| {
                    s.equalizer = Equalizer {
                        on: here,
                        bands: treble,
                    };
                });
            });
            cx.run_until_parked();
            let now = block.read_with(&cx, |block, _| block.effects().equalizer);
            assert_eq!(now, equalizer, "with that of Settings on: {here}");
        }
    }
}

/// The loudness that the other Plays knows of a file is used once the file is
/// open, for its own track alone, and what its tags say goes before it.
#[gpui::test]
fn a_file_is_as_loud_as_the_other_plays_says(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    let effects = Effects {
        same_loudness: true,
        ..Effects::default()
    };
    // As it's played before it's open.
    let mut heard = |file: std::path::PathBuf, track: usize| {
        let held = held_media(file.clone());
        block.update(&mut cx, |block, cx| {
            block.open_in_place(media::Source::File(file), Default::default(), cx);
            let played = PlayedAs {
                effects,
                loudness: Some(Measured {
                    track,
                    loudness: -30.0,
                }),
                ..plain()
            };
            assert!(!block.player().is_known());
            block.play_as(played, cx);
        });
        held.open();
        testing::wait_until(&mut cx, |cx| {
            block.update(cx, |block, cx| {
                block.background_tick(cx);
                block.player().is_known() && block.sent_loudness.is_none()
            })
        });
        block.read_with(&cx, |block, _| {
            assert_eq!(block.effects(), effects);
            block.player().info().unwrap().loudness()
        })
    };
    assert_eq!(heard(fixture("clip-subs.mkv"), 1), Some(-30.0));
    let picture = heard(fixture("clip-chapters.mkv"), 0);
    assert_ne!(picture, Some(-30.0), "its picture's");
    let tags = ["REPLAYGAIN_TRACK_GAIN=+2.00 dB"];
    let tagged = tone("received-10.flac", 10.0, &tags);
    assert_eq!(heard(tagged, 0), Some(-20.0));
}

/// What it says of one file is not true of the next.
#[gpui::test]
fn another_file_is_not_as_loud_as_the_one_before(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    block.update(&mut cx, |block, cx| {
        let played = PlayedAs {
            loudness: Some(Measured {
                track: 1,
                loudness: -30.0,
            }),
            ..plain()
        };
        block.play_as(played, cx);
        block.play_instead(fixture("clip-subs.mkv"), cx);
        assert_eq!(block.sent_loudness, None);
    });
}
