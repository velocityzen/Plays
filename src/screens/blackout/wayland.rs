//! The covers on Wayland.
//!
//! Each cover is a black layer over an output, above everything else, and
//! never gets the keyboard. This uses the overlay layer of the wlr layer-shell
//! protocol. GNOME, for example, does not have this protocol, so there are no
//! covers on it. A screen of gpui is the output with the same position and
//! size.
//!
//! The covers have their own connection, which a separate thread makes when a
//! screen must be covered for the first time. If this fails or the connection
//! is lost, the app tries again. It waits 1 second at first, and twice as long
//! after each failure, up to 60 seconds.
//!
//! An app sees the mouse only over its own windows. When the mouse moves or
//! clicks on a cover, the cover disappears, and the app no longer sees the
//! mouse there. The compositor then reports when the user stops all input, so
//! that the cover can come back. This needs version 2 of the ext-idle-notify
//! protocol.

#![cfg_attr(test, allow(dead_code))]

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, FromRawFd};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{Bounds, DevicePixels, Pixels, point, size};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

use super::{Area, Mouse, Spot};

/// The wait to connect again after the first try that failed, doubled
/// after each that fails in a row, up to the most.
const FIRST_WAIT: Duration = Duration::from_secs(1);
const MAX_WAIT: Duration = Duration::from_secs(60);

/// The black layers over the outputs, with their connection to the compositor.
#[derive(Default)]
pub struct Covers {
    wayland: Option<Wayland>,
    /// The connection being made, which waits on the compositor.
    connecting: Option<Receiver<Connected>>,
    /// When to try again, after tries that failed, and how many in a row.
    again: Option<Instant>,
    failed: u32,
    /// The compositor can't have covers.
    never: bool,
}

impl Covers {
    /// The connection, with what the compositor has said since it was
    /// last looked at; none while it's being made, nor where it can't be,
    /// or is lost.
    fn wayland(&mut self) -> Option<&mut Wayland> {
        if self.wayland.is_none() {
            self.connect();
        }
        if !self.wayland.as_mut()?.dispatch() {
            log::warn!("Black out other screens: the Wayland connection was lost");
            self.wayland = None;
            self.failed();
        }
        self.wayland.as_mut()
    }

    /// Take the connection made, or start making one when it's time.
    fn connect(&mut self) {
        if let Some(connecting) = &self.connecting {
            match connecting.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(Connected::Made(wayland)) => {
                    self.wayland = Some(*wayland);
                    self.failed = 0;
                }
                Ok(Connected::Never) => self.never = true,
                Ok(Connected::Failed) | Err(TryRecvError::Disconnected) => self.failed(),
            }
            self.connecting = None;
            return;
        }
        if self.never || self.again.is_some_and(|again| Instant::now() < again) {
            return;
        }
        let (made, connecting) = mpsc::sync_channel(1);
        let started = thread::Builder::new()
            .name("blackout wayland".into())
            .spawn(move || made.send(Wayland::connect()).ok());
        match started {
            Ok(_) => self.connecting = Some(connecting),
            Err(err) => {
                log::warn!("Black out other screens: can't connect: {err}");
                self.failed();
            }
        }
    }

    /// A try to connect failed, or the connection was lost: wait longer
    /// to try again.
    fn failed(&mut self) {
        self.failed += 1;
        self.again = Some(Instant::now() + wait_after(self.failed));
    }

    /// Returns the last place of the mouse over a cover, or `None` if it was
    /// over none or there is no connection.
    ///
    /// Call this only while a window is in full screen, because it can start
    /// to connect.
    pub fn mouse(&mut self) -> Option<Mouse> {
        let state = &mut self.wayland()?.state;
        state.hear_rest();
        state.sight.mouse(|screen| {
            state
                .covers
                .iter()
                .any(|cover| cover.screen.screen == screen)
        })
    }

    /// Covers the screens in `covers`, and removes all other covers. Without a
    /// connection, this starts to connect and covers nothing yet.
    pub fn show(&mut self, covers: &[Area]) {
        if let Some(wayland) = self.wayland() {
            wayland.state.show(covers);
            wayland.queue.flush().ok();
        }
    }

    /// Forgets the mouse, and stops the reports about input from the
    /// compositor.
    ///
    /// Call this when no window is in full screen. It never starts to connect.
    pub fn forget(&mut self) {
        if self.wayland.is_some()
            && let Some(wayland) = self.wayland()
        {
            wayland.state.sight = Sight::default();
            if let Some(rest) = wayland.state.rest.take() {
                rest.destroy();
                wayland.queue.flush().ok();
            }
        }
    }
}

/// The wait after `failed` tries in a row that failed.
fn wait_after(failed: u32) -> Duration {
    let doubled = 1_u32 << failed.saturating_sub(1).min(6);
    (FIRST_WAIT * doubled).min(MAX_WAIT)
}

/// What a try to connect came to.
enum Connected {
    Made(Box<Wayland>),
    /// The compositor can't have covers.
    Never,
    /// It may yet: it isn't up, or went.
    Failed,
}

struct Wayland {
    queue: EventQueue<State>,
    state: State,
}

impl Wayland {
    fn connect() -> Connected {
        let Ok(connection) = Connection::connect_to_env() else {
            return Connected::Failed;
        };
        let Ok((globals, mut queue)) = registry_queue_init::<State>(&connection) else {
            return Connected::Failed;
        };
        let qh = queue.handle();
        let Some(kit) = Kit::bind(&globals, &qh) else {
            return Connected::Never;
        };
        let mut state = State {
            kit,
            qh: qh.clone(),
            outputs: Vec::new(),
            covers: Vec::new(),
            seat: None,
            pointer: None,
            sight: Sight::default(),
            rest: None,
        };
        let registry = globals.registry();
        globals.contents().with_list(|list| {
            for global in list {
                state.added(registry, global.name, &global.interface, global.version);
            }
        });
        // What each output and the seat are.
        if queue.roundtrip(&mut state).is_err() {
            return Connected::Failed;
        }
        Connected::Made(Box::new(Wayland { queue, state }))
    }

    /// Read and handle what the compositor has sent, without waiting for
    /// more: false once the connection is lost.
    fn dispatch(&mut self) -> bool {
        let fatal = |error: &WaylandError| !matches!(error, WaylandError::Io(error) if error.kind() == io::ErrorKind::WouldBlock);
        if let Err(error) = self.queue.flush()
            && fatal(&error)
        {
            return false;
        }
        if let Some(guard) = self.queue.prepare_read()
            && let Err(error) = guard.read()
            && fatal(&error)
        {
            return false;
        }
        self.queue.dispatch_pending(&mut self.state).is_ok()
    }
}

/// What every cover is made with.
struct Kit {
    compositor: WlCompositor,
    layers: ZwlrLayerShellV1,
    viewporter: WpViewporter,
    /// Says when input rests, where the compositor can (version 2).
    idle: Option<ExtIdleNotifierV1>,
    /// One black pixel, scaled over a whole output.
    black: WlBuffer,
}

impl Kit {
    fn bind(globals: &GlobalList, qh: &QueueHandle<State>) -> Option<Kit> {
        let Ok(layers) = globals.bind::<ZwlrLayerShellV1, _, _>(qh, 1..=4, ()) else {
            log::info!(
                "Black out other screens: the compositor has no layer-shell, so nothing covers them"
            );
            return None;
        };
        let compositor = globals.bind::<WlCompositor, _, _>(qh, 1..=4, ()).ok()?;
        let viewporter = globals.bind::<WpViewporter, _, _>(qh, 1..=1, ()).ok()?;
        let shm = globals.bind::<WlShm, _, _>(qh, 1..=1, ()).ok()?;
        let idle = globals.bind::<ExtIdleNotifierV1, _, _>(qh, 2..=2, ()).ok();
        Some(Kit {
            compositor,
            layers,
            viewporter,
            idle,
            black: black(&shm, qh)?,
        })
    }
}

/// One black pixel, in memory the compositor reads.
fn black(shm: &WlShm, qh: &QueueHandle<State>) -> Option<WlBuffer> {
    // SAFETY: the name is a C string; memfd_create makes a file that's
    // ours alone.
    let fd = unsafe { libc::memfd_create(c"plays-blackout".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    // SAFETY: a file descriptor just made, owned by nothing else.
    let file = unsafe { File::from_raw_fd(fd) };
    // Four bytes of zeros: a pixel of XRGB8888, black.
    file.set_len(4).ok()?;
    let pool = shm.create_pool(file.as_fd(), 4, qh, ());
    let buffer = pool.create_buffer(0, 1, 1, 4, wl_shm::Format::Xrgb8888, qh, ());
    pool.destroy();
    Some(buffer)
}

struct State {
    kit: Kit,
    qh: QueueHandle<State>,
    outputs: Vec<Output>,
    covers: Vec<Cover>,
    seat: Option<WlSeat>,
    pointer: Option<WlPointer>,
    sight: Sight,
    /// Says when input rests, while a window is full screen.
    rest: Option<ExtIdleNotificationV1>,
}

struct Output {
    /// Its global's name, which it's removed by.
    global: u32,
    output: WlOutput,
    position: Option<(i32, i32)>,
    size: Option<(i32, i32)>,
    scale: i32,
    /// Where gpui has it, once the compositor has said.
    bounds: Option<Bounds<Pixels>>,
}

struct Cover {
    screen: Area,
    /// Its output's global name.
    output: u32,
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    viewport: WpViewport,
    /// The size the compositor gave it, once it has.
    size: Option<Size>,
}

/// A width and height, as the compositor gives a cover.
type Size = (u32, u32);

impl Cover {
    fn destroy(&self) {
        self.viewport.destroy();
        self.layer.destroy();
        self.surface.destroy();
    }
}

impl State {
    fn added(&mut self, registry: &WlRegistry, name: u32, interface: &str, version: u32) {
        let qh = &self.qh;
        if interface == WlOutput::interface().name {
            self.outputs.push(Output {
                global: name,
                output: registry.bind(name, version.min(4), qh, name),
                position: None,
                size: None,
                scale: 1,
                bounds: None,
            });
        } else if interface == WlSeat::interface().name && self.seat.is_none() {
            self.seat = Some(registry.bind(name, version.min(5), qh, ()));
        }
    }

    fn removed(&mut self, name: u32) {
        let Some(index) = self.outputs.iter().position(|output| output.global == name) else {
            return;
        };
        let output = self.outputs.remove(index);
        self.covers.retain(|cover| {
            let gone = cover.output == name;
            if gone {
                cover.destroy();
            }
            !gone
        });
        if output.output.version() >= 3 {
            output.output.release();
        }
    }

    fn show(&mut self, covers: &[Area]) {
        let outputs: Vec<_> = self
            .outputs
            .iter()
            .filter_map(|output| Some((output.global, output.bounds?)))
            .collect();
        let wanted = outputs_of(covers, &outputs);
        self.covers.retain(|cover| {
            let keep = wanted.contains(&(cover.output, cover.screen.clone()));
            if !keep {
                cover.destroy();
            }
            keep
        });
        for (output, screen) in wanted {
            let up = self
                .covers
                .iter()
                .any(|cover| cover.output == output && cover.screen == screen);
            if !up {
                self.cover(output, screen);
            }
        }
    }

    /// Put a black layer over `output`, which shows once the compositor
    /// says how big it is.
    fn cover(&mut self, output: u32, screen: Area) {
        let Some(on) = self.outputs.iter().find(|on| on.global == output) else {
            return;
        };
        let qh = &self.qh;
        let surface = self.kit.compositor.create_surface(qh, ());
        let layer = self.kit.layers.get_layer_surface(
            &surface,
            Some(&on.output),
            Layer::Overlay,
            "plays-blackout".into(),
            qh,
            (),
        );
        layer.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
        layer.set_size(0, 0);
        // Over panels too, not beside them.
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        let viewport = self.kit.viewporter.get_viewport(&surface, qh, ());
        surface.commit();
        self.covers.push(Cover {
            screen,
            output,
            surface,
            layer,
            viewport,
            size: None,
        });
    }

    /// Hear when input rests, where the compositor says, until `forget`.
    /// Till it says so, it hasn't: it tells of input only once it has.
    fn hear_rest(&mut self) {
        if self.rest.is_none()
            && let (Some(idle), Some(seat)) = (&self.kit.idle, &self.seat)
        {
            let timeout = super::POLL.as_millis() as u32;
            self.rest = Some(idle.get_input_idle_notification(timeout, seat, &self.qh, ()));
            self.sight.rested(false);
        }
    }
}

/// Returns the output for each screen to cover, as the global name of the
/// output and the screen.
///
/// `outputs` has the global name and the bounds of each output. An output
/// belongs to the screen with the same bounds. Mirrored outputs have the same
/// bounds. They are covered only if all of their screens must be, because one
/// of them can show the window in full screen.
pub fn outputs_of(covers: &[Area], outputs: &[(u32, Bounds<Pixels>)]) -> Vec<(u32, Area)> {
    let mut found = Vec::new();
    for (nth, (output, bounds)) in outputs.iter().enumerate() {
        let screens: Vec<_> = covers
            .iter()
            .filter(|screen| screen.bounds == *bounds)
            .collect();
        let alike = outputs.iter().filter(|(_, other)| other == bounds).count();
        if screens.len() < alike {
            continue;
        }
        // Of the outputs at these bounds, which this is.
        let before = outputs[..nth]
            .iter()
            .filter(|(_, other)| other == bounds)
            .count();
        found.push((*output, screens[before].clone()));
    }
    found
}

/// Returns the bounds of an output in gpui.
///
/// `position` and `pixels` are the position and the size that the compositor
/// gives, and `scale` is the factor by which both are divided. Returns `None`
/// until the compositor gives both.
pub fn bounds(
    position: Option<(i32, i32)>,
    pixels: Option<(i32, i32)>,
    scale: i32,
) -> Option<Bounds<Pixels>> {
    let ((x, y), (width, height)) = position.zip(pixels)?;
    let bounds = Bounds::new(
        point(DevicePixels(x), DevicePixels(y)),
        size(DevicePixels(width), DevicePixels(height)),
    );
    Some(bounds.to_pixels(scale as f32))
}

/// What the covers know about the mouse: its last place on a cover, the
/// buttons that are down, and whether the user stopped all input.
#[derive(Default)]
pub struct Sight {
    /// The screen of the cover it was last over, and where it last moved
    /// on one.
    seen: Option<(Area, (f64, f64))>,
    buttons: u32,
    stirring: bool,
}

impl Sight {
    /// Records that the mouse is over the cover of `screen`, at the point `at`
    /// on the cover.
    ///
    /// If the mouse was over a cover before, its recorded position does not
    /// change until it moves. A new cover that appears under a mouse at rest
    /// is therefore not a move.
    pub fn entered(&mut self, screen: Area, at: (f64, f64)) {
        let at = self
            .seen
            .take()
            .map_or_else(|| on(&screen, at), |(_, was)| was);
        self.seen = Some((screen, at));
    }

    /// Records that the mouse moved to the point `at` on the current cover.
    pub fn moved(&mut self, at: (f64, f64)) {
        if let Some((screen, was)) = &mut self.seen {
            *was = on(screen, at);
        }
    }

    /// Records that the mouse left the cover. No button counts as down
    /// afterward.
    pub fn left(&mut self) {
        self.buttons = 0;
    }

    /// Records that a button went down, or up if `down` is `false`.
    pub fn pressed(&mut self, down: bool) {
        self.buttons = if down {
            self.buttons + 1
        } else {
            self.buttons.saturating_sub(1)
        };
    }

    /// Records whether the user stopped all input, as the compositor reports.
    pub fn rested(&mut self, rested: bool) {
        self.stirring = !rested;
    }

    /// Returns the last place of the mouse over a cover, or `None` if it was
    /// over none.
    ///
    /// `covered` returns `true` for a screen with a cover. The mouse is busy
    /// while a button is down. Without a cover on its screen, it is also busy
    /// until the user stops all input.
    pub fn mouse(&self, covered: impl Fn(u32) -> bool) -> Option<Mouse> {
        let (screen, at) = self.seen.as_ref()?;
        Some(Mouse {
            // Each output is a screen of its own.
            spot: Spot {
                screen: screen.screen,
                at: None,
            },
            at: *at,
            busy: self.buttons > 0 || (self.stirring && !covered(screen.screen)),
        })
    }
}

/// `at` on `screen`'s cover, on the whole desktop.
fn on(screen: &Area, (x, y): (f64, f64)) -> (f64, f64) {
    let origin = screen.bounds.origin;
    (
        f64::from(f32::from(origin.x)) + x,
        f64::from(f32::from(origin.y)) + y,
    )
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => state.added(registry, name, &interface, version),
            wl_registry::Event::GlobalRemove { name } => state.removed(name),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for State {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state
            .outputs
            .iter_mut()
            .find(|output| output.global == *global)
        else {
            return;
        };
        match event {
            wl_output::Event::Geometry { x, y, .. } => output.position = Some((x, y)),
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                ..
            } if flags.contains(wl_output::Mode::Current) => {
                output.size = Some((width, height));
            }
            wl_output::Event::Scale { factor } => output.scale = factor,
            wl_output::Event::Done => {
                output.bounds = bounds(output.position, output.size, output.scale);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        else {
            return;
        };
        let has = capabilities.contains(wl_seat::Capability::Pointer);
        match (&state.pointer, has) {
            (None, true) => state.pointer = Some(seat.get_pointer(qh, ())),
            (Some(pointer), false) => {
                if pointer.version() >= 3 {
                    pointer.release();
                }
                state.pointer = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                let Some(cover) = state.covers.iter().find(|cover| cover.surface == surface) else {
                    return;
                };
                // No arrow on black.
                pointer.set_cursor(serial, None, 0, 0);
                state
                    .sight
                    .entered(cover.screen.clone(), (surface_x, surface_y));
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => state.sight.moved((surface_x, surface_y)),
            wl_pointer::Event::Leave { .. } => state.sight.left(),
            wl_pointer::Event::Button {
                state: WEnum::Value(button),
                ..
            } => state
                .sight
                .pressed(button == wl_pointer::ButtonState::Pressed),
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(index) = state.covers.iter().position(|cover| cover.layer == *layer) else {
            return;
        };
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                let cover = &mut state.covers[index];
                layer.ack_configure(serial);
                if width == 0 || height == 0 {
                    return;
                }
                cover.viewport.set_destination(width as i32, height as i32);
                cover.surface.attach(Some(&state.kit.black), 0, 0);
                cover.surface.damage(0, 0, i32::MAX, i32::MAX);
                cover.surface.commit();
                cover.size = Some((width, height));
            }
            zwlr_layer_surface_v1::Event::Closed => state.covers.remove(index).destroy(),
            _ => {}
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => state.sight.rested(true),
            ext_idle_notification_v1::Event::Resumed => state.sight.rested(false),
            _ => {}
        }
    }
}

delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlShmPool);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
delegate_noop!(State: ZwlrLayerShellV1);
delegate_noop!(State: ExtIdleNotifierV1);

#[cfg(test)]
#[path = "tests/wayland.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/wayland_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/wayland_hardware.rs"]
mod hardware;
