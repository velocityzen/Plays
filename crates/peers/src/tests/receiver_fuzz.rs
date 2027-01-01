use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::OnceLock;

use hegel::TestCase;
use hegel::generators as gs;
use pairing::tlv8::{Tag, Tlv};

use super::tests::Raw;
use super::*;
use crate::fake::{Fake, paired_with};
use crate::message::Request;
use crate::message::properties::command;
use crate::sender::Sender;
use crate::wire::MAX_LINE;

/// A fake receiver for a test's every case, and a sender paired with it.
type Shared = OnceLock<(Fake, pairing::Paired)>;

fn fake(shared: &'static Shared) -> &'static (Fake, pairing::Paired) {
    shared.get_or_init(|| {
        let fake = Fake::start();
        let paired = paired_with(&fake);
        (fake, paired)
    })
}

/// A pairing message as anyone might send it: pair-setup's or
/// pair-verify's, at any step, of any length, whole or not.
fn frame(tc: &TestCase) -> Vec<u8> {
    if tc.draw(gs::weighted_booleans(0.1)) {
        return tc.draw(gs::binary().max_size(32));
    }
    let mut tlv = Tlv::new().byte(Tag::State, tc.draw(gs::integers::<u8>().max_value(6)));
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(3)) {
        let tag = tc.draw(gs::sampled_from(vec![
            Tag::Method,
            Tag::Identifier,
            Tag::PublicKey,
            Tag::Proof,
            Tag::EncryptedData,
            Tag::Flags,
        ]));
        let length = tc.draw(gs::sampled_from(vec![0usize, 1, 32, 64, 384]));
        tlv = tlv.with(tag, tc.draw(gs::binary().min_size(length).max_size(length)));
    }
    let message = tlv.encode();
    let kind = tc.draw(gs::sampled_from(vec![Kind::Setup, Kind::Verify]));
    let mut frame = Vec::new();
    write_frame(&mut frame, kind, &message).unwrap();
    if tc.draw(gs::weighted_booleans(0.1)) {
        let keep = tc.draw(gs::integers::<usize>().max_value(frame.len()));
        frame.truncate(keep);
    }
    frame
}

/// Whatever anyone sends before pairing, no one pairs, a PIN it showed is
/// shown no more once it goes, and the listener takes senders after it.
#[hegel::test(test_cases = 50)]
fn what_anyone_sends_before_pairing_pairs_no_one(tc: TestCase) {
    static SHARED: Shared = OnceLock::new();
    let (fake, paired) = fake(&SHARED);
    let count = tc.draw(gs::integers::<usize>().max_value(4));
    let frames: Vec<Vec<u8>> = (0..count).map(|_| frame(&tc)).collect();
    let mut stream = TcpStream::connect(fake.addresses()[0]).unwrap();
    for frame in frames {
        if stream.write_all(&frame).is_err() {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.read_to_end(&mut Vec::new());
    drop(stream);

    // What it heard before this sender, it took in first.
    let (mut sender, _heard) = Sender::connect(&fake.addresses(), paired, "Den", "1").unwrap();
    sender.status().unwrap();
    let played = fake.wait_until(|played| played.connected == 1);
    assert_eq!(played.pin, None);
    assert_eq!(played.paired.len(), 1);
    drop(played);
    drop(sender);
    fake.wait_until(|played| played.connected == 0);
}

/// A line as a paired sender might send it, and what's to come of it.
enum Line {
    /// Numbered: it's answered by its number.
    Asked(u64, Vec<u8>),
    /// It ends the connection.
    Garbage(Vec<u8>),
}

fn line(tc: &TestCase) -> Line {
    let id = tc.draw(gs::integers::<u64>());
    match tc.draw(gs::integers::<u8>().max_value(9)) {
        0 => {
            let word = tc.draw(gs::from_regex(r"[a-z_]{0,10}").fullmatch(true));
            Line::Asked(id, format!(r#"{{"id":{id},"do":"{word}"}}"#).into_bytes())
        }
        1 => {
            let mut garbage = vec![b'}'];
            garbage.extend(tc.draw(gs::binary().max_size(40)));
            garbage.retain(|&b| b != b'\n');
            Line::Garbage(garbage)
        }
        2 => Line::Garbage(
            tc.draw(gs::sampled_from(vec![
                r#"{"do":"play"}"#,
                "[]",
                "42",
                r#""play""#,
                "",
                r#"{"id":-3,"do":"play"}"#,
            ]))
            .as_bytes()
            .to_vec(),
        ),
        3 if tc.draw(gs::weighted_booleans(0.1)) => Line::Garbage(vec![b' '; MAX_LINE + 1]),
        _ => {
            let command = command(tc, true);
            Line::Asked(id, serde_json::to_vec(&Request { id, command }).unwrap())
        }
    }
}

/// Whatever a paired sender says, each request is answered by its number
/// till what isn't one ends the connection, nothing unchecked reaches the
/// app, and the listener takes senders after it.
#[hegel::test(test_cases = 60)]
fn what_a_paired_sender_says_is_answered_or_ends_its_connection(tc: TestCase) {
    static SHARED: Shared = OnceLock::new();
    let (fake, paired) = fake(&SHARED);
    let count = tc.draw(gs::integers::<usize>().max_value(6));
    let lines: Vec<Line> = (0..count).map(|_| line(&tc)).collect();
    let mut raw = Raw::connect(fake.addresses()[0], paired);
    raw.hello();
    for line in lines {
        match line {
            Line::Asked(id, line) => {
                raw.send(&[line.as_slice(), b"\n"].concat()).unwrap();
                let said = raw.said().expect("an answer");
                assert_eq!(said.answers(), Some(id), "{said:?}");
                let stop = serde_json::from_slice::<serde_json::Value>(&line)
                    .is_ok_and(|value| value["do"] == "stop");
                if stop && matches!(said, Said::Done { .. }) {
                    assert!(raw.ends());
                    break;
                }
            }
            Line::Garbage(line) => {
                let _ = raw.send(&[line.as_slice(), b"\n"].concat());
                assert!(raw.ends());
                break;
            }
        }
    }
    drop(raw);
    fake.wait_until(|played| played.connected == 0);
    for told in &fake.played().commands {
        assert_eq!(told.clone().checked().as_ref(), Ok(told));
    }
    let (mut sender, _heard) = Sender::connect(&fake.addresses(), paired, "Den", "1").unwrap();
    sender.status().unwrap();
}
