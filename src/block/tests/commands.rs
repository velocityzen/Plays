//! What the playback shortcuts do to a block where a file lacks what
//! they'd pick.

use gpui::{Entity, TestAppContext, VisualTestContext};

use crate::block::Block;
use crate::testing::{self, fixture};
use media::tracks::TrackKind;

/// A block playing the fixture `name`, in a window of the test's own.
fn playing(name: &str, cx: &mut TestAppContext) -> (Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture(name)], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    (block, cx)
}

/// The track of `kind` `block` plays.
fn picked(block: &Entity<Block>, kind: TrackKind, cx: &VisualTestContext) -> Option<usize> {
    block.read_with(cx, |block, _| {
        block.player().info().and_then(|info| info.selected(kind))
    })
}

#[gpui::test]
fn the_next_sound_in_a_file_without_any_says_so(cx: &mut TestAppContext) {
    let (block, mut cx) = playing("clip-ip.mkv", cx);
    block.update(&mut cx, |block, cx| block.next_track(TrackKind::Audio, cx));
    assert_eq!(
        block.read_with(&cx, |block, _| block.noted()),
        Some("No audio".into())
    );
}

#[gpui::test]
fn no_subtitles_is_a_choice_but_no_sound_isnt(cx: &mut TestAppContext) {
    let (block, mut cx) = playing("clip-languages.mkv", cx);
    let sound = picked(&block, TrackKind::Audio, &cx);
    assert!(sound.is_some());
    let picked_none = block.update(&mut cx, |block, cx| {
        block.select_track_number(TrackKind::Audio, None, cx)
    });
    assert!(!picked_none, "refused");
    assert_eq!(
        picked(&block, TrackKind::Audio, &cx),
        sound,
        "its sound plays on"
    );

    block.update(&mut cx, |block, cx| {
        block.select_track_number(TrackKind::Subtitle, Some(1), cx)
    });
    assert!(picked(&block, TrackKind::Subtitle, &cx).is_some());
    let picked_none = block.update(&mut cx, |block, cx| {
        block.select_track_number(TrackKind::Subtitle, None, cx)
    });
    assert!(picked_none);
    assert_eq!(
        picked(&block, TrackKind::Subtitle, &cx),
        None,
        "subtitles off"
    );
}

/// Turned on again, the subtitles are those that showed last, whatever turned
/// them off.
#[gpui::test]
fn subtitles_turned_on_again_are_those_turned_off(cx: &mut TestAppContext) {
    let (block, mut cx) = playing("clip-languages.mkv", cx);
    type TurnOff = fn(&mut Block, &mut gpui::Context<Block>);
    let ways: [(&str, TurnOff); 3] = [
        ("hidden", |block, cx| block.turn_subtitles(|_| false, cx)),
        ("none picked", |block, cx| {
            block.select_track_number(TrackKind::Subtitle, None, cx);
        }),
        ("after the last", |block, cx| {
            block.next_track(TrackKind::Subtitle, cx);
        }),
    ];
    for (way, turn_off) in ways {
        block.update(&mut cx, |block, cx| {
            block.select_track_number(TrackKind::Subtitle, Some(2), cx)
        });
        let french = picked(&block, TrackKind::Subtitle, &cx);
        assert_eq!(french, Some(4));
        block.update(&mut cx, turn_off);
        assert_eq!(picked(&block, TrackKind::Subtitle, &cx), None, "{way}");
        block.update(&mut cx, |block, cx| block.turn_subtitles(|_| true, cx));
        assert_eq!(picked(&block, TrackKind::Subtitle, &cx), french, "{way}");
    }
}

/// How many times `block` was sought, and where to last.
fn seeks(block: &Entity<Block>, cx: &VisualTestContext) -> (u64, f64) {
    block.read_with(cx, |block, _| {
        let seen = block.seen();
        (seen.seeks, seen.sought)
    })
}

#[gpui::test]
fn the_number_keys_seek_to_tenths_of_the_file(cx: &mut TestAppContext) {
    let (block, mut cx) = playing("clip.mp4", cx);
    let duration = block
        .read_with(&cx, |block, _| block.duration())
        .expect("its length");
    let (before, _) = seeks(&block, &cx);
    for (at, tenths) in [5, 1, 9].into_iter().enumerate() {
        testing::press(&mut cx, &tenths.to_string());
        assert_eq!(
            seeks(&block, &cx),
            (before + at as u64 + 1, duration * f64::from(tenths) / 10.0),
            "{tenths}"
        );
    }
    assert_eq!(block.read_with(&cx, |block, _| block.noted()), None);
}

#[gpui::test]
fn a_file_of_no_known_length_is_not_sought_and_says_so(cx: &mut TestAppContext) {
    let (block, mut cx) = playing("clip-no-duration.mkv", cx);
    assert_eq!(block.read_with(&cx, |block, _| block.duration()), None);
    let before = seeks(&block, &cx);
    testing::press(&mut cx, "5");
    assert_eq!(seeks(&block, &cx), before, "not sought");
    assert_eq!(
        block.read_with(&cx, |block, _| block.noted()),
        Some("No length to seek in".into())
    );
}

/// Cast to a device that can't step through frames, a block says so, and
/// tells the device nothing of it.
#[gpui::test]
fn cast_to_a_tv_a_frame_step_says_it_cant(cx: &mut TestAppContext) {
    use std::sync::Arc;

    use crate::block::Direction;
    use crate::block::osd::Osd;
    use crate::cast::fake::{Call, FakeTarget};
    use crate::cast::{Casting, Shows};

    let (block, mut cx) = playing("clip.mp4", cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    testing::wait_until(&mut cx, |_| !fake.screen(&tv).lock().calls.is_empty());
    block.update(&mut cx, |block, cx| {
        block.step_frame(Direction::Forward, cx)
    });
    cx.run_until_parked();
    let noted = block.read_with(&cx, |block, _| {
        block.osd().map(|(osd, _)| match osd {
            Osd::Text(text) => text.to_string(),
            Osd::Reel(_) => String::new(),
        })
    });
    assert_eq!(
        noted.as_deref(),
        Some("Can't step through frames on Living Room")
    );
    let calls = fake.screen(&tv).lock().calls.clone();
    assert!(
        !calls.iter().any(|call| matches!(call, Call::Step(_))),
        "{calls:?}"
    );
}

#[gpui::test]
fn a_block_says_whether_it_loops(cx: &mut TestAppContext) {
    let (block, mut cx) = playing("clip.mp4", cx);
    let mut turn = |on: bool| {
        block.update(&mut cx, |block, cx| {
            block.turn_loop(|_| on, cx);
            (block.is_looping(), block.noted())
        })
    };
    assert_eq!(turn(true), (true, Some("Loop On".into())));
    assert_eq!(turn(false), (false, Some("Loop Off".into())));
}

#[gpui::test]
fn subtitles_turned_off_say_so_and_turned_on_name_their_track(cx: &mut TestAppContext) {
    let (block, mut cx) = playing("clip-languages.mkv", cx);
    let mut turn = |on: bool| {
        block.update(&mut cx, |block, cx| {
            block.turn_subtitles(|_| on, cx);
            block.noted().unwrap().to_string()
        })
    };
    assert_eq!(turn(true), "Subtitles: English");
    assert_eq!(turn(false), "Subtitles Off");
    assert_eq!(turn(false), "Subtitles Off", "off already");
}
