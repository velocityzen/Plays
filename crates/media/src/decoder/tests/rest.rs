use super::*;
use crate::decoder::decode_video;
use crate::decoder::decoders::tests::playing;
use crate::decoder::tests::landed;
use crate::source::Source;
use crate::testing::fixture;

/// How often the decode thread looks, a round each.
const ROUND: Duration = Duration::from_millis(10);

/// It rests after 50 ms, the frames kept going 60 ms after that, waking it
/// taking 10 ms at most.
const LIMITS: Limits = Limits {
    after: Duration::from_millis(50),
    pictures_after: Duration::from_millis(60),
    wake_most: Duration::from_millis(10),
};

/// The decode thread's rounds, one every `ROUND`, the time stepped on for
/// each round rather than waited for.
struct Rounds {
    rest: Rest,
    at: Instant,
}

impl Rounds {
    fn new() -> Self {
        Self {
            rest: Rest::default(),
            at: Instant::now(),
        }
    }

    /// The next round, as the decoder `could` rest or not: whether it rests
    /// from then on.
    fn rests(&mut self, could: bool) -> bool {
        self.at += ROUND;
        self.rest.rests_now(could, self.at, LIMITS)
    }

    /// Round after round, as `could` says, till it rests or the rounds run
    /// out: the round it rested at.
    fn rests_at(&mut self, could: &[bool]) -> Option<usize> {
        (could.iter()).position(|&could| self.rests(could))
    }

    /// The next round, `idle` or not: whether the frames kept go then.
    fn lets_go(&mut self, idle: bool) -> bool {
        self.at += ROUND;
        self.rest.lets_go(idle, self.at, LIMITS)
    }

    /// The rounds the frames kept go at, out of those `idle` or not.
    fn lets_go_at(&mut self, idle: &[bool]) -> Vec<usize> {
        let rounds = idle.iter().enumerate();
        rounds
            .filter_map(|(round, &idle)| self.lets_go(idle).then_some(round))
            .collect()
    }
}

#[test]
fn it_rests_once_it_has_had_nothing_to_do_for_long_enough() {
    let mut rounds = Rounds::new();
    // Busy at the start, then still: rests once still for 50 ms, five
    // rounds after the first still one.
    let could = [&[false; 3][..], &[true; 20]].concat();
    assert_eq!(rounds.rests_at(&could), Some(3 + 5));
    assert!(rounds.rest.is_resting());
    assert_eq!(rounds.rests_at(&[true; 20]), None, "rests once");
}

#[test]
fn busy_it_starts_counting_again_and_kept_awake_it_never_rests() {
    let mut rounds = Rounds::new();
    // Busy every few rounds, as played and paused faster than it rests.
    let could: Vec<bool> = (0..20).map(|round| round % 3 != 0).collect();
    assert_eq!(rounds.rests_at(&could), None);

    rounds.rest.keep_awake(true);
    assert_eq!(rounds.rests_at(&[true; 20]), None, "kept awake");
    rounds.rest.keep_awake(false);
    assert_eq!(rounds.rests_at(&[true; 20]), Some(5), "counted from then");
}

#[test]
fn it_wakes_quickly_within_half_of_what_the_frames_queued_last() {
    let quickly = |waking: Option<u64>, lasting| {
        let waking = waking.map(Duration::from_millis);
        LIMITS.wakes_quickly(waking, Duration::from_millis(lasting))
    };
    assert!(quickly(Some(5), 10) && !quickly(Some(6), 10));
    assert!(!quickly(Some(1), 0), "nothing queued");
    assert!(!quickly(None, 500), "not known");
    // However long the frames last, not past what it may take.
    assert!(quickly(Some(10), 1000) && !quickly(Some(11), 1000));
}

#[test]
fn resting_long_enough_the_frames_kept_go_once() {
    let mut rounds = Rounds::new();
    assert_eq!(rounds.rests_at(&[true; 20]), Some(5));
    // Six rounds on from the one it rested at, busy or not.
    assert_eq!(rounds.lets_go_at(&[false; 20]), [5]);
    assert!(rounds.rest.is_resting());
}

#[test]
fn paused_as_long_without_resting_the_frames_kept_go_all_the_same() {
    let mut rounds = Rounds::new();
    // Eleven rounds after the first idle one, once; then again, once it was
    // busy.
    let idle = [&[true; 20][..], &[false], &[true; 20]].concat();
    assert_eq!(rounds.lets_go_at(&idle), [11, 21 + 11]);
    // Busy in between, not as long at a time.
    let idle: Vec<bool> = (0..40).map(|round| round % 11 != 0).collect();
    assert!(rounds.lets_go_at(&idle).is_empty());
}

#[test]
fn it_is_due_when_it_next_does_something_by_itself() {
    let shared = Shared::new(None, 1.0);
    shared.rest_after(LIMITS.after, LIMITS.pictures_after);
    let mut rounds = Rounds::new();
    assert_eq!(rounds.rest.due(&shared), None, "busy");
    // Paused where it can't rest: the frames kept go.
    let mut round = |could| {
        let rests = rounds.rests(could);
        let lets_go = rounds.rest.lets_go(true, rounds.at, LIMITS);
        let due = rounds.rest.due(&shared);
        (rests, lets_go, due.map(|due| due - rounds.at))
    };
    let first = LIMITS.after + LIMITS.pictures_after;
    assert_eq!(round(false), (false, false, Some(first)));
    // Where it can, it rests first, then they go, and nothing is left to do.
    assert_eq!(round(true), (false, false, Some(LIMITS.after)));
    for _ in 1..5 {
        assert!(!round(true).0);
    }
    assert_eq!(round(true), (true, false, Some(LIMITS.pictures_after)));
    for _ in 1..6 {
        assert!(!round(true).1);
    }
    assert_eq!(round(true), (false, true, None));
}

#[test]
fn it_never_rests_while_its_clock_runs_or_its_block_casts() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let mut session = landed(&shared, &demuxer);
    shared.queue(std::iter::empty());
    while decode_video(&mut session, &mut decoders, &demuxer) {}
    assert!(shared.queued_until().is_some_and(|until| until > 0.2));
    shared.rest_after(Duration::ZERO, Duration::from_secs(60));
    let mut rest = Rest::default();
    let rests = |rest: &mut Rest, decoders: &mut Decoders| {
        (0..5).any(|_| {
            rest.note(false, decoders, &demuxer, &shared);
            assert_eq!(rest.is_resting(), decoders.rests());
            shared.is_resting()
        })
    };
    shared.clock().start();
    assert!(!rests(&mut rest, &mut decoders), "rested playing");
    shared.clock().pause();
    rest.keep_awake(true);
    assert!(!rests(&mut rest, &mut decoders), "rested casting");
    rest.keep_awake(false);
    assert!(rests(&mut rest, &mut decoders), "paused, it rests");
    // Awake again only once its decoder is.
    rest.woken(&decoders, &shared);
    assert!(rest.is_resting() && shared.is_resting());
    decoders.wake(&demuxer, &shared).unwrap();
    rest.woken(&decoders, &shared);
    assert!(!rest.is_resting() && !shared.is_resting());
}
