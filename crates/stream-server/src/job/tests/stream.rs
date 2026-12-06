use std::time::Instant;

use super::*;
use crate::job::tests::tone_in;

#[test]
fn a_stream_waits_for_its_device_to_take_what_it_sent() {
    let (sender, receiver) = sync_channel(1);
    sender.send(vec![1]).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let sending = thread::spawn({
        let stop = Arc::clone(&stop);
        move || send_chunk(&sender, vec![2], &stop)
    });
    thread::sleep(Duration::from_millis(100));
    assert!(!sending.is_finished(), "waits while there's no room");
    assert_eq!(receiver.recv().unwrap(), [1]);
    assert!(sending.join().unwrap(), "sent once there's room");
    assert_eq!(receiver.recv().unwrap(), [2]);
}

#[test]
fn a_stream_stopped_while_its_device_takes_nothing_lets_go_at_once() {
    let (sender, receiver) = sync_channel(1);
    sender.send(vec![1]).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let sending = thread::spawn({
        let stop = Arc::clone(&stop);
        move || send_chunk(&sender, vec![2], &stop)
    });
    thread::sleep(Duration::from_millis(100));
    stop.store(true, Ordering::Relaxed);
    let stopped = Instant::now();
    while !sending.is_finished() {
        assert!(stopped.elapsed() < Duration::from_secs(2), "still waiting");
        thread::sleep(STREAM_WAIT);
    }
    assert!(!sending.join().unwrap());
    assert_eq!(receiver.try_iter().collect::<Vec<_>>(), [vec![1]]);
}

#[test]
fn a_stream_stopped_while_its_device_takes_nothing_closes_what_makes_it() {
    let (media, _) = tone_in(None);
    let media = Arc::new(media);
    // A device that takes nothing: no room for what's made.
    let (sender, receiver) = sync_channel(0);
    let stop = Arc::new(AtomicBool::new(false));
    let streaming = thread::spawn({
        let stop = Arc::clone(&stop);
        move || make_stream(&media, 0.0, &stop, &sender).is_ok()
    });
    // Stopped once it's made something, as slow as the machine is to
    // open what makes it, and then takes nothing more: stopped before, it
    // would have been stopped opening it, not sending.
    assert!(
        receiver.recv_timeout(Duration::from_secs(10)).is_ok(),
        "it makes something"
    );
    stop.store(true, Ordering::Relaxed);
    let stopped = Instant::now();
    while !streaming.is_finished() {
        assert!(
            stopped.elapsed() < Duration::from_secs(5),
            "still making it"
        );
        thread::sleep(STREAM_WAIT);
    }
    assert!(streaming.join().unwrap());
}

#[test]
fn a_stream_whose_device_hung_up_ends() {
    let (sender, receiver) = sync_channel(1);
    let stop = AtomicBool::new(false);
    assert!(send_chunk(&sender, vec![1], &stop));
    drop(receiver);
    assert!(!send_chunk(&sender, vec![2], &stop), "full, then gone");
}
