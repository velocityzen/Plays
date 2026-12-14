//! The socket: taking it, or finding a Plays there, or one gone; only
//! files handed over while control from the command line is off; what a
//! client asks and
//! what comes back; files handed over by a Plays started with them; events
//! heard; and starting Plays when none answers. Each
//! client runs on a thread of its own, as another process would, while
//! the test runs the app.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use socket2::{Domain, SockAddr, Socket, Type};

use super::client::{self, Client, Failure};
use super::clock::Clock;
use super::protocol::{Ask, Heard};
use super::server::LONGEST;
use super::*;
use crate::api::{self, Error, Invocation, Target};
use crate::files::{self, permissions_hold_here};
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture, wait_until};
use crate::ui::theme::layout::WINDOW_SIZE;

/// A socket of a test's own, in a folder not made yet, and removed as the
/// test ends, pass or fail. Short: a socket's path has room for about a
/// hundred bytes.
pub(crate) fn socket(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("plays-{name}-{}", std::process::id()));
    files::gone_as_test_ends(folder).join(NAME)
}

/// The folders the tests in `text` name for `socket` or `serving`.
fn folders_named(text: &str) -> Vec<&str> {
    ["socket(\"", "serving(\""]
        .into_iter()
        .flat_map(|call| {
            text.match_indices(call).filter_map(move |(at, _)| {
                let rest = &text[at + call.len()..];
                rest.find('"').map(|end| &rest[..end])
            })
        })
        .collect()
}

#[test]
fn each_test_has_a_socket_folder_of_its_own() {
    assert_eq!(
        folders_named(r#"socket("a"); serving("b", cx); socket(name)"#),
        ["a", "b"]
    );
    let mut named = Vec::new();
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).unwrap();
                named.extend(folders_named(&text).into_iter().map(str::to_owned));
            }
        }
    }
    assert!(named.len() > 40, "{named:?}");
    let mut seen = HashSet::new();
    let twice: Vec<&String> = named.iter().filter(|name| !seen.insert(*name)).collect();
    assert!(
        twice.is_empty(),
        "two tests in one folder at once: {twice:?}"
    );
}

#[test]
fn a_tests_folders_are_removed_as_it_ends() {
    let made = thread::spawn(|| {
        let open = socket("made");
        let shut = socket("shut");
        for path in [&open, &shut] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let folder = shut.parent().unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o000)).unwrap();
        [open, shut]
    })
    .join()
    .unwrap();
    for path in made {
        let folder = path.parent().unwrap();
        assert!(!folder.exists(), "{} left", folder.display());
    }
}

/// Another Plays, listening at a socket: this test binary, running only
/// `listen_as_another_process`. Dropped, it's killed, as one that crashed:
/// gone without removing its socket. A process of its own, as that Plays
/// would be: on macOS a socket is made, and only then kept from processes
/// started after, so one another test starts between the two has it too,
/// and keeps it listening after this process drops its own.
struct OtherPlays(Child);

impl OtherPlays {
    fn listening_at(path: &Path) -> Self {
        let mut plays = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "--nocapture",
                "api::socket::tests::listen_as_another_process",
            ])
            .env("PLAYS_LISTEN", path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let said = BufReader::new(plays.stdout.take().unwrap());
        let listening = said
            .lines()
            .map_while(Result::ok)
            .any(|line| line == LISTENING);
        let plays = Self(plays);
        assert!(listening, "the other Plays takes the socket");
        plays
    }
}

impl Drop for OtherPlays {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// What `listen_as_another_process` says once it listens.
const LISTENING: &str = "listening";

/// Started as another process by `OtherPlays`: takes the socket at
/// `PLAYS_LISTEN`, says so, and holds it until it's killed, or what
/// started it goes. Passes by itself.
#[test]
#[ignore = "started as another process by OtherPlays"]
fn listen_as_another_process() {
    let Some(path) = std::env::var_os("PLAYS_LISTEN") else {
        return;
    };
    let Ok(Claimed::Ours(_listener)) = claim(Path::new(&path)) else {
        panic!("taking the socket")
    };
    println!("{LISTENING}");
    io::stdin().read_to_end(&mut Vec::new()).ok();
}

/// The app, with its first window in front, answering on a socket of its
/// own, with control from the command line on.
pub(crate) fn serving(
    name: &str,
    cx: &mut TestAppContext,
) -> (PathBuf, PlayerWindowHandle, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    let path = socket(name);
    TestAppContext::update(&cx, |cx| serve(path.clone(), None, cx));
    allow_control(&mut cx, true);
    (path, window, cx)
}

/// Turn control from the command line on or off, as Settings does.
pub(crate) fn allow_control(cx: &mut TestAppContext, on: bool) {
    cx.update(|cx| Settings::update(cx, Save::Later, |s| s.command_line_control = on));
    cx.run_until_parked();
}

/// Run the app until `done`, as long as that takes: looking again each
/// time another thread says it changed something (`testing::changed`), a
/// client's among them, never at a time.
pub(crate) fn drive(cx: &mut TestAppContext, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    testing::until(|| {
        cx.run_until_parked();
        done(cx)
    });
}

/// A client talking on a thread of its own, as another process would:
/// it says it changed something as it ends, however it ends.
pub(crate) struct Talking<T> {
    thread: thread::JoinHandle<T>,
    ended: Arc<AtomicBool>,
}

impl<T: Send + 'static> Talking<T> {
    /// `talk`, started.
    pub(crate) fn start(talk: impl FnOnce() -> T + Send + 'static) -> Self {
        let ended = Arc::new(AtomicBool::new(false));
        let ends = Ends(Arc::clone(&ended));
        let thread = thread::spawn(move || {
            let _ends = ends;
            talk()
        });
        Self { thread, ended }
    }

    /// Whether it has ended.
    pub(crate) fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }

    /// What it came to, once it has ended.
    pub(crate) fn join(self) -> T {
        self.thread.join().expect("the client")
    }
}

/// Dropped as a client's thread ends: says so, as a change.
struct Ends(Arc<AtomicBool>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
        testing::changed();
    }
}

/// Run `talk` on a thread of its own, as another process would, while
/// the app answers it; what it came to.
pub(crate) fn talk<T: Send + 'static>(
    cx: &mut TestAppContext,
    talk: impl FnOnce() -> T + Send + 'static,
) -> T {
    let talking = Talking::start(talk);
    drive(cx, |_| talking.ended());
    talking.join()
}

/// Listen on a thread of its own: `listen` subscribes, and the test goes
/// on once it has, then hears what it hears; what it heard.
fn listening<T: Send + 'static>(
    cx: &mut TestAppContext,
    path: &Path,
    listen: impl FnOnce(&mut Client) -> T + Send + 'static,
    heard: impl FnOnce(&mut Client) -> Vec<(String, Value)> + Send + 'static,
) -> (T, Talking<Vec<(String, Value)>>) {
    let path = path.to_owned();
    let (subscribed, answered) = mpsc::channel();
    let hearing = Talking::start(move || {
        let mut client = Client::connect(&path).expect("connecting");
        subscribed.send(listen(&mut client)).ok();
        testing::changed();
        heard(&mut client)
    });
    let mut answer = None;
    drive(cx, |_| {
        answer = answered.try_recv().ok();
        answer.is_some()
    });
    (answer.expect("its answer"), hearing)
}

/// The events heard until one of `last`'s kind.
fn until(client: &mut Client, last: &str) -> Vec<(String, Value)> {
    let mut heard = Vec::new();
    loop {
        let event = client.next_event().expect("an event");
        let done = event.0 == last;
        heard.push(event);
        if done {
            return heard;
        }
    }
}

fn kinds(heard: &[(String, Value)]) -> Vec<&str> {
    heard.iter().map(|(kind, _)| kind.as_str()).collect()
}

fn window_id(window: PlayerWindowHandle, cx: &VisualTestContext) -> String {
    window
        .read_with(cx, |player_window, _| player_window.id().to_string())
        .unwrap()
}

fn in_window(name: &str) -> Target {
    Target {
        window: Some(name.into()),
        block: None,
    }
}

/// Its exit status and what it says.
fn said(failure: Failure) -> (u8, String) {
    (failure.exit_status(), failure.to_string())
}

#[test]
fn takes_the_socket_in_a_folder_only_this_user_can_open() {
    let path = socket("fresh");
    let Ok(Claimed::Ours(_listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    assert_eq!(mode(&path), 0o600);
    assert!(UnixStream::connect(&path).is_ok(), "it listens");
}

#[test]
fn the_socket_is_bound_aside_then_linked_where_it_goes() {
    let path = socket("aside");
    let Ok(Claimed::Ours(listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    let folder = path.parent().unwrap();
    let bound = listener.answering.listener.local_addr().unwrap();
    let bound = bound.as_pathname().expect("bound at a path");
    assert_eq!(bound.file_name(), Some(BOUND.as_ref()));
    let aside = bound.parent().unwrap();
    assert_eq!(aside.parent(), Some(folder), "beside it");
    assert!(!aside.exists(), "and gone");
    let mut left: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, [LOCK, RUNNING, NAME].map(OsString::from));
    assert!(
        UnixStream::connect(&path).is_ok(),
        "it listens where it goes"
    );
}

#[test]
fn a_name_taken_beside_the_socket_is_passed_over() {
    let path = socket("names");
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder.join("taken")).unwrap();
    let mut names = ["taken", "free"].into_iter();
    let aside = Aside::made_as(folder, || names.next().unwrap().to_owned()).unwrap();
    assert_eq!(aside.0, folder.join("free"));
    let mode = fs::metadata(&aside.0).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "only this user opens it");
    drop(aside);
    assert!(!folder.join("free").exists(), "removed as it's dropped");
    assert!(folder.join("taken").exists(), "what was there left");

    let mut asked = 0;
    let err = Aside::made_as(folder, || {
        asked += 1;
        "taken".to_owned()
    })
    .err()
    .expect("none free");
    assert_eq!(asked, NAMES, "a few tried");
    assert!(err.to_string().starts_with("no name free"), "{err}");
}

#[test]
fn finds_a_plays_answering_there_and_leaves_its_socket_be() {
    let path = socket("running");
    let Ok(Claimed::Ours(_listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    assert!(matches!(claim(&path), Ok(Claimed::Running)));
    assert!(
        UnixStream::connect(&path).is_ok(),
        "the first still listens"
    );
}

#[test]
fn a_plays_gone_leaves_the_socket_to_the_next() {
    let path = socket("next");
    let Ok(Claimed::Ours(first)) = claim(&path) else {
        panic!("taking the socket")
    };
    assert!(matches!(claim(&path), Ok(Claimed::Running)));
    drop(first);
    let Ok(Claimed::Ours(_next)) = claim(&path) else {
        panic!("taken once the first is gone")
    };
    assert!(UnixStream::connect(&path).is_ok(), "the next listens there");
}

/// `claim_waiting` for `path`, `wait` long, on a thread of its own, by a
/// stepped clock: the clock, and the claim.
fn claiming(path: &Path, wait: Duration) -> (Clock, Talking<io::Result<Claimed>>) {
    let (clock, path) = (Clock::stepped(), path.to_owned());
    let by = clock.clone();
    (
        clock,
        Talking::start(move || claim_waiting(&path, wait, &by)),
    )
}

/// A process a Plays was starting as it went has a copy of what it had
/// open, its lock among them, till it runs its program: a moment, which
/// the next waits for, trying again in a moment. Giving up after
/// `RUNNING_WAIT` is the next test's.
#[test]
fn a_plays_gone_as_it_started_a_program_leaves_the_socket_to_the_next() {
    let path = socket("starting");
    let Ok(Claimed::Ours(first)) = claim(&path) else {
        panic!("taking the socket")
    };
    let copy = first.held._running.try_clone().unwrap();
    drop(first);
    // So that it waits for the copy alone.
    once_free(&path, LOCK);
    let (clock, next) = claiming(&path, RUNNING_WAIT);
    assert_eq!(clock.waited_on(), clock.started() + LOCK_POLL, "it waits");
    drop(copy);
    once_free(&path, RUNNING);
    clock.step_out(|| next.ended());
    let Ok(Claimed::Ours(_next)) = next.join() else {
        panic!("taken once the copy is let go of")
    };
    assert_eq!(clock.stepped_by(), LOCK_POLL, "at its next try");
    assert!(UnixStream::connect(&path).is_ok(), "the next listens there");
}

/// Once the lock `name` beside the socket at `path` is free, as long as
/// that takes. Let go of as it's closed, a lock is held a moment more by
/// a program another test starts as it's open, till that program's start
/// closes its copy.
fn once_free(path: &Path, name: &str) {
    let lock = held_open(&folder(path).join(name)).unwrap();
    lock.lock().unwrap();
    lock.unlock().unwrap();
}

#[test]
fn a_lock_held_past_the_wait_is_a_plays_running() {
    let path = socket("held-past");
    let Ok(Claimed::Ours(first)) = claim(&path) else {
        panic!("taking the socket")
    };
    let copy = first.held._running.try_clone().unwrap();
    drop(first);
    once_free(&path, LOCK);
    let (clock, asked) = claiming(&path, RUNNING_WAIT);
    clock.step_out(|| asked.ended());
    assert!(matches!(asked.join(), Ok(Claimed::Running)));
    assert_eq!(clock.stepped_by(), RUNNING_WAIT, "waited for it first");
    drop(copy);
    once_free(&path, LOCK);
    once_free(&path, RUNNING);
    let (clock, next) = claiming(&path, RUNNING_WAIT);
    clock.step_out(|| next.ended());
    let Ok(Claimed::Ours(_next)) = next.join() else {
        panic!("taken once it's let go of")
    };
    assert_eq!(clock.stepped_by(), Duration::ZERO, "at once");
}

/// A socket at `path` that nothing answers on: bound and never listening,
/// so no copy of it answers either. One that listened, dropped, still
/// answers wherever a program started meanwhile took a copy of it, for as
/// long as that program runs, and other tests start programs.
fn unanswered(path: &Path) {
    let socket = Socket::new(Domain::UNIX, Type::STREAM, None).unwrap();
    socket.bind(&SockAddr::unix(path).unwrap()).unwrap();
}

/// A Plays running, holding the lock, that doesn't answer, as one whose
/// clients fill what it can take: it still runs, and keeps its socket.
#[test]
fn a_plays_running_that_doesnt_answer_isnt_taken_over() {
    let path = socket("busy");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let running = held_open(&path.with_file_name(RUNNING)).unwrap();
    running.lock().unwrap();
    unanswered(&path);
    let refused = UnixStream::connect(&path).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::ConnectionRefused);
    let left = fs::symlink_metadata(&path).unwrap().ino();

    assert!(matches!(claim(&path), Ok(Claimed::Running)));
    assert_eq!(fs::symlink_metadata(&path).unwrap().ino(), left, "kept");
    assert!(UnixStream::connect(&path).is_err(), "not taken over");
    running.unlock().unwrap();
    let Ok(Claimed::Ours(_listener)) = claim(&path) else {
        panic!("taken over once it's gone")
    };
    assert!(UnixStream::connect(&path).is_ok(), "this one listens there");
}

#[test]
fn a_socket_left_by_a_plays_that_crashed_is_taken_over() {
    let path = socket("stale");
    // Crashed: gone without removing it.
    drop(OtherPlays::listening_at(&path));
    assert!(path.exists());
    assert!(UnixStream::connect(&path).is_err(), "no one answers there");

    let Ok(Claimed::Ours(_listener)) = claim(&path) else {
        panic!("taking it over")
    };
    assert!(UnixStream::connect(&path).is_ok(), "this one listens there");
}

#[test]
fn what_isnt_a_socket_is_left_where_the_socket_would_be() {
    let path = socket("file");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "mine").unwrap();
    assert!(claim(&path).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
}

#[test]
fn only_a_socket_is_removed() {
    let path = socket("removed");
    let Ok(Claimed::Ours(listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    drop(listener);
    remove(&path).unwrap();
    assert!(!path.exists());
    remove(&path).expect("nothing there to remove");

    fs::write(&path, "mine").unwrap();
    let err = remove(&path).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
}

#[test]
fn tests_run_alone_without_a_socket() {
    assert_eq!(path(), None);
    assert!(matches!(
        start(&[OsString::from("/media/film.mkv")]),
        Start::Runs(None)
    ));
}

#[test]
fn a_socket_named_in_the_environment_is_taken_there() {
    let named = |name: &str| path_named(Some(name.into()));
    assert_eq!(
        named("/run/other/plays.sock"),
        Some("/run/other/plays.sock".into())
    );
    assert_eq!(named(""), None, "an empty one names none");
    assert_eq!(path_named(None), None);
}

#[test]
fn two_plays_starting_at_once_take_the_socket_in_turn() {
    let path = socket("turns");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Another, looking.
    let lock = fs::File::create(path.with_file_name(LOCK)).unwrap();
    lock.lock().unwrap();
    let (clock, claimed) = claiming(&path, RUNNING_WAIT);
    clock.waited_on();
    assert!(!claimed.ended(), "it waits its turn");
    lock.unlock().unwrap();
    clock.step_out(|| claimed.ended());
    assert!(matches!(claimed.join(), Ok(Claimed::Ours(_))));
    assert_eq!(clock.stepped_by(), LOCK_POLL, "at its next try");
}

#[test]
fn a_folder_others_can_write_in_isnt_used() {
    let path = socket("shared");
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o777)).unwrap();
    let err = claim(&path).err().expect("refused");
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert!(
        err.to_string().ends_with("isn't this user's alone"),
        "{err}"
    );
    assert!(!path.exists(), "nothing taken there");
    assert!(!path.with_file_name(LOCK).exists(), "nor its lock");
}

#[test]
fn a_folder_of_this_users_others_can_only_read_is_used_as_it_is() {
    let path = socket("readable");
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
    let Ok(Claimed::Ours(_listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(folder), 0o755, "as it was");
    assert_eq!(mode(&path), 0o600, "no one else connects");
}

#[test]
fn another_users_folder_isnt_used() {
    if !permissions_hold_here() {
        return;
    }
    let path = Path::new("/usr/plays-test.sock");
    let err = claim(path).err().expect("refused");
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(err.to_string(), "/usr isn't this user's alone");
    assert!(!path.exists());
}

/// The lock beside the socket at `path`, made and held, as by another
/// Plays taking the socket.
fn held_by_another(path: &Path) -> fs::File {
    made_private(folder(path)).unwrap();
    let lock = held_open(&path.with_file_name(LOCK)).unwrap();
    lock.lock().unwrap();
    lock
}

/// Another Plays holding the lock is waited for as it takes the socket,
/// but one holding it longer than it takes, stopped, say, no longer: the
/// socket isn't taken, and why is said.
#[test]
fn a_plays_holding_the_lock_is_waited_for_but_not_for_ever() {
    let path = socket("lock-held");
    let lock = held_by_another(&path);
    let (clock, claimed) = claiming(&path, RUNNING_WAIT);
    clock.step_out(|| claimed.ended());
    let Err(err) = claimed.join() else {
        panic!("taken while another held the lock")
    };
    assert_eq!(err.kind(), io::ErrorKind::TimedOut, "{err}");
    assert!(err.to_string().contains(LOCK), "{err}");
    assert_eq!(clock.stepped_by(), LOCK_WAIT, "waited that long");
    assert!(!path.exists(), "not taken");

    // Let go of halfway, as it waits to look again.
    let (clock, claimed) = claiming(&path, RUNNING_WAIT);
    while clock.waited_on() <= clock.started() + LOCK_WAIT / 2 {
        clock.step_to(clock.waited_on());
    }
    lock.unlock().unwrap();
    clock.step_out(|| claimed.ended());
    assert!(
        matches!(claimed.join(), Ok(Claimed::Ours(_))),
        "taken once let go"
    );
    assert_eq!(
        clock.stepped_by(),
        LOCK_WAIT / 2 + LOCK_POLL,
        "taken as it looked again"
    );
}

#[test]
fn a_lock_that_is_a_link_isnt_followed() {
    let path = socket("linked");
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    let elsewhere = folder.join("mine");
    fs::write(&elsewhere, "mine").unwrap();
    std::os::unix::fs::symlink(&elsewhere, path.with_file_name(LOCK)).unwrap();
    assert!(claim(&path).is_err());
    assert_eq!(
        fs::read_to_string(&elsewhere).unwrap(),
        "mine",
        "not emptied"
    );
    assert!(!path.exists());
}

#[test]
fn a_folder_that_is_a_link_isnt_followed() {
    let path = socket("linked-folder");
    let real = path.parent().unwrap();
    fs::create_dir_all(real).unwrap();
    fs::set_permissions(real, fs::Permissions::from_mode(0o700)).unwrap();
    // This user's own folder, but where the link goes its maker could
    // change.
    let link = real.join("link");
    std::os::unix::fs::symlink(real, &link).unwrap();
    let err = claim(&link.join(NAME)).err().expect("refused");
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(
        err.to_string(),
        format!("{} isn't this user's alone", link.display())
    );
    assert!(!path.exists(), "nothing taken where it goes");
    assert!(!path.with_file_name(LOCK).exists(), "nor its lock");
}

#[test]
fn a_client_tells_another_users_plays_nothing() {
    let path = socket("theirs");
    let Ok(Claimed::Ours(_listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    let user = this_user();
    // As though another user's Plays answered there, through a folder
    // they could change.
    let err = client::connected(&path, user.wrapping_add(1)).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(
        err.to_string(),
        format!("another user's Plays answers at {}", path.display())
    );
    assert!(client::connected(&path, user).is_ok(), "this user's is");
}

/// A Plays of the test's own at `path`, answering one client with
/// `lines`, as they come, once it asks; then it goes.
fn answering(path: &Path, lines: &'static [&'static str]) -> thread::JoinHandle<()> {
    let Ok(Claimed::Ours(listener)) = claim(path) else {
        panic!("taking the socket")
    };
    thread::spawn(move || {
        let (stream, _) = listener.answering.listener.accept().unwrap();
        let mut asked = String::new();
        BufReader::new(&stream).read_line(&mut asked).unwrap();
        for line in lines {
            writeln!(&stream, "{line}").unwrap();
        }
    })
}

#[test]
fn a_client_passes_over_other_answers_and_keeps_the_events_that_come_first() {
    let path = socket("others");
    let plays = answering(
        &path,
        &[
            r#"{"id": 99, "result": "stale"}"#,
            r#"{"type": "block.playback.playing", "payload": {"block_id": "1"}}"#,
            r#"{"id": 1, "result": "hello"}"#,
            r#"{"type": "block.playback.paused", "payload": null}"#,
        ],
    );
    let mut client = Client::connect(&path).unwrap();
    assert_eq!(client.request(Ask::Hello).unwrap(), "hello");
    assert_eq!(client.events_waiting(), 1);
    plays.join().unwrap();
    assert_eq!(
        client.next_event().unwrap(),
        ("block.playback.playing".into(), json!({"block_id": "1"}))
    );
    assert_eq!(
        client.next_event().unwrap(),
        ("block.playback.paused".into(), Value::Null)
    );
    assert_eq!(
        said(client.next_event().unwrap_err()),
        (4, "Plays closed the connection".into()),
        "it went"
    );
}

#[test]
fn an_event_half_read_by_the_time_given_is_read_whole_the_next_time() {
    let path = socket("halves");
    let Ok(Claimed::Ours(listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    let (go_on, told) = mpsc::channel();
    let (half, wrote) = mpsc::channel();
    let plays = thread::spawn(move || {
        let (stream, _) = listener.answering.listener.accept().unwrap();
        let mut asked = String::new();
        BufReader::new(&stream).read_line(&mut asked).unwrap();
        writeln!(&stream, r#"{{"id": 1, "result": "hello"}}"#).unwrap();
        write!(&stream, r#"{{"type": "block.playback.ended", "pay"#).unwrap();
        half.send(()).unwrap();
        told.recv().unwrap();
        writeln!(&stream, r#"load": {{"block_id": "1"}}}}"#).unwrap();
    });
    let clock = Clock::stepped();
    let mut client = Client::connect_by(&path, clock.clone()).unwrap();
    client.request(Ask::Hello).unwrap();
    wrote.recv().unwrap();
    let soon = clock.after(Duration::from_millis(100));
    // Stepped to its time once it waits, the half there to read first.
    let stepping = clock.clone();
    let stepping = thread::spawn(move || stepping.step_to(stepping.waited_on()));
    assert_eq!(
        client.next_event_by(Some(soon)).unwrap(),
        None,
        "half by then"
    );
    stepping.join().unwrap();
    assert_eq!(clock.now(), soon);
    go_on.send(()).unwrap();
    assert_eq!(
        client.next_event_by(None).unwrap(),
        Some(("block.playback.ended".into(), json!({"block_id": "1"})))
    );
    plays.join().unwrap();
}

#[test]
fn a_request_unanswered_in_time_may_still_be_done() {
    let path = socket("slow");
    let Ok(Claimed::Ours(listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    let clock = Clock::stepped();
    let mut client = Client::connect_by(&path, clock.clone()).unwrap();
    // Taken, and never answered.
    let _taken = listener.answering.listener.accept().unwrap();
    let asking = Talking::start(move || client.hello().map_err(said));
    clock.step_out(|| asking.ended());
    assert_eq!(
        asking.join().unwrap_err(),
        (
            6,
            "Plays didn't answer in time: it may still do what was asked".into()
        )
    );
    assert_eq!(
        clock.stepped_by(),
        client::ANSWER_WAIT,
        "it waited that long"
    );
}

#[test]
fn a_plays_started_from_the_command_line_is_opened_as_the_app_its_in() {
    let app = Path::new("/Applications/Plays.app/Contents/MacOS/plays");
    let socket = std::ffi::OsStr::new("/tmp/elsewhere/plays.sock");
    let opened = |program, socket| {
        client::opening(program, socket).map(|open: Command| {
            let args = open
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned());
            (open.get_program().to_owned(), args.collect::<Vec<_>>())
        })
    };
    if cfg!(target_os = "macos") {
        assert_eq!(
            opened(app, Some(socket)),
            Some((
                "open".into(),
                vec![
                    "-n".into(),
                    "-g".into(),
                    "-a".into(),
                    "/Applications/Plays.app".into(),
                    "--env".into(),
                    "PLAYS_SOCKET=/tmp/elsewhere/plays.sock".into(),
                ]
            ))
        );
        let opened_plain = opened(app, None).unwrap().1;
        assert_eq!(opened_plain, ["-n", "-g", "-a", "/Applications/Plays.app"]);
    } else {
        assert_eq!(opened(app, Some(socket)), None, "macOS's alone");
    }
    let built = Path::new("/Users/me/plays/target/debug/plays");
    assert_eq!(
        opened(built, Some(socket)),
        None,
        "not in an app: run as is"
    );
}

#[test]
fn a_plays_going_without_an_answer_closed_the_connection() {
    let path = socket("gone");
    let plays = answering(&path, &[]);
    let gone = Client::connect(&path).unwrap().request(Ask::Hello);
    plays.join().unwrap();
    assert_eq!(
        said(gone.unwrap_err()),
        (4, "Plays closed the connection".into())
    );
}

#[gpui::test]
fn a_call_comes_back_with_its_result_or_why_not(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("calls", cx);
    let id = window_id(window, &cx);
    let activations = cx.app_activations();

    let (hello, listed, renamed, wrong) = talk(&mut cx, move || {
        let mut client = Client::connect(&path).unwrap();
        let hello = client.request(Ask::Hello).unwrap();
        let listed = client.call("window.ls", Value::Null, Target::default());
        let renamed = client.call("window.rename", json!({"label": "Films"}), in_window("1"));
        let wrong = [
            client.call("window.dance", Value::Null, Target::default()),
            client.call("window.rename", json!({"label": 7}), Target::default()),
            client.call("window.focus", Value::Null, in_window("Attic")),
        ]
        .map(|failed| said(failed.unwrap_err()));
        (hello, listed.unwrap(), renamed.unwrap(), wrong)
    });

    assert_eq!(
        hello,
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id(),
            "client_id": 1,
        })
    );
    assert_eq!(listed[0]["id"], json!(id));
    assert_eq!(renamed, Value::Null);
    let label = window.read_with(&cx, |player_window, _| {
        player_window.label().map(str::to_owned)
    });
    assert_eq!(label.unwrap().as_deref(), Some("Films"), "it ran");
    let [none, bad, missing] = wrong;
    assert_eq!(none, (1, "no command window.dance".to_owned()));
    assert_eq!(bad.0, 2, "{}", bad.1);
    assert!(bad.1.starts_with("window.rename: "), "{}", bad.1);
    assert_eq!(missing, (3, "no window Attic".to_owned()));
    assert_eq!(
        cx.app_activations(),
        activations,
        "Plays stays behind the terminal"
    );
}

/// The number of the client connecting at `path`, or why none could.
fn numbered(cx: &mut TestAppContext, path: &Path) -> Result<Value, (u8, String)> {
    let path = path.to_owned();
    talk(cx, move || {
        let mut client = Client::connect(&path).map_err(|err| said(err.into()))?;
        let hello = client.hello().map_err(said)?;
        Ok(hello["client_id"].clone())
    })
}

/// What asking each thing but to open files comes to: those refused.
fn refusals(cx: &mut TestAppContext, path: &Path) -> Vec<(u8, String)> {
    let path = path.to_owned();
    talk(cx, move || {
        let mut client = Client::connect(&path).expect("connecting");
        let call = Ask::Call {
            command: "window.new".into(),
            args: Value::Null,
            target: Target::default(),
        };
        let subscribe = Ask::Subscribe {
            scope: Heard::All,
            positions: false,
        };
        let describe = Ask::Describe {
            command: "window.ls".into(),
        };
        [
            Ask::Hello,
            call,
            Ask::Commands,
            describe,
            subscribe,
            Ask::Unsubscribe,
            Ask::Cue {
                name: "block.2.position@1s".into(),
            },
        ]
        .into_iter()
        .filter_map(|ask| client.request(ask).err().map(said))
        .collect()
    })
}

/// What a command line hears with control from it off.
fn off() -> (u8, String) {
    said(Failure::Command(Error::command_line_off()))
}

/// Whether `window` comes to play the clip, and it alone.
fn plays_the_clip(cx: &mut VisualTestContext, window: PlayerWindowHandle) -> bool {
    let clip = fixture("clip.mp4").display().to_string();
    wait_until(cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                let files = player_window.players();
                files.len() == 1 && files[0].read(cx).summary()["file"] == clip
            })
            .unwrap()
    })
}

#[gpui::test]
fn with_control_off_the_socket_takes_only_files_handed_over(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let path = socket("control-off");
    TestAppContext::update(&cx, |cx| serve(path.clone(), None, cx));
    cx.run_until_parked();
    assert!(
        !Settings::default().command_line_control,
        "off until Settings turns it on"
    );
    assert_eq!(refusals(&mut cx, &path), vec![off(); 7], "all but files");
    let handing = path.clone();
    let handed = talk(&mut cx, move || {
        let clip = OsString::from("tests/fixtures/clip.mp4");
        client::hand_over(&handing, &[clip]).map_err(said)
    });
    assert_eq!(handed, Ok(()));
    assert!(plays_the_clip(&mut cx, window), "handed over, it opens");

    allow_control(&mut cx, true);
    assert_eq!(
        numbered(&mut cx, &path),
        Ok(json!(3)),
        "answered as it's on"
    );
    allow_control(&mut cx, false);
    assert!(path.exists(), "kept as it's off, for files");
    assert_eq!(numbered(&mut cx, &path), Err(off()));
}

#[gpui::test]
fn a_socket_taken_as_plays_starts_is_answered_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    allow_control(&mut cx, true);
    let path = socket("started-on");
    let Start::Runs(listener @ Some(_)) = start_at(Some(path.clone()), &[]) else {
        panic!("taking the socket")
    };
    TestAppContext::update(&cx, |cx| serve(path.clone(), listener, cx));
    assert_eq!(numbered(&mut cx, &path), Ok(json!(1)));
    allow_control(&mut cx, false);
    assert_eq!(numbered(&mut cx, &path), Err(off()), "refused as it's off");
}

#[gpui::test]
fn a_socket_another_plays_answers_on_is_left_to_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let path = socket("left-to-it");
    let Ok(Claimed::Ours(_theirs)) = claim(&path) else {
        panic!("taking the socket")
    };
    TestAppContext::update(&cx, |cx| serve(path.clone(), None, cx));
    allow_control(&mut cx, true);
    allow_control(&mut cx, false);
    cx.quit();
    assert!(
        path.exists(),
        "as control is turned on and off, and the app quits"
    );
}

#[gpui::test]
fn a_plays_not_listening_says_why_and_tries_again_as_control_is_turned_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let path = socket("not-listening");
    let theirs = OtherPlays::listening_at(&path);
    TestAppContext::update(&cx, |cx| serve(path.clone(), None, cx));
    let why = |cx: &VisualTestContext| cx.read(|cx| cx.global::<NotListening>().0.clone());
    assert_eq!(why(&cx).as_deref(), Some("Another Plays answers it."));
    // Gone, as one that crashed: its socket left.
    drop(theirs);
    allow_control(&mut cx, true);
    assert_eq!(why(&cx), None, "taken as control is turned on");
    assert_eq!(numbered(&mut cx, &path), Ok(json!(1)));
}

#[gpui::test]
fn turning_control_off_cuts_off_whoever_is_connected(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("control-cut", cx);
    let (_, hearing) = listening(
        &mut cx,
        &path,
        |client| client.subscribe(Heard::All, false).unwrap(),
        |client| loop {
            if let Err(failure) = client.next_event() {
                let (status, _) = said(failure);
                return vec![("cut off".to_owned(), json!(status))];
            }
        },
    );
    allow_control(&mut cx, false);
    // Its connection ends.
    drive(&mut cx, |_| hearing.ended());
    assert_eq!(
        hearing.join(),
        [("cut off".to_owned(), json!(4))],
        "as if Plays went"
    );
    assert_eq!(numbered(&mut cx, &path), Err(off()), "nor taken on again");
}

#[gpui::test]
fn commands_are_listed_and_described(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("listed", cx);
    let (commands, described, none) = talk(&mut cx, move || {
        let mut client = Client::connect(&path).unwrap();
        let describe = |client: &mut Client, command: &str| {
            client.request(Ask::Describe {
                command: command.into(),
            })
        };
        (
            client.request(Ask::Commands).unwrap(),
            describe(&mut client, "window.ls").unwrap(),
            said(describe(&mut client, "window.dance").unwrap_err()),
        )
    });
    let by_id: Vec<Value> = api::by_id().into_iter().map(api::Spec::describe).collect();
    assert_eq!(commands, Value::from(by_id), "every command, by id");
    assert_eq!(described, api::find("window.ls").unwrap().describe());
    assert_eq!(none, (1, "no command window.dance".to_owned()));
}

#[gpui::test]
fn a_request_it_cant_read_is_answered_so_and_the_client_goes_on(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("unread", cx);
    let answers = talk(&mut cx, move || {
        let stream = UnixStream::connect(&path).unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let mut ask = |line: &str| {
            writeln!(&stream, "{line}").unwrap();
            let answer = lines.next().expect("an answer").unwrap();
            serde_json::from_str::<Value>(&answer).unwrap()
        };
        [
            ask("nonsense"),
            ask(r#"{"id": 7, "method": "dance"}"#),
            // Blank lines aren't asking anything.
            ask("\n \r\n{\"id\": 8, \"method\": \"hello\"}"),
        ]
    });
    let [nonsense, dance, hello] = answers;
    assert_eq!(nonsense["id"], Value::Null);
    assert_eq!(nonsense["error"], "bad_request");
    assert_eq!(dance["id"], 7);
    assert_eq!(dance["error"], "bad_request");
    assert!(
        dance["message"].as_str().unwrap().contains("dance"),
        "{dance}"
    );
    assert_eq!(hello["id"], 8);
    assert_eq!(hello["result"]["client_id"], 1);
}

#[gpui::test]
fn a_client_sending_too_long_a_line_is_cut_off(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("long", cx);
    let sending = path.clone();
    let answer = talk(&mut cx, move || {
        let mut stream = UnixStream::connect(&sending).unwrap();
        let line = vec![b'{'; usize::try_from(LONGEST).unwrap() + 1];
        // It may be cut off before all of it is written.
        stream.write_all(&line).ok();
        let mut answer = String::new();
        BufReader::new(&stream).read_line(&mut answer).ok();
        answer
    });
    assert_eq!(answer, "", "it's cut off without an answer");

    let hello = talk(&mut cx, move || {
        Client::connect(&path).unwrap().request(Ask::Hello).unwrap()
    });
    assert_eq!(hello["client_id"], 2, "others are answered");
}

#[gpui::test]
fn a_plays_started_with_files_hands_them_to_the_one_running(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("handover", cx);
    let activations = cx.app_activations();
    let handed = talk(&mut cx, move || {
        let relative = OsString::from("tests/fixtures/clip.mp4");
        client::hand_over(&path, &[relative]).map_err(said)
    });
    assert_eq!(handed, Ok(()));

    let clip = fixture("clip.mp4").display().to_string();
    let open = wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                let files = player_window.players();
                files.len() == 1 && files[0].read(cx).summary()["file"] == clip
            })
            .unwrap()
    });
    assert!(open, "it opens in the window in front, by its full path");
    assert_eq!(
        cx.app_activations(),
        activations + 1,
        "Plays comes to the front"
    );
}

/// A file whose name isn't UTF-8, handed over, opens by that name whole,
/// not one like it.
#[gpui::test]
fn a_file_whose_name_isnt_utf8_is_handed_over_whole(cx: &mut TestAppContext) {
    use std::os::unix::ffi::OsStringExt;
    let (path, window, mut cx) = serving("handover-bytes", cx);
    let name = b"tests/fixtures/clip\xff.mp4".to_vec();
    let file = std::env::current_dir()
        .unwrap()
        .join(OsString::from_vec(name.clone()));
    let handed = talk(&mut cx, move || {
        client::hand_over(&path, &[OsString::from_vec(name)]).map_err(said)
    });
    assert_eq!(handed, Ok(()));
    let opened = files::address(&file);
    assert!(opened.starts_with("file:///"), "{opened}");
    let open = wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                let files = player_window.players();
                files.len() == 1 && files[0].read(cx).summary()["file"] == opened.as_str()
            })
            .unwrap()
    });
    assert!(open, "it opens by its name whole");
}

/// Started as another process by the test after it, as `plays ARGS`
/// would be: hands what `PLAYS_HAND_OVER` lists, a line each, to the Plays
/// answering at `PLAYS_SOCKET`, and exits with the status, as `main` does.
/// Passes by itself.
#[test]
#[ignore = "started as another process by the test after it"]
fn hand_over_as_another_process() {
    let (Some(path), Some(args)) = (
        std::env::var_os("PLAYS_SOCKET"),
        std::env::var("PLAYS_HAND_OVER").ok(),
    ) else {
        return;
    };
    let args: Vec<OsString> = args.lines().map(OsString::from).collect();
    match start_at(Some(path.into()), &args) {
        Start::HandedOver(status) => std::process::exit(status.into()),
        Start::Runs(_) => std::process::exit(99),
    }
}

/// How another Plays started as `plays ARGS`, with the one at `path`
/// running, exits: as this test binary, running only
/// `hand_over_as_another_process`.
fn another_plays(cx: &mut TestAppContext, path: &Path, args: &[&str]) -> Option<i32> {
    let mut plays = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "api::socket::tests::hand_over_as_another_process",
        ])
        .env("PLAYS_SOCKET", path)
        .env("PLAYS_HAND_OVER", args.join("\n"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut exited = None;
    let done = wait_until(cx, |_| {
        exited = plays.try_wait().unwrap();
        exited.is_some()
    });
    assert!(done, "the other Plays exited");
    exited.unwrap().code()
}

#[gpui::test]
fn another_plays_started_with_files_hands_them_over_and_exits(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("process", cx);
    assert_eq!(
        another_plays(&mut cx, &path, &["tests/fixtures/clip.mp4"]),
        Some(0)
    );
    let clip = fixture("clip.mp4").display().to_string();
    let open = wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                let files = player_window.players();
                files.len() == 1 && files[0].read(cx).summary()["file"] == clip
            })
            .unwrap()
    });
    assert!(open, "the file opens in this one");

    let refused = another_plays(&mut cx, &path, &["gopher://192.0.2.1/a.mkv"]);
    assert_eq!(refused, Some(2), "with the status for what it can't open");
}

#[test]
fn a_plays_starting_with_none_running_takes_the_socket() {
    let path = socket("first");
    let Start::Runs(Some(_listener)) = start_at(Some(path.clone()), &[]) else {
        panic!("taking the socket")
    };
    assert!(UnixStream::connect(&path).is_ok());
    let in_the_way = socket("in-the-way");
    fs::create_dir_all(&in_the_way).unwrap();
    assert!(
        matches!(start_at(Some(in_the_way), &[]), Start::Runs(None)),
        "with something else there, it runs without one"
    );
}

#[gpui::test]
fn with_control_off_another_plays_started_with_files_hands_them_over_too(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let path = socket("process-off");
    let Start::Runs(listener @ Some(_)) = start_at(Some(path.clone()), &[]) else {
        panic!("taking the socket")
    };
    TestAppContext::update(&cx, |cx| serve(path.clone(), listener, cx));
    assert_eq!(
        another_plays(&mut cx, &path, &["tests/fixtures/clip.mp4"]),
        Some(0),
        "and exits: one Plays runs"
    );
    assert!(
        plays_the_clip(&mut cx, window),
        "the file opens in this one"
    );
}

#[gpui::test]
fn files_are_handed_over_by_their_full_paths_and_streams_as_given(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("addresses", cx);
    TestAppContext::update(&cx, api::intercept);
    let handed = talk(&mut cx, move || {
        let args = [
            "tests/fixtures/clip.mp4",
            "/media/film.mkv",
            "https://192.0.2.1/live.m3u8",
        ]
        .map(OsString::from);
        client::hand_over(&path, &args).map_err(said)
    });
    assert_eq!(handed, Ok(()));
    let urls = json!([
        fixture("clip.mp4").display().to_string(),
        "/media/film.mkv",
        "https://192.0.2.1/live.m3u8",
    ]);
    assert_eq!(
        TestAppContext::update(&cx, api::recorded),
        [Invocation::new("app.open")
            .with_args(json!({"urls": urls}))
            .from(api::Source::Cli)]
    );
}

#[gpui::test]
fn a_plays_started_with_nothing_brings_the_one_running_forward(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("forward", cx);
    let id = window_id(window, &cx);
    let activations = cx.app_activations();
    TestAppContext::update(&cx, api::record);
    let handing = path.clone();
    let handed = talk(&mut cx, move || {
        client::hand_over(&handing, &[]).map_err(said)
    });
    assert_eq!(handed, Ok(()));
    assert_eq!(cx.app_activations(), activations + 1);
    assert_eq!(
        TestAppContext::update(&cx, api::recorded),
        [Invocation::new("window.focus")
            .in_window(id)
            .from(api::Source::Cli)]
    );

    // With no window open, it opens one.
    window
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let handed = talk(&mut cx, move || client::hand_over(&path, &[]).map_err(said));
    assert_eq!(handed, Ok(()));
    assert_eq!(
        TestAppContext::update(&cx, api::recorded),
        [Invocation::new("window.new").from(api::Source::Cli)]
    );
    assert!(TestAppContext::update(&cx, |cx| api::front_window(cx)).is_some());
}

#[gpui::test]
fn a_plays_that_cant_open_what_its_handed_says_why(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("refused", cx);
    let handed = talk(&mut cx, move || {
        client::hand_over(&path, &[OsString::from("gopher://192.0.2.1/a.mkv")]).map_err(said)
    });
    let (status, why) = handed.unwrap_err();
    assert_eq!(status, 2);
    assert!(why.contains("gopher:// streams aren't supported"), "{why}");
    let files = window.read_with(&cx, |player_window, _| player_window.players().len());
    assert_eq!(files.unwrap(), 0);
}

#[gpui::test]
fn a_client_gone_is_heard_leaving_though_a_process_has_its_socket(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("held", cx);
    let (_, apps) = listening(
        &mut cx,
        &path,
        |client| client.subscribe(Heard::App, false).unwrap(),
        |client| until(client, "app.client_left"),
    );
    let mut holding = talk(&mut cx, move || {
        let mut client = Client::connect(&path).unwrap();
        client.hello().unwrap();
        // As a process started as it connected would: with its socket too.
        let socket = client.socket().try_clone().unwrap();
        Command::new("sleep")
            .arg("30")
            .stdin(OwnedFd::from(socket))
            .spawn()
            .unwrap()
    });
    // Plays hears it leave while that process runs.
    drive(&mut cx, |_| apps.ended());
    holding.kill().ok();
    holding.wait().ok();
    assert_eq!(
        kinds(&apps.join()),
        ["app.client_connected", "app.client_left"]
    );
}

#[gpui::test]
fn events_reach_those_who_subscribe_as_they_happen(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("events", cx);
    let (_, everything) = listening(
        &mut cx,
        &path,
        |client| client.subscribe(Heard::All, false).unwrap(),
        |client| until(client, "app.client_left"),
    );
    let (_, apps) = listening(
        &mut cx,
        &path,
        |client| client.subscribe(Heard::App, false).unwrap(),
        |client| until(client, "app.client_left"),
    );

    let clip = fixture("clip.mp4").display().to_string();
    talk(&mut cx, move || {
        let mut client = Client::connect(&path).unwrap();
        let open = json!({"urls": [clip]});
        client.call("app.open", open, Target::default()).unwrap();
        // Its block is made in a moment, and seen as the next command runs.
        let blocks = |client: &mut Client| {
            let listed = client.call("block.ls", Value::Null, Target::default());
            listed.unwrap().as_array().map_or(0, Vec::len)
        };
        assert_eq!(blocks(&mut client), 1, "made as it was answered");
        let rename = json!({"label": "Films"});
        client
            .call("window.rename", rename, Target::default())
            .unwrap();
    });
    drive(&mut cx, |_| everything.ended() && apps.ended());

    // The second subscriber connected as the first listened.
    let everything = everything.join();
    let apps = apps.join();
    assert_eq!(
        everything[0],
        ("app.client_connected".into(), json!({"client_id": 2}))
    );
    let everything = &everything[1..];
    assert_eq!(
        kinds(&apps),
        [
            "app.client_connected",
            "app.command_run",
            "app.command_run",
            "window.label_changed",
            "app.client_left",
        ]
    );
    assert_eq!(apps[0].1, json!({"client_id": 3}));
    assert_eq!(apps[1].1["command"], "app.open");
    assert_eq!(apps[1].1["source"], "cli", "from the command line");
    assert_eq!(apps[2].1["command"], "window.rename");
    assert_eq!(apps[3].1["label"], "Films");
    assert_eq!(apps[4].1, json!({"client_id": 3}));
    assert!(
        kinds(everything).contains(&"block.created"),
        "what's in a window is heard by those listening to everything: {:?}",
        kinds(everything)
    );
    let heard_by_both: Vec<&(String, Value)> = everything
        .iter()
        .filter(|(kind, _)| kinds(&apps).contains(&kind.as_str()))
        .collect();
    assert_eq!(heard_by_both, apps.iter().collect::<Vec<_>>());
}

#[gpui::test]
fn a_cue_is_told_once_to_the_client_that_set_it_though_it_subscribes_again(
    cx: &mut TestAppContext,
) {
    let (path, window, mut cx) = serving("cues", cx);
    let early = path.clone();
    let unheard = talk(&mut cx, move || {
        let mut client = Client::connect(&early).unwrap();
        client.cue("block.2.position@1s").map_err(said)
    });
    let (status, why) = unheard.unwrap_err();
    assert_eq!(status, 1);
    assert!(why.contains("subscribe before"), "{why}");

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx);
        })
        .unwrap();
    let opened = wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                let players = player_window.players();
                let first = players.first();
                first.is_some_and(|block| block.read(cx).player().is_playing())
            })
            .unwrap()
    });
    assert!(opened);
    // Paused at its start while the cue is set, as a busy machine may
    // otherwise play past it first, and played once it's set.
    let run = |cx: &mut VisualTestContext, invocation| {
        let ran = TestAppContext::update(cx, |cx| api::run(invocation, cx));
        assert!(ran.is_ok(), "{ran:?}");
    };
    run(&mut cx, Invocation::new("block.playback.pause"));
    run(
        &mut cx,
        Invocation::new("block.playback.seek").with_args(json!({"time": 0})),
    );
    let block = window
        .read_with(&cx, |player_window, cx| {
            player_window.players()[0].read(cx).id()
        })
        .unwrap()
        .to_string();
    let name = format!("block.{block}.position@1s");
    let (set, hearing) = listening(
        &mut cx,
        &path,
        {
            let name = name.clone();
            move |client| {
                client.subscribe(Heard::App, false).unwrap();
                let set = client.cue(&name);
                client.subscribe(Heard::App, false).unwrap();
                set
            }
        },
        {
            let name = name.clone();
            move |client| until(client, &name)
        },
    );
    assert_eq!(set.unwrap()["block"], json!(block));
    run(&mut cx, Invocation::new("block.playback.play"));
    // Played on till it's heard: on its thread, once it's told.
    if !testing::play_until(&mut cx, |_| hearing.ended()) {
        drive(&mut cx, |_| hearing.ended());
    }
    let heard = hearing.join();
    let (kind, payload) = heard.last().unwrap();
    assert_eq!(kind, &name);
    assert_eq!(payload["block_id"], json!(block));
    assert!(payload["time"].as_f64().unwrap() >= 1.0, "{payload}");
    assert_eq!(
        kinds(&heard).iter().filter(|&&kind| kind == name).count(),
        1
    );
}

#[gpui::test]
fn a_subscriber_to_one_window_hears_only_its_events(cx: &mut TestAppContext) {
    let (path, first, mut cx) = serving("window", cx);
    let second =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    cx.run_until_parked();
    let (answer, hearing) = listening(
        &mut cx,
        &path,
        |client| client.subscribe(Heard::Window("1".into()), false).unwrap(),
        |client| vec![client.next_event().unwrap()],
    );
    assert_eq!(answer, json!({"window": window_id(first, &cx)}));

    let renaming = path.clone();
    talk(&mut cx, move || {
        let mut client = Client::connect(&renaming).unwrap();
        for (window, label) in [("2", "Two"), ("1", "One")] {
            let rename = json!({"label": label});
            client
                .call("window.rename", rename, in_window(window))
                .unwrap();
        }
    });
    drive(&mut cx, |_| hearing.ended());
    assert_eq!(
        hearing.join(),
        [(
            "window.label_changed".into(),
            json!({"window_id": window_id(first, &cx), "window_title": "One", "label": "One"})
        )]
    );
    assert_ne!(window_id(second, &cx), window_id(first, &cx));

    let none = talk(&mut cx, move || {
        let mut client = Client::connect(&path).unwrap();
        said(
            client
                .subscribe(Heard::Window("Attic".into()), false)
                .unwrap_err(),
        )
    });
    assert_eq!(none, (3, "no window Attic".to_owned()));
}

#[gpui::test]
fn positions_reach_only_those_who_ask_for_them(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("positions", cx);
    let (_, hearing) = listening(
        &mut cx,
        &path,
        |client| client.subscribe(Heard::All, true).unwrap(),
        |client| until(client, "block.playback.position"),
    );
    let (_, without) = listening(
        &mut cx,
        &path,
        |client| client.subscribe(Heard::All, false).unwrap(),
        |client| until(client, "window.label_changed"),
    );
    let clip = fixture("clip.mp4").display().to_string();
    let opened = TestAppContext::update(&cx, |cx| {
        api::run(
            Invocation::new("app.open").with_args(json!({"urls": [clip]})),
            cx,
        )
    });
    assert!(opened.is_ok(), "{opened:?}");
    // Played on till where the file is is heard: on its thread, once it's
    // told.
    if !testing::play_until(&mut cx, |_| hearing.ended()) {
        drive(&mut cx, |_| hearing.ended());
    }
    let position = hearing.join().pop().unwrap();
    assert!(position.1["position"].is_number(), "{position:?}");

    // The other hears none before what comes after.
    let renamed = TestAppContext::update(&cx, |cx| {
        api::run(
            Invocation::new("window.rename").with_args(json!({"label": "Films"})),
            cx,
        )
    });
    assert_eq!(renamed, Ok(Value::Null));
    drive(&mut cx, |_| without.ended());
    let without = without.join();
    assert!(
        !kinds(&without).contains(&"block.playback.position"),
        "{:?}",
        kinds(&without)
    );
}

#[gpui::test]
fn a_subscriber_running_a_command_hears_it_run_before_the_answer(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("own", cx);
    let (waiting, first) = talk(&mut cx, move || {
        let mut client = Client::connect(&path).unwrap();
        client.subscribe(Heard::All, false).unwrap();
        let rename = json!({"label": "Films"});
        client
            .call("window.rename", rename, Target::default())
            .unwrap();
        (client.events_waiting(), client.next_event().unwrap())
    });
    assert_eq!(waiting, 1);
    assert_eq!(first.0, "app.command_run");
    assert_eq!(first.1["command"], "window.rename");
}

#[gpui::test]
fn after_unsubscribing_nothing_more_is_heard(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("unheard", cx);
    let waiting = talk(&mut cx, move || {
        let mut client = Client::connect(&path).unwrap();
        client.subscribe(Heard::All, false).unwrap();
        client.request(Ask::Unsubscribe).unwrap();
        let rename = json!({"label": "Films"});
        client
            .call("window.rename", rename, Target::default())
            .unwrap();
        client.request(Ask::Hello).unwrap();
        client.events_waiting()
    });
    assert_eq!(waiting, 0);
}

#[gpui::test]
fn the_socket_is_removed_as_the_app_quits(cx: &mut TestAppContext) {
    let (path, _, cx) = serving("quits", cx);
    assert!(path.exists());
    cx.quit();
    assert!(!path.exists());
}

/// What a client hears until `app.quit`, which its connection closes after.
fn to_the_end(client: &mut Client) -> Vec<(String, Value)> {
    let heard = until(client, "app.quit");
    assert_eq!(
        client.next_event().map_err(said),
        Err((4, "Plays closed the connection".into())),
        "then the end"
    );
    heard
}

#[gpui::test]
fn as_the_app_quits_listeners_hear_the_windows_close_and_quit_then_the_end(
    cx: &mut TestAppContext,
) {
    let (path, window, mut cx) = serving("quitting", cx);
    let w = window_id(window, &cx);
    let (_, all) = listening(
        &mut cx,
        &path,
        |client| client.subscribe(Heard::All, false).unwrap(),
        to_the_end,
    );
    let (_, first) = listening(
        &mut cx,
        &path,
        |client| client.subscribe(Heard::Window("1".into()), false).unwrap(),
        to_the_end,
    );
    // One that only asked: its connection closes too.
    let (_, asked) = listening(
        &mut cx,
        &path,
        |client| client.request(Ask::Hello).unwrap(),
        |client| {
            let end = client.next_event().map_err(said);
            vec![("end".into(), json!(end.unwrap_err().1))]
        },
    );

    cx.quit();
    let all = all.join();
    assert_eq!(
        kinds(&all),
        [
            "app.client_connected",
            "app.client_connected",
            "window.closed",
            "window.active_changed",
            "app.quit",
        ]
    );
    assert_eq!(all[2].1, json!({"window_id": w, "window_title": "Plays"}));
    assert_eq!(all[4].1, json!({}));
    let first = first.join();
    assert_eq!(kinds(&first), ["window.closed", "app.quit"]);
    assert_eq!(
        asked.join(),
        [("end".into(), json!("Plays closed the connection"))]
    );
    assert!(!path.exists());
}

#[test]
fn a_command_with_plays_running_reaches_it_without_starting_another() {
    let path = socket("reached");
    let Ok(Claimed::Ours(_listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    let start: &dyn Fn() -> io::Result<()> = &|| panic!("started another");
    assert!(client::connect_or_start(&path, Some(start), &Clock::stepped()).is_ok());
}

/// How many Plays a command line started, and whether it connected or
/// what it said.
type Autostarted = (usize, Result<(), (u8, String)>);

/// A command line connecting to the Plays at `path`, on a thread of its
/// own, by a stepped clock, starting one as none answers: the clock, and
/// how many it started and whether it connected.
fn autostarting(path: &Path) -> (Clock, Talking<Autostarted>) {
    let (clock, path) = (Clock::stepped(), path.to_owned());
    let by = clock.clone();
    let connecting = Talking::start(move || {
        let started = AtomicUsize::new(0);
        let start: &dyn Fn() -> io::Result<()> = &|| {
            started.fetch_add(1, Ordering::SeqCst);
            Ok(())
        };
        let connected = client::connect_or_start(&path, Some(start), &by);
        (
            started.load(Ordering::SeqCst),
            connected.map(drop).map_err(said),
        )
    });
    (clock, connecting)
}

#[test]
fn a_command_with_no_plays_running_starts_it_and_waits_for_it() {
    let path = socket("autostart");
    let (clock, connecting) = autostarting(&path);
    // It takes a moment to start: the command line waits.
    assert_eq!(clock.waited_on(), clock.started() + client::START_POLL);
    let Ok(Claimed::Ours(_listener)) = claim(&path) else {
        panic!("taking the socket")
    };
    clock.step_out(|| connecting.ended());
    assert_eq!(connecting.join(), (1, Ok(())));
    assert_eq!(clock.stepped_by(), client::START_POLL, "at its next look");
}

#[test]
fn a_plays_started_that_never_answers_is_waited_for_no_longer_than_it_may() {
    let path = socket("autostart-silent");
    let (clock, connecting) = autostarting(&path);
    clock.step_out(|| connecting.ended());
    let (started, connected) = connecting.join();
    assert_eq!(started, 1);
    let (status, why) = connected.unwrap_err();
    assert_eq!(status, 4);
    assert!(why.starts_with("can't reach Plays: "), "{why}");
    assert_eq!(
        clock.stepped_by(),
        client::START_WAIT,
        "it waited that long"
    );
}

#[test]
fn a_command_with_no_plays_running_and_none_to_start_says_so() {
    let path = socket("unreached");
    let none = client::connect_or_start(&path, None, &Clock::stepped())
        .map(drop)
        .map_err(said);
    let (status, why) = none.unwrap_err();
    assert_eq!(status, 4);
    assert!(why.starts_with("can't reach Plays: "), "{why}");

    let failing: &dyn Fn() -> io::Result<()> = &|| Err(io::Error::other("no such program"));
    let failed = client::connect_or_start(&path, Some(failing), &Clock::stepped()).map(drop);
    assert_eq!(
        failed.map_err(said),
        Err((4, "can't reach Plays: no such program".to_owned()))
    );
}

#[test]
fn a_command_with_the_socket_of_a_plays_gone_starts_another() {
    let path = socket("crashed");
    // Crashed: gone without removing it.
    drop(OtherPlays::listening_at(&path));
    let start: &dyn Fn() -> io::Result<()> = &|| Err(io::Error::other("started"));
    let started = client::connect_or_start(&path, Some(start), &Clock::stepped()).map(drop);
    assert_eq!(
        started.map_err(said),
        Err((4, "can't reach Plays: started".to_owned()))
    );
}

#[test]
fn a_plays_that_cant_be_reached_for_another_reason_isnt_started() {
    if !permissions_hold_here() {
        return;
    }
    let path = socket("denied");
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o000)).unwrap();
    let start: &dyn Fn() -> io::Result<()> = &|| panic!("started another");
    let denied = client::connect_or_start(&path, Some(start), &Clock::stepped()).map(drop);
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
    let (status, why) = denied.map_err(said).unwrap_err();
    assert_eq!(status, 4);
    assert!(why.contains("ermission denied"), "{why}");
}

#[test]
fn each_failure_has_its_exit_status() {
    let cases = [
        (Failure::Unreachable(io::ErrorKind::NotFound.into()), 4),
        (Failure::Closed, 4),
        (Failure::Command(Error::failed("no")), 1),
        (Failure::Command(Error::bad_args("a.b", "no")), 2),
        (Failure::Command(Error::not_found("block", "x")), 3),
        (Failure::BadRequest("no".into()), 1),
    ];
    for (failure, status) in cases {
        assert_eq!(failure.exit_status(), status, "{failure}");
    }
    assert_eq!(
        Failure::BadRequest("no method".into()).to_string(),
        "Plays didn't understand: no method"
    );
}
