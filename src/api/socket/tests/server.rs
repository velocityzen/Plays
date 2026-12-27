use std::path::Path;

use futures::channel::mpsc::TryRecvError;

use super::*;
use crate::api::socket::tests::{Talking, once_free};

/// The next message told the app, waiting for it as long as it takes:
/// none once nothing can tell it more.
fn next(told: &mut UnboundedReceiver<Message>) -> Option<Message> {
    loop {
        let seen = crate::testing::changes();
        match told.try_recv() {
            Ok(message) => return Some(message),
            Err(TryRecvError::Closed) => return None,
            Err(TryRecvError::Empty) => crate::testing::wait_for_change(seen),
        }
    }
}

/// The socket at `path`, as the app has it before it's taken, waiting by
/// `clock`; and what it tells the app.
fn socket_at(path: &Path, clock: &Clock) -> (Socket, UnboundedReceiver<Message>) {
    let (messages, told) = unbounded();
    let socket = Socket {
        path: path.to_owned(),
        messages,
        last: Arc::default(),
        seats: Arc::default(),
        taken: None,
        clock: clock.clone(),
    };
    (socket, told)
}

#[test]
fn a_client_with_too_much_waiting_for_it_is_cut_off() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let (lines, waiting) = mpsc::sync_channel(1);
    let out = Out {
        lines,
        stream: Arc::new(ours),
    };
    theirs.set_nonblocking(true).unwrap();
    let mut read = String::new();
    let open = |read: &mut String| BufReader::new(&theirs).read_line(read);

    out.send("one".into());
    let err = open(&mut read).expect_err("nothing written yet");
    assert_eq!(err.kind(), io::ErrorKind::WouldBlock, "still connected");
    out.send("two".into());
    assert_eq!(
        waiting.try_iter().collect::<Vec<_>>(),
        [Outgoing::Line("one".into())]
    );
    assert_eq!(open(&mut read).unwrap(), 0, "cut off");
}

#[test]
fn a_client_asking_faster_than_the_app_takes_it_is_read_no_further() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let (messages, mut told) = unbounded();
    let seat = Arc::<Seats>::default().take().unwrap();
    let reading = thread::spawn(move || read(1, &ours, seat, &messages));
    for asked in 0..WAITING + 2 {
        writeln!(theirs, "{asked}").unwrap();
    }
    let waiting: Vec<_> = (0..WAITING).map(|_| next(&mut told).unwrap()).collect();
    assert!(told.try_recv().is_err(), "none more while those wait");
    drop(waiting);
    for asked in WAITING..WAITING + 2 {
        let Some(Message::Line(1, line, _)) = next(&mut told) else {
            panic!("line {asked}, read once the app takes those")
        };
        assert_eq!(line, asked.to_string());
    }
    drop(theirs);
    reading.join().unwrap();
    assert!(matches!(next(&mut told), Some(Message::Left(1))));
}

#[test]
fn a_client_sent_the_end_is_written_what_came_before_then_its_connection_closes() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let (lines, outgoing) = mpsc::sync_channel(OUTBOX);
    let out = Out {
        lines,
        stream: Arc::new(ours),
    };
    out.send("one".into());
    out.send("two".into());
    out.end();
    out.send("after".into());
    let stream = Arc::clone(&out.stream);
    let writing = thread::spawn(move || write(&stream, &outgoing));
    writing.join().unwrap();

    let mut written = String::new();
    BufReader::new(&theirs)
        .read_to_string(&mut written)
        .unwrap();
    assert_eq!(written, "one\ntwo\n", "then the end, and nothing after");
    assert!(
        out.lines.try_send(Outgoing::End).is_err(),
        "no longer written"
    );
}

/// Closing waits for another Plays looking at the socket, so one taking
/// it as this one lets go of it keeps it.
#[test]
fn closing_the_socket_waits_for_a_plays_looking_at_it() {
    let path = crate::api::socket::tests::socket("close-turn");
    let clock = Clock::stepped();
    let (mut socket, _told) = socket_at(&path, &clock);
    assert_eq!(socket.claim(), None, "taken");
    let lock = std::fs::File::open(path.with_file_name(super::super::LOCK)).unwrap();
    lock.lock().unwrap();
    let closing = Talking::start(move || socket.close().map(JoinHandle::join));
    clock.waited_on();
    assert!(!closing.ended(), "it waits its turn");
    assert!(path.exists(), "the socket left till then");
    lock.unlock().unwrap();
    clock.step_out(|| closing.ended());
    assert!(closing.join().is_some_and(|ended| ended.is_ok()));
    assert!(!path.exists(), "then removed");
}

/// Closing waits no longer than it may for another Plays holding the lock,
/// stopped as it took it, say: the socket's left for the next Plays to
/// take over, as one a Plays that crashed left.
#[test]
fn closing_waits_no_longer_than_it_may_for_a_plays_holding_the_lock() {
    let path = crate::api::socket::tests::socket("close-stopped");
    let clock = Clock::stepped();
    let (mut socket, _told) = socket_at(&path, &clock);
    assert_eq!(socket.claim(), None, "taken");
    let lock = std::fs::File::open(path.with_file_name(super::super::LOCK)).unwrap();
    lock.lock().unwrap();
    let closing = Talking::start(move || socket.close());
    clock.step_out(|| closing.ended());
    let taking = closing.join().expect("it was taken");
    assert_eq!(
        clock.stepped_by(),
        super::super::LOCK_WAIT,
        "it waited that long"
    );
    taking.join().unwrap();
    assert!(path.exists(), "the socket left");
    drop(lock);
    assert!(
        matches!(super::super::claim(&path), Ok(Claimed::Ours(_))),
        "taken over by the next Plays"
    );
}

#[test]
fn closing_the_socket_stops_the_thread_taking_clients() {
    let path = crate::api::socket::tests::socket("close");
    let (mut socket, _told) = socket_at(&path, &Clock::stepped());
    assert_eq!(socket.claim(), None, "taken");
    // So that closing, by a clock that stands still, has nothing to wait for.
    once_free(&path, super::super::LOCK);
    // Not connecting, which would wake the thread itself.
    assert!(path.exists(), "taken");
    let taking = socket.close().expect("it was taken");
    taking.join().expect("the thread taking clients ends");
    assert!(!path.exists(), "removed");
    assert!(socket.close().is_none(), "nothing more to close");
    assert!(
        matches!(super::super::claim(&path), Ok(Claimed::Ours(_))),
        "left to the next Plays"
    );
}

/// Another socket put where this Plays' was, as by one that took it over:
/// closing leaves it there, connecting to nothing to stop.
#[test]
fn closing_leaves_a_socket_another_put_there() {
    let path = crate::api::socket::tests::socket("close-theirs");
    let (mut socket, _told) = socket_at(&path, &Clock::stepped());
    assert_eq!(socket.claim(), None, "taken");
    // So that closing, by a clock that stands still, has nothing to wait for.
    once_free(&path, super::super::LOCK);
    std::fs::remove_file(&path).unwrap();
    let theirs = std::os::unix::net::UnixListener::bind(&path).unwrap();
    theirs.set_nonblocking(true).unwrap();
    let taking = socket.close().expect("it was taken");
    taking.join().expect("the thread taking clients ends");
    let none = theirs.accept().unwrap_err();
    assert_eq!(none.kind(), io::ErrorKind::WouldBlock, "nothing connected");
    assert!(path.exists(), "theirs left");
    let _client = UnixStream::connect(&path).unwrap();
    assert!(theirs.accept().is_ok(), "and answering");
}

#[test]
fn a_client_of_another_users_is_shut_out() {
    let path = crate::api::socket::tests::socket("strangers");
    let Ok(Claimed::Ours(mut listener)) = super::super::claim(&path) else {
        panic!("taking the socket")
    };
    let user = listener.answering.user;
    // As though another user's Plays answered, this test a process of a
    // user other than its.
    listener.answering.user = user.wrapping_add(1);
    let taking = |listener: Listener| {
        let (messages, told) = unbounded();
        let (wake, woken) = UnixStream::pair().unwrap();
        let thread = thread::spawn(move || {
            let seats = Arc::default();
            accept(
                &listener.answering,
                &woken,
                &AtomicU64::new(0),
                &seats,
                &messages,
            );
            listener
        });
        (told, move || {
            drop(wake);
            thread.join().unwrap()
        })
    };
    let (mut told, stop) = taking(listener);
    let mut refused = UnixStream::connect(&path).unwrap();
    assert_eq!(refused.read(&mut [0; 8]).unwrap(), 0, "shut out");
    let mut listener = stop();
    assert!(told.try_recv().is_err(), "the app isn't told of it");

    listener.answering.user = user;
    let (mut told, stop) = taking(listener);
    let _admitted = UnixStream::connect(&path).unwrap();
    let connected = next(&mut told);
    assert!(
        matches!(connected, Some(Message::Connected(1, ..))),
        "one of this user's is answered"
    );
    stop();
}

/// Past the most clients connected at once, one more is told why and shut
/// out, the app told nothing of it; one going gives its seat to the next.
#[test]
fn a_client_past_the_most_connected_is_told_why_and_shut_out() {
    let path = crate::api::socket::tests::socket("most-clients");
    let Ok(Claimed::Ours(listener)) = super::super::claim(&path) else {
        panic!("taking the socket")
    };
    let (messages, mut told) = unbounded();
    let (wake, woken) = UnixStream::pair().unwrap();
    let taking = thread::spawn(move || {
        let seats = Arc::default();
        accept(
            &listener.answering,
            &woken,
            &AtomicU64::new(0),
            &seats,
            &messages,
        );
    });
    // What the app would keep of each, so it's written to till it goes.
    let mut kept = Vec::new();
    let mut connected = |told: &mut UnboundedReceiver<Message>| match next(told) {
        Some(Message::Connected(client, out, writing)) => {
            kept.push((out, writing));
            Some(client)
        }
        _ => None,
    };
    let mut seated: Vec<_> = (1..=MAX_CLIENTS as u64)
        .map(|n| {
            let client = UnixStream::connect(&path).unwrap();
            assert_eq!(connected(&mut told), Some(n), "seated");
            client
        })
        .collect();

    let mut refused = BufReader::new(UnixStream::connect(&path).unwrap());
    let mut line = String::new();
    refused.read_line(&mut line).unwrap();
    let said: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(said["id"], Value::Null);
    assert_eq!(said["error"], "failed");
    let why = said["message"].as_str().unwrap();
    assert!(why.contains(&format!("{MAX_CLIENTS} clients")), "{why}");
    assert_eq!(refused.read_line(&mut line).unwrap(), 0, "shut out");
    assert!(told.try_recv().is_err(), "the app isn't told of it");
    use crate::api::socket::client;
    match client::Client::connect(&path).unwrap().hello() {
        Err(client::Failure::Command(Error::Failed { message })) => {
            assert!(
                message.contains(&format!("{MAX_CLIENTS} clients")),
                "{message}"
            );
        }
        other => panic!("the command line told {other:?}"),
    }

    seated.pop().unwrap().shutdown(Shutdown::Both).unwrap();
    assert!(
        matches!(next(&mut told), Some(Message::Left(_))),
        "one went"
    );
    let _next = UnixStream::connect(&path).unwrap();
    let next = MAX_CLIENTS as u64 + 1;
    assert_eq!(connected(&mut told), Some(next), "its seat taken");
    drop(wake);
    taking.join().unwrap();
}

#[gpui::test]
fn app_open_answers_once_its_blocks_are_made_after_their_events(cx: &mut gpui::TestAppContext) {
    use crate::api::socket::client;
    use crate::api::socket::tests::{serving, talk};

    let (path, window, mut cx) = serving("opened", cx);
    let clip = crate::testing::fixture("clip.mp4");
    let clip = clip.display().to_string();
    let empty = crate::files::test_folder("open-nothing");
    std::fs::create_dir_all(&empty).unwrap();
    let empty = empty.display().to_string();
    let (opened, heard, none) = talk(&mut cx, move || {
        let mut client = client::Client::connect(&path).unwrap();
        client.subscribe(Heard::All, false).unwrap();
        let both = json!({"urls": [clip, clip]});
        let opened = client.call("app.open", both, Target::default()).unwrap();
        let heard: Vec<(String, Value)> = (0..client.events_waiting())
            .map(|_| client.next_event().unwrap())
            .collect();
        let nothing = json!({"urls": [empty]});
        let none = client.call("app.open", nothing, Target::default());
        (opened, heard, none.unwrap())
    });
    let (id, blocks) = window
        .read_with(&cx, |player_window, cx| {
            let blocks = player_window.all_blocks().into_iter();
            let blocks: Vec<String> = blocks.map(|view| view.read(cx).id().to_string()).collect();
            (player_window.id().to_string(), blocks)
        })
        .unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(opened, json!({"window": id, "blocks": blocks}));
    let created: Vec<&Value> = heard
        .iter()
        .filter(|(kind, _)| kind == "block.created")
        .map(|(_, payload)| &payload["block_id"])
        .collect();
    assert_eq!(json!(created), json!(blocks), "each told before the answer");
    assert_eq!(none, json!({"window": id, "blocks": []}), "nothing found");
}
