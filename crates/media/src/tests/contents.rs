use std::sync::mpsc;

use futures::FutureExt;

use subtitles::captions::Kind;
use subtitles::{Cue, CueContent, ass};

use super::*;
use crate::cover::Found;
use crate::decoder::Shared;
use crate::nudge::Nudge;

/// What a decoder says, and what its player knows of its media, open.
fn open() -> (Shared, Contents) {
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0));
    shared.opened(MediaInfo::default(), None);
    contents.hear(0.0);
    (shared, contents)
}

/// Whatever is said of what the file holds nudges its app's windows, which a
/// paused or hidden player waits for to take it in: nothing is known of it
/// before it does.
#[test]
fn what_the_decoder_threads_find_out_nudges_the_windows_to_take_it_in() {
    let nudge = Nudge::default();
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0).nudging(nudge.clone()));
    let nudged = nudge.listen();
    shared.opened(MediaInfo::default(), None);
    assert!(nudged.now_or_never().is_some(), "known");
    assert!(contents.info().is_none(), "not taken in yet");
    assert_eq!(contents.info_now().duration, None);

    let nudged = nudge.listen();
    shared.update_info(|info| info.duration = Some(2.0));
    assert!(nudged.now_or_never().is_some(), "changed");
    assert_eq!(contents.info().unwrap().duration, None);
    assert_eq!(contents.info_now().duration, Some(2.0));

    let nudged = nudge.listen();
    shared.settle_subtitles();
    assert!(nudged.now_or_never().is_some(), "the subtitles are picked");
    assert!(!contents.subtitles_settled());
    contents.hear(0.0);
    assert!(contents.subtitles_settled());
}

/// What kind the pictures are is told as it changes alone, and nudges the
/// windows then: SDR till told otherwise.
#[test]
fn the_kind_of_the_pictures_is_told_as_it_changes() {
    let nudge = Nudge::default();
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0).nudging(nudge.clone()));
    for (offered, tells) in [
        (Offered::Sdr, false),
        (Offered::Hdr, true),
        (Offered::Hdr, false),
        (Offered::DolbyVision, true),
        (Offered::Hdr10Plus, true),
        (Offered::Sdr, true),
    ] {
        let (before, nudged) = (contents.offered(), nudge.listen());
        shared.offer(offered);
        assert_eq!(nudged.now_or_never().is_some(), tells, "{offered:?}");
        assert_eq!(contents.offered(), before, "not taken in yet");
        assert_eq!(contents.hear(0.0), tells, "{offered:?}");
        assert_eq!(contents.offered(), offered);
    }
}

/// Told by two threads at once, as the decode thread and the one that
/// converts apart can, each kind is told in its turn: none comes late, for
/// the player to go by from then on.
#[test]
fn told_by_two_threads_each_kind_of_the_pictures_is_told_in_its_turn() {
    let (reports, told) = mpsc::channel();
    let shared = Shared::new(None, 1.0).reporting(reports);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                for _ in 0..2_000 {
                    shared.offer(Offered::Hdr);
                    shared.offer(Offered::Sdr);
                }
            });
        }
    });
    let told: Vec<Offered> = (told.try_iter())
        .map(|report| match report {
            Report::Offered(offered) => offered,
            _ => panic!("something else told"),
        })
        .collect();
    assert_eq!(told.first(), Some(&Offered::Hdr));
    assert!(told.windows(2).all(|two| two[0] != two[1]), "one told late");
    assert_eq!(told.last(), Some(&shared.offered()));
}

/// The frames kept for a player that rests long are let go of without a
/// nudge, as its next tick has them kept again. It's told once.
#[test]
fn the_frames_kept_let_go_of_are_told_of_once_and_wake_no_window() {
    let nudge = Nudge::default();
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0).nudging(nudge.clone()));
    let nudged = nudge.listen();
    shared.kept_gone();
    assert!(nudged.now_or_never().is_none(), "a paused window woken");
    assert!(!contents.take_kept_gone(), "not taken in yet");
    contents.hear(0.0);
    assert!(contents.take_kept_gone());
    assert!(!contents.take_kept_gone(), "told once");
}

/// What tells its file apart comes once it's read, for its player to join the
/// others of it, once: a stream's too, which nothing tells apart.
#[test]
fn what_tells_its_file_apart_is_taken_once() {
    for file in [Some("a".to_owned()), None] {
        let nudge = Nudge::default();
        let (shared, mut contents) = Contents::of(Shared::new(None, 1.0).nudging(nudge.clone()));
        assert_eq!(contents.join_file(), None, "not read");
        assert_eq!(contents.file(), &File::Unread, "waited for still");
        let nudged = nudge.listen();
        shared.told_apart(file.clone());
        assert!(nudged.now_or_never().is_some(), "its window looks");
        assert_eq!(contents.file(), &File::Unread, "not taken in yet");
        contents.hear(0.0);
        assert_eq!(contents.join_file(), Some(file));
        assert_eq!(contents.file(), &File::Joined);
        assert_eq!(contents.join_file(), None, "once");
    }
}

/// Subtitles picked and then none, quickly, twice: the decode thread, behind,
/// says what played for each of the first picks only after the last were made.
/// What it says of an earlier pick doesn't hide a later one, so the last, no
/// subtitles, which it said played a moment before, is still sent, and shows.
#[test]
fn what_the_decode_thread_says_of_an_earlier_pick_doesnt_hide_a_later_one() {
    let (shared, mut contents) = open();
    // The subtitles it opens with picked.
    shared.settle_subtitles();
    contents.hear(0.0);
    let kind = TrackKind::Subtitle;
    let picked = contents.select_track(kind, Some(2)).expect("a change");
    let none = contents.select_track(kind, None).expect("a change");
    let again = contents.select_track(kind, Some(2)).expect("a change");
    let shown = |contents: &mut Contents| contents.info_now().selected(kind);

    shared.played(kind, Some(2), picked);
    assert_eq!(shown(&mut contents), Some(2));
    shared.played(kind, None, none);
    assert_eq!(shown(&mut contents), Some(2), "as last picked");
    let last = contents
        .select_track(kind, None)
        .expect("sent, though none played a moment before");
    shared.played(kind, Some(2), again);
    assert_eq!(shown(&mut contents), None, "as last picked");
    shared.played(kind, None, last);
    assert_eq!(shown(&mut contents), None);
    assert_eq!(contents.select_track(kind, None), None, "no change");
}

/// What plays, said before a pick and taken in only after it, is late as much
/// as if it had been said after: it's of an earlier pick.
#[test]
fn a_report_on_its_way_as_another_track_is_picked_doesnt_hide_that_one() {
    for kind in [TrackKind::Video, TrackKind::Audio, TrackKind::Subtitle] {
        let (shared, mut contents) = open();
        let first = contents.select_track(kind, Some(1)).unwrap();
        // Said, and not taken in yet.
        shared.played(kind, Some(1), first);
        let second = contents.select_track(kind, Some(2)).unwrap();
        assert_eq!(contents.info_now().selected(kind), Some(2), "{kind:?}");
        // It can't be played.
        shared.played(kind, Some(1), second);
        assert_eq!(contents.info_now().selected(kind), Some(1), "{kind:?}");
    }
}

/// Subtitles turned off as the decode thread picks those it opens with,
/// which it says it shows only after: the choice is sent though none were
/// said to show, and they stay off. Once it's picked them, what shows
/// chosen again is no change, as the same sound or picture always is.
#[test]
fn subtitles_chosen_as_it_picks_those_it_opens_with_are_sent_and_stay() {
    let (shared, mut contents) = open();
    let kind = TrackKind::Subtitle;
    let off = contents
        .select_track(kind, None)
        .expect("sent while it picks its own");
    assert_eq!(contents.select_track(TrackKind::Audio, None), None);
    // Its own pick, said after.
    shared.played_subtitles(Some(2), false, 0);
    assert_eq!(contents.info_now().selected(kind), None);
    shared.played_subtitles(None, false, off);
    shared.settle_subtitles();
    assert_eq!(contents.info_now().selected(kind), None);
    assert_eq!(contents.select_track(kind, None), None, "no change");
}

/// Once it has done the last pick of a kind, it says what plays, a track
/// that couldn't be played put back; the picks of other kinds don't wait
/// on it, nor it on them.
#[test]
fn the_decode_thread_says_what_plays_once_it_has_done_the_last_pick() {
    let (shared, mut contents) = open();
    let audio = contents.select_track(TrackKind::Audio, Some(3)).unwrap();
    contents.select_track(TrackKind::Subtitle, Some(4)).unwrap();
    shared.played(TrackKind::Audio, Some(1), audio);
    let info = contents.info_now();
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
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0));
    let info = MediaInfo {
        has_video: true,
        video_track: Some(0),
        ..MediaInfo::default()
    };
    shared.opened(info, None);
    let held = contents.info_now();

    shared.update_info(|info| {
        info.video_track = Some(0);
        info.hardware = None;
        info.alpha = false;
    });
    assert!(Arc::ptr_eq(&held, &contents.info_now()), "its video again");
    shared.found_tracks(Vec::new());
    contents.add_tracks(&[]);
    assert!(Arc::ptr_eq(&held, &contents.info_now()), "no files found");
    shared.played(TrackKind::Video, Some(0), 0);
    shared.played_subtitles(None, false, 0);
    assert!(Arc::ptr_eq(&held, &contents.info_now()), "what plays again");

    shared.update_info(|info| info.alpha = true);
    let changed = contents.info_now();
    assert!(!Arc::ptr_eq(&held, &changed) && changed.alpha);
    assert!(!held.alpha, "the old as it was");
    shared.played(TrackKind::Video, None, 0);
    let after = contents.info_now();
    assert_eq!(after.video_track, None);
    assert!(!Arc::ptr_eq(&changed, &after), "what plays changed");
}

/// Forced events alone are picked for the subtitles showing, in turn with
/// picks of them: what the decode thread says of an earlier pick doesn't
/// hide a later one, and another track picked shows whole.
#[test]
fn forced_events_alone_are_picked_in_turn_with_the_subtitles() {
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0));
    let kind = TrackKind::Subtitle;
    assert_eq!(contents.select_forced(true), None, "not known yet");
    shared.opened(MediaInfo::default(), None);
    contents.hear(0.0);
    let shown = |contents: &mut Contents| {
        let info = contents.info_now();
        (info.selected(kind), info.forced_subtitles)
    };
    assert_eq!(contents.select_forced(true), None, "none show");
    let picked = contents.select_track(kind, Some(2)).unwrap();
    let alone = contents.select_forced(true).expect("a change");
    assert!(alone > picked);
    assert_eq!(shown(&mut contents), (Some(2), true), "shown right away");
    assert_eq!(contents.select_forced(true), None, "no change");
    shared.played_subtitles(Some(2), false, picked);
    assert_eq!(shown(&mut contents), (Some(2), true), "as last picked");
    shared.played_subtitles(Some(2), true, alone);
    assert_eq!(shown(&mut contents), (Some(2), true));
    // Another track shows whole; the same one stays as it is.
    contents.select_track(kind, Some(2));
    assert_eq!(shown(&mut contents), (Some(2), true));
    let other = contents.select_track(kind, Some(3)).unwrap();
    assert_eq!(shown(&mut contents), (Some(3), false));
    // A track that can't be played: the one before put back, forced.
    shared.played_subtitles(Some(2), true, other);
    assert_eq!(shown(&mut contents), (Some(2), true));
    let whole = contents.select_forced(false).unwrap();
    shared.played_subtitles(None, true, whole);
    assert_eq!(shown(&mut contents), (None, false), "none to show alone");
}

/// Two tracks, numbered from `first`.
fn tracks(first: usize) -> [Track; 2] {
    [first, first + 1].map(|index| Track::captions(index, 0, Kind::Cea608))
}

/// Track `index`, of sound as loud as its tags say.
fn sound(index: usize, loudness: Option<f32>) -> Track {
    Track {
        kind: TrackKind::Audio,
        loudness,
        ..Track::captions(index, 0, Kind::Cea608)
    }
}

/// Tracks the user added are listed at once, those found beside the file
/// before that, said later, ahead of them: in the order they're numbered.
#[test]
fn tracks_found_are_listed_in_the_order_they_are_numbered_however_late_they_are_said() {
    let (shared, mut contents) = open();
    let found = tracks(3);
    let added = tracks(3 + found.len());
    contents.add_tracks(&added);
    assert_eq!(contents.info().unwrap().tracks, added);
    shared.found_tracks(found.to_vec());
    assert_eq!(contents.info_now().tracks, [found, added].concat());
}

/// Nothing said of a file, or picked, before it's open does anything; what is
/// said once its player let go of it is lost, and does no harm.
#[test]
fn nothing_is_picked_or_changed_before_its_file_is_open_or_once_its_player_is_gone() {
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0));
    assert_eq!(contents.select_track(TrackKind::Subtitle, Some(1)), None);
    assert_eq!(contents.pick_number(TrackKind::Subtitle), 0);
    contents.add_tracks(&tracks(0));
    shared.update_info(|info| info.alpha = true);
    contents.hear(0.0);
    assert!(contents.info().is_none());
    shared.opened(MediaInfo::default(), None);
    assert!(!contents.info_now().alpha);
    drop(contents);
    shared.update_info(|info| info.alpha = true);
    shared.settle_subtitles();
}

/// Whoever sees what the stream holds sees where it asks to start too, till
/// the player goes there.
#[test]
fn media_that_asks_to_start_partway_is_known_once_the_player_goes_there() {
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0));
    assert!(!contents.is_known());
    assert!(contents.take_partway().is_none(), "not open yet");
    shared.opened(MediaInfo::default(), Some(Partway::At(3.0)));
    contents.hear(0.0);
    assert!(contents.info().is_some());
    assert!(!contents.is_known());
    assert!(matches!(contents.take_partway(), Some(Partway::At(3.0))));
    assert!(contents.is_known());
    assert!(contents.take_partway().is_none(), "it is taken once");
}

/// The sound knows how loud the track that plays is, whatever of them is said
/// or picked last.
#[test]
fn the_sound_is_told_how_loud_the_track_playing_is() {
    let (shared, mut contents) = Contents::of(Shared::new(Some(48_000), 1.0));
    let info = MediaInfo {
        tracks: vec![sound(7, Some(-30.0)), sound(8, None)],
        audio_track: Some(7),
        ..MediaInfo::default()
    };
    shared.opened(info, None);
    let told = || shared.audio().unwrap().loudness();
    assert_eq!(told(), None);
    contents.hear(0.0);
    assert_eq!(told(), Some(-30.0));
    contents.select_track(TrackKind::Audio, Some(8)).unwrap();
    assert_eq!(told(), None, "not known");
    let measured = |track, loudness| Measured { track, loudness };
    assert!(contents.set_measured(measured(8, -9.0)));
    assert_eq!(told(), Some(-9.0));
    assert!(!contents.set_measured(measured(8, -20.0)), "known");
    assert_eq!(told(), Some(-9.0));
}

/// A cue that shows `text` in the first second.
fn cue(text: &str) -> Cue {
    let content = CueContent {
        texts: vec![ass::parse_ass(text).unwrap()],
        ..CueContent::default()
    };
    Cue::new(0.0, Some(1.0), Some(Arc::new(content)))
}

/// The words that show half a second on, with all that's found out till now.
fn words(contents: &mut Contents) -> Vec<String> {
    contents.hear(0.5);
    contents.show(0.5);
    (contents.showing().iter())
        .flat_map(|cue| cue.texts.iter().map(|text| text.text.clone()))
        .collect()
}

/// Subtitles turned off, or their forced events alone asked for: the cues of
/// those before go at once, and none of them comes back, however late the
/// decode thread, behind, says it decoded more. What it decodes for the pick
/// made then, or a later one, shows.
#[test]
fn cues_decoded_for_an_earlier_pick_dont_show_after_a_later_one() {
    let none = Vec::<String>::new();
    for off in [true, false] {
        let (shared, mut contents) = open();
        let kind = TrackKind::Subtitle;
        let first = contents.select_track(kind, Some(2)).unwrap();
        shared.clear_cues();
        shared.queue_cues(vec![cue("before")], first);
        assert_eq!(words(&mut contents), ["before"]);
        // Decoded before, and not taken in yet.
        shared.queue_cues(vec![cue("on its way")], first);
        let second = match off {
            true => contents.select_track(kind, None),
            false => contents.select_forced(true),
        };
        assert_eq!(words(&mut contents), none, "off: {off}");
        shared.queue_cues(vec![cue("late")], first);
        assert_eq!(words(&mut contents), none, "off: {off}");
        shared.clear_cues();
        shared.queue_cues(vec![cue("forced")], second.unwrap());
        assert_eq!(words(&mut contents), ["forced"]);
        let third = contents.select_track(kind, Some(3)).unwrap();
        shared.queue_cues(vec![cue("other")], third);
        assert_eq!(words(&mut contents), ["forced", "other"]);
    }
}

/// Another track picked, the cues of the one before show till the decode
/// thread says those are over: it takes a while to read the other's file.
/// Forced events no longer alone, those showing stay.
#[test]
fn cues_stay_till_the_decode_thread_plays_other_subtitles() {
    let (shared, mut contents) = open();
    let kind = TrackKind::Subtitle;
    let first = contents.select_track(kind, Some(2)).unwrap();
    shared.queue_cues(vec![cue("one")], first);
    let second = contents.select_track(kind, Some(3)).unwrap();
    shared.queue_cues(vec![cue("two")], first);
    assert_eq!(words(&mut contents), ["one", "two"]);
    shared.clear_cues();
    shared.queue_cues(vec![cue("three")], second);
    assert_eq!(words(&mut contents), ["three"]);
    let alone = contents.select_forced(true).unwrap();
    shared.queue_cues(vec![cue("four")], alone);
    contents.select_forced(false).unwrap();
    assert_eq!(words(&mut contents), ["four"]);
    contents.clear_cues();
    assert!(words(&mut contents).is_empty());
}

/// Cues are kept by where the playhead is as they're taken in, not where it
/// was as they were decoded: those of where it went to stay.
#[test]
fn cues_are_kept_around_where_the_playhead_is_as_they_are_taken_in() {
    let (shared, mut contents) = open();
    let far = Cue::new(600.0, Some(601.0), cue("far").content);
    shared.queue_cues(vec![cue("near")], 0);
    contents.hear(0.0);
    shared.queue_cues(vec![far], 0);
    contents.seeked(0.0, 600.5);
    contents.hear(600.5);
    contents.show(600.5);
    assert_eq!(contents.showing().len(), 1);
    assert_eq!(words(&mut contents), Vec::<String>::new(), "gone");
}

/// Cues nudge the windows only while the player's clock stands still:
/// playing, it ticks by itself, and they come ahead. None decoded, nothing
/// is said.
#[test]
fn cues_nudge_the_windows_while_nothing_plays() {
    let nudge = Nudge::default();
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0).nudging(nudge.clone()));
    for (plays, nudges) in [(false, true), (true, false)] {
        if plays {
            shared.clock().start();
        }
        let nudged = nudge.listen();
        shared.queue_cues(vec![cue("one")], 0);
        assert_eq!(nudged.now_or_never().is_some(), nudges, "plays: {plays}");
        assert_eq!(words(&mut contents), ["one"], "plays: {plays}");
    }
    shared.clock().pause();
    let nudged = nudge.listen();
    shared.queue_cues(Vec::new(), 0);
    assert!(nudged.now_or_never().is_none());
    assert!(!contents.hear(0.0));
}

/// A cover found, a pixel wide and `height` high.
fn cover(height: u32) -> Found {
    let image = RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(1, height))]);
    Found {
        image: Arc::new(image),
        coded: Arc::from(&b"\x89PNG\r\n\x1a\n"[..]),
    }
}

/// Whether its cover is known, and how high the one it shows is, with all
/// that's found out till now.
fn cover_now(contents: &mut Contents) -> (bool, Option<i32>) {
    contents.hear(0.0);
    let height = (contents.cover()).map(|cover| cover.image.size(0).height.0);
    (contents.cover_known(), height)
}

/// A cover found, or none, nudges the windows, which show it as they take it
/// in. One sent before that's heard of shows where there's none, and not in
/// place of the file's own.
#[test]
fn a_cover_shows_once_it_is_taken_in_and_one_sent_meanwhile_where_there_is_none() {
    for found in [true, false] {
        let nudge = Nudge::default();
        let (shared, mut contents) = Contents::of(Shared::new(None, 1.0).nudging(nudge.clone()));
        let nudged = nudge.listen();
        shared.found_cover(found.then(|| cover(1)));
        assert!(nudged.now_or_never().is_some());
        assert!(!contents.cover_known(), "not taken in yet");
        contents.expect_sent_cover();
        let own = found.then_some(1);
        assert_eq!(cover_now(&mut contents), (found, own));
        shared.sent_cover_came(Some(cover(2)));
        assert_eq!(cover_now(&mut contents), (true, own.or(Some(2))));
        assert!(contents.take_cover().is_some());
        assert_eq!(cover_now(&mut contents), (true, None));
    }
}
