use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Reads at most so many bytes at a time, as a network gives them, and has
/// nothing there yet every other time.
struct Trickle<'a> {
    bytes: &'a [u8],
    most: usize,
    is_there: bool,
}

impl Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.is_there = !self.is_there;
        if !self.is_there {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let some = self.bytes.len().min(self.most);
        let read = (&self.bytes[..some]).read(buf)?;
        self.bytes = &self.bytes[read..];
        Ok(read)
    }
}

/// What `frames` has next, asked again for as long as it isn't there.
fn next(frames: &mut Frames, stream: &mut Trickle<'_>) -> Option<Incoming> {
    loop {
        match frames.next(stream) {
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
            next => return next.unwrap(),
        }
    }
}

/// Messages of any length, around those where a frame's length is written
/// another way, however they're split into frames and come.
#[hegel::test]
fn messages_come_whole_however_theyre_split(tc: TestCase) {
    let end = tc.draw(gs::sampled_from(vec![End::Client, End::Server]));
    let length = hegel::one_of!(
        gs::integers::<usize>().max_value(300),
        gs::sampled_from(vec![125, 126, 127, 65_535, 65_536]),
    );
    let mut messages = Vec::new();
    let mut bytes = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(4)) {
        let seed = tc.draw(gs::integers::<u8>());
        let message: Vec<u8> = (0..tc.draw(&length))
            .map(|at| seed.wrapping_add(at as u8))
            .collect();
        let cut = tc.draw(gs::integers::<usize>().max_value(message.len()));
        let pieces = if tc.draw(gs::booleans()) {
            vec![&message[..]]
        } else {
            vec![&message[..cut], &message[cut..]]
        };
        for (at, piece) in pieces.iter().enumerate() {
            let kind = if at == 0 { BINARY } else { CONTINUATION };
            let mask = (end == End::Server).then(|| tc.draw(gs::arrays(gs::integers::<u8>())));
            bytes.extend(framed(at + 1 == pieces.len(), kind, mask, piece));
        }
        messages.push(Incoming::Message(message));
    }
    let mut stream = Trickle {
        bytes: &bytes,
        most: tc.draw(gs::integers::<usize>().min_value(1).max_value(5_000)),
        is_there: false,
    };
    let mut frames = Frames::new(end, Vec::new());
    for message in messages {
        assert_eq!(next(&mut frames, &mut stream), Some(message));
    }
    assert_eq!(next(&mut frames, &mut stream), None);
}
