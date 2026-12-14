//! Answering on the socket. A thread takes each client that connects, a
//! process of this user's, and two more each read what it asks and write
//! what it's told; the app answers on the UI thread, as a key's command
//! runs, in the order asked, but for a command answering once what it
//! started is done, as `app.open` does once its blocks are made: as that
//! comes. Events a client hears go out as they're told, those told before
//! an answer before it. A client that stops reading, with `OUTBOX`
//! lines waiting for it, is cut off rather than kept in memory; one
//! asking faster than the app takes it is read no further while `WAITING`
//! of its lines wait for the app, its writes waiting in turn. Past
//! `MOST_CLIENTS` connected, one more is told why, and shut out. As the
//! app quits, each client is sent what it was told, the windows closing
//! and `app.quit` among it, before its connection closes (`end_on_quit`).
//! A connection ends both ways (`shutdown`), not only closed here: on
//! macOS a process Plays starts as a client connects may have it too, and
//! would keep it open.
//!
//! With control from the command line off in Settings, only files handed
//! over are taken: all else is refused (`allowed`), and turning it off
//! cuts every client off. A Plays not listening, as another answers there
//! or the socket can't be taken, says why in Settings (`NotListening`),
//! and tries again as control is turned on.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::poll_fn;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{App, Global, Task};
use parking_lot::{Condvar, Mutex};
use serde_json::{Value, json};

use super::clock::Clock;
use super::protocol::{self, Ask, Heard, Request};
use super::{Answering, Claimed, Held, Listener};
use crate::api::events::{self, Event, Scope, cues};
use crate::api::{self, Answer, Error, Invocation, Source, Spec, Target, target};
use crate::settings::Settings;

/// How many lines may wait for a client before it's cut off.
const OUTBOX: usize = 1024;

/// How many of a client's lines may wait for the app at once; the next is
/// read once the app takes one.
const WAITING: usize = 64;

/// The longest line a client may send, in bytes; one longer cuts it off.
pub(super) const LONGEST: u64 = 1 << 20;

/// How long to wait before taking the next client, as taking the last
/// failed: with no file descriptors left, say. And how long one shut out
/// may take to be told why.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// How many clients may be connected at once, each with two threads: a
/// script leaking connections takes no more.
#[cfg(not(test))]
const MOST_CLIENTS: usize = 64;
/// As many as a test runs command lines at once, and a few more.
#[cfg(test)]
const MOST_CLIENTS: usize = 8;

/// How often the app, quitting, looks whether each client has been sent
/// all it was told.
const WRITTEN_POLL: Duration = Duration::from_millis(2);

/// A client's number, told with `app.client_connected` and `app.client_left`.
type ClientId = u64;

/// The clients connected, by number.
type Clients = Rc<RefCell<HashMap<ClientId, Client>>>;

/// Why this Plays doesn't listen on its socket, while it doesn't: another
/// answers there, or it can't be taken. For Settings to say.
#[derive(Default)]
pub struct NotListening(pub Option<String>);

impl Global for NotListening {}

/// The socket, as the app answers on it.
struct Socket {
    path: PathBuf,
    /// What the threads tell the app.
    messages: UnboundedSender<Message>,
    /// The last client's number.
    last: Arc<AtomicU64>,
    /// The clients connected, counted.
    seats: Arc<Seats>,
    /// While it's taken: the thread taking clients.
    taken: Option<Taking>,
    /// What waiting for the lock as it closes goes by.
    clock: Clock,
}

/// The thread taking clients, what wakes it to stop, and what says the
/// socket is this Plays'.
struct Taking {
    wake: UnixStream,
    held: Held,
    thread: JoinHandle<()>,
}

impl Socket {
    /// Take the socket, unless another Plays answers there, and each
    /// client connecting: why not, if it isn't taken.
    fn claim(&mut self) -> Option<String> {
        let path = self.path.display();
        let why = match super::claim_waiting(&self.path, super::RUNNING_WAIT, &self.clock) {
            Ok(Claimed::Ours(listener)) => return self.take(listener),
            Ok(Claimed::Running) => "Another Plays answers it.".to_owned(),
            Err(err) => format!("Its socket, {path}, can't be taken: {err}."),
        };
        log::warn!("not listening on {path}: {why}");
        Some(why)
    }

    /// Take each client connecting on `listener`, on a thread of its own:
    /// why not, if it can't.
    fn take(&mut self, listener: Listener) -> Option<String> {
        let Listener { answering, held } = listener;
        let (last, messages) = (Arc::clone(&self.last), self.messages.clone());
        let seats = Arc::clone(&self.seats);
        let taking = UnixStream::pair().and_then(|(wake, woken)| {
            // Not waiting for a client that went before it was taken.
            answering.listener.set_nonblocking(true)?;
            let thread = thread::Builder::new()
                .name("plays-socket".into())
                .spawn(move || accept(&answering, &woken, &last, &seats, &messages))?;
            Ok((wake, thread))
        });
        match taking {
            Ok((wake, thread)) => {
                self.taken = Some(Taking { wake, held, thread });
                None
            }
            Err(err) => {
                log::warn!("can't answer on the socket: {err}");
                super::remove_held(&self.path, &held).ok();
                Some(format!("It can't answer on its socket: {err}."))
            }
        }
    }

    /// Stop taking clients and remove the socket, if it's taken and still
    /// this Plays' there: the thread that took them, which ends once
    /// woken. With the lock held, so another Plays taking the socket as
    /// this one lets go of it keeps it, and finds none running.
    fn close(&mut self) -> Option<JoinHandle<()>> {
        let Taking { wake, held, thread } = self.taken.take()?;
        let looking = super::locked(&self.path, &self.clock);
        // Gone, it wakes the thread to stop.
        drop(wake);
        match &looking {
            Ok(_) => drop(super::remove_held(&self.path, &held)),
            Err(err) => log::debug!("leaving the socket, as its lock can't be taken: {err}"),
        }
        drop(held);
        drop(looking);
        Some(thread)
    }
}

/// The clients connected, counted by the thread taking them.
#[derive(Default)]
struct Seats(AtomicUsize);

impl Seats {
    /// A client's seat, unless `MOST_CLIENTS` have one.
    fn take(self: &Arc<Self>) -> Option<Seat> {
        let free = |taken: usize| (taken < MOST_CLIENTS).then_some(taken + 1);
        self.0
            .try_update(Ordering::SeqCst, Ordering::SeqCst, free)
            .ok()?;
        Some(Seat(Arc::clone(self)))
    }
}

/// A client's seat, given back as its connection's read no more.
struct Seat(Arc<Seats>);

impl Drop for Seat {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What the threads tell the app.
enum Message {
    /// A client connected, how to write to it, and the thread writing.
    Connected(ClientId, Out, JoinHandle<()>),
    /// A line from a client, counted among its waiting till it's taken.
    Line(ClientId, String, Waits),
    /// A client went, or was cut off.
    Left(ClientId),
    /// A command's answer to a client, come once what it started is done.
    Answer(ClientId, Value),
}

/// A client's lines waiting for the app, counted.
#[derive(Default)]
struct Waiting {
    count: Mutex<usize>,
    taken: Condvar,
}

impl Waiting {
    /// Once fewer than `WAITING` lines wait, one more.
    fn wait(self: &Arc<Self>) -> Waits {
        let mut count = self.count.lock();
        self.taken.wait_while(&mut count, |count| *count >= WAITING);
        *count += 1;
        Waits(Arc::clone(self))
    }
}

/// A line waiting for the app, counted till it's let go of.
struct Waits(Arc<Waiting>);

impl Drop for Waits {
    fn drop(&mut self) {
        *self.0.count.lock() -= 1;
        self.0.taken.notify_one();
    }
}

/// What goes out to a client: a line, or the end, once what's before it
/// is written, of its connection.
#[derive(Debug, PartialEq)]
enum Outgoing {
    Line(String),
    End,
}

/// Writing to a client.
#[derive(Clone)]
struct Out {
    lines: SyncSender<Outgoing>,
    stream: Arc<UnixStream>,
}

impl Out {
    /// Send `line`.
    fn send(&self, line: String) {
        self.put(Outgoing::Line(line));
    }

    /// Close the connection once what was sent is written.
    fn end(&self) {
        self.put(Outgoing::End);
    }

    /// Send `outgoing`, or cut the client off if too much waits for it.
    fn put(&self, outgoing: Outgoing) {
        if let Err(TrySendError::Full(_)) = self.lines.try_send(outgoing) {
            log::warn!("cutting off a socket client that isn't reading");
            self.stream.shutdown(Shutdown::Both).ok();
        }
    }
}

/// A client, as the app sees it.
struct Client {
    out: Out,
    /// The events it hears, while it does.
    hearing: Option<Hearing>,
    /// The thread writing to it, which ends once its connection closes.
    writing: JoinHandle<()>,
}

impl Client {
    /// Send what it was told and is still waiting to be, then close its
    /// connection; what's handed back finishes once that's written.
    fn end(self) -> JoinHandle<()> {
        if let Some(hearing) = &self.hearing {
            hearing.send_waiting(&self.out);
        }
        self.out.end();
        self.writing
    }

    /// Send `answer`, after the events told before it.
    fn answer(&self, answer: &Value) {
        if let Some(hearing) = &self.hearing {
            hearing.send_waiting(&self.out);
        }
        self.out.send(answer.to_string());
    }
}

/// The events a client hears, and the task sending each as it's told.
struct Hearing {
    told: Rc<RefCell<UnboundedReceiver<Event>>>,
    /// What tells them, the cues it sets among them.
    to: UnboundedSender<Event>,
    _sending: Task<()>,
}

impl Hearing {
    /// Send those told and still waiting to be, as before an answer: the
    /// events told as its request ran, such as its `app.command_run`, come
    /// first.
    fn send_waiting(&self, out: &Out) {
        while let Ok(event) = self.told.borrow_mut().try_recv() {
            tell(out, &event);
        }
    }
}

/// Send `event` to a client.
fn tell(out: &Out, event: &Event) {
    match serde_json::to_string(event) {
        Ok(line) => out.send(line),
        Err(err) => log::warn!("can't tell {}: {err}", event.name()),
    }
}

/// Answer what clients ask on the socket at `path`, taken as Plays
/// started (`listener`), else now: with control from the command line off,
/// only files handed over. Removed as the app quits.
pub fn serve(path: PathBuf, listener: Option<Listener>, cx: &mut App) {
    let (messages, mut received) = unbounded();
    let mut socket = Socket {
        path,
        messages,
        last: Arc::default(),
        seats: Arc::default(),
        taken: None,
        clock: Clock::System,
    };
    let why = match listener {
        Some(listener) => socket.take(listener),
        None => socket.claim(),
    };
    cx.set_global(NotListening(why));
    let answers = socket.messages.clone();
    let socket = Rc::new(RefCell::new(socket));
    let clients = Clients::default();
    follow_control(&socket, &clients, cx);
    end_on_quit(socket, &clients, cx);
    cx.spawn(async move |cx| {
        while let Some(message) = received.next().await {
            let handled = cx.update(|cx| handle(message, &mut clients.borrow_mut(), &answers, cx));
            if handled.is_err() {
                break;
            }
        }
    })
    .detach();
}

/// As the app quits, tell those listening the windows closing and `app.quit`,
/// send each client what it was told, as nothing else runs then, and
/// close its connection; remove the socket, and wait, as long as quitting
/// does, for what was sent to be written.
fn end_on_quit(socket: Rc<RefCell<Socket>>, clients: &Clients, cx: &mut App) {
    let clients = Rc::clone(clients);
    cx.on_app_quit(move |cx| {
        events::quit(cx);
        let writing: Vec<JoinHandle<()>> = clients
            .borrow_mut()
            .drain()
            .map(|(_, client)| client.end())
            .collect();
        socket.borrow_mut().close();
        let executor = cx.background_executor().clone();
        async move {
            while !writing.iter().all(JoinHandle::is_finished) {
                executor.timer(WRITTEN_POLL).await;
            }
        }
    })
    .detach();
}

/// Whether Settings has control from the command line on.
fn allowed(cx: &App) -> bool {
    cx.try_global::<Settings>()
        .is_some_and(|settings| settings.command_line_control)
}

/// As Settings turns control from the command line off, let go of every
/// client: each hears no more and is told nothing more, its connection
/// closing once what it was sent is written. The socket stays, for files
/// handed over. As it turns it on, take the socket, if this Plays doesn't
/// listen on it.
fn follow_control(socket: &Rc<RefCell<Socket>>, clients: &Clients, cx: &mut App) {
    let socket = Rc::clone(socket);
    let clients = Rc::clone(clients);
    let mut was = allowed(cx);
    cx.observe_global::<Settings>(move |cx| {
        let now = allowed(cx);
        if !was && now && socket.borrow().taken.is_none() {
            let why = socket.borrow_mut().claim();
            cx.set_global(NotListening(why));
        }
        if was && !now {
            // Once what it's answering, if anything, is answered.
            let clients = Rc::clone(&clients);
            cx.defer(move |cx| {
                let gone: Vec<ClientId> = clients.borrow_mut().drain().map(|(id, _)| id).collect();
                for client in gone {
                    events::client_left(client, cx);
                }
            });
        }
        was = now;
    })
    .detach();
}

/// Take each client that connects, numbering them on from `last`, a seat
/// each, until `woken` is written to or its other end goes, or the app
/// stops listening. One of another user's is shut out, and one with no
/// seat left, told why.
fn accept(
    listener: &Answering,
    woken: &UnixStream,
    last: &AtomicU64,
    seats: &Arc<Seats>,
    messages: &UnboundedSender<Message>,
) {
    loop {
        match ready(listener, woken) {
            Ok(true) => {}
            Ok(false) => return,
            Err(err) => {
                log::warn!("can't wait for a socket client: {err}");
                thread::sleep(ACCEPT_PAUSE);
                continue;
            }
        }
        let stream = match listener.listener.accept() {
            // Taken as the listener is, but read and written as it waits.
            Ok((stream, _)) => match stream.set_nonblocking(false) {
                Ok(()) => stream,
                Err(err) => {
                    log::warn!("can't take a socket client: {err}");
                    continue;
                }
            },
            // It went before it was taken.
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => continue,
            Err(err) => {
                log::warn!("can't take a socket client: {err}");
                thread::sleep(ACCEPT_PAUSE);
                continue;
            }
        };
        if !listener.admits(&stream) {
            log::warn!("shutting out a socket client of another user's");
            stream.shutdown(Shutdown::Both).ok();
            continue;
        }
        let Some(seat) = seats.take() else {
            log::warn!("shutting out a socket client: {MOST_CLIENTS} are connected");
            shut_out(&stream);
            continue;
        };
        let client = last.fetch_add(1, Ordering::SeqCst) + 1;
        match connect(client, stream, seat, messages) {
            Ok(()) => {}
            Err(err) if messages.is_closed() => {
                log::debug!("the app has stopped answering on the socket: {err}");
                return;
            }
            Err(err) => log::warn!("can't answer a socket client: {err}"),
        }
    }
}

/// Tell a client there's no seat for it, as an error answering no
/// request, if it takes it in time, and close its connection.
fn shut_out(stream: &UnixStream) {
    let why =
        format!("{MOST_CLIENTS} clients are connected to Plays: one has to go before another can");
    let line = protocol::answer(&Value::Null, Err(Error::failed(why)));
    stream.set_write_timeout(Some(ACCEPT_PAUSE)).ok();
    let mut writing = stream;
    writeln!(writing, "{line}").ok();
    stream.shutdown(Shutdown::Both).ok();
}

/// Whether a client waits on `listener`, waiting till one does: false
/// once `woken` is.
fn ready(listener: &Answering, woken: &UnixStream) -> io::Result<bool> {
    let mut fds = [
        libc::pollfd {
            fd: listener.listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: woken.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    loop {
        // SAFETY: both are open as long as this waits, and `fds` holds
        // the two it says.
        let polled = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if polled >= 0 {
            return Ok(fds[1].revents == 0);
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

/// Start reading what `client` asks and writing what it's told, in its
/// `seat`; one that can't be is shut out, and has left, if the app took
/// it.
fn connect(
    client: ClientId,
    stream: UnixStream,
    seat: Seat,
    messages: &UnboundedSender<Message>,
) -> io::Result<()> {
    let stream = Arc::new(stream);
    let answering = start_answering(client, &stream, seat, messages);
    if answering.is_err() {
        stream.shutdown(Shutdown::Both).ok();
        to_app(messages, Message::Left(client)).ok();
    }
    answering
}

/// The threads reading what `client` asks on `stream` and writing what
/// it's told, started, and the app told it connected: its `seat` given
/// back as it's read no more.
fn start_answering(
    client: ClientId,
    stream: &Arc<UnixStream>,
    seat: Seat,
    messages: &UnboundedSender<Message>,
) -> io::Result<()> {
    let (lines, outgoing) = mpsc::sync_channel(OUTBOX);
    let writing = Arc::clone(stream);
    let writing = thread::Builder::new()
        .name("plays-socket-out".into())
        .spawn(move || write(&writing, &outgoing))?;
    // Before anything it asks.
    let out = Out {
        lines,
        stream: Arc::clone(stream),
    };
    to_app(messages, Message::Connected(client, out, writing))
        .map_err(|_| io::Error::other("the app isn't answering"))?;
    let (reading, messages) = (Arc::clone(stream), messages.clone());
    thread::Builder::new()
        .name("plays-socket-in".into())
        .spawn(move || read(client, &reading, seat, &messages))?;
    Ok(())
}

/// Send what `client` asks, a line at a time, until it goes, while fewer
/// than `WAITING` of its lines wait for the app; then give back its
/// `seat`, before the app hears it left.
fn read(client: ClientId, stream: &UnixStream, seat: Seat, messages: &UnboundedSender<Message>) {
    let mut reader = BufReader::new(stream);
    let waiting = Arc::new(Waiting::default());
    loop {
        let mut line = String::new();
        match (&mut reader).take(LONGEST).read_line(&mut line) {
            Ok(0) => break,
            Ok(read) if read as u64 == LONGEST && !line.ends_with('\n') => {
                log::warn!("cutting off a socket client that sent too long a line");
                break;
            }
            Ok(_) => {
                let line = line.trim_end_matches(['\n', '\r']);
                if !line.trim().is_empty()
                    && to_app(
                        messages,
                        Message::Line(client, line.to_owned(), waiting.wait()),
                    )
                    .is_err()
                {
                    break;
                }
            }
            Err(err) => {
                log::debug!("socket client {client} went: {err}");
                break;
            }
        }
    }
    stream.shutdown(Shutdown::Both).ok();
    drop(seat);
    to_app(messages, Message::Left(client)).ok();
}

/// Tell the app `message`, from a thread of the socket's: waking a test
/// that runs the app.
fn to_app(messages: &UnboundedSender<Message>, message: Message) -> Result<(), ()> {
    let told = messages.unbounded_send(message).map_err(drop);
    #[cfg(test)]
    crate::testing::changed();
    told
}

/// Write each line sent to the client, until it goes, is cut off, or its
/// connection's end is sent; then close it.
fn write(stream: &UnixStream, outgoing: &Receiver<Outgoing>) {
    let mut out = BufWriter::new(stream);
    'writing: while let Ok(first) = outgoing.recv() {
        // Those waiting too, before flushing.
        for next in std::iter::once(first).chain(outgoing.try_iter()) {
            let Outgoing::Line(line) = next else {
                out.flush().ok();
                break 'writing;
            };
            if writeln!(out, "{line}").is_err() {
                break 'writing;
            }
        }
        if out.flush().is_err() {
            break;
        }
    }
    stream.shutdown(Shutdown::Both).ok();
}

/// Do what a thread tells; an answer that comes later is told to
/// `answers`, as a thread tells.
fn handle(
    message: Message,
    clients: &mut HashMap<ClientId, Client>,
    answers: &UnboundedSender<Message>,
    cx: &mut App,
) {
    match message {
        Message::Connected(client, out, writing) => {
            let connected = Client {
                out,
                hearing: None,
                writing,
            };
            clients.insert(client, connected);
            events::client_connected(client, cx);
        }
        Message::Line(id, line, _taken) => {
            let Some(client) = clients.get_mut(&id) else {
                return;
            };
            let answer = match protocol::read(&line) {
                Ok(Request { id: asked, ask }) => match answer(id, ask, client, cx) {
                    Answer::Now(done) => protocol::answer(&asked, done),
                    Answer::Later(done) => {
                        let answers = answers.clone();
                        cx.spawn(async move |_| {
                            let answer = protocol::answer(&asked, done.await);
                            answers.unbounded_send(Message::Answer(id, answer)).ok();
                        })
                        .detach();
                        return;
                    }
                },
                Err((asked, why)) => protocol::bad_request(&asked, &why),
            };
            client.answer(&answer);
        }
        Message::Answer(id, answer) => {
            // What the command did, told first.
            events::look(cx);
            if let Some(client) = clients.get(&id) {
                client.answer(&answer);
            }
        }
        Message::Left(client) => {
            if clients.remove(&client).is_some() {
                events::client_left(client, cx);
            }
        }
    }
}

/// What `ask` comes back with, for `client`, numbered `id`: now, or once
/// the command it calls has done what it started.
fn answer(id: ClientId, ask: Ask, client: &mut Client, cx: &mut App) -> Answer {
    if !matches!(ask, Ask::HandOver { .. }) && !allowed(cx) {
        return Answer::Now(Err(Error::command_line_off()));
    }
    let done = match ask {
        Ask::Hello => Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id(),
            "client_id": id,
        })),
        Ask::Call {
            command,
            args,
            target,
        } => {
            let invocation = Invocation {
                command,
                args,
                target,
                source: Source::Cli,
            };
            return api::run_answered(invocation, cx);
        }
        Ask::Commands => Ok(api::by_id().into_iter().map(Spec::describe).collect()),
        Ask::Describe { command } => api::find(&command)
            .map(Spec::describe)
            .ok_or(Error::NoSuchCommand { command }),
        Ask::Subscribe { scope, positions } => subscribe(&scope, positions, client, cx),
        Ask::Unsubscribe => {
            client.hearing = None;
            Ok(Value::Null)
        }
        Ask::Cue { name } => cue(&name, client, cx),
        Ask::HandOver { urls } => hand_over(urls, cx),
    };
    Answer::Now(done)
}

/// Send `client` the events `heard` names from now on, in place of those
/// it heard: positions too with `positions`. Hands back the id of the
/// window named, as names change.
fn subscribe(
    heard: &Heard,
    positions: bool,
    client: &mut Client,
    cx: &mut App,
) -> Result<Value, Error> {
    let (scope, answer) = match heard {
        Heard::App => (Scope::App, Value::Null),
        Heard::All => (Scope::All, Value::Null),
        Heard::Window(name) => {
            let named = Target {
                window: Some(name.clone()),
                block: None,
            };
            let id = target::read(target::window(&named, cx)?, cx)?.id();
            (Scope::Window(id), json!({"window": id.to_string()}))
        }
    };
    let (to, told) = unbounded();
    events::listen_into(scope, positions, to.clone(), cx);
    if let Some(hearing) = &client.hearing {
        cues::hand_over(&hearing.to, &to, cx);
    }
    let told = Rc::new(RefCell::new(told));
    let out = client.out.clone();
    let heard = Rc::clone(&told);
    let sending = cx.spawn(async move |_| {
        while let Some(event) = poll_fn(|cx| heard.borrow_mut().poll_next_unpin(cx)).await {
            tell(&out, &event);
        }
    });
    client.hearing = Some(Hearing {
        told,
        to,
        _sending: sending,
    });
    Ok(answer)
}

/// Tell `client` once the block its cue `name` names reaches it, among the
/// events it hears (`cues::cue`).
fn cue(name: &str, client: &Client, cx: &mut App) -> Result<Value, Error> {
    let Some(hearing) = &client.hearing else {
        return Err(Error::failed(format!(
            "{name}: subscribe before setting a cue"
        )));
    };
    cues::cue(name, &hearing.to, cx)
}

/// Open `urls`, handed over by a Plays started with them, as files opened
/// from Finder are, and come to the front, in front of the terminal they
/// may have come from; with none, bring the window in front forward, or
/// open one.
fn hand_over(urls: Vec<String>, cx: &mut App) -> Result<Value, Error> {
    let invocation = if !urls.is_empty() {
        Invocation::new("app.open").with_args(json!({"urls": urls}))
    } else if let Some(window) = target::front_window(cx) {
        Invocation::new("window.focus").in_window(target::read(window, cx)?.id().to_string())
    } else {
        Invocation::new("window.new")
    };
    let done = api::run(invocation.from(Source::Cli), cx);
    cx.activate(true);
    done
}

#[cfg(test)]
#[path = "tests/server.rs"]
mod tests;
