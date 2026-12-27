//! The refresh rates of screens on X11, with RandR.
//!
//! A screen of gpui is a monitor of RandR, and its id is the atom of the name
//! of the monitor, such as `DP-1`. The connection to the X server is separate
//! from the one of gpui. It is made when it is first needed.

use x11rb::connection::Connection as _;
use x11rb::protocol::randr::{ConnectionExt as _, GetCrtcInfoReply, ModeFlag, ModeInfo, SetConfig};
use x11rb::protocol::xproto::{ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

use super::fitting::{Mode, Modes};
use super::matching::System;

/// Modes that show half of the lines at a time, or each line twice. They look
/// different, so they do not stand for a mode without this.
const NOT_WHOLE: [ModeFlag; 2] = [ModeFlag::INTERLACE, ModeFlag::DOUBLE_SCAN];

/// How often a change is tried again because something else changed the screens
/// at the same moment.
const TRIES: usize = 3;

/// The monitors of an X server.
#[derive(Default)]
pub struct Screens {
    /// The X display, or the one that `DISPLAY` names.
    display: Option<String>,
    x: Option<X>,
}

struct X {
    connection: RustConnection,
    root: Window,
}

/// A monitor, with what it shows now.
struct Monitor {
    /// Its part of the X server's desktop.
    crtc: u32,
    now: GetCrtcInfoReply,
    /// The modes with the size of the current one, which comes first.
    modes: Vec<ModeInfo>,
    /// When it was read, by the clock of the X server.
    read: u32,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

impl Screens {
    /// Returns the name of the monitor whose id is `atom`.
    pub fn name(&mut self, atom: u32) -> Option<String> {
        let x = self.connected().ok()?;
        let name = x.connection.get_atom_name(atom).ok()?.reply().ok()?.name;
        String::from_utf8(name).ok()
    }

    /// The connection, made again if it was lost.
    fn connected(&mut self) -> Result<&X> {
        if let Some(x) = &self.x
            && x.connection.get_input_focus()?.reply().is_err()
        {
            self.x = None;
        }
        if self.x.is_none() {
            let (connection, screen) = x11rb::connect(self.display.as_deref())?;
            let root = (connection.setup().roots.get(screen)).ok_or("no such screen")?;
            self.x = Some(X {
                root: root.root,
                connection,
            });
        }
        self.x.as_ref().ok_or_else(|| "no connection".into())
    }
}

impl X {
    /// The monitor called `name`. One that several outputs show together, as
    /// some large ones do, has no single mode, so it can't change.
    fn monitor(&self, name: &str) -> Result<Monitor> {
        let atom = (self.connection)
            .intern_atom(true, name.as_bytes())?
            .reply()?
            .atom;
        let monitors = self.connection.randr_get_monitors(self.root, true)?;
        let monitors = monitors.reply()?.monitors;
        let monitor = (monitors.iter())
            .find(|monitor| monitor.name == atom)
            .ok_or("no such screen")?;
        let &[output] = &monitor.outputs[..] else {
            return Err("it is not a single output".into());
        };
        let resources = (self.connection)
            .randr_get_screen_resources_current(self.root)?
            .reply()?;
        let read = resources.config_timestamp;
        let output = (self.connection)
            .randr_get_output_info(output, read)?
            .reply()?;
        let crtc = output.crtc;
        let now = (self.connection).randr_get_crtc_info(crtc, read)?.reply()?;
        let mode = |id: u32| resources.modes.iter().find(|mode| mode.id == id).copied();
        let current = mode(now.mode).ok_or("it is off")?;
        let modes = alike(current, output.modes.iter().filter_map(|&id| mode(id)));
        Ok(Monitor {
            crtc,
            now,
            modes,
            read,
        })
    }

    /// Sets mode `id` of `monitor`, with all else as it is.
    fn set(&self, monitor: &Monitor, id: u32) -> Result<SetConfig> {
        let now = &monitor.now;
        let reply = (self.connection)
            .randr_set_crtc_config(
                monitor.crtc,
                x11rb::CURRENT_TIME,
                monitor.read,
                now.x,
                now.y,
                id,
                now.rotation,
                &now.outputs,
            )?
            .reply()?;
        Ok(reply.status)
    }
}

/// `current` and those of `modes` that show the same and differ only in their
/// rate.
fn alike(current: ModeInfo, modes: impl Iterator<Item = ModeInfo>) -> Vec<ModeInfo> {
    let size = |mode: &ModeInfo| (mode.width, mode.height);
    let whole = |mode: &ModeInfo| !NOT_WHOLE.iter().any(|&flag| mode.mode_flags.contains(flag));
    let others = modes.filter(|mode| mode.id != current.id);
    let same = others.filter(|mode| size(mode) == size(&current) && whole(mode) && whole(&current));
    std::iter::once(current).chain(same).collect()
}

/// The refreshes per second of a mode: its pixels per second, divided by those
/// of a picture with its borders. 0 if the mode does not say.
fn rate(mode: &ModeInfo) -> f64 {
    let pixels = f64::from(mode.htotal) * f64::from(mode.vtotal);
    if pixels == 0.0 {
        return 0.0;
    }
    f64::from(mode.dot_clock) / pixels
}

fn mode(mode: &ModeInfo) -> Mode {
    Mode {
        id: mode.id.into(),
        rate: rate(mode),
    }
}

impl System for Screens {
    fn modes(&mut self, screen: &str) -> Option<Modes> {
        let monitor = self.connected().and_then(|x| x.monitor(screen));
        let monitor = monitor
            .inspect_err(|err| log::info!("screen {screen}: can't read its modes: {err}"))
            .ok()?;
        Some(Modes {
            now: mode(monitor.modes.first()?),
            all: monitor.modes.iter().map(mode).collect(),
        })
    }

    fn set(&mut self, screen: &str, mode: Mode) -> std::result::Result<(), String> {
        let mut set = || -> Result<()> {
            let id = u32::try_from(mode.id)?;
            let x = self.connected()?;
            for _ in 0..TRIES {
                match x.set(&x.monitor(screen)?, id)? {
                    SetConfig::SUCCESS => return Ok(()),
                    // Read before the last change: read it again.
                    SetConfig::INVALID_CONFIG_TIME => {}
                    refused => return Err(format!("RandR says {refused:?}").into()),
                }
            }
            Err("the screens keep changing".into())
        };
        set().map_err(|err| err.to_string())
    }
}

#[cfg(test)]
#[path = "tests/x11.rs"]
pub(super) mod tests;
