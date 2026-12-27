//! The refresh rates of screens on Wayland, with wlr-output-management.
//!
//! Sway, Hyprland and other compositors have this protocol. GNOME and KDE do
//! not have it, and keep their own protocols for their own settings.
//!
//! The protocol calls a screen that it can change a head. Its name, such as
//! `DP-1`, and its description are those that gpui has for the screen. The
//! connection to the compositor is separate from the one of gpui, and stays
//! open.

use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1;
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_v1::{
    self, ZwlrOutputConfigurationV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_head_v1::{
    self, ZwlrOutputHeadV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_manager_v1::{
    self, ZwlrOutputManagerV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_mode_v1::{
    self, ZwlrOutputModeV1,
};

use super::fitting::{Mode, Modes};
use super::matching::System;

/// How often a change is tried again because something else changed the screens
/// at the same moment.
const TRIES: usize = 3;

/// The screens of the compositor.
#[derive(Default)]
pub struct Screens {
    /// The socket of the compositor, or the one that `WAYLAND_DISPLAY` names.
    socket: Option<PathBuf>,
    wayland: Option<Wayland>,
}

struct Wayland {
    queue: EventQueue<State>,
    state: State,
}

struct State {
    manager: ZwlrOutputManagerV1,
    /// The number of the last whole description of the heads, which a change
    /// must name.
    serial: Option<u32>,
    heads: Vec<Head>,
    answer: Option<Answer>,
}

/// What the compositor says to a change.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Answer {
    Succeeded,
    Failed,
    /// The heads changed meanwhile.
    Cancelled,
}

/// A screen that can change.
struct Head {
    head: ZwlrOutputHeadV1,
    name: String,
    description: String,
    enabled: bool,
    current: Option<ZwlrOutputModeV1>,
    modes: Vec<HeadMode>,
}

struct HeadMode {
    mode: ZwlrOutputModeV1,
    size: (i32, i32),
    /// In thousandths of a refresh per second.
    refresh: i32,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

impl Screens {
    /// Returns `true` if the compositor lets apps change its screens.
    pub fn are_there(&mut self) -> bool {
        self.asked()
            .inspect_err(|err| log::info!("the refresh rate stays with the compositor: {err}"))
            .is_ok()
    }

    /// Returns the name of the head of the screen that gpui calls `shown`.
    pub fn name(&mut self, shown: &str) -> Option<String> {
        let heads = &self.asked().ok()?.state.heads;
        let head = (heads.iter()).find(|head| shown_name(&head.name, &head.description) == shown);
        head.map(|head| head.name.clone())
    }

    /// The connection, with all that the compositor said until now. It is made
    /// again if it was lost.
    fn asked(&mut self) -> Result<&mut Wayland> {
        if let Some(wayland) = &mut self.wayland
            && wayland.catch_up().is_err()
        {
            self.wayland = None;
        }
        if self.wayland.is_none() {
            let connection = match &self.socket {
                Some(socket) => Connection::from_socket(UnixStream::connect(socket)?)?,
                None => Connection::connect_to_env()?,
            };
            self.wayland = Some(Wayland::on(&connection)?);
        }
        self.wayland.as_mut().ok_or_else(|| "no connection".into())
    }
}

impl Wayland {
    fn on(connection: &Connection) -> Result<Self> {
        let (globals, queue) = registry_queue_init::<State>(connection)?;
        let qh = queue.handle();
        let manager = globals.bind::<ZwlrOutputManagerV1, _, _>(&qh, 1..=4, ())?;
        let state = State {
            manager,
            serial: None,
            heads: Vec::new(),
            answer: None,
        };
        let mut wayland = Self { queue, state };
        wayland.catch_up()?;
        Ok(wayland)
    }

    /// Wait until the compositor answered all that was asked.
    fn catch_up(&mut self) -> Result<()> {
        self.queue.roundtrip(&mut self.state)?;
        Ok(())
    }

    /// Has the head `name` use the mode with this `refresh` and its size. All
    /// other heads stay as they are, but the protocol wants each one named.
    fn change(&mut self, name: &str, refresh: u64) -> Result<Answer> {
        let qh = self.queue.handle();
        let state = &mut self.state;
        let serial = state.serial.ok_or("it described no screens")?;
        let head = state.head(name).ok_or("no such screen")?;
        let mode = head
            .alike()
            .find(|mode| u64::from(mode.refresh.unsigned_abs()) == refresh)
            .ok_or("no such mode")?;
        let change = state.manager.create_configuration(serial, &qh, ());
        for other in &state.heads {
            if !other.enabled {
                change.disable_head(&other.head);
                continue;
            }
            let configured = change.enable_head(&other.head, &qh, ());
            if other.name == name {
                configured.set_mode(&mode.mode);
            }
        }
        state.answer = None;
        change.apply();
        while self.state.answer.is_none() {
            self.queue.blocking_dispatch(&mut self.state)?;
        }
        change.destroy();
        self.state.answer.take().ok_or_else(|| "no answer".into())
    }
}

/// The name that gpui gives a screen: its description, with its name if that
/// is not in it, or else its name.
fn shown_name(name: &str, description: &str) -> String {
    if description.is_empty() {
        name.to_owned()
    } else if description.contains(name) {
        description.to_owned()
    } else {
        format!("{description} ({name})")
    }
}

impl State {
    fn head(&self, name: &str) -> Option<&Head> {
        self.heads.iter().find(|head| head.name == name)
    }

    fn head_mut(&mut self, of: &ZwlrOutputHeadV1) -> Option<&mut Head> {
        self.heads.iter_mut().find(|head| head.head == *of)
    }
}

impl Head {
    fn now(&self) -> Option<&HeadMode> {
        let current = self.current.as_ref()?;
        self.modes.iter().find(|mode| mode.mode == *current)
    }

    /// The modes with the size of the current one.
    fn alike(&self) -> impl Iterator<Item = &HeadMode> {
        let size = self.now().map(|now| now.size);
        self.modes
            .iter()
            .filter(move |mode| Some(mode.size) == size)
    }
}

impl HeadMode {
    /// Its id is its rate, because each connection has other objects for the
    /// modes of a head.
    fn mode(&self) -> Mode {
        Mode {
            id: self.refresh.unsigned_abs().into(),
            rate: f64::from(self.refresh) / 1000.0,
        }
    }
}

impl System for Screens {
    fn modes(&mut self, screen: &str) -> Option<Modes> {
        let head = self.asked().ok()?.state.head(screen)?;
        Some(Modes {
            now: head.now()?.mode(),
            all: head.alike().map(HeadMode::mode).collect(),
        })
    }

    fn set(&mut self, screen: &str, mode: Mode) -> std::result::Result<(), String> {
        let mut set = || -> Result<()> {
            for _ in 0..TRIES {
                match self.asked()?.change(screen, mode.id)? {
                    Answer::Succeeded => return Ok(()),
                    Answer::Failed => return Err("the compositor refused".into()),
                    Answer::Cancelled => {}
                }
            }
            Err("the screens keep changing".into())
        };
        set().map_err(|err| err.to_string())
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrOutputManagerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrOutputManagerV1,
        event: zwlr_output_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_output_manager_v1::Event::Head { head } => state.heads.push(Head {
                head,
                name: String::new(),
                description: String::new(),
                enabled: false,
                current: None,
                modes: Vec::new(),
            }),
            zwlr_output_manager_v1::Event::Done { serial } => state.serial = Some(serial),
            _ => {}
        }
    }

    event_created_child!(State, ZwlrOutputManagerV1, [
        zwlr_output_manager_v1::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for State {
    fn event(
        state: &mut Self,
        of: &ZwlrOutputHeadV1,
        event: zwlr_output_head_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, zwlr_output_head_v1::Event::Finished) {
            state.heads.retain(|head| head.head != *of);
            if of.version() >= 3 {
                of.release();
            }
            return;
        }
        let Some(head) = state.head_mut(of) else {
            return;
        };
        match event {
            zwlr_output_head_v1::Event::Name { name } => head.name = name,
            zwlr_output_head_v1::Event::Description { description } => {
                head.description = description;
            }
            zwlr_output_head_v1::Event::Enabled { enabled } => head.enabled = enabled != 0,
            zwlr_output_head_v1::Event::CurrentMode { mode } => head.current = Some(mode),
            zwlr_output_head_v1::Event::Mode { mode } => head.modes.push(HeadMode {
                mode,
                size: (0, 0),
                refresh: 0,
            }),
            _ => {}
        }
    }

    event_created_child!(State, ZwlrOutputHeadV1, [
        zwlr_output_head_v1::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for State {
    fn event(
        state: &mut Self,
        of: &ZwlrOutputModeV1,
        event: zwlr_output_mode_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, zwlr_output_mode_v1::Event::Finished) {
            for head in &mut state.heads {
                head.modes.retain(|mode| mode.mode != *of);
            }
            if of.version() >= 3 {
                of.release();
            }
            return;
        }
        let mut modes = state.heads.iter_mut().flat_map(|head| &mut head.modes);
        let Some(mode) = modes.find(|mode| mode.mode == *of) else {
            return;
        };
        match event {
            zwlr_output_mode_v1::Event::Size { width, height } => mode.size = (width, height),
            zwlr_output_mode_v1::Event::Refresh { refresh } => mode.refresh = refresh,
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrOutputConfigurationV1,
        event: zwlr_output_configuration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.answer = match event {
            zwlr_output_configuration_v1::Event::Succeeded => Some(Answer::Succeeded),
            zwlr_output_configuration_v1::Event::Failed => Some(Answer::Failed),
            zwlr_output_configuration_v1::Event::Cancelled => Some(Answer::Cancelled),
            _ => return,
        };
    }
}

delegate_noop!(State: ZwlrOutputConfigurationHeadV1);

#[cfg(test)]
#[path = "tests/wayland.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/wayland_hardware.rs"]
mod hardware;
