use futures::FutureExt;

use super::*;
use crate::audio::AudioChunk;
use crate::tests::read_while_held;

const RATE: u32 = 48_000;

/// A frame for the seek `serial`, its picture a single pixel.
fn frame(serial: u64, pts: f64) -> VideoFrame {
    let pixel = image::RgbaImage::new(1, 1);
    let image = RenderImage::new(vec![image::Frame::new(pixel)]);
    VideoFrame {
        pts,
        timestamp: None,
        serial,
        picture: Picture::Image(Arc::new(image)),
        second_field: false,
        lead: false,
    }
}

/// The times of the frames handed out now.
fn handed_out(shared: &Shared) -> Option<Vec<f64>> {
    let frames = shared.frames()?;
    Some(frames.iter().map(|frame| frame.pts).collect())
}

/// A seek lets go of the frames queued once their queue's let go of:
/// they come out of it whole, drawing free to take the queue meanwhile,
/// and are all freed by the time the seek's started, none kept.
#[test]
fn a_seek_frees_the_frames_queued_once_their_queue_is_let_go_of() {
    let shared = Shared::new(None, 1.0);
    let first = shared.serial();
    shared.reset_queues(first);
    let frames: Vec<VideoFrame> = (0..3).map(|n| frame(first, f64::from(n))).collect();
    let pictures: Vec<_> = frames
        .iter()
        .map(|frame| match &frame.picture {
            Picture::Image(image) => Arc::downgrade(image),
            Picture::Frame(_) => unreachable!(),
        })
        .collect();
    for frame in frames {
        shared.push_frame(frame);
    }

    let second = shared.new_serial();
    let passed = shared.restart_frames(second);
    assert!(shared.video.try_lock().is_some(), "the queue let go of");
    let times: Vec<f64> = passed.iter().map(|frame| frame.pts).collect();
    assert_eq!(times, [0.0, 1.0, 2.0]);
    assert!(pictures.iter().all(|picture| picture.upgrade().is_some()));
    assert_eq!(shared.queued_frames(), 0);
    drop(passed);
    assert!(pictures.iter().all(|picture| picture.upgrade().is_none()));

    let pictures: Vec<_> = (0..2)
        .map(|n| {
            let frame = frame(second, f64::from(n));
            let Picture::Image(image) = &frame.picture else {
                unreachable!();
            };
            let picture = Arc::downgrade(image);
            shared.push_frame(frame);
            picture
        })
        .collect();
    let third = shared.new_serial();
    shared.reset_queues(third);
    assert!(
        pictures.iter().all(|picture| picture.upgrade().is_none()),
        "none kept"
    );
    assert_eq!(shared.queued_frames(), 0);
    shared.push_frame(frame(third, 5.0));
    assert_eq!(handed_out(&shared), Some(vec![5.0]));
}

#[test]
fn a_frame_queued_before_a_seek_is_never_handed_out_after_it() {
    let shared = Shared::new(None, 1.0);
    assert_eq!(handed_out(&shared), None, "nothing decoded yet");
    let first = shared.serial();
    shared.reset_queues(first);
    shared.push_frame(frame(first, 0.0));
    assert_eq!(handed_out(&shared), Some(vec![0.0]));

    let second = shared.new_serial();
    assert_eq!(
        handed_out(&shared),
        None,
        "the decode thread hasn't got to the seek yet"
    );
    assert_eq!(shared.queued_frames(), 1, "the decode thread's own");

    shared.reset_queues(second);
    // One decoded for the seek before arriving late.
    shared.push_frame(frame(first, 1.0));
    shared.push_frame(frame(second, 2.0));
    assert_eq!(handed_out(&shared), Some(vec![2.0]));
}

#[test]
fn sound_queued_before_a_seek_is_not_counted_after_it() {
    let shared = Shared::new(Some(RATE), 1.0);
    let audio = shared.audio().expect("a mixer's rate was given");
    shared.reset_queues(shared.serial());
    audio.push(AudioChunk {
        pts: 0.0,
        samples: vec![0.0; RATE as usize * 2],
        pos: 0,
        rate: RATE,
        boosted: false,
        pauses: Vec::new(),
    });
    assert_eq!(shared.queued_audio(), 1.0);
    let queued = || read_while_held(&audio.queue, || shared.queued_audio());
    assert_eq!(queued(), 1.0, "without the mixer's lock");

    shared.new_serial();
    assert_eq!(shared.queued_audio(), 0.0);
    assert_eq!(queued(), 0.0);
    shared.reset_queues(shared.serial());
    assert_eq!(queued(), 0.0, "started again for the seek");
}

#[test]
fn the_sound_has_the_same_serial() {
    let shared = Shared::new(Some(RATE), 1.0);
    let serial = shared.new_serial();
    let audio = shared.audio().expect("a mixer's rate was given");
    assert_eq!(audio.serial.load(Ordering::Acquire), serial);
}

#[test]
fn a_landing_for_an_earlier_seek_is_not_taken() {
    let shared = Shared::new(None, 1.0);
    let first = shared.serial();
    shared.set_landed(first, 3.0);
    let second = shared.new_serial();
    assert_eq!(shared.take_landed(), None);

    shared.set_landed(second, 5.0);
    assert_eq!(shared.take_landed(), Some(5.0));
    assert_eq!(shared.take_landed(), None, "it is taken once");
}

#[test]
fn the_end_of_an_earlier_seek_is_not_the_end() {
    let shared = Shared::new(None, 1.0);
    assert!(!shared.eof(), "nothing decoded yet");
    let first = shared.serial();
    shared.set_eof(first);
    assert!(shared.eof());

    let second = shared.new_serial();
    assert!(!shared.eof(), "the seek after it has just started");
    shared.set_eof(second);
    assert!(shared.eof());
}

#[test]
fn the_first_failure_is_the_one_kept() {
    let shared = Shared::new(None, 1.0);
    assert_eq!(shared.error(), None);
    shared.fail("the demuxer failed".into());
    shared.fail("the decoder failed after it".into());
    assert_eq!(shared.error().as_deref(), Some("the demuxer failed"));
}

/// Subtitles picked and then none, quickly, twice: the decode thread,
/// behind, says what played for each of the first picks only after the
/// last were made. What it says of an earlier pick doesn't hide a later
/// one, so the last, no subtitles, which it said played a moment before,
/// is still sent, and shows.
/// What the file holds, known or changed, nudges its app's windows to look
/// again, as no other change may wake them. The same said again doesn't.
#[test]
fn what_the_file_holds_known_or_changed_nudges_its_windows() {
    let nudge = Nudge::default();
    let shared = Shared::new(None, 1.0).nudging(nudge.clone());
    let nudged = nudge.listen();
    shared.set_info(MediaInfo::default());
    assert!(nudged.now_or_never().is_some(), "known");
    let nudged = nudge.listen();
    shared.update_info(|info| info.duration = Some(2.0));
    assert!(nudged.now_or_never().is_some(), "changed");
    let nudged = nudge.listen();
    shared.update_info(|info| info.duration = Some(2.0));
    assert!(nudged.now_or_never().is_none(), "the same again");
}

#[test]
fn what_the_decode_thread_says_of_an_earlier_pick_doesnt_hide_a_later_one() {
    let shared = Shared::new(None, 1.0);
    shared.set_info(MediaInfo::default());
    // The subtitles it opens with picked.
    shared.settle_subtitles();
    let kind = TrackKind::Subtitle;
    let shown = || shared.info().unwrap().selected(kind);
    let picked = shared.select_track(kind, Some(2)).expect("a change");
    let none = shared.select_track(kind, None).expect("a change");
    let again = shared.select_track(kind, Some(2)).expect("a change");

    shared.played(kind, Some(2), picked);
    assert_eq!(shown(), Some(2));
    shared.played(kind, None, none);
    assert_eq!(shown(), Some(2), "as last picked");
    let last = shared
        .select_track(kind, None)
        .expect("sent, though none played a moment before");
    shared.played(kind, Some(2), again);
    assert_eq!(shown(), None, "as last picked");
    shared.played(kind, None, last);
    assert_eq!(shown(), None);
    assert_eq!(shared.select_track(kind, None), None, "no change");
}

/// Subtitles turned off as the decode thread picks those it opens with,
/// which it says it shows only after: the choice is sent though none were
/// said to show, and they stay off. Once it's picked them, what shows
/// chosen again is no change, as the same sound or picture always is.
#[test]
fn subtitles_chosen_as_it_picks_those_it_opens_with_are_sent_and_stay() {
    let shared = Shared::new(None, 1.0);
    shared.set_info(MediaInfo::default());
    let kind = TrackKind::Subtitle;
    let shown = || shared.info().unwrap().selected(kind);
    let off = shared
        .select_track(kind, None)
        .expect("sent while it picks its own");
    assert_eq!(shared.select_track(TrackKind::Audio, None), None);
    // Its own pick, said after.
    shared.played_subtitles(Some(2), false, 0);
    assert_eq!(shown(), None);
    shared.played_subtitles(None, false, off);
    shared.settle_subtitles();
    assert_eq!(shown(), None);
    assert_eq!(shared.select_track(kind, None), None, "no change");
}

/// Once it has done the last pick of a kind, it says what plays, a track
/// that couldn't be played put back; the picks of other kinds don't wait
/// on it, nor it on them.
#[test]
fn the_decode_thread_says_what_plays_once_it_has_done_the_last_pick() {
    let shared = Shared::new(None, 1.0);
    shared.set_info(MediaInfo::default());
    let audio = shared.select_track(TrackKind::Audio, Some(3)).unwrap();
    shared.select_track(TrackKind::Subtitle, Some(4)).unwrap();
    shared.played(TrackKind::Audio, Some(1), audio);
    let info = shared.info().unwrap();
    assert_eq!(info.selected(TrackKind::Audio), Some(1), "3 can't play");
    assert_eq!(info.selected(TrackKind::Subtitle), Some(4));
}

/// What a file holds is new info only where it changes. Said again as it
/// is, as a decoder opened again says its video, or the decode thread
/// what plays, it stays the info it was, which whoever holds it finds no
/// change in. Changed, it's new info, the old left as it was for whoever
/// reads it.
#[test]
fn what_a_file_holds_is_new_info_only_where_it_changes() {
    let shared = Shared::new(None, 1.0);
    shared.set_info(MediaInfo {
        has_video: true,
        video_track: Some(0),
        ..MediaInfo::default()
    });
    let held = shared.info().unwrap();
    let still = |shared: &Shared| Arc::ptr_eq(&held, &shared.info().unwrap());

    shared.update_info(|info| {
        info.video_track = Some(0);
        info.hardware = None;
        info.alpha = false;
    });
    assert!(still(&shared), "its video said again");
    assert!(shared.add_tracks(&mut []));
    assert!(still(&shared), "no files found beside it");
    shared.played(TrackKind::Video, Some(0), 0);
    shared.played_subtitles(None, false, 0);
    assert!(still(&shared), "what plays said again");

    shared.update_info(|info| info.alpha = true);
    let changed = shared.info().unwrap();
    assert!(!Arc::ptr_eq(&held, &changed) && changed.alpha);
    assert!(!held.alpha, "the old as it was");
    shared.played(TrackKind::Video, None, 0);
    assert_eq!(shared.info().unwrap().video_track, None);
    assert!(
        !Arc::ptr_eq(&changed, &shared.info().unwrap()),
        "what plays changed"
    );
}

/// Forced events alone are picked for the subtitles showing, in turn with
/// picks of them: what the decode thread says of an earlier pick doesn't
/// hide a later one, and another track picked shows whole.
#[test]
fn forced_events_alone_are_picked_in_turn_with_the_subtitles() {
    let shared = Shared::new(None, 1.0);
    let kind = TrackKind::Subtitle;
    assert_eq!(shared.select_forced(true), None, "not known yet");
    shared.set_info(MediaInfo::default());
    let shown = || {
        let info = shared.info().unwrap();
        (info.selected(kind), info.forced_subtitles)
    };
    assert_eq!(shared.select_forced(true), None, "none show");
    let picked = shared.select_track(kind, Some(2)).unwrap();
    let alone = shared.select_forced(true).expect("a change");
    assert!(alone > picked);
    assert_eq!(shown(), (Some(2), true), "shown right away");
    assert_eq!(shared.select_forced(true), None, "no change");
    shared.played_subtitles(Some(2), false, picked);
    assert_eq!(shown(), (Some(2), true), "as last picked");
    shared.played_subtitles(Some(2), true, alone);
    assert_eq!(shown(), (Some(2), true));
    // Another track shows whole; the same one stays as it is.
    shared.select_track(kind, Some(2));
    assert_eq!(shown(), (Some(2), true));
    let other = shared.select_track(kind, Some(3)).unwrap();
    assert_eq!(shown(), (Some(3), false));
    // A track that can't be played: the one before put back, forced.
    shared.played_subtitles(Some(2), true, other);
    assert_eq!(shown(), (Some(2), true));
    let whole = shared.select_forced(false).unwrap();
    shared.played_subtitles(None, true, whole);
    assert_eq!(shown(), (None, false), "none to show alone");
}

/// A scrub waiting for the one under way takes the frames it queued: they
/// are handed out for the scrub, each of it, on its way, and its own queue
/// after them; one still of the scrub before doesn't.
#[test]
fn frames_carried_over_to_a_later_seek_are_handed_out_for_it() {
    let shared = Shared::new(None, 1.0);
    let first = shared.serial();
    shared.reset_queues(first);
    shared.push_frame(frame(first, 1.0));
    let second = shared.new_serial();
    assert_eq!(handed_out(&shared), None, "the scrub before's");

    shared.renumber_frames(second);
    assert_eq!(handed_out(&shared), Some(vec![1.0]));
    let frames = shared.frames().unwrap();
    assert!(frames.iter().all(|f| f.serial == second && f.lead));
    drop(frames);
    shared.push_frame(frame(first, 1.5));
    shared.push_frame(frame(second, 2.0));
    assert_eq!(handed_out(&shared), Some(vec![1.0, 2.0]));
}

/// A scrub after another carries the latest frame queued over, handed out
/// for it on its way, whatever that was: the frame of the one before, its
/// keyframe, or one carried over to it already; the rest let go of.
/// Nothing queued carries nothing over.
#[test]
fn a_scrub_carries_the_frame_of_the_one_before_over() {
    let shared = Shared::new(None, 1.0);
    let carried = |shared: &Shared, serial: u64| {
        let frames = shared.frames().unwrap();
        let on_its_way = frames.iter().all(|f| f.serial == serial && f.lead);
        let times = frames.iter().map(|f| f.pts).collect::<Vec<_>>();
        on_its_way.then_some(times)
    };
    let first = shared.serial();
    shared.reset_queues(first);
    shared.push_frame(VideoFrame {
        second_field: false,
        lead: true,
        ..frame(first, 0.0)
    });
    shared.push_frame(frame(first, 1.0));
    shared.push_frame(frame(first, 2.0));
    let second = shared.new_serial();
    shared.carry_frames_over(second);
    assert_eq!(carried(&shared, second), Some(vec![2.0]));
    let third = shared.new_serial();
    shared.carry_frames_over(third);
    assert_eq!(carried(&shared, third), Some(vec![2.0]), "carried again");

    shared.frames().unwrap().clear();
    let fourth = shared.new_serial();
    shared.carry_frames_over(fourth);
    assert_eq!(handed_out(&shared), Some(vec![]), "nothing to carry");
    shared.push_frame(VideoFrame {
        second_field: false,
        lead: true,
        ..frame(fourth, 0.0)
    });
    let fifth = shared.new_serial();
    shared.carry_frames_over(fifth);
    assert_eq!(carried(&shared, fifth), Some(vec![0.0]), "a keyframe alone");
}

/// What waking it takes where that's quick.
const QUICK: Option<Duration> = Some(Duration::from_millis(1));

/// How long the frames queued last, played while it wakes.
const LASTING: Duration = Duration::from_millis(500);

/// The decode thread's rounds, one every 10 ms, the time stepped on for
/// each round rather than waited for.
struct Rounds {
    at: Instant,
    still: Option<Instant>,
}

impl Rounds {
    fn new() -> Self {
        Self {
            at: Instant::now(),
            still: None,
        }
    }

    /// The next round, `busy` or not, waking it taking `waking` and the
    /// frames queued `lasting`: whether it rests then.
    fn rests(
        &mut self,
        shared: &Shared,
        busy: bool,
        waking: Option<Duration>,
        lasting: Duration,
    ) -> bool {
        self.at += Duration::from_millis(10);
        shared.rests_now(self.at, &mut self.still, busy, waking, lasting)
    }

    /// Round after round, `busy` or not, waking it quick, till it rests or
    /// the rounds run out: the round it rested at.
    fn rests_at(&mut self, shared: &Shared, busy: &[bool]) -> Option<usize> {
        (busy.iter()).position(|&busy| self.rests(shared, busy, QUICK, LASTING))
    }
}

#[test]
fn it_rests_once_it_has_had_nothing_to_do_for_long_enough_and_till_it_wakes() {
    let shared = Shared::new(None, 1.0);
    shared.rest_after(Duration::from_millis(50), Duration::from_secs(60));
    let mut rounds = Rounds::new();
    // Busy at the start, then still: rests once still for 50 ms, five
    // rounds after the first still one.
    let busy = [&[true; 3][..], &[false; 20]].concat();
    assert_eq!(rounds.rests_at(&shared, &busy), Some(3 + 5));
    assert!(shared.is_resting());
    assert!(!rounds.rests(&shared, false, QUICK, LASTING), "rests once");

    // Stirred while it rests: woken by a seek instead.
    assert!(shared.stir());
    shared.woke();
    assert!(!shared.is_resting());
    assert!(!shared.stir(), "awake");
}

#[test]
fn stirred_or_busy_it_starts_counting_again_and_kept_awake_it_never_rests() {
    let shared = Shared::new(None, 1.0);
    shared.rest_after(Duration::from_millis(50), Duration::from_secs(60));
    let mut rounds = Rounds::new();
    // A stir each round, as playing and pausing faster than it rests.
    let stirred = (0..20).any(|_| {
        assert!(!shared.stir());
        rounds.rests(&shared, false, QUICK, LASTING)
    });
    assert!(!stirred, "rested though stirred");
    // Busy every few rounds.
    let busy: Vec<bool> = (0..20).map(|round| round % 3 == 0).collect();
    assert_eq!(rounds.rests_at(&shared, &busy), None);

    shared.stay_awake(true);
    assert_eq!(rounds.rests_at(&shared, &[false; 20]), None, "kept awake");
    shared.stay_awake(false);
    assert_eq!(rounds.rests_at(&shared, &[false; 20]), Some(5));
}

#[test]
fn where_waking_takes_longer_than_half_the_frames_queued_last_or_isnt_known_it_never_rests() {
    let shared = Shared::new(None, 1.0);
    shared.rest_after(Duration::from_millis(50), Duration::from_secs(60));
    let mut rounds = Rounds::new();
    let rests_at = |rounds: &mut Rounds, waking: Option<u64>, lasting: u64| {
        let waking = waking.map(Duration::from_millis);
        let lasting = Duration::from_millis(lasting);
        (0..20).position(|_| rounds.rests(&shared, false, waking, lasting))
    };
    assert_eq!(rests_at(&mut rounds, Some(41), 80), None, "slow");
    assert_eq!(rests_at(&mut rounds, Some(1), 0), None, "nothing queued");
    assert_eq!(rests_at(&mut rounds, None, 500), None, "not known");
    // Quick enough, it counts from then.
    assert_eq!(rests_at(&mut rounds, Some(40), 80), Some(5));

    // However long the frames last, not past what it may take.
    shared.woke();
    shared.wake_within(Duration::from_millis(10));
    assert_eq!(rests_at(&mut rounds, Some(11), 1000), None);
}

#[test]
fn resting_long_enough_the_frames_kept_go() {
    let shared = Shared::new(None, 1.0);
    shared.rest_after(Duration::ZERO, Duration::from_millis(50));
    let rested = Instant::now();
    let after = |ms| rested + Duration::from_millis(ms);
    assert!(!shared.rested_long(rested, after(0)));
    assert!(!shared.rested_long(rested, after(49)));
    assert!(shared.rested_long(rested, after(50)));
}

#[test]
fn the_last_frame_queued_says_when_the_frames_queued_last_till() {
    let shared = Shared::new(None, 1.0);
    assert_eq!(shared.queued_until(), None);
    shared.queue([frame(1, 0.0), frame(1, 0.04)]);
    assert_eq!(shared.queued_until(), Some(0.04));
}

#[test]
fn a_refresh_lasts_as_long_as_the_middle_of_those_its_frames_were_drawn_for_lately() {
    let shared = Shared::new(None, 1.0);
    assert_eq!(shared.refresh_length(), None);
    let start = Instant::now();
    let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
    shared.note_refresh(at(0.0));
    assert_eq!(shared.refresh_length(), None, "one alone");
    let near =
        |refresh: Option<f64>, ms: f64| refresh.is_some_and(|r| (r * 1000.0 - ms).abs() < 0.01);
    // 120 Hz, a refresh missed among them, then a gap in drawing.
    let mut time = 0.0;
    for _ in 0..10 {
        time += 8.333;
        shared.note_refresh(at(time));
    }
    time += 16.667;
    shared.note_refresh(at(time));
    time += 500.0;
    shared.note_refresh(at(time));
    assert!(
        near(shared.refresh_length(), 8.333),
        "{:?}",
        shared.refresh_length()
    );
    // One noted out of turn is passed over.
    shared.note_refresh(at(time - 4.0));
    time += 8.333;
    shared.note_refresh(at(time));
    assert!(
        near(shared.refresh_length(), 8.333),
        "{:?}",
        shared.refresh_length()
    );
    // On a 60 Hz screen from then on: once most of those it knows are
    // that screen's.
    for _ in 0..8 {
        time += 16.667;
        shared.note_refresh(at(time));
    }
    assert!(
        near(shared.refresh_length(), 16.667),
        "{:?}",
        shared.refresh_length()
    );
}

#[test]
fn a_gap_in_drawing_or_two_screens_refreshing_at_once_isnt_how_long_a_refresh_lasts() {
    let shared = Shared::new(None, 1.0);
    let start = Instant::now();
    let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
    shared.note_refresh(at(0.0));
    shared.note_refresh(at(500.0));
    assert_eq!(shared.refresh_length(), None, "a gap");
    shared.note_refresh(at(501.0));
    assert_eq!(shared.refresh_length(), None, "two at once");
    shared.note_refresh(at(509.333));
    let refresh = shared.refresh_length().unwrap();
    assert!((refresh - 0.008_333).abs() < 1e-6, "{refresh}");
}

#[test]
fn a_refresh_noted_out_of_turn_is_passed_over_and_those_after_it_count_from_the_last() {
    let shared = Shared::new(None, 1.0);
    let start = Instant::now();
    let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
    shared.note_refresh(at(0.0));
    shared.note_refresh(at(8.333));
    shared.note_refresh(at(4.0));
    shared.note_refresh(at(16.667));
    let refresh = shared.refresh_length().unwrap();
    assert!((refresh - 0.008_333).abs() < 1e-5, "{refresh}");
}

#[test]
fn a_thread_taking_the_time_a_test_slowed_it_by_is_seen_taking_it_till_its_time_moves_on() {
    let time = Time::stepped(std::time::Instant::now());
    let shared = Arc::new(Shared::on(None, 1.0, time.clone()));
    // Nothing to take, it's not seen taking it.
    shared.take(Duration::ZERO);
    assert!(!shared.taking());
    let taking = std::thread::spawn({
        let shared = shared.clone();
        move || shared.take(Duration::from_millis(30))
    });
    crate::testing::until(|| shared.taking());
    time.step(Duration::from_millis(30));
    taking.join().unwrap();
    assert!(!shared.taking());
}

#[test]
fn its_threads_taking_the_time_a_test_slowed_them_by_are_counted_till_they_wake() {
    let time = Time::stepped(std::time::Instant::now());
    let shared = Arc::new(Shared::on(None, 1.0, time.clone()));
    assert_eq!(shared.takers(), 0);
    let taking: Vec<_> = [10, 20]
        .map(|ms| {
            let shared = shared.clone();
            std::thread::spawn(move || shared.take(Duration::from_millis(ms)))
        })
        .into();
    crate::testing::until(|| shared.takers() == 2);
    assert!(shared.taking());
    // The first's time has come: it counts till it wakes.
    time.step(Duration::from_millis(10));
    crate::testing::until(|| shared.takers() == 1);
    assert!(shared.taking());
    time.step(Duration::from_millis(10));
    for thread in taking {
        thread.join().unwrap();
    }
    assert_eq!(shared.takers(), 0);
}

#[test]
fn a_cover_found_or_none_found_wakes_a_test_waiting_for_it() {
    let pixel = image::RgbaImage::new(1, 1);
    let cover = Arc::new(RenderImage::new(vec![image::Frame::new(pixel)]));
    for found in [true, false] {
        let shared = Shared::new(None, 1.0);
        let seen = crate::testing::changes();
        shared.found_cover(found.then(|| Found {
            image: cover.clone(),
            coded: Arc::from(&b"coded"[..]),
        }));
        assert!(crate::testing::changes() > seen, "no change");
        assert!(shared.cover_known());
        assert_eq!(shared.cover().is_some(), found);
        assert_eq!(shared.speaker_cover().is_some(), found);
    }
}

/// A picture `width` by `height`, all of one color, as gpui has it.
fn picture(width: u32, height: u32) -> Arc<RenderImage> {
    let pixels = image::RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 200, 255]));
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

/// The size of the JPEG `bytes`, and its first pixel, as red, green and
/// blue.
fn jpeg(bytes: &[u8]) -> ((u32, u32), [u8; 3]) {
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .expect("a JPEG")
        .to_rgb8();
    (decoded.dimensions(), decoded.get_pixel(0, 0).0)
}

#[test]
fn a_small_jpeg_or_png_cover_goes_to_a_speaker_as_the_file_holds_it() {
    for coded in [&b"\xff\xd8\xff\xe0small"[..], b"\x89PNG\r\n\x1a\nsmall"] {
        let shared = Shared::new(None, 1.0);
        shared.found_cover(Some(Found {
            image: picture(2, 2),
            coded: Arc::from(coded),
        }));
        assert_eq!(shared.speaker_cover().as_deref(), Some(coded));
    }
}

#[test]
fn a_large_cover_or_another_kind_goes_to_a_speaker_as_a_jpeg_600_pixels_a_side() {
    let mut large = vec![0; MAX_SPEAKER + 1];
    large[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
    for (coded, (width, height), made) in [
        (large, (1200, 300), (600, 150)),
        (b"BMbitmap".to_vec(), (300, 1200), (150, 600)),
        (b"II*\0tiff".to_vec(), (40, 30), (40, 30)),
    ] {
        let shared = Shared::new(None, 1.0);
        shared.found_cover(Some(Found {
            image: picture(width, height),
            coded: coded.into(),
        }));
        let cover = shared.speaker_cover().expect("made a JPEG");
        let (size, pixel) = jpeg(&cover);
        assert_eq!(size, made);
        // gpui's BGRA, as red, green and blue, near enough as a JPEG keeps
        // it.
        let near = |a: u8, b: u8| a.abs_diff(b) <= 8;
        assert!(
            near(pixel[0], 200) && near(pixel[1], 20) && near(pixel[2], 10),
            "{pixel:?}"
        );
    }
}

#[test]
fn a_cover_found_after_one_shows_changes_neither_it_nor_its_bytes() {
    let image = |width| {
        let pixels = image::RgbaImage::new(width, 1);
        Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
    };
    let shared = Shared::new(None, 1.0);
    let first = &b"\x89PNG\r\n\x1a\nfirst"[..];
    shared.found_cover(Some(Found {
        image: image(1),
        coded: Arc::from(first),
    }));
    shared.found_cover(Some(Found {
        image: image(2),
        coded: Arc::from(&b"\x89PNG\r\n\x1a\nsecond"[..]),
    }));
    assert_eq!(shared.cover().unwrap().size(0).width.0, 1);
    assert_eq!(shared.speaker_cover().as_deref(), Some(first));
}

/// A decode thread for `shared`, as far as its waits go: it waits till
/// rung, then looks at what it has to do, which takes as long as `look`
/// is held, counting `looks`, till `stop`.
fn waiting_and_looking<'a>(
    scope: &'a std::thread::Scope<'a, '_>,
    shared: &'a Shared,
    look: &'a Mutex<()>,
    looks: &'a AtomicUsize,
    stop: &'a AtomicBool,
) {
    scope.spawn(move || {
        loop {
            shared.wait(None);
            if stop.load(Ordering::SeqCst) {
                return;
            }
            looks.fetch_add(1, Ordering::SeqCst);
            crate::testing::changed();
            drop(look.lock());
        }
    });
}

#[test]
fn rung_to_look_again_while_waiting_its_decode_thread_looks_once_and_no_wait_is_waited_out() {
    let shared = Shared::new(None, 1.0);
    let (look, looks, stop) = (Mutex::new(()), AtomicUsize::new(0), AtomicBool::new(false));
    std::thread::scope(|scope| {
        waiting_and_looking(scope, &shared, &look, &looks, &stop);
        crate::testing::until(|| shared.waits() == 1);
        let looked = shared.ring_to_look_again();
        crate::testing::until(&looked);
        assert_eq!((looks.load(Ordering::SeqCst), shared.waits()), (1, 2));
        stop.store(true, Ordering::SeqCst);
        shared.ring();
    });
}

#[test]
fn rung_to_look_again_while_looking_its_decode_thread_looks_once_more_after() {
    let shared = Shared::new(None, 1.0);
    let (look, looks, stop) = (Mutex::new(()), AtomicUsize::new(0), AtomicBool::new(false));
    std::thread::scope(|scope| {
        let held = look.lock();
        waiting_and_looking(scope, &shared, &look, &looks, &stop);
        crate::testing::until(|| shared.waits() == 1);
        shared.ring();
        // Looking, from before what the test changed.
        crate::testing::until(|| looks.load(Ordering::SeqCst) == 1);
        let looked = shared.ring_to_look_again();
        assert!(!looked(), "looking still");
        drop(held);
        crate::testing::until(&looked);
        assert_eq!(looks.load(Ordering::SeqCst), 2, "once more");
        stop.store(true, Ordering::SeqCst);
        shared.ring();
    });
}

/// A test's time moving on ends a wait only as the system's clock would,
/// once it reads what the wait was to last: one till it's rung goes on. A
/// decoder that nothing rings as it's to decode on is then seen to sleep.
#[test]
fn its_time_moving_on_ends_only_a_wait_that_is_to_last_till_then() {
    let hour = Duration::from_secs(3600);
    let time = Time::stepped(Instant::now());
    let shared = Shared::on(None, 1.0, time.clone());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            shared.wait(None);
            shared.wait(Some(hour));
            shared.wait(None);
        });
        // Asleep in the first, it sleeps on each time its time moves on.
        for sleeps in 1..=3 {
            crate::testing::until(|| shared.sleeps() == sleeps);
            assert_eq!(shared.waits(), 1);
            time.step(hour);
        }
        crate::testing::until(|| shared.sleeps() == 4);
        shared.ring();
        // In the second, short of its hour; then that's over.
        for sleeps in 5..=6 {
            crate::testing::until(|| shared.sleeps() == sleeps);
            assert_eq!(shared.waits(), 2);
            time.step(hour / 2);
        }
        crate::testing::until(|| shared.waits() == 3);
        shared.ring();
    });
}

/// An output can take the sound queued while a test's time stands still, as
/// a speaker that plays it does: a wait to last a while is over by the
/// system's clock too, to queue more.
#[test]
fn a_wait_to_last_a_while_is_over_though_its_time_stands_still() {
    let shared = Shared::on(None, 1.0, Time::stepped(Instant::now()));
    shared.wait(Some(Duration::from_millis(1)));
    assert_eq!(shared.waits(), 1);
}

/// Woken as it sleeps, as by each test beside it that moves its time on, a
/// wait sleeps on only till it was to end: were it as long again from each,
/// one woken often enough would never end.
#[test]
fn a_wait_woken_sleeps_on_only_till_it_was_to_end() {
    let time = Time::stepped(Instant::now());
    let shared = Shared::on(None, 1.0, time.clone());
    let mut till = Vec::new();
    std::thread::scope(|scope| {
        scope.spawn(|| shared.wait(Some(Duration::from_secs(3600))));
        for sleeps in 1..=4 {
            crate::testing::until(|| shared.sleeps() == sleeps);
            till.push(shared.sleeps_till());
            time.step(Duration::ZERO);
        }
        shared.ring();
    });
    assert!(till[0].is_some());
    assert_eq!(till, [till[0]; 4]);
}

/// How long a refresh lasts is worked out as each is noted, not each time
/// it's read, as each frame decoded reads it: and not for one passed over.
#[test]
fn how_long_a_refresh_lasts_is_worked_out_as_each_is_noted_not_as_its_read() {
    let shared = Shared::new(None, 1.0);
    let start = Instant::now();
    let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
    for refresh in 0..4 {
        shared.note_refresh(at(f64::from(refresh) * 8.333));
    }
    assert_eq!(shared.refreshes_worked_out(), 3);
    for _ in 0..10 {
        let refresh = shared.refresh_length().unwrap();
        assert!((refresh - 0.008_333).abs() < 1e-6, "{refresh}");
    }
    assert_eq!(shared.refreshes_worked_out(), 3, "worked out as it's read");
    // A gap in drawing, and one noted out of turn, are passed over.
    shared.note_refresh(at(600.0));
    shared.note_refresh(at(590.0));
    assert_eq!(
        shared.refreshes_worked_out(),
        3,
        "worked out for one passed over"
    );
    assert!((shared.refresh_length().unwrap() - 0.008_333).abs() < 1e-6);
}

/// A cover a pixel wide and `height` high.
fn cover(height: u32) -> Found {
    let image = RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(1, height))]);
    Found {
        image: Arc::new(image),
        coded: Arc::from(&b"\x89PNG\r\n\x1a\n"[..]),
    }
}

/// Whether `shared` knows its cover, and how high the one it shows is.
fn cover_of(shared: &Shared) -> (bool, Option<i32>) {
    let height = shared.cover().map(|cover| cover.size(0).height.0);
    assert_eq!(shared.speaker_cover().is_some(), height.is_some());
    (shared.cover_known(), height)
}

/// A cover sent shows where the file has none, whichever is known first,
/// and which that is isn't known before both are.
#[test]
fn a_cover_sent_shows_where_the_file_has_none() {
    // Here before the file is looked through.
    let shared = Shared::new(None, 1.0);
    shared.expect_sent_cover();
    shared.sent_cover_came(Some(cover(2)));
    assert_eq!(cover_of(&shared), (false, None));
    shared.found_cover(None);
    assert_eq!(cover_of(&shared), (true, Some(2)));

    // Here after it.
    let shared = Shared::new(None, 1.0);
    shared.expect_sent_cover();
    shared.found_cover(None);
    assert_eq!(cover_of(&shared), (false, None));
    shared.sent_cover_came(Some(cover(2)));
    assert_eq!(cover_of(&shared), (true, Some(2)));

    // Sent once the file is known to have none.
    let shared = Shared::new(None, 1.0);
    shared.found_cover(None);
    assert_eq!(cover_of(&shared), (true, None));
    shared.expect_sent_cover();
    assert_eq!(cover_of(&shared), (false, None));
    shared.sent_cover_came(Some(cover(2)));
    assert_eq!(cover_of(&shared), (true, Some(2)));
}

#[test]
fn the_files_own_cover_shows_whatever_is_sent() {
    let sent = |shared: &Shared| shared.sent_cover_came(Some(cover(2)));
    let own = |shared: &Shared| shared.found_cover(Some(cover(3)));
    let expect = |shared: &Shared| shared.expect_sent_cover();
    type Step<'a> = &'a dyn Fn(&Shared);
    let orders: [[Step<'_>; 3]; 3] = [
        [&expect, &sent, &own],
        [&expect, &own, &sent],
        [&own, &expect, &sent],
    ];
    for (i, order) in orders.iter().enumerate() {
        let shared = Shared::new(None, 1.0);
        for step in order {
            step(&shared);
        }
        assert_eq!(cover_of(&shared), (true, Some(3)), "order {i}");
    }
}

/// One that can't be had is as none sent.
#[test]
fn a_cover_sent_that_never_comes_leaves_none_known() {
    let shared = Shared::new(None, 1.0);
    shared.expect_sent_cover();
    shared.sent_cover_came(None);
    assert_eq!(cover_of(&shared), (false, None));
    shared.found_cover(None);
    assert_eq!(cover_of(&shared), (true, None));

    let shared = Shared::new(None, 1.0);
    shared.expect_sent_cover();
    shared.found_cover(None);
    shared.sent_cover_came(None);
    assert_eq!(cover_of(&shared), (true, None));
}
