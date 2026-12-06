use super::*;
use crate::job::tests::tone_in;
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

#[test]
fn a_live_job_that_panics_fails_what_waits_on_it_at_once() {
    let (media, _) = tone_in(None);
    let live = Live::made_by(Arc::new(media), |_, _, _| panic!("made to panic"));
    let asked = Instant::now();
    let Err(err) = live.window() else {
        panic!("a window of a job that panicked");
    };
    assert!(err.to_string().ends_with("made to panic"), "{err}");
    assert!(live.init().is_err());
    assert!(!lock(&live.state).running, "let go of");
    assert!(asked.elapsed() < WAIT / 4, "{:?}", asked.elapsed());
}
