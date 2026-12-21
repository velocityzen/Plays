use std::io::Cursor;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Bytes as a peer might send them: frames of any kind and length, whole
/// or cut short, or anything.
fn sent(tc: &TestCase) -> Vec<u8> {
    let mut sent = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(4)) {
        if tc.draw(gs::weighted_booleans(0.2)) {
            sent.extend(tc.draw(gs::binary().max_size(16)));
            continue;
        }
        let kind = tc.draw(gs::sampled_from(vec![b'S', b'V', b'{', 0]));
        let message = tc.draw(gs::binary().max_size(64));
        let length = tc.draw(hegel::one_of!(
            gs::just(message.len() as u16),
            gs::integers::<u16>(),
        ));
        sent.push(kind);
        sent.extend(length.to_be_bytes());
        sent.extend(message);
    }
    sent
}

#[hegel::test]
fn frames_read_are_the_pairing_messages_sent_whole(tc: TestCase) {
    let sent = sent(&tc);
    let mut read = Cursor::new(sent.as_slice());
    let mut at = 0;
    while let Ok(Some((kind, message))) = read_frame(&mut read) {
        assert!(message.len() <= MOST_FRAME);
        let frame = &sent[at..at + 3 + message.len()];
        assert_eq!(frame[0], kind.byte());
        assert_eq!(
            usize::from(u16::from_be_bytes([frame[1], frame[2]])),
            message.len()
        );
        assert_eq!(&frame[3..], message.as_slice());
        at += frame.len();
    }
}

#[hegel::test]
fn lines_read_are_those_sent_within_the_bound(tc: TestCase) {
    let mut sent = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(5)) {
        let length = tc.draw(hegel::one_of!(
            gs::integers::<usize>().max_value(64),
            gs::sampled_from(vec![MOST_LINE - 1, MOST_LINE, MOST_LINE + 1]),
        ));
        sent.extend(std::iter::repeat_n(b'a', length));
        if tc.draw(gs::weighted_booleans(0.9)) {
            sent.push(b'\n');
        }
    }
    let mut lines = Lines::new(Cursor::new(sent.clone()));
    let mut read = Vec::new();
    while let Ok(Some(line)) = lines.next() {
        assert!(line.len() <= MOST_LINE);
        assert!(!line.contains(&b'\n'));
        read.extend(line);
        read.push(b'\n');
    }
    assert!(sent.starts_with(&read));
}
