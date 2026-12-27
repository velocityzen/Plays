use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use super::*;

fn segment(start: f64, duration: f64) -> Segment {
    Segment {
        name: format!("{start}.m4s"),
        version: 0,
        start,
        duration,
        init: Some(Arc::new(b"init".to_vec())),
        bytes: b"media".to_vec(),
        last: false,
    }
}

fn read_all(buffer: &Buffer, at: u64, count: usize) -> Option<(Read, Vec<u8>)> {
    let mut into = vec![0; count];
    let read = buffer.read(at, &mut into)?;
    into.truncate(match read {
        Read::Bytes(bytes) => bytes,
        Read::End | Read::Interrupted => 0,
    });
    Some((read, into))
}

/// A file's bytes put out of order, over each other, read back as one.
#[test]
fn bytes_put_in_any_order_read_back_as_they_are() {
    let buffer = Buffer::new();
    buffer.found_file(File {
        whole: Some(12),
        ranged: true,
    });
    buffer.put_bytes(6, b"ghij");
    buffer.put_bytes(0, b"abc");
    // Over both, touching neither's ends.
    buffer.put_bytes(2, b"CDEFG");
    assert_eq!(
        read_all(&buffer, 0, 12),
        Some((Read::Bytes(10), b"abCDEFGhij".to_vec()))
    );
    assert_eq!(
        read_all(&buffer, 7, 2),
        Some((Read::Bytes(2), b"hi".to_vec()))
    );
    // Touching what's there joins it.
    buffer.put_bytes(10, b"kl");
    assert_eq!(
        read_all(&buffer, 4, 12),
        Some((Read::Bytes(8), b"EFGhijkl".to_vec()))
    );
    // Within what's there, it keeps what's either side.
    buffer.put_bytes(4, b"ef");
    assert_eq!(
        read_all(&buffer, 0, 12),
        Some((Read::Bytes(12), b"abCDefGhijkl".to_vec()))
    );
    assert_eq!(read_all(&buffer, 12, 4), Some((Read::End, Vec::new())));
}

/// Copied for each piece, a stream of 50 MB takes minutes on a busy
/// machine.
#[test]
fn pieces_that_follow_each_other_are_kept_without_copying_those_before() {
    let buffer = Buffer::new();
    let mut moved = 0;
    let mut last = std::ptr::null();
    for piece in 0..4096_u64 {
        buffer.put_bytes(piece * 4, &[piece as u8; 4]);
        let at = buffer.kept().bytes[&0].as_slices().0.as_ptr();
        moved += usize::from(at != last);
        last = at;
    }
    assert!(moved <= 16, "moved {moved} times, more than to grow");
    let (read, bytes) = read_all(&buffer, 4000, 8).unwrap();
    assert_eq!(read, Read::Bytes(8));
    assert_eq!(bytes, [232, 232, 232, 232, 233, 233, 233, 233]);
}

/// Nor is what's kept copied as what's behind it is let go of, a piece at
/// a time: it's hundreds of megabytes of a film.
#[test]
fn what_is_kept_is_not_copied_as_what_is_behind_is_let_go_of() {
    let buffer = Buffer::new();
    let bytes: Vec<u8> = (0..1_000_u32).map(|at| at as u8).collect();
    buffer.put_bytes(0, &bytes);
    let last = |buffer: &Buffer| {
        let kept = buffer.kept();
        let (_, run) = kept.bytes.last_key_value().unwrap();
        std::ptr::from_ref(run.back().unwrap())
    };
    let before = last(&buffer);
    for byte in (100..900).step_by(100) {
        buffer.forget_before(0.0, byte);
        assert_eq!(last(&buffer), before, "from {byte}");
        assert_eq!(buffer.runs().0, [(byte, 1_000)]);
        assert_eq!(buffer.kept().bytes[&byte], &bytes[byte as usize..]);
    }
    // More comes after, and over it.
    buffer.put_bytes(990, &[7; 20]);
    let mut wanted = bytes[800..990].to_vec();
    wanted.extend([7; 20]);
    assert_eq!(read_all(&buffer, 800, 1_000).unwrap().1, wanted);
}

/// Where its decoder reads in two places by turns, as in a file whose
/// sound is far from its pictures, what's from the first on is kept,
/// however far the second is; no longer read, it's let go of.
#[test]
fn what_its_decoder_reads_by_turns_is_kept() {
    let buffer = Buffer::new();
    buffer.put_bytes(0, &[0; 10_000]);
    for turn in 0..50 {
        read_all(&buffer, 1_000 + turn * 10, 10);
        read_all(&buffer, 9_000 + turn * 10, 10);
        buffer.forget_before(0.0, 8_000);
    }
    let (from, _) = buffer.runs().0[0];
    assert!((1_000..=1_490).contains(&from), "from {from}");
    for turn in 50..90 {
        read_all(&buffer, 9_000 + turn * 10, 10);
    }
    buffer.forget_before(0.0, 8_000);
    assert_eq!(buffer.runs().0, [(1_380, 10_000)], "read a while ago");
    for turn in 0..64 {
        read_all(&buffer, 9_000 + turn * 10, 10);
    }
    buffer.forget_before(0.0, 8_000);
    assert_eq!(buffer.runs().0, [(8_000, 10_000)]);
}

/// How far it's decoded is as its decoder says for the last seek, with
/// where it last read to; a seek starts it anew, and what gave nothing
/// isn't waited for. Whoever's told is, once it's something, or nothing.
#[test]
fn how_far_it_is_decoded_is_since_the_last_seek() {
    let buffer = Buffer::new();
    let told = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&told);
    buffer.on_change(Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    let told = || told.swap(0, Ordering::SeqCst);
    let to = |time, byte| Decoded::To(Place { time, byte });
    buffer.put_bytes(0, &[0; 100]);
    // Nothing decodes it.
    buffer.set_decoded_to(0, 1.0);
    assert_eq!((buffer.decoded(), told()), (Decoded::Unknown, 0));
    buffer.set_decodes(true);
    assert_eq!((buffer.decoded(), told()), (Decoded::Nothing, 1));
    read_all(&buffer, 0, 40);
    buffer.set_decoded_to(0, 1.0);
    assert_eq!((buffer.decoded(), told()), (to(1.0, 40), 1));
    read_all(&buffer, 40, 20);
    buffer.set_decoded_to(0, 2.0);
    // Sound a little behind the picture.
    buffer.set_decoded_to(0, 1.9);
    buffer.skip_seek_output(0);
    assert_eq!((buffer.decoded(), told()), (to(2.0, 60), 0), "told once");

    buffer.seek(30.0);
    assert_eq!((buffer.decoded(), told()), (Decoded::Nothing, 1));
    // Of before the seek.
    buffer.set_decoded_to(0, 2.1);
    buffer.skip_seek_output(0);
    assert_eq!((buffer.decoded(), told()), (Decoded::Nothing, 0));
    buffer.skip_seek_output(1);
    assert_eq!((buffer.decoded(), told()), (Decoded::Unknown, 1));
    // It gave something after all.
    buffer.set_decoded_to(1, 30.0);
    assert_eq!(buffer.decoded(), to(30.0, 60));
    // Its decoder stopped.
    buffer.set_decodes(false);
    assert_eq!(buffer.decoded(), Decoded::Unknown);
    buffer.seek(1.0);
    assert_eq!(buffer.decoded(), Decoded::Unknown);
}

/// Where nothing came, a read gets nothing, and its end comes only once
/// it's said.
#[test]
fn where_nothing_came_a_read_gets_nothing() {
    let buffer = Buffer::new();
    // What it is isn't known yet.
    assert_eq!(read_all(&buffer, 0, 4), None);
    buffer.found_file(File {
        whole: None,
        ranged: false,
    });
    buffer.put_bytes(0, b"abcd");
    assert_eq!(read_all(&buffer, 4, 4), None);
    buffer.put_bytes(4, b"");
    assert_eq!(read_all(&buffer, 4, 4), None);
    buffer.stream_ended();
    assert_eq!(read_all(&buffer, 4, 4), Some((Read::End, Vec::new())));
    assert_eq!(
        read_all(&buffer, 1, 2),
        Some((Read::Bytes(2), b"bc".to_vec()))
    );

    // Of a file of 12 bytes, the last is not its end.
    let buffer = Buffer::new();
    buffer.found_file(File {
        whole: Some(12),
        ranged: true,
    });
    assert_eq!(read_all(&buffer, 11, 4), None);
    assert_eq!(read_all(&buffer, 12, 4), Some((Read::End, Vec::new())));
}

/// A read that waits wants what it waits for, and gets it once it comes.
#[test]
fn a_read_that_waits_gets_what_comes() {
    let buffer = Buffer::new();
    buffer.found_file(File {
        whole: Some(100),
        ranged: true,
    });
    buffer.put_bytes(0, b"abcd");
    let reader = {
        let buffer = Arc::clone(&buffer);
        thread::spawn(move || {
            let mut into = [0; 4];
            let read = buffer.wait_read(50, &mut into, 0);
            (read, into)
        })
    };
    buffer.put_bytes(48, b"xyzw");
    assert_eq!(reader.join().unwrap(), (Read::Bytes(2), *b"zw\0\0"));
    assert_eq!(buffer.wanted(), None);
}

/// A read that waits is let go by a seek or a stop, and a read from before
/// a seek reads nothing.
#[test]
fn a_seek_or_a_stop_lets_a_read_go() {
    let buffer = Buffer::new();
    buffer.found_file(File {
        whole: Some(100),
        ranged: true,
    });
    let reader = {
        let buffer = Arc::clone(&buffer);
        thread::spawn(move || buffer.wait_read(50, &mut [0; 4], 0))
    };
    buffer.seek(30.0);
    assert_eq!(reader.join().unwrap(), Read::Interrupted);
    assert_eq!(buffer.sought(), Some(Sought { seeks: 1, to: 30.0 }));
    buffer.put_bytes(0, b"abcd");
    // Read as it was before the seek, nothing is.
    assert_eq!(buffer.wait_read(0, &mut [0; 4], 0), Read::Interrupted);
    assert_eq!(buffer.wait_read(0, &mut [0; 4], 1), Read::Bytes(4));
    assert_eq!(buffer.wanted(), None);

    let segments = Buffer::new();
    let waiter = {
        let segments = Arc::clone(&segments);
        thread::spawn(move || segments.wait_segment_from(0.0, 0))
    };
    segments.stop();
    assert!(waiter.join().unwrap().is_none());
    assert!(segments.stopped());
    segments.put_segment(segment(0.0, 6.0));
    assert!(segments.wait_segment_from(0.0, 0).is_none());
}

/// A read of what isn't there wants it, till it comes, or a seek leaves
/// it.
#[test]
fn a_read_of_what_is_not_there_wants_it() {
    let buffer = Buffer::new();
    buffer.found_file(File {
        whole: Some(1000),
        ranged: true,
    });
    assert_eq!(buffer.wanted(), None);
    assert_eq!(read_all(&buffer, 900, 4), None);
    assert_eq!(buffer.wanted(), Some(900));
    // What comes elsewhere leaves it wanted.
    buffer.put_bytes(0, b"abcd");
    assert_eq!(buffer.wanted(), Some(900));
    buffer.put_bytes(896, b"abcdefgh");
    assert_eq!(buffer.wanted(), None);
    assert_eq!(read_all(&buffer, 900, 4).unwrap().0, Read::Bytes(4));
    assert_eq!(read_all(&buffer, 950, 4), None);
    buffer.seek(10.0);
    assert_eq!(buffer.wanted(), None);
}

/// A segment is found where it plays, or the next one, and segments far
/// behind are let go.
#[test]
fn segments_are_found_by_where_they_play() {
    let buffer = Buffer::new();
    buffer.put_segment(segment(6.0, 6.0));
    buffer.put_segment(segment(12.0, 6.0));
    buffer.put_segment(segment(30.0, 6.0));
    assert_eq!(buffer.wait_kind(), Some(Kind::Segments));
    let start = |at: f64| buffer.segment_from(at).map(|segment| segment.start);
    assert_eq!(start(0.0), Some(6.0));
    assert_eq!(start(6.0), Some(6.0));
    assert_eq!(start(11.9), Some(6.0));
    // Its end is the next's start.
    assert_eq!(start(12.0), Some(12.0));
    assert_eq!(start(18.0), Some(30.0));
    assert_eq!(start(36.0), None);
    // Each is read after its init segment.
    let whole = buffer.segment_from(6.0).unwrap().whole();
    assert_eq!(whole, b"initmedia");
    // One come again is kept as it came last.
    let mut again = segment(12.0, 6.0);
    again.version = 1;
    buffer.put_segment(again);
    assert_eq!(buffer.segment_from(13.0).unwrap().version, 1);
    buffer.forget_before(20.0, 0);
    assert_eq!(start(0.0), Some(30.0));
}

/// A file's bytes before where it plays are let go, in the run they're in
/// too.
#[test]
fn bytes_far_behind_are_let_go() {
    let buffer = Buffer::new();
    buffer.found_file(File {
        whole: Some(100),
        ranged: true,
    });
    buffer.put_bytes(0, b"abcdef");
    buffer.put_bytes(10, b"klmnop");
    buffer.forget_before(0.0, 12);
    assert_eq!(read_all(&buffer, 0, 4), None);
    assert_eq!(read_all(&buffer, 11, 4), None);
    assert_eq!(
        read_all(&buffer, 12, 8),
        Some((Read::Bytes(4), b"mnop".to_vec()))
    );
}

/// The cues are given in their playlist's order, as they came.
#[test]
fn cues_are_kept_in_their_order() {
    let buffer = Buffer::new();
    buffer.put_cues(2, "WEBVTT\n\nc");
    buffer.put_cues(0, "WEBVTT\n\na");
    let cues: Vec<String> = buffer.cues().iter().map(|cues| cues.to_string()).collect();
    assert_eq!(cues, ["WEBVTT\n\na", "WEBVTT\n\nc"]);
}

/// A file's length, as its decoder finds it, is kept, and told.
#[test]
fn a_files_length_is_kept_and_told() {
    let buffer = Buffer::new();
    let told = Arc::new(AtomicUsize::new(0));
    let telling = Arc::clone(&told);
    buffer.on_change(Box::new(move || {
        telling.fetch_add(1, Ordering::Relaxed);
    }));
    assert_eq!(buffer.duration(), None);
    buffer.found_duration(27.4);
    assert_eq!(buffer.duration(), Some(27.4));
    assert_eq!(told.load(Ordering::Relaxed), 1);
}

/// Whoever wants to know is told of each seek, each stop, and bytes the
/// decoder comes to want; not of bytes that come.
#[test]
fn seeks_stops_and_wants_are_told() {
    let buffer = Buffer::new();
    let told = Arc::new(AtomicUsize::new(0));
    let telling = Arc::clone(&told);
    buffer.on_change(Box::new(move || {
        telling.fetch_add(1, Ordering::Relaxed);
    }));
    let told = || told.load(Ordering::Relaxed);
    buffer.found_file(File {
        whole: Some(100),
        ranged: true,
    });
    buffer.put_bytes(0, b"abcd");
    assert_eq!(told(), 0);
    let mut into = [0; 4];
    assert_eq!(buffer.read(50, &mut into), None);
    assert_eq!(told(), 1);
    // Wanted still: not told again.
    assert_eq!(buffer.read(50, &mut into), None);
    assert_eq!(told(), 1);
    buffer.seek(10.0);
    assert_eq!(told(), 2);
    buffer.stop();
    assert_eq!(told(), 3);
}
