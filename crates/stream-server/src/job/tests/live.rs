use super::*;
use crate::job::tests::{Packets, copied_in, tone_in, video_in};
use crate::media::Source;
use crate::profile::Segments;

/// A live stream cut into segments, and one that ends before its first
/// cut: each hands over MP4's init segment first, once.
#[test]
fn a_live_stream_hands_over_mp4s_init_segment_before_its_first_segment() {
    let (mut media, _) = tone_in(Some(Segments::Fmp4));
    for segment in [0.1, 10.0] {
        media.segment = segment;
        let mut made = Vec::new();
        make_live(&media, &Arc::default(), &mut |product| {
            made.push(matches!(product, LiveProduct::Init(_)));
            true
        })
        .unwrap();
        assert!(made.len() >= 2, "{segment} s segments: {made:?}");
        assert!(made[0], "{segment} s segments start with the init segment");
        assert_eq!(made.iter().filter(|init| **init).count(), 1);
    }
}

/// Its time never passing, as a clock never stepped has it, what waits
/// fails only as the job does.
#[test]
fn a_live_job_that_panics_fails_what_waits_on_it_at_once() {
    let (media, _) = tone_in(None);
    let clock = Clock::stepped(Instant::now());
    let live = Live::timed_by(Arc::new(media), |_, _, _| panic!("made to panic"), clock);
    let Err(err) = live.window() else {
        panic!("a window of a job that panicked");
    };
    assert!(err.to_string().ends_with("made to panic"), "{err}");
    assert!(live.init().is_err());
    assert!(!live.running(), "let go of");
}

/// Each segment `media` is cut into live, each holding `most` bytes of
/// packets at most: how long it is, and its video's packets.
fn live_segments(media: &Media, most: usize) -> Vec<(f64, Packets)> {
    let mut made = Vec::new();
    cut_live(
        media,
        &Arc::default(),
        &mut |product| {
            if let LiveProduct::Segment { duration, bytes } = product {
                made.push((duration, video_in(&bytes)));
            }
            true
        },
        most,
    )
    .unwrap();
    made
}

/// Copied video with a keyframe each second, live in one-second
/// segments: cut at each, each starting with it.
#[test]
fn live_copied_video_is_cut_at_its_keyframes() {
    let segments = live_segments(&copied_in("clip-no-duration.mkv", 1.0), MAX_BYTES);
    assert_eq!(segments.len(), 12);
    for (n, (duration, video)) in segments.iter().enumerate() {
        assert!((duration - 1.0).abs() < 0.05, "{n}: {duration}");
        assert!(video[0].1, "{n} starts with a keyframe");
        assert!((video[0].0 - n as f64).abs() < 1e-3, "{n}: {video:?}");
    }
}

/// Copied video with a keyframe only at its start, live in segments a
/// tenth of a second long: cut at the frame past the longest a segment
/// may be, none longer by more than a frame.
#[test]
fn live_copied_video_with_keyframes_too_far_apart_is_cut_between_them() {
    let segments = live_segments(&copied_in("clip-one-key.mp4", 0.1), MAX_BYTES);
    let (longest, frame) = (0.1 * LONGEST_COPIED, 0.04);
    assert!(segments.len() >= 11, "{} segments", segments.len());
    let target = crate::playlist::live_target(0.1);
    for (n, (duration, video)) in segments.iter().enumerate() {
        assert!(*duration <= longest + frame + 1e-9, "{n}: {duration}");
        assert!(
            duration.round() as u64 <= target,
            "{n}: {duration} past the target"
        );
        assert_eq!(
            video[0].1,
            n == 0,
            "{n}: only the first starts at a keyframe"
        );
        let spans = video[video.len() - 1].0 - video[0].0;
        assert!(spans <= longest + 1e-9, "{n}: {spans}");
    }
    let packets: usize = segments.iter().map(|(_, video)| video.len()).sum();
    assert_eq!(packets, 150, "every frame");
}

/// Live segments are cut wherever the next packet would take one past
/// the most bytes, whether or not there's a keyframe or it's long: each
/// holds as many of the source's packets as fit.
#[test]
fn a_live_segment_holds_the_most_bytes_at_most() {
    let most = 2048;
    let media = copied_in("clip-one-key.mp4", 10.0);
    let mut input = crate::media::Opener::default()
        .open(&media.source, Arc::default())
        .unwrap();
    let mut fit: Vec<usize> = vec![0];
    let mut bytes = 0;
    for (_, packet) in input.packets() {
        if bytes > 0 && bytes + packet.size() > most {
            fit.push(0);
            bytes = 0;
        }
        bytes += packet.size();
        *fit.last_mut().unwrap() += 1;
    }
    assert!(fit.len() >= 7, "{fit:?}");
    let segments = live_segments(&media, most);
    let held: Vec<usize> = segments.iter().map(|(_, video)| video.len()).collect();
    assert_eq!(held, fit);
    // As many as it takes, and no more.
    assert_eq!(live_segments(&media, MAX_BYTES).len(), 1);
}

/// Asking what's made, as a HEAD does, starts nothing and moves nothing
/// to where it's asked for; what is made, it has.
#[test]
fn asking_whats_made_of_a_live_stream_starts_nothing_and_moves_nothing() {
    let (media, _) = tone_in(None);
    let live = Live::made_by(Arc::new(media), |_, _, _| panic!("made to panic"));
    assert!(live.made(0).is_none());
    assert!(live.made_init().is_none());
    {
        let state = lock(&live.state);
        assert_eq!(state.stage, Stage::Idle, "none started");
    }
    let bytes = Arc::new(vec![1, 2, 3]);
    lock(&live.state).segments.push_back(LiveSegment {
        sequence: 4,
        duration: 1.0,
        bytes: Arc::clone(&bytes),
    });
    assert!(Arc::ptr_eq(&live.made(4).unwrap(), &bytes));
    assert!(live.made(5).is_none());
    let state = lock(&live.state);
    assert_eq!(state.wanted, 0, "where it's asked for, as it was");
    assert_eq!(state.stage, Stage::Idle);
}

/// A segment of nothing.
fn nothing() -> LiveProduct {
    LiveProduct::Segment {
        duration: 0.1,
        bytes: Vec::new(),
    }
}

/// Segments of nothing, as many as are taken.
fn endless(
    _: &Media,
    _: &Arc<AtomicBool>,
    deliver: &mut dyn FnMut(LiveProduct) -> bool,
) -> Result<(), Error> {
    while deliver(nothing()) {}
    Ok(())
}

/// `N` segments of nothing, then the end.
fn made<const N: usize>(
    _: &Media,
    _: &Arc<AtomicBool>,
    deliver: &mut dyn FnMut(LiveProduct) -> bool,
) -> Result<(), Error> {
    for _ in 0..N {
        if !deliver(nothing()) {
            break;
        }
    }
    Ok(())
}

/// A paced job holds once it's made `AHEAD` segments, till the device
/// asks for more, then holds as far past that; closed, it holds no more.
#[test]
fn a_paced_live_job_holds_once_its_made_ahead() {
    let (media, _) = tone_in(None);
    let live = Live::made_by(Arc::new(media), endless);
    assert!(live.window().is_ok());
    assert_eq!(live.until_holding(), Some(AHEAD));
    assert!(live.segment(0).is_ok());
    assert_eq!(live.until_holding(), Some(AHEAD + 1), "past the one asked");
    live.close();
    assert_eq!(live.until_holding(), None);
}

/// A job that never holds, not paced, as a live stream's, or ending
/// before it's made `AHEAD`, is waited for only till it ends.
#[test]
fn a_live_job_that_never_holds_is_waited_for_till_it_ends() {
    let (media, _) = tone_in(None);
    let live = Live::made_by(Arc::new(media), made::<2>);
    assert!(live.window().is_ok());
    assert_eq!(live.until_holding(), None, "ended before it made AHEAD");
    assert_eq!(lock(&live.state).next_sequence, 2);

    let (mut media, _) = tone_in(None);
    media.source = Source::Stream {
        url: "tcp://127.0.0.1:1".into(),
        certificate: None,
        live: true,
    };
    let live = Live::made_by(Arc::new(media), made::<{ 2 * AHEAD }>);
    assert!(live.window().is_ok());
    assert_eq!(live.until_holding(), None, "not paced");
    assert_eq!(lock(&live.state).next_sequence, 2 * AHEAD);
}

/// Closed, it keeps nothing a job hands over after, as one that was making
/// it as it closed does, and has the job stop.
#[test]
fn a_closed_live_job_keeps_nothing_more() {
    let (media, _) = tone_in(None);
    let live = Live::made_by(Arc::new(media), made::<0>);
    assert!(live.store(nothing()), "open, it goes on");
    live.close();
    assert!(!live.store(nothing()));
    assert!(!live.store(LiveProduct::Init(vec![1])));
    let state = lock(&live.state);
    assert!(state.segments.is_empty() && state.init.is_none());
    assert_eq!(state.next_sequence, 1);
}
