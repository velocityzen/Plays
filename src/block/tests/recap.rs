//! The subtitles that show for a while after the user went back: for how long,
//! which ones, and what ends them earlier.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use parking_lot::Mutex;
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Invocation};
use crate::block::block::effects::tests::playing;
use crate::block::playlist::Playlist;
use crate::cast::fake::{Call, FakeTarget, Screen};
use crate::cast::target::State;
use crate::cast::{Casting, Shows};
use crate::settings::Save;
use crate::testing::{self, STEP, fixture};
use media::Source;
use media::testing::made::made_from;

/// The subtitle tracks of the `film`, in turn: forced ones and whole ones in
/// English, and whole ones in German.
const FORCED: Option<usize> = Some(2);
const ENGLISH: Option<usize> = Some(3);
const GERMAN: Option<usize> = Some(4);

/// Subtitles with one line for all of the `film`.
const LINE: &str = "1\n00:00:00,000 --> 00:00:10,000\nA line\n";

/// A video of ten seconds with English sound, and only the subtitle tracks in
/// `kept`. None shows as it opens.
fn film(name: &str, kept: &[&str]) -> PathBuf {
    let picture = "testsrc2=size=160x120:rate=25:duration=10";
    let mut args = vec!["-f", "lavfi", "-i", picture, "-f", "lavfi", "-t", "10"];
    args.extend(["-i", "anullsrc=r=48000:cl=stereo", "-i", "line.srt"]);
    args.extend(["-map", "0:v", "-map", "1:a", "-c:v", "libx264", "-g", "5"]);
    args.extend(["-pix_fmt", "yuv420p", "-c:a", "aac"]);
    args.extend(["-metadata:s:a:0", "language=eng"]);
    for _ in kept {
        args.extend(["-map", "2:s"]);
    }
    let of: Vec<_> = (0..kept.len())
        .map(|at| {
            (
                format!("-metadata:s:s:{at}"),
                format!("-disposition:s:{at}"),
            )
        })
        .collect();
    for (kept, (language, forced)) in kept.iter().zip(&of) {
        let (its, flags) = match *kept {
            "forced" => ("language=eng", "forced"),
            "english" => ("language=eng", "0"),
            _ => ("language=ger", "0"),
        };
        args.extend([language, its, forced, flags]);
    }
    args.extend(["-c:s", "subrip"]);
    made_from("ffmpeg", name, &[("line.srt", LINE)], &args)
}

/// The sound of the `film` with whole subtitles, and no picture to show them on.
fn sound() -> PathBuf {
    let made = [
        "-f",
        "lavfi",
        "-t",
        "10",
        "-i",
        "anullsrc=r=48000:cl=stereo",
    ];
    let mut args = made.to_vec();
    args.extend(["-i", "line.srt", "-map", "0:a", "-map", "1:s"]);
    args.extend(["-c:a", "aac", "-c:s", "subrip", "-disposition:s:0", "0"]);
    made_from("ffmpeg", "recap-sound.mka", &[("line.srt", LINE)], &args)
}

/// A block that plays the `film` with all its tracks from the start, and shows
/// none of them. The user picked nothing.
fn opened(cx: &mut TestAppContext) -> (Entity<Block>, VisualTestContext) {
    let (block, mut cx) = playing(film("recap.mkv", &["forced", "english", "german"]), cx);
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().subtitles_settled())
    });
    assert_eq!(track(&block, &cx), FORCED, "as it opens");
    run("block.subtitles.off", Value::Null, &mut cx);
    forget_picked(&block, &mut cx);
    (block, cx)
}

/// The user picked nothing in the file, as far as the block knows.
fn forget_picked(block: &Entity<Block>, cx: &mut VisualTestContext) {
    block.update(cx, |block, _| block.picked = Default::default());
}

/// Plays `file` in place of what plays, and waits for its subtitles.
fn play_instead(block: &Entity<Block>, file: PathBuf, cx: &mut VisualTestContext) {
    crate::block::block::effects::tests::play(block, file, cx);
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |block, _| block.player().subtitles_settled())
    });
}

/// The block that is [`opened`], at `from` seconds.
fn watching(from: f64, cx: &mut TestAppContext) -> (Entity<Block>, VisualTestContext) {
    let (block, mut cx) = opened(cx);
    seek(&block, from, &mut cx);
    (block, cx)
}

fn seek(block: &Entity<Block>, to: f64, cx: &mut VisualTestContext) {
    block.update(cx, |block, cx| block.seek_to(Seconds(to), cx));
    testing::step_clock(cx, STEP);
}

fn run(command: &str, args: Value, cx: &mut VisualTestContext) {
    let command = Invocation::new(command).with_args(args);
    TestAppContext::update(cx, |cx| api::run(command, cx)).unwrap();
}

fn back(block: &Entity<Block>, by: f64, cx: &mut VisualTestContext) {
    block.update(cx, |block, cx| block.seek_by(Seconds(-by), cx));
}

fn position(block: &Entity<Block>, cx: &VisualTestContext) -> f64 {
    block.read_with(cx, |block, _| block.position())
}

/// The subtitles that show, and whether only their forced events do.
fn shown(block: &Entity<Block>, cx: &VisualTestContext) -> (Option<usize>, bool) {
    let info = block.read_with(cx, |block, _| block.player().info().unwrap());
    (info.subtitle_track, info.forced_subtitles)
}

fn track(block: &Entity<Block>, cx: &VisualTestContext) -> Option<usize> {
    shown(block, cx).0
}

/// Play until the subtitles change, and say where that was.
fn changed(block: &Entity<Block>, cx: &mut VisualTestContext) -> f64 {
    let before = shown(block, cx);
    let changed = testing::play_until(cx, |cx| shown(block, cx) != before);
    assert!(changed, "{before:?} for ever");
    position(block, cx)
}

/// Whether `at` is `until`, or up to two steps of the clock after it. The clock
/// follows the sound, so it is right to a few milliseconds.
#[track_caller]
fn assert_about(at: f64, until: f64) {
    assert!(at > until - 0.01 && at < until + 0.21, "{at}, not {until}");
}

#[gpui::test]
fn subtitles_show_for_twice_the_time_gone_back(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    let from = position(&block, &cx);
    back(&block, 2.0, &mut cx);
    assert_eq!(track(&block, &cx), ENGLISH, "at once");
    assert_about(changed(&block, &mut cx), from + 2.0);
    assert_eq!(track(&block, &cx), None);

    let from = position(&block, &cx);
    back(&block, 1.0, &mut cx);
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), ENGLISH);
    assert_about(changed(&block, &mut cx), from + 2.0);
    assert_eq!(track(&block, &cx), None);
}

/// The choice of the user is that they're off: it is kept, and the subtitles
/// hidden before are those that show for a while.
#[gpui::test]
fn what_the_user_picked_stays(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(4.0, cx);
    run(
        "block.subtitles.select_track",
        json!({"number": 3}),
        &mut cx,
    );
    assert_eq!(track(&block, &cx), GERMAN);
    back(&block, 1.0, &mut cx);
    assert!(!block.read_with(&cx, |block, _| block.recap.is_showing()));
    run("block.subtitles.off", Value::Null, &mut cx);
    let picked = block.read_with(&cx, |block, _| block.picked);
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), GERMAN);
    assert_eq!(block.read_with(&cx, |block, _| block.picked), picked);
    changed(&block, &mut cx);
    assert_eq!(track(&block, &cx), None);
    run("block.subtitles.on", Value::Null, &mut cx);
    assert_eq!(track(&block, &cx), GERMAN, "hidden before");
}

/// Whatever turned the subtitles off, those that showed last are the ones that
/// show for a while.
#[gpui::test]
fn the_subtitles_turned_off_last_show(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    for (command, args) in [
        ("block.subtitles.off", Value::Null),
        ("block.subtitles.toggle", Value::Null),
        ("block.subtitles.select_track", json!({"number": null})),
        // They come after the last track.
        ("block.subtitles.next_track", Value::Null),
    ] {
        forget_picked(&block, &mut cx);
        run(
            "block.subtitles.select_track",
            json!({"number": 3}),
            &mut cx,
        );
        assert_eq!(track(&block, &cx), GERMAN);
        run(command, args, &mut cx);
        assert_eq!(track(&block, &cx), None, "{command}");
        seek(&block, 5.0, &mut cx);
        back(&block, 1.0, &mut cx);
        assert_eq!(track(&block, &cx), GERMAN, "{command}");

        // Off once more while none show, they are still the ones.
        seek(&block, 5.0, &mut cx);
        assert_eq!(track(&block, &cx), None, "{command}");
        run(
            "block.subtitles.select_track",
            json!({"number": null}),
            &mut cx,
        );
        back(&block, 1.0, &mut cx);
        assert_eq!(track(&block, &cx), GERMAN, "{command}, twice");
        seek(&block, 5.0, &mut cx);
    }
}

/// Of two tracks in the same language, the one that the user turned off is
/// kept with the file.
#[gpui::test]
fn a_file_opened_again_shows_the_subtitles_turned_off_in_it(cx: &mut TestAppContext) {
    let file = film("recap-alike.mkv", &["english", "english"]);
    let (block, mut cx) = playing(film("recap-none.mkv", &[]), cx);
    play_instead(&block, file.clone(), &mut cx);
    for number in [json!(2), Value::Null] {
        run(
            "block.subtitles.select_track",
            json!({"number": number}),
            &mut cx,
        );
    }
    play_instead(&block, film("recap-none.mkv", &[]), &mut cx);
    play_instead(&block, file, &mut cx);
    seek(&block, 5.0, &mut cx);
    assert_eq!(track(&block, &cx), None, "off, as it was left");
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), Some(3));
}

/// The file has changed since, and the track turned off in it is gone.
#[gpui::test]
fn others_show_if_the_subtitles_turned_off_are_gone(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    block.update(&mut cx, |block, _| block.picked.hide_subtitles(9));
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), ENGLISH);
}

/// The next files show the language that the user turned off, before those that
/// Settings prefer. One without it shows another.
#[gpui::test]
fn the_files_after_it_show_the_language_turned_off(cx: &mut TestAppContext) {
    let (block, mut cx) = opened(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.languages.subtitles = vec!["eng".to_owned()];
        });
    });
    for number in [json!(3), Value::Null] {
        run(
            "block.subtitles.select_track",
            json!({"number": number}),
            &mut cx,
        );
    }
    for (name, kept, there) in [
        ("recap-2.mkv", &["english", "german"][..], Some(3)),
        ("recap-3.mkv", &["english"][..], Some(2)),
        ("recap-4.mkv", &["english", "forced", "german"][..], Some(4)),
    ] {
        play_instead(&block, film(name, kept), &mut cx);
        seek(&block, 5.0, &mut cx);
        assert_eq!(track(&block, &cx), None, "{name}: off, as before");
        back(&block, 1.0, &mut cx);
        assert_eq!(track(&block, &cx), there, "{name}");
    }
}

#[gpui::test]
fn more_steps_in_a_row_look_for_another_part(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(9.0, cx);
    for (step, there) in [ENGLISH, ENGLISH, None, None].into_iter().enumerate() {
        back(&block, 1.0, &mut cx);
        assert_eq!(track(&block, &cx), there, "step {step}");
    }
    // Found: the next step back is for a line.
    testing::play_on(&mut cx, 20);
    assert_eq!(track(&block, &cx), None);
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), ENGLISH);
}

/// A line heard again and again shows each time, as long as it takes.
#[gpui::test]
fn a_line_can_be_heard_more_than_twice(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(3.0, cx);
    let mut from = position(&block, &cx);
    for time in 0..4 {
        back(&block, 2.0, &mut cx);
        assert_eq!(track(&block, &cx), ENGLISH, "time {time}");
        testing::play_on(&mut cx, 25);
        assert_eq!(track(&block, &cx), ENGLISH, "time {time}");
        from = position(&block, &cx).max(from);
    }
    // It went back from where it was last, two steps of the clock before now.
    let until = changed(&block, &mut cx);
    assert!(until > from && until < from + 2.0, "{until}");
}

/// Going back a little more while they show does not end them earlier.
#[gpui::test]
fn they_show_until_after_the_first_line_missed(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    let from = position(&block, &cx);
    back(&block, 3.0, &mut cx);
    testing::play_on(&mut cx, 20);
    let back_from = position(&block, &cx);
    assert!(back_from < from, "{back_from}");
    back(&block, 1.0, &mut cx);
    assert_about(changed(&block, &mut cx), from + (from - (back_from - 1.0)));
}

/// The user went elsewhere, or plays a part again and again.
#[gpui::test]
fn going_elsewhere_ends_them(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    for by in ["seek", "forward", "step", "loop"] {
        seek(&block, 5.0, &mut cx);
        back(&block, 2.0, &mut cx);
        testing::play_on(&mut cx, 3);
        assert_eq!(track(&block, &cx), ENGLISH, "{by}");
        match by {
            "seek" => seek(&block, 4.0, &mut cx),
            "forward" => run("block.playback.seek_forward", Value::Null, &mut cx),
            "step" => run("block.playback.previous_frame", Value::Null, &mut cx),
            _ => {
                run("block.playback.play", Value::Null, &mut cx);
                let at = position(&block, &cx);
                for (point, time) in [("set_a", at - 0.4), ("set_b", at + 0.4)] {
                    let point = format!("block.playback.ab_loop.{point}");
                    run(&point, json!({"time": time}), &mut cx);
                }
                run("block.playback.ab_loop.on", Value::Null, &mut cx);
                assert!(changed(&block, &mut cx) < at + 0.4);
            }
        }
        testing::step_clock(&mut cx, STEP);
        assert_eq!(track(&block, &cx), None, "{by}");
    }
}

/// Another choice of the user wins, and stays after the time is over.
#[gpui::test]
fn the_users_own_choice_stays_on(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    for (command, args, there) in [
        ("block.subtitles.on", Value::Null, ENGLISH),
        ("block.subtitles.toggle", Value::Null, None),
        ("block.subtitles.select_track", json!({"number": 3}), GERMAN),
    ] {
        run("block.subtitles.off", Value::Null, &mut cx);
        forget_picked(&block, &mut cx);
        seek(&block, 5.0, &mut cx);
        back(&block, 1.0, &mut cx);
        assert_eq!(track(&block, &cx), ENGLISH);
        run(command, args, &mut cx);
        testing::play_on(&mut cx, 30);
        assert_eq!(track(&block, &cx), there, "{command}");
        let picked = block.read_with(&cx, |block, _| block.picked.subtitles);
        // Hidden, they are those that showed for a while.
        let kept = picking::Subtitles {
            track: there.or(ENGLISH).unwrap(),
            visibility: match there {
                Some(_) => picking::Visibility::Whole,
                None => picking::Visibility::Hidden,
            },
        };
        assert_eq!(picked, Some(kept), "{command}");
    }
}

/// Forced subtitles have only the lines that everyone needs. The others show
/// in their place for a while.
#[gpui::test]
fn forced_subtitles_come_back_after_the_whole_ones(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    run(
        "block.subtitles.select_track",
        json!({"number": 1}),
        &mut cx,
    );
    assert_eq!(track(&block, &cx), FORCED);
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), ENGLISH);
    changed(&block, &mut cx);
    assert_eq!(track(&block, &cx), FORCED);
}

/// Of bitmap subtitles, the forced events alone can show. All of them show for
/// a while.
#[gpui::test]
fn forced_events_come_back_after_all_events(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(fixture("clip-dvdsub.mkv"), cx);
    seek(&block, 1.0, &mut cx);
    run("block.subtitles.forced.on", Value::Null, &mut cx);
    assert_eq!(shown(&block, &cx), (Some(2), true));
    back(&block, 0.4, &mut cx);
    assert_eq!(shown(&block, &cx), (Some(2), false));
    changed(&block, &mut cx);
    assert_eq!(shown(&block, &cx), (Some(2), true));

    // All of them stay if the user turns them on in this time.
    seek(&block, 1.0, &mut cx);
    back(&block, 0.4, &mut cx);
    run("block.subtitles.forced.off", Value::Null, &mut cx);
    testing::play_on(&mut cx, 9);
    assert_eq!(shown(&block, &cx), (Some(2), false));
}

#[gpui::test]
fn nothing_shows_without_whole_subtitles_or_if_settings_say_so(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.recap_subtitles = false));
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), None, "settings");
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.recap_subtitles = true));

    // Nothing is missed at the very start.
    run("block.playback.pause", Value::Null, &mut cx);
    seek(&block, 0.0, &mut cx);
    block.update(&mut cx, |block, cx| {
        block.seek_by(Seconds(-1.0), cx);
        assert!(!block.recap.is_showing(), "the start");
    });

    for file in [
        sound(),
        film("recap-forced.mkv", &["forced"]),
        film("recap-none.mkv", &[]),
        fixture("tone.m4a"),
    ] {
        crate::block::block::effects::tests::play(&block, file.clone(), &mut cx);
        seek(&block, 1.0, &mut cx);
        let before = shown(&block, &cx);
        back(&block, 0.5, &mut cx);
        assert_eq!(shown(&block, &cx), before, "{}", file.display());
        assert!(!block.read_with(&cx, |block, _| block.recap.is_showing()));
    }
}

/// A TV can have to load the video again for other subtitles, which takes
/// longer than the line. So it gets none for a while, nor those that show for
/// a while as the cast starts.
#[gpui::test]
fn a_tv_gets_no_subtitles_for_a_while(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), ENGLISH);
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    assert_eq!(track(&block, &cx), None, "as the cast starts");
    testing::wait_until(&mut cx, |_| !fake.screen(&tv).lock().calls.is_empty());
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), None);
}

/// Casts `block` to another Plays, and waits until that has the file.
fn cast_to_player(block: &Entity<Block>, cx: &mut VisualTestContext) -> Arc<Mutex<Screen>> {
    let fake = FakeTarget::of_players();
    let study = fake.add("Study", Shows::Video);
    let screen = fake.screen(&study);
    screen.lock().profile.is_player = true;
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    block.update(cx, |block, cx| block.cast_to(Some(study), cx));
    testing::wait_until(cx, |_| !screen.lock().calls.is_empty());
    screen
}

/// `screen` plays at `time`, and the block hears it.
fn there_at(block: &Entity<Block>, screen: &Mutex<Screen>, time: f64, cx: &mut VisualTestContext) {
    {
        let mut screen = screen.lock();
        screen.status.state = State::Playing;
        screen.status.position = Seconds(time);
        screen.status.duration = Some(Seconds(10.0));
    }
    for _ in 0..2 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        block.update(cx, |block, cx| block.background_tick(cx));
        cx.run_until_parked();
    }
}

/// Another Plays plays the file itself, so other subtitles show there at once.
/// Where it is, is all that says that it started the file again.
#[gpui::test]
fn another_plays_shows_them_for_a_while_too(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    let screen = cast_to_player(&block, &mut cx);
    let there = || {
        let screen = screen.lock();
        let told = screen.calls.iter().rev().find_map(|call| match call {
            Call::Played(played) => Some(played.subtitles.is_some()),
            _ => None,
        });
        told.unwrap_or(false)
    };
    for (over, why) in [(8.5, "played on"), (0.5, "started again")] {
        there_at(&block, &screen, 6.0, &mut cx);
        assert!(!there());
        back(&block, 2.0, &mut cx);
        there_at(&block, &screen, 5.0, &mut cx);
        assert_eq!((track(&block, &cx), there()), (ENGLISH, true), "{why}");
        there_at(&block, &screen, over, &mut cx);
        assert_eq!((track(&block, &cx), there()), (None, false), "{why}");
    }
}

/// With the sound on a speaker, the picture is here, and so are they.
#[gpui::test]
fn they_show_while_a_speaker_plays_the_sound(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(5.0, cx);
    let fake = FakeTarget::default();
    let kitchen = fake.add("Kitchen", Shows::Sound);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    block.update(&mut cx, |block, cx| {
        block.cast_to(Some(kitchen.clone()), cx)
    });
    testing::wait_until(&mut cx, |_| !fake.screen(&kitchen).lock().calls.is_empty());
    assert!(block.read_with(&cx, |block, _| block.casts_sound_only()));
    back(&block, 1.0, &mut cx);
    assert_eq!(track(&block, &cx), ENGLISH);
}

/// Before the block looks again where it is, the user can go elsewhere, and
/// back from there.
#[gpui::test]
fn a_step_back_after_a_seek_is_from_there(cx: &mut TestAppContext) {
    let (block, mut cx) = watching(8.0, cx);
    back(&block, 1.0, &mut cx);
    block.update(&mut cx, |block, cx| {
        block.seek_to(Seconds(4.0), cx);
        block.seek_by(Seconds(-1.0), cx);
    });
    assert_eq!(track(&block, &cx), ENGLISH);
    assert_about(changed(&block, &mut cx), 5.0);
}

/// Another file shows its own subtitles, whatever showed for a while before,
/// also if it opens where the user left it.
#[gpui::test]
fn another_file_shows_what_it_opens_with(cx: &mut TestAppContext) {
    let (block, mut cx) = opened(cx);
    testing::play_on(&mut cx, 20);
    back(&block, 1.0, &mut cx);
    assert!(track(&block, &cx).is_some());
    let file = film("recap-forced.mkv", &["forced"]);
    block.update(&mut cx, |block, cx| {
        block.play_instead(file, cx);
        block.seek_to(Seconds(0.5), cx);
    });
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().subtitles_settled())
    });
    testing::play_on(&mut cx, 40);
    assert!(position(&block, &cx) > 3.0);
    assert_eq!(track(&block, &cx), FORCED);
}

/// While another Plays plays the end of a file, the next one of the playlist is
/// open here already. If the user goes on to it, it shows its own subtitles.
#[gpui::test]
fn a_file_open_before_shows_what_it_opens_with(cx: &mut TestAppContext) {
    let (block, mut cx) = opened(cx);
    let first = block.read_with(&cx, |block, _| block.player().source().clone());
    let next = Source::File(film("recap-forced.mkv", &["forced"]));
    let playlist = Playlist::new(vec![first, next.clone()]).unwrap();
    block.update(&mut cx, |block, _| block.set_playlist_as(Some(playlist)));
    let screen = cast_to_player(&block, &mut cx);
    screen.lock().takes_next = true;
    there_at(&block, &screen, 9.0, &mut cx);
    back(&block, 2.0, &mut cx);
    testing::wait_until(&mut cx, |cx| {
        block.update(cx, |block, cx| {
            block.background_tick(cx);
            let next = block.opened_ahead();
            next.is_some_and(|(_, next, _)| next.is_known() && next.subtitles_settled())
        })
    });
    assert_eq!(track(&block, &cx), ENGLISH);
    run("block.playback.next_file", Value::Null, &mut cx);
    block.read_with(&cx, |block, _| {
        assert_eq!(*block.player().source(), next);
        assert!(block.player().is_known(), "it was open");
    });
    there_at(&block, &screen, 3.0, &mut cx);
    assert_eq!(track(&block, &cx), FORCED);
}
