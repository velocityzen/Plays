use std::io::Cursor;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Keys from a secret of any bytes.
fn keys(tc: &TestCase) -> Keys {
    Keys::control(&secret(tc))
}

fn secret(tc: &TestCase) -> Vec<u8> {
    tc.draw(gs::binary().max_size(64))
}

/// Bytes of any length up to three frames, often about a frame's end.
#[hegel::composite]
fn bytes(tc: &TestCase) -> Vec<u8> {
    let length = tc.draw(hegel::one_of!(
        gs::sampled_from(vec![0usize, 1, FRAME - 1, FRAME, FRAME + 1, 2 * FRAME]),
        gs::integers::<usize>().max_value(3 * FRAME),
    ));
    tc.draw(gs::binary().min_size(length).max_size(length))
}

/// What `stream` reads, in reads of `sizes` in turn, until its end or an
/// error: what it read, and the error.
fn read_all(stream: &mut impl Read, sizes: &[usize]) -> (Vec<u8>, Option<io::Error>) {
    let mut read = Vec::new();
    for &size in sizes.iter().cycle() {
        let mut buf = vec![0; size];
        match stream.read(&mut buf) {
            Ok(0) => return (read, None),
            Ok(n) => read.extend_from_slice(&buf[..n]),
            Err(err) => return (read, Some(err)),
        }
    }
    unreachable!("sizes is never empty")
}

fn sizes(tc: &TestCase) -> Vec<usize> {
    tc.draw(
        gs::vecs(gs::integers::<usize>().min_value(1).max_value(2 * FRAME))
            .min_size(1)
            .max_size(4),
    )
}

/// Each write goes on the wire as frames of at most `FRAME` bytes, each
/// its plaintext's length, the plaintext sealed, and its tag.
#[hegel::test]
fn each_write_is_framed_by_its_length_and_its_tag(tc: TestCase) {
    let pieces = tc.draw(gs::vecs(bytes()).max_size(4));
    let mut ours = Sealed::new(Vec::new(), keys(&tc));
    for piece in &pieces {
        ours.write_all(piece).unwrap();
    }
    let frames: usize = pieces.iter().map(|piece| piece.len().div_ceil(FRAME)).sum();
    let written: usize = pieces.iter().map(Vec::len).sum();
    assert_eq!(ours.get_ref().len(), written + frames * (2 + TAG));
}

/// What's written in any pieces, of any length, is read on the other side
/// whole and in order, however it's read.
#[hegel::test]
fn what_is_written_is_read_whole_however_it_is_read(tc: TestCase) {
    let keys = keys(&tc);
    let pieces = tc.draw(gs::vecs(bytes()).max_size(4));
    let mut ours = Sealed::new(Vec::new(), keys);
    for piece in &pieces {
        ours.write_all(piece).unwrap();
    }
    let wire = ours.get_ref().clone();
    let written: Vec<u8> = pieces.concat();

    let mut theirs = Sealed::new(Cursor::new(wire), keys.swapped());
    let (read, err) = read_all(&mut theirs, &sizes(&tc));
    assert!(err.is_none(), "{err:?}");
    assert_eq!(read, written);
}

/// How the wire is changed on the way.
#[derive(Debug, Clone, Copy)]
enum Change {
    /// A byte of frame `frame` flipped, `at` bytes into it.
    Flip {
        frame: usize,
        at: usize,
        by: u8,
    },
    Drop {
        frame: usize,
    },
    Repeat {
        frame: usize,
    },
    /// Frame `frame` and the one after it, the other way round.
    Swap {
        frame: usize,
    },
    /// Cut `at` bytes into frame `frame`.
    Cut {
        frame: usize,
        at: usize,
    },
}

/// A message written at once, changed on the way as `change` says, is read
/// up to the frame changed and no further: the reader stops with an error,
/// or, where the wire ends at a frame's end, with the frames before it.
#[hegel::test]
fn a_wire_changed_on_the_way_reads_only_the_frames_before_the_change(tc: TestCase) {
    let keys = keys(&tc);
    let length = tc.draw(gs::integers::<usize>().min_value(1).max_value(4 * FRAME));
    let message = tc.draw(gs::binary().min_size(length).max_size(length));
    let mut ours = Sealed::new(Vec::new(), keys);
    ours.write_all(&message).unwrap();
    let wire = ours.get_ref().clone();
    let plain: Vec<&[u8]> = message.chunks(FRAME).collect();
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let mut start = 0;
    for chunk in &plain {
        let end = start + 2 + chunk.len() + TAG;
        frames.push(wire[start..end].to_vec());
        start = end;
    }

    let frame = tc.draw(gs::integers::<usize>().max_value(frames.len() - 1));
    let size = frames[frame].len();
    let change = match tc.draw(gs::integers::<u8>().max_value(4)) {
        0 => Change::Flip {
            frame,
            at: tc.draw(gs::integers::<usize>().max_value(size - 1)),
            by: tc.draw(gs::integers::<u8>().min_value(1)),
        },
        1 => Change::Drop { frame },
        2 => Change::Repeat { frame },
        3 if frame + 1 < frames.len() => Change::Swap { frame },
        _ => Change::Cut {
            frame,
            at: tc.draw(gs::integers::<usize>().max_value(size - 1)),
        },
    };
    let mut changed = frames.clone();
    // The frames read whole, and whether reading ends in an error.
    let (whole, fails) = match change {
        Change::Flip { frame, at, by } => {
            changed[frame][at] ^= by;
            (frame, true)
        }
        Change::Drop { frame } => {
            changed.remove(frame);
            (frame, frame + 1 < frames.len())
        }
        Change::Repeat { frame } => {
            changed.insert(frame, frames[frame].clone());
            (frame + 1, true)
        }
        Change::Swap { frame } => {
            changed.swap(frame, frame + 1);
            (frame, true)
        }
        Change::Cut { frame, at } => {
            changed.truncate(frame + 1);
            changed[frame].truncate(at);
            (frame, at > 0)
        }
    };
    let mut theirs = Sealed::new(Cursor::new(changed.concat()), keys.swapped());
    let (read, err) = read_all(&mut theirs, &sizes(&tc));
    assert_eq!(read, plain[..whole].concat(), "{change:?}");
    assert_eq!(err.is_some(), fails, "{change:?}: {err:?}");
}

/// Any bytes, or a wire sealed with other keys, read as nothing: the reader
/// stops with an error, or finds the wire empty. Its own keys, as it uses
/// them to write, are other keys to read with.
#[hegel::test]
fn what_other_keys_sealed_or_any_bytes_read_as_nothing(tc: TestCase) {
    let ours = secret(&tc);
    let keys = Keys::control(&ours);
    let wire = if tc.draw(gs::booleans()) {
        tc.draw(gs::binary().max_size(3 * FRAME))
    } else {
        let theirs = secret(&tc);
        tc.assume(theirs != ours);
        let other = Keys::control(&theirs);
        let swapped = tc.draw(gs::booleans());
        let mut sealed = Sealed::new(Vec::new(), if swapped { keys } else { other });
        sealed.write_all(&tc.draw(bytes())).unwrap();
        sealed.get_ref().clone()
    };
    let mut theirs = Sealed::new(Cursor::new(wire.clone()), keys);
    let (read, err) = read_all(&mut theirs, &sizes(&tc));
    assert!(read.is_empty(), "{} bytes read", read.len());
    assert_eq!(err.is_none(), wire.is_empty(), "{err:?}");
}
