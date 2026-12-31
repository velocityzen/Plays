use std::path::PathBuf;

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Answer, Error, Invocation};
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, fixture};
use media::fitting::speeds;
use media::testing::made::media;
use media::tracks::TrackKind;

#[test]
fn says_why_subtitles_didnt_fit_and_how_they_did() {
    assert_eq!(unfit_text(Unfit::FewLines), "too few lines to tell");
    assert_eq!(
        unfit_text(Unfit::NoSpeech),
        "too little speech to fit them to"
    );
    assert_eq!(unfit_text(Unfit::NoMatch), "they don't match the speech");
    assert_eq!(sync_text(Speed::AsTimed, 1.2), "+1.2 s");
    assert_eq!(sync_text(pal(), -0.3), "25 → 23.976 fps, −300 ms");
}

/// A file with no delays of its own is played with those of the one before
/// it; its sound's and its subtitles' are each its own or not.
#[test]
fn a_file_has_its_own_delays_or_those_of_the_one_before() {
    let delays = |audio, subtitles, subtitle_speed| Delays {
        audio,
        subtitles,
        subtitle_speed,
    };
    let none = delays(0.0, 0.0, Speed::AsTimed);
    let before = delays(0.3, -1.0, pal());
    assert_eq!(none.or(before), before);
    assert_eq!(before.or(none), before);
    let sound = delays(0.1, 0.0, Speed::AsTimed);
    assert_eq!(sound.or(before), delays(0.1, -1.0, pal()));
    let late = delays(0.0, 2.0, Speed::AsTimed);
    assert_eq!(late.or(before), delays(0.3, 2.0, Speed::AsTimed));
    let sped = delays(0.0, 0.0, pal());
    assert_eq!(sped.or(before), delays(0.3, 0.0, pal()));
}

#[test]
fn says_delays_plainly() {
    assert_eq!(delay_text(0.0), "0 ms");
    assert_eq!(delay_text(-0.0), "0 ms");
    assert_eq!(delay_text(0.2), "+200 ms");
    assert_eq!(delay_text(-0.05), "−50 ms");
    assert_eq!(delay_text(1.0), "+1 s");
    assert_eq!(delay_text(-1.25), "−1.25 s");
    assert_eq!(delay_text(12.3), "+12.3 s");
    // Steps of 50 ms add up without drifting.
    let delay = (0..7).fold(0.0, |d, _| to_milliseconds(d + 0.05));
    assert_eq!(delay_text(delay), "+350 ms");
    assert_eq!(to_milliseconds(delay), 0.35);
}

/// The block `window` has, once its file has opened.
fn opened(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Entity<Block> {
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    testing::wait_until(cx, |cx| {
        block(cx).is_some_and(|view| view.read_with(cx, |view, _| view.player().is_known()))
    });
    block(cx).unwrap()
}

/// A block of its own in a window of its own playing `file`.
pub(super) fn playing(
    file: PathBuf,
    cx: &mut TestAppContext,
) -> (Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![file], cx)
        })
        .unwrap();
    (opened(window, &mut cx), cx)
}

/// Play `file` in `block`'s place, once it has opened.
fn play(block: &Entity<Block>, file: &str, cx: &mut VisualTestContext) {
    block.update(cx, |view, cx| view.play_instead(fixture(file), cx));
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().is_known() && view.player().subtitles_settled()
        })
    });
}

/// Show `block`'s subtitles numbered `number`: at once where they're
/// listed, else once they are. Captions in a video's packets are once
/// it's read them, as it plays.
fn show(block: &Entity<Block>, number: usize, cx: &mut VisualTestContext) {
    let pick = |cx: &mut TestAppContext| {
        block.update(cx, |view, cx| {
            view.select_track_number(TrackKind::Subtitle, Some(number), cx)
        })
    };
    if !pick(cx) {
        testing::wait_until(cx, pick);
    }
}

/// Sync the subtitles of the block in front, before `meanwhile`: what it
/// answers, now or once it's done.
pub(super) fn sync(
    cx: &mut VisualTestContext,
    meanwhile: impl FnOnce(&mut VisualTestContext),
) -> Result<Value, String> {
    let answer = TestAppContext::update(cx, |cx| {
        api::run_answered(Invocation::new("block.subtitles.sync"), cx)
    });
    let answered = match answer {
        Answer::Now(now) => now,
        Answer::Later(later) => {
            meanwhile(cx);
            let (send, mut done) = futures::channel::oneshot::channel();
            TestAppContext::update(cx, |cx| {
                cx.spawn(async move |_| send.send(later.await)).detach();
            });
            cx.run_until_parked();
            done.try_recv()
                .ok()
                .flatten()
                .expect("an answer once it's done")
        }
    };
    answered.map_err(|err| match err {
        Error::Failed { message } => message,
        other => panic!("{other:?}"),
    })
}

/// `block`'s subtitles' speed and delay, and the note it shows.
pub(super) fn timing(
    block: &Entity<Block>,
    cx: &VisualTestContext,
) -> (Speed, f64, Option<String>) {
    block.read_with(cx, |view, _| {
        let player = view.player();
        (
            player.subtitle_speed(),
            player.subtitle_delay(),
            view.noted(),
        )
    })
}

/// Timed for 25 frames a second, half a second late.
fn off() -> Fit {
    Fit {
        speed: pal(),
        offset: -0.5,
    }
}

/// From 25 frames a second to 23.976.
pub(super) fn pal() -> Speed {
    speeds()
        .into_iter()
        .find(|speed| {
            matches!(
                speed,
                Speed::Rates {
                    from: "25",
                    to: "23.976",
                    ..
                }
            )
        })
        .unwrap()
}

#[gpui::test]
fn turns_down_syncing_subtitles_it_has_nothing_to_fit_with(cx: &mut TestAppContext) {
    let refused = |why: &str| (Speed::AsTimed, 0.0, Some(why.to_owned()));
    // With clip.srt beside it, turned off.
    let (block, mut cx) = playing(fixture("clip.mp4"), cx);
    block.update(&mut cx, |view, cx| {
        view.select_track_number(TrackKind::Subtitle, None, cx);
    });
    let none = "No subtitles showing";
    assert_eq!(sync(&mut cx, |_| ()), Err(none.to_owned()));
    assert_eq!(timing(&block, &cx), refused(none));

    // Captions come with the video's packets, a frame at a time.
    play(&block, "clip-eia608.mp4", &mut cx);
    show(&block, 1, &mut cx);
    let captions = "Can't sync captions";
    assert_eq!(sync(&mut cx, |_| ()), Err(captions.to_owned()));
    assert_eq!(timing(&block, &cx), refused(captions));

    // Subtitles from a file, with no sound to hear.
    play(&block, "clip-ip.mkv", &mut cx);
    block.update(&mut cx, |view, cx| {
        view.add_file(fixture("clip.srt"), TrackKind::Subtitle, cx);
    });
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.shows_subtitles())
    });
    assert_eq!(sync(&mut cx, |_| ()), Err("No audio".to_owned()));

    // A stream's, which can't be read whole.
    let stream = Source::parse_url("http://127.0.0.1:9/clip.mkv").unwrap();
    block.update(&mut cx, |view, cx| view.switch_to(stream, false, cx));
    let why = "Can't sync a stream's subtitles";
    assert_eq!(sync(&mut cx, |_| ()), Err(why.to_owned()));
    assert_eq!(timing(&block, &cx), refused(why));
}

#[gpui::test]
fn says_why_subtitles_didnt_fit_and_leaves_them_as_they_were(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("clip-subs.mkv"), cx);
    show(&block, 1, &mut cx);
    block.update(&mut cx, |view, cx| {
        view.set_subtitle_delay(Seconds(0.5), cx)
    });
    // Two lines.
    let why = "too few lines to tell";
    assert_eq!(sync(&mut cx, |_| ()), Err(why.to_owned()));
    let note = format!("Can't sync subtitles: {why}");
    assert_eq!(
        timing(&block, &cx),
        (Speed::AsTimed, 0.5, Some(note.clone()))
    );
    // Done, it syncs again; a file's, the same.
    assert_eq!(sync(&mut cx, |_| ()), Err(why.to_owned()));
    play(&block, "clip.mp4", &mut cx);
    assert!(
        block.read_with(&cx, |view, _| view.shows_subtitles()),
        "clip.srt"
    );
    assert_eq!(sync(&mut cx, |_| ()), Err(why.to_owned()));
    assert_eq!(timing(&block, &cx), (Speed::AsTimed, 0.5, Some(note)));
}

/// The video's own sound and subtitles are heard and read from where the
/// media starts in its file; a file's subtitles from their own start.
#[gpui::test]
fn syncs_from_where_the_media_starts_in_its_file(cx: &mut TestAppContext) {
    let clip = fixture("clip-subs.mkv");
    let clip = clip.to_str().expect("a path in UTF-8");
    let later = media(
        "sync-later/clip-subs.mkv",
        &[
            "-i",
            clip,
            "-map",
            "0",
            "-c",
            "copy",
            "-output_ts_offset",
            "10",
        ],
    );
    let (block, mut cx) = playing(later.clone(), cx);
    show(&block, 1, &mut cx);
    let start = block.read_with(&cx, |view, _| view.player().info().unwrap().start);
    // About 10 s in, as each FFmpeg muxes it.
    assert!((start - 10.0).abs() < 0.1, "{start}");
    let job = || block.read_with(&cx, |view, _| view.sync_job()).unwrap();
    let (own, sound) = (job().subtitles, job().sound);
    assert_eq!((&own.0, own.2), (&later, start));
    assert_eq!((&sound.0, sound.2), (&later, start));

    block.update(&mut cx, |view, cx| {
        view.add_file(fixture("clip.srt"), TrackKind::Subtitle, cx);
    });
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().info().and_then(|info| info.subtitle_track) != Some(own.1)
        })
    });
    let job = block.read_with(&cx, |view, _| view.sync_job()).unwrap();
    assert_eq!(job.subtitles, (fixture("clip.srt"), 0, 0.0));
    assert_eq!(job.sound, sound);
}

/// Synced from the menu, a key or the palette, which go on without its
/// answer, it's done all the same.
#[gpui::test]
fn syncs_with_no_one_waiting_for_its_answer(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("clip-subs.mkv"), cx);
    show(&block, 1, &mut cx);
    let note = "Can't sync subtitles: too few lines to tell".to_owned();
    for _ in 0..2 {
        let run = TestAppContext::update(&cx, |cx| {
            api::run(Invocation::new("block.subtitles.sync"), cx)
        });
        assert_eq!(run, Ok(Value::Null));
        testing::wait_until(&mut cx, |cx| {
            block.read_with(cx, |view, _| view.noted().as_ref() == Some(&note))
        });
    }
}

#[gpui::test]
fn syncs_once_at_a_time_and_lets_go_as_what_it_syncs_changes(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("clip-languages.mkv"), cx);
    show(&block, 1, &mut cx);
    let again = |cx: &mut VisualTestContext| {
        assert_eq!(
            sync(cx, |_| ()),
            Err("Already syncing subtitles".to_owned())
        );
    };
    let other = sync(&mut cx, |cx| {
        again(cx);
        show(&block, 2, cx);
    });
    assert_eq!(other, Err("other subtitles show now".to_owned()));

    let elsewhere = sync(&mut cx, |cx| play(&block, "clip-subs.mkv", cx));
    assert_eq!(elsewhere, Err("it plays something else now".to_owned()));
    let (speed, delay, note) = timing(&block, &cx);
    assert_eq!((speed, delay), (Speed::AsTimed, 0.0));
    assert!(!note.is_some_and(|note| note.starts_with("Can't sync")));
}

#[gpui::test]
fn keeps_subtitles_speed_with_their_file_till_reset(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("clip-subs.mkv"), cx);
    show(&block, 1, &mut cx);
    let inspected = |cx: &mut VisualTestContext| {
        let inspected =
            TestAppContext::update(cx, |cx| api::run(Invocation::new("block.inspect"), cx));
        inspected.unwrap()["subtitle_speed"].clone()
    };
    assert_eq!(inspected(&mut cx), Value::Null);
    block.update(&mut cx, |view, cx| view.sync_to(off(), cx));
    let synced = |block: &Entity<Block>, cx: &VisualTestContext| {
        let (speed, delay, _) = timing(block, cx);
        (speed, delay)
    };
    assert_eq!(synced(&block, &cx), (pal(), -0.5));
    assert_eq!(inspected(&mut cx), json!({"from": "25", "to": "23.976"}));

    // Another file in its place shows them as this one did; this one again
    // as it did.
    play(&block, "clip-ip.mkv", &mut cx);
    assert_eq!(synced(&block, &cx), (pal(), -0.5));
    // With none of its own, it has none to reset.
    TestAppContext::update(&cx, |cx| {
        api::run(Invocation::new("block.subtitles.reset_delay"), cx)
    })
    .unwrap();
    assert_eq!(
        timing(&block, &cx),
        (pal(), -0.5, Some("No subtitles".to_owned()))
    );
    play(&block, "clip-subs.mkv", &mut cx);
    assert_eq!(synced(&block, &cx), (pal(), -0.5));

    // Its own speed is its own with no delay too.
    let timed = |offset| Fit {
        speed: Speed::AsTimed,
        offset,
    };
    block.update(&mut cx, |view, cx| {
        view.sync_to(
            Fit {
                offset: 0.0,
                ..off()
            },
            cx,
        )
    });
    play(&block, "clip-ip.mkv", &mut cx);
    block.update(&mut cx, |view, cx| view.sync_to(timed(0.3), cx));
    play(&block, "clip-subs.mkv", &mut cx);
    assert_eq!(synced(&block, &cx), (pal(), 0.0));

    for reset in [
        "block.subtitles.reset_delay",
        "window.subtitles.reset_delay",
    ] {
        block.update(&mut cx, |view, cx| view.sync_to(off(), cx));
        TestAppContext::update(&cx, |cx| api::run(Invocation::new(reset), cx)).unwrap();
        assert_eq!(synced(&block, &cx), (Speed::AsTimed, 0.0), "{reset}");
        assert_eq!(inspected(&mut cx), Value::Null);
    }
}

/// A new delay is named with its value; where there's nothing to delay, a
/// note says what the file lacks.
#[gpui::test]
fn names_the_delay_it_sets_or_what_the_file_lacks(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("clip-languages.mkv"), cx);
    let delayed = |by: f64, cx: &mut VisualTestContext| {
        block.update(cx, |view, cx| {
            view.set_audio_delay(Seconds(by), cx);
            let audio = view.noted().unwrap();
            view.set_subtitle_delay(Seconds(by), cx);
            [audio, view.noted().unwrap()]
        })
    };
    show(&block, 1, &mut cx);
    assert_eq!(
        delayed(0.25, &mut cx),
        ["Audio Delay +250 ms", "Subtitle Delay +250 ms"]
    );
    assert_eq!(
        delayed(0.0, &mut cx),
        ["Audio Delay 0 ms", "Subtitle Delay 0 ms"]
    );
    play(&block, "clip-ip.mkv", &mut cx);
    assert_eq!(delayed(0.25, &mut cx), ["No audio", "No subtitles"]);
}
