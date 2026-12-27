//! A compositor for the tests: it has no windows, only screens that change
//! their refresh rate, as wlroots' compositors let apps do it.

use std::os::fd::AsRawFd as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use wayland_protocols_wlr::output_management::v1::server::{
    zwlr_output_configuration_head_v1::{self as configured, ZwlrOutputConfigurationHeadV1},
    zwlr_output_configuration_v1::{self as configuration, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self as head, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self as manager, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self as mode, ZwlrOutputModeV1},
};
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, ListeningSocket, New,
    Resource as _,
};

/// A screen of the compositor.
#[derive(Clone)]
pub struct Screen {
    pub name: &'static str,
    /// Width, height and thousandths of a refresh per second.
    pub modes: Vec<(i32, i32, i32)>,
    /// The mode in use, or `None` if it is off.
    pub now: Option<usize>,
}

/// How the compositor answers the next change.
#[derive(Clone, Copy, PartialEq)]
pub enum Next {
    Applies,
    Refuses,
    /// Something else changes the screens first, so often.
    IsLate(u32),
}

pub struct Desktop {
    pub screens: Vec<Screen>,
    pub next: Next,
    serial: u32,
    ended: bool,
}

/// The compositor, on a thread and a socket of its own, until it is dropped.
pub struct Compositor {
    pub socket: PathBuf,
    pub desktop: Arc<Mutex<Desktop>>,
    thread: Option<JoinHandle<()>>,
}

struct State {
    desktop: Arc<Mutex<Desktop>>,
    /// The heads told of so far: a client's manager, which of the screens,
    /// and the modes.
    heads: Vec<(
        ZwlrOutputManagerV1,
        usize,
        ZwlrOutputHeadV1,
        Vec<ZwlrOutputModeV1>,
    )>,
}

/// A change as a client puts it together.
pub struct Change {
    serial: u32,
    /// Each head named, and the mode it is to have, if another.
    named: Mutex<Vec<(ZwlrOutputHeadV1, Option<ZwlrOutputModeV1>)>>,
}

struct Nobody;
impl wayland_server::backend::ClientData for Nobody {}

impl Compositor {
    pub fn start(screens: Vec<Screen>) -> Self {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        let number = STARTED.fetch_add(1, Ordering::Relaxed);
        let name = format!("plays-compositor-{}-{number}", std::process::id());
        let socket = std::env::temp_dir().join(name);
        let listening = ListeningSocket::bind_absolute(socket.clone()).unwrap();
        let desktop = Arc::new(Mutex::new(Desktop {
            screens,
            next: Next::Applies,
            serial: 1,
            ended: false,
        }));
        let state = State {
            desktop: desktop.clone(),
            heads: Vec::new(),
        };
        let thread = std::thread::spawn(move || run(&listening, state));
        Self {
            socket,
            desktop,
            thread: Some(thread),
        }
    }

    /// The mode that `screen` shows now.
    pub fn shows(&self, screen: &str) -> Option<(i32, i32, i32)> {
        let desktop = self.desktop.lock().unwrap();
        let screen = desktop.screens.iter().find(|to| to.name == screen)?;
        screen.now.map(|now| screen.modes[now])
    }
}

impl Drop for Compositor {
    fn drop(&mut self) {
        self.desktop.lock().unwrap().ended = true;
        // Wakes its thread.
        UnixStream::connect(&self.socket).ok();
        let ended = self.thread.take().map(JoinHandle::join);
        let failed = ended.is_some_and(|ended| ended.is_err());
        assert!(!failed || std::thread::panicking(), "the compositor failed");
    }
}

fn run(listening: &ListeningSocket, mut state: State) {
    let mut display: Display<State> = Display::new().unwrap();
    let mut handle = display.handle();
    handle.create_global::<State, ZwlrOutputManagerV1, ()>(4, ());
    let clients = display.backend().poll_fd().as_raw_fd();
    let mut fds = [listening.as_raw_fd(), clients].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        // SAFETY: both are open while this runs, and there are two of them.
        unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if state.desktop.lock().unwrap().ended {
            return;
        }
        while let Some(client) = listening.accept().unwrap() {
            handle.insert_client(client, Arc::new(Nobody)).unwrap();
        }
        display.dispatch_clients(&mut state).unwrap();
        display.flush_clients().unwrap();
    }
}

impl State {
    /// Tell each client which modes the screens have, and that this is all.
    fn tell(&self) {
        let desktop = self.desktop.lock().unwrap();
        for (manager, screen, head, modes) in &self.heads {
            if let Some(now) = desktop.screens[*screen].now {
                head.current_mode(&modes[now]);
            }
            if *screen + 1 == desktop.screens.len() {
                manager.done(desktop.serial);
            }
        }
    }

    fn head_of(&self, head: &ZwlrOutputHeadV1) -> Option<(usize, &[ZwlrOutputModeV1])> {
        let mut heads = self.heads.iter();
        let (_, screen, _, modes) = heads.find(|(_, _, to, _)| to == head)?;
        Some((*screen, modes))
    }

    fn is_on(&self, head: &ZwlrOutputHeadV1) -> bool {
        let (screen, _) = self.head_of(head).unwrap();
        self.desktop.lock().unwrap().screens[screen].now.is_some()
    }

    /// Do what `change` says, and return whether it applies.
    fn apply(&self, change: &Change) -> Next {
        let mut desktop = self.desktop.lock().unwrap();
        match desktop.next {
            Next::Refuses => return Next::Refuses,
            Next::IsLate(times) => {
                desktop.serial += 1;
                desktop.next = match times {
                    0 | 1 => Next::Applies,
                    times => Next::IsLate(times - 1),
                };
            }
            Next::Applies => {}
        }
        if change.serial != desktop.serial {
            return Next::IsLate(1);
        }
        let named = change.named.lock().unwrap();
        assert_eq!(named.len(), desktop.screens.len(), "each head is named");
        for (head, mode) in named.iter() {
            let (screen, modes) = self.head_of(head).unwrap();
            if let Some(mode) = mode {
                let mode = modes.iter().position(|to| to == mode).unwrap();
                desktop.screens[screen].now = Some(mode);
            }
        }
        desktop.serial += 1;
        Next::Applies
    }
}

impl GlobalDispatch<ZwlrOutputManagerV1, ()> for State {
    fn bind(
        state: &mut Self,
        display: &DisplayHandle,
        client: &Client,
        manager: New<ZwlrOutputManagerV1>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        let manager = init.init(manager, ());
        let version = manager.version();
        let screens = state.desktop.lock().unwrap().screens.clone();
        for (index, screen) in screens.iter().enumerate() {
            let head = client
                .create_resource::<ZwlrOutputHeadV1, _, Self>(display, version, ())
                .unwrap();
            manager.head(&head);
            head.name(screen.name.into());
            head.description(format!("A test's screen ({})", screen.name));
            let mut modes = Vec::new();
            for &(width, height, refresh) in &screen.modes {
                let mode = client
                    .create_resource::<ZwlrOutputModeV1, _, Self>(display, version, ())
                    .unwrap();
                head.mode(&mode);
                mode.size(width, height);
                mode.refresh(refresh);
                modes.push(mode);
            }
            head.enabled(screen.now.is_some().into());
            let manager = manager.clone();
            state.heads.push((manager, index, head, modes));
        }
        state.tell();
    }
}

impl Dispatch<ZwlrOutputManagerV1, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZwlrOutputManagerV1,
        request: manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let manager::Request::CreateConfiguration { id, serial } = request {
            let named = Mutex::default();
            init.init(id, Change { serial, named });
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, Change> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        configuration: &ZwlrOutputConfigurationV1,
        request: configuration::Request,
        change: &Change,
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match request {
            configuration::Request::EnableHead { id, head } => {
                assert!(state.is_on(&head), "it turns no screen on");
                change.named.lock().unwrap().push((head.clone(), None));
                init.init(id, (configuration.clone(), head));
            }
            configuration::Request::DisableHead { head } => {
                assert!(!state.is_on(&head), "it turns no screen off");
                change.named.lock().unwrap().push((head, None));
            }
            configuration::Request::Apply => {
                let applied = state.apply(change);
                if applied != Next::Refuses {
                    state.tell();
                }
                match applied {
                    Next::Applies => configuration.succeeded(),
                    Next::Refuses => configuration.failed(),
                    Next::IsLate(_) => configuration.cancelled(),
                }
            }
            _ => {}
        }
    }
}

/// The change it is part of, and the head.
type Part = (ZwlrOutputConfigurationV1, ZwlrOutputHeadV1);

impl Dispatch<ZwlrOutputConfigurationHeadV1, Part> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZwlrOutputConfigurationHeadV1,
        request: configured::Request,
        (configuration, head): &Part,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let configured::Request::SetMode { mode } = request else {
            panic!("it changes only the mode");
        };
        let change = configuration.data::<Change>().unwrap();
        let mut named = change.named.lock().unwrap();
        let (_, set) = named.iter_mut().find(|(to, _)| to == head).unwrap();
        *set = Some(mode);
    }
}

impl Dispatch<ZwlrOutputHeadV1, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZwlrOutputHeadV1,
        _: head::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<ZwlrOutputModeV1, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZwlrOutputModeV1,
        _: mode::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}
