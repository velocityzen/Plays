use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{Is, PICTURE, film_keeping, is, micros, rest};
use super::*;

/// Where `all` has the packet to read after a seek to `seconds`: the
/// picture's last keyframe by then, or the first from then on.
fn keyframe(all: &[Is], seconds: f64, after: bool) -> Option<usize> {
    let is_key = |is: &Is| is.0 == PICTURE && is.2;
    if after {
        all.iter().position(|is| is_key(is) && is.1 >= seconds)
    } else {
        all.iter().rposition(|is| is_key(is) && is.1 <= seconds)
    }
}

#[hegel::test]
fn reads_and_seeks_in_any_order_give_the_files_packets(tc: TestCase) {
    let again = Arc::new(AtomicUsize::new(0));
    let all = rest(&mut film_keeping(MAX_KEPT, &again));
    // From one packet to all of them.
    let max_kept = tc.draw(gs::integers::<usize>().max_value(400_000));
    let mut whole = film_keeping(max_kept, &again);
    let mut at = 0;
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(8)) {
        let seconds = tc.draw(gs::integers::<i32>().min_value(-500).max_value(5000));
        let seconds = f64::from(seconds) / 1000.0;
        let after = tc.draw(gs::booleans());
        let due = keyframe(&all, seconds, after);
        if after && due.is_some() {
            whole.seek_after(micros(seconds)).unwrap();
            at = due.unwrap();
        } else {
            if after {
                let err = whole.seek_after(micros(seconds)).unwrap_err();
                assert_eq!(err, ffmpeg::Error::Eof);
            }
            whole.seek_before(micros(seconds), None).unwrap();
            at = keyframe(&all, seconds, false).unwrap_or(0);
        }
        for _ in 0..tc.draw(gs::integers::<usize>().max_value(150)) {
            match whole.read() {
                Ok(packet) => assert_eq!(is(&packet), all[at], "packet {at}"),
                Err(err) => {
                    assert_eq!((err, at), (ffmpeg::Error::Eof, all.len()));
                    break;
                }
            }
            at += 1;
        }
        let kept: usize = whole.kept.iter().map(|p| p.size() + PACKET_COST).sum();
        assert_eq!(whole.bytes, kept);
        // More than that only of what is still to be read.
        assert!(kept <= max_kept || whole.first + 1 >= whole.at, "{kept}");
    }
    let whole_file: usize = all.iter().map(|is| is.3 + PACKET_COST).sum();
    if max_kept >= whole_file {
        assert_eq!(again.load(Ordering::Relaxed), 0, "all of it is kept");
    }
    assert_eq!(rest(&mut whole), all[at..]);
}
