use super::*;
use crate::job::tests::tone_in;

/// A stream holding `held` chunks at most, its two halves.
fn holding(held: usize) -> (Arc<Stream>, Sending, Chunks) {
    let stream = Arc::new(Stream::holding(held));
    let (sending, chunks) = channel(Arc::clone(&stream));
    (stream, sending, chunks)
}

/// Once the stream has waited for room `waits` times in all.
fn waited(stream: &Stream, waits: usize) {
    let mut queue = lock(&stream.queue);
    while queue.waits < waits {
        queue = sync::wait(&stream.changed, queue);
    }
}

#[test]
fn a_stream_waits_for_its_device_to_take_what_it_sent() {
    let (stream, sending, mut chunks) = holding(1);
    assert!(send_chunk(&sending, vec![1]));
    thread::scope(|scope| {
        let sent = scope.spawn(|| send_chunk(&sending, vec![2]));
        // It waits while there's no room.
        waited(&stream, 1);
        assert!(!sent.is_finished());
        assert_eq!(chunks.next(), Some(vec![1]));
        assert!(sent.join().unwrap(), "sent once there's room");
    });
    assert_eq!(chunks.next(), Some(vec![2]));
    drop(sending);
    assert_eq!(chunks.next(), None, "ended");
}

#[test]
fn a_stream_stopped_while_its_device_takes_nothing_lets_go_at_once() {
    let (stream, sending, chunks) = holding(1);
    assert!(send_chunk(&sending, vec![1]));
    thread::scope(|scope| {
        let sent = scope.spawn(|| send_chunk(&sending, vec![2]));
        waited(&stream, 1);
        // Woken by it, where it waits for room.
        stream.stop();
        assert!(!sent.join().unwrap());
    });
    assert!(stream.stopped());
    drop(sending);
    assert_eq!(chunks.collect::<Vec<_>>(), [vec![1]]);
}

/// Stopped with room for it, a chunk is still sent, as a device taking
/// all it's sent ends the stream at its next.
#[test]
fn a_stream_stopped_with_room_sends_what_it_made() {
    let (stream, sending, chunks) = holding(2);
    stream.stop();
    assert!(send_chunk(&sending, vec![1]));
    drop(sending);
    assert_eq!(chunks.collect::<Vec<_>>(), [vec![1]]);
}

#[test]
fn a_stream_stopped_while_its_device_takes_nothing_closes_what_makes_it() {
    // Two chunks of it: a batch, and the rest.
    let (media, _) = tone_in(None);
    // A device that takes nothing: room for the first, none for the next.
    let (stream, sending, chunks) = holding(1);
    thread::scope(|scope| {
        let streaming = scope.spawn(|| make_stream(&media, 0.0, &sending).is_ok());
        // Stopped once it's made something and waits for room: stopped
        // before, it would have been stopped opening what makes it, not
        // sending.
        waited(&stream, 1);
        stream.stop();
        assert!(streaming.join().unwrap());
    });
    // The one it had room for, and no more.
    drop(sending);
    assert_eq!(chunks.count(), 1);
}

#[test]
fn a_stream_whose_device_hung_up_ends() {
    let (stream, sending, chunks) = holding(1);
    assert!(send_chunk(&sending, vec![1]));
    drop(chunks);
    assert!(!send_chunk(&sending, vec![2]), "full, then gone");
    assert!(!stream.stopped());
}

/// One whose device hangs up while it waits for room is woken by it.
#[test]
fn a_stream_waiting_for_room_ends_as_its_device_hangs_up() {
    let (stream, sending, chunks) = holding(1);
    assert!(send_chunk(&sending, vec![1]));
    thread::scope(|scope| {
        let sent = scope.spawn(|| send_chunk(&sending, vec![2]));
        waited(&stream, 1);
        drop(chunks);
        assert!(!sent.join().unwrap());
    });
}

/// A stream not made has no chunks, and nothing waits for them.
#[test]
fn chunks_of_none_end_at_once() {
    assert_eq!(Chunks::none().count(), 0);
}

/// Each stream ends as what makes it lets go, and not before.
#[test]
fn a_stream_is_made_till_what_makes_it_lets_go() {
    let (stream, sending, _chunks) = holding(1);
    assert!(!stream.made());
    drop(sending);
    assert!(stream.made());
}
