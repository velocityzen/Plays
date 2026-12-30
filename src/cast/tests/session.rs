use std::cell::Cell;
use std::rc::Rc;

use network::events::{Events, events};

use super::*;

/// What the fake says as it goes.
#[derive(Clone, PartialEq, Debug)]
enum Said {
    Playing(u32),
    Ended(Error),
}

/// Why a command to the fake fails.
#[derive(Debug)]
enum Refusal {
    /// Its session ended.
    Ended,
    Refused,
}

/// A protocol's session that does as it's told, counting how many times
/// it was ended.
struct Fake {
    ended: Rc<Cell<u32>>,
}

impl Remote for Told<Fake, Said> {
    type Error = Refusal;

    fn ended(event: &Said) -> Option<Error> {
        match event {
            Said::Ended(how) => Some(how.clone()),
            Said::Playing(_) => None,
        }
    }

    fn failed(err: Refusal) -> Option<Error> {
        match err {
            Refusal::Ended => None,
            Refusal::Refused => Some(Error::Failed("refused".into())),
        }
    }

    fn end(self) {
        self.ended.set(self.ended.get() + 1);
    }
}

/// A fake, as an adapter keeps it.
type Fakes = Core<Told<Fake, Said>>;

/// A session with a fake: what has it say something, and how many times
/// it was ended.
fn connected() -> (Fakes, Events<Said>, Rc<Cell<u32>>) {
    let (says, events) = events();
    let ended = Rc::new(Cell::new(0));
    let fake = Fake {
        ended: Rc::clone(&ended),
    };
    (Core::new(Told::new((fake, events))), says, ended)
}

#[test]
fn what_it_says_is_heard_in_order_but_how_it_ended_which_is_kept() {
    let (mut core, says, _) = connected();
    assert_eq!(core.over(), None);
    assert!(says.send(Said::Playing(1)));
    assert!(says.send(Said::Ended(Error::Replaced)));
    assert!(says.send(Said::Playing(2)));
    assert_eq!(core.heard(), Some(Said::Playing(1)));
    assert_eq!(core.heard(), Some(Said::Playing(2)));
    assert_eq!(core.heard(), None);
    assert_eq!(core.over(), Some(Error::Replaced));
    assert_eq!(core.over(), Some(Error::Replaced), "kept");
}

/// Once all it said is heard, as the link hears each poll, more said on
/// another thread, as a device's events come, is a change a test waiting
/// for it looks again at.
#[test]
fn more_said_once_all_is_heard_is_a_change() {
    let (mut core, says, _) = connected();
    assert_eq!(core.heard(), None);
    let seen = crate::testing::changes();
    let saying = std::thread::spawn(move || says.send(Said::Playing(1)));
    crate::testing::wait_for_change(seen);
    assert!(saying.join().unwrap());
    assert_eq!(core.heard(), Some(Said::Playing(1)));
}

/// A session whose events end without a word is a change too, and says
/// nothing of how it ended.
#[test]
fn events_ending_without_a_word_are_a_change_that_says_nothing() {
    let (mut core, says, _) = connected();
    assert_eq!(core.over(), None);
    let seen = crate::testing::changes();
    std::thread::spawn(move || drop(says)).join().unwrap();
    crate::testing::wait_for_change(seen);
    assert_eq!(core.heard(), None);
    assert_eq!(core.over(), None);
}

#[test]
fn a_command_failing_as_the_session_ended_says_how_it_ended() {
    let (mut core, says, _) = connected();
    assert_eq!(core.failed(Refusal::Ended), Error::Gone, "it didn't say");
    assert!(says.send(Said::Ended(Error::Stopped)));
    assert_eq!(core.failed(Refusal::Ended), Error::Stopped);
    assert_eq!(
        core.failed(Refusal::Refused),
        Error::Failed("refused".into())
    );
}

#[test]
fn what_it_said_before_a_command_failed_as_the_session_ended_is_heard_after() {
    let (mut core, says, _) = connected();
    assert!(says.send(Said::Playing(1)));
    assert!(says.send(Said::Ended(Error::Stopped)));
    assert_eq!(core.failed(Refusal::Ended), Error::Stopped);
    assert_eq!(core.heard(), Some(Said::Playing(1)));
}

#[test]
fn a_command_is_told_and_what_went_wrong_is_as_the_block_is_told() {
    let (mut core, _, _) = connected();
    assert_eq!(core.tell(|_| Ok::<_, Refusal>(1)), Ok(1));
    assert_eq!(
        core.tell(|_| Err::<(), _>(Refusal::Refused)),
        Err(Error::Failed("refused".into()))
    );
    assert_eq!(
        core.tell(|_| Err::<(), _>(Refusal::Ended)),
        Err(Error::Gone)
    );
}

#[test]
fn a_session_that_ended_there_is_told_nothing_more_and_says_how() {
    let (mut core, says, ended) = connected();
    assert!(says.send(Said::Ended(Error::Replaced)));
    let mut told = false;
    let telling = core.tell(|_| {
        told = true;
        Ok::<_, Refusal>(())
    });
    assert_eq!(telling, Err(Error::Replaced));
    assert!(!told);
    assert!(matches!(core.live(), Err(Error::Replaced)));
    assert!(core.remote().is_ok(), "kept till stopped");
    assert_eq!(ended.get(), 0);
}

#[test]
fn stopped_it_ends_the_session_once_and_is_gone() {
    let (mut core, _, ended) = connected();
    core.stop();
    assert_eq!(ended.get(), 1);
    assert!(matches!(core.remote(), Err(Error::Gone)));
    assert!(matches!(core.live(), Err(Error::Gone)));
    assert_eq!(core.tell(|_| Ok::<_, Refusal>(())), Err(Error::Gone));
    core.stop();
    assert_eq!(ended.get(), 1, "once");
}

/// What it said before it was stopped is heard after, and nothing it says
/// from then on.
#[test]
fn what_it_said_before_it_was_stopped_is_heard_after() {
    let (mut core, says, _) = connected();
    assert!(says.send(Said::Playing(1)));
    assert!(says.send(Said::Ended(Error::Replaced)));
    core.stop();
    assert!(!says.send(Said::Playing(2)), "nothing hears it");
    assert_eq!(core.heard(), Some(Said::Playing(1)));
    assert_eq!(core.heard(), None);
    assert_eq!(core.over(), Some(Error::Replaced));
}

#[test]
fn given_it_plays_as_told() {
    assert_eq!(Playback::given(true), Playback::Playing);
    assert_eq!(Playback::given(false), Playback::Paused);
    for playback in [Playback::Playing, Playback::Paused] {
        assert!(!playback.is_finished());
        assert_eq!(playback.start_over(), None);
        assert_eq!(playback.at_end(9.0), None);
    }
}

#[test]
fn told_to_play_it_plays_unless_it_played_to_the_end() {
    let mut paused = Playback::Paused;
    paused.play();
    assert_eq!(paused, Playback::Playing);
    let mut finished = Playback::Finished {
        start_over: Some(3.0),
    };
    finished.play();
    assert_eq!(
        finished,
        Playback::Finished {
            start_over: Some(3.0)
        }
    );
}

#[test]
fn played_to_the_end_it_plays_again_from_the_start_or_where_it_was_sent() {
    let mut playback = Playback::Playing;
    playback.finish();
    assert!(playback.is_finished());
    assert_eq!(playback.start_over(), Some(0.0));
    assert_eq!(playback.at_end(9.0), Some((State::Ended, 9.0)));
    let sent = Playback::Finished {
        start_over: Some(3.0),
    };
    assert_eq!(sent.start_over(), Some(3.0));
    assert_eq!(sent.at_end(9.0), Some((State::Paused, 3.0)));
}

#[test]
fn heard_to_play_to_the_end_again_it_stays_where_it_was_sent() {
    let mut sent = Playback::Finished {
        start_over: Some(3.0),
    };
    sent.finish();
    assert_eq!(
        sent,
        Playback::Finished {
            start_over: Some(3.0)
        }
    );
}
