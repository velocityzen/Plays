use hegel::TestCase;
use hegel::generators as gs;

use network::events;

use super::tests::speaking;
use super::*;
use crate::message::properties::said;

/// A line as a receiver might say it: what it says, what a newer one
/// might, or garbage.
fn line(tc: &TestCase) -> Vec<u8> {
    match tc.draw(gs::integers::<u8>().max_value(5)) {
        0 => {
            let word = tc.draw(gs::from_regex(r"[a-z_]{0,10}").fullmatch(true));
            format!(r#"{{"said":"{word}"}}"#).into_bytes()
        }
        1 => {
            let mut garbage = tc.draw(gs::binary().max_size(40));
            garbage.retain(|&b| b != b'\n');
            garbage
        }
        _ => serde_json::to_vec(&said(tc)).unwrap(),
    }
}

/// Whatever a receiver says, a sender hears its cast played to the end
/// any number of times, then over once, and asks nothing more of it.
#[hegel::test(test_cases = 60)]
fn whatever_a_receiver_says_ends_a_cast_once(tc: TestCase) {
    let count = tc.draw(gs::integers::<usize>().max_value(6));
    let lines: Vec<Vec<u8>> = (0..count).map(|_| line(&tc)).collect();
    let receiver = speaking(lines);
    let (mut sender, mut heard) =
        Sender::connect(&[receiver.address], &receiver.paired, "Den", "1").unwrap();
    let mut all = Vec::new();
    while let Some(event) = events::wait(&mut heard) {
        all.push(event);
    }
    let (last, before) = all.split_last().expect("how it ended");
    assert!(*last != Event::Ended, "{all:?}");
    assert!(before.iter().all(|event| *event == Event::Ended), "{all:?}");
    assert!(matches!(sender.status(), Err(Error::Ended)));
}
