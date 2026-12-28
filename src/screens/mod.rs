//! The screens of the computer, and the places of windows on them.
//!
//! The command Output Device, in the Video menu and in the cast menu of a
//! block, shows a window on one of these screens. An AirPlay screen is one of
//! them after the user connects it as a separate screen, in Control Center →
//! Screen Mirroring. macOS then also sends the sound to it.
//!
//! The systems differ:
//!
//! - On macOS, AppKit gives the names of the screens and moves the windows.
//! - On X11, each monitor is a screen. Its name comes from its product data
//!   (EDID), and gpui moves the windows.
//! - On Wayland, each output is a screen, with the description that the
//!   compositor gives. The compositor is the program that shows all windows.
//!   It also chooses their places, so it can refuse to show a window in full
//!   screen on a given screen.
//!
//! A new window opens on the screen that is in use. This is the screen of the
//! window in front, or else the screen with the mouse. The new window for a
//! single block opens beside its old window, or where the user dropped the
//! block.
//!
//! The coordinates are those of gpui. On macOS, the bounds of a window are
//! relative to its screen. On X11, they are relative to the desktop.

use std::collections::BTreeSet;
use std::rc::Rc;

use gpui::{
    App, Bounds, DisplayId, Global, Pixels, PlatformDisplay, Point, Size, Subscription, Window,
    point,
};

use crate::hooks::Unhooked;
use ui::theme::layout::WINDOW_GAP;

/// A screen of the computer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Screen {
    /// The id in gpui. On macOS, this is the `CGDirectDisplayID`.
    pub id: u32,
    /// The name that the system gives. If it gives none, this is `Screen 1`,
    /// `Screen 2` and so on.
    pub name: String,
    /// The bounds in gpui. On macOS, the origin is always 0. On other systems,
    /// it is the position on the desktop.
    pub bounds: Bounds<Pixels>,
    /// Whether the screen is a part of the computer, as in a laptop. This is
    /// known only on macOS, and `false` elsewhere.
    pub built_in: bool,
}

/// Returns the connected screens, in the order that the system gives.
///
/// This asks the system, which is slow on X11. Use [`connected`] for code that
/// runs often.
pub fn list(cx: &App) -> Vec<Screen> {
    let names = os::names();
    cx.displays()
        .iter()
        .enumerate()
        .map(|(index, screen)| {
            let id = u32::from(screen.id());
            let name = names
                .iter()
                .find(|(screen, _)| *screen == id)
                .map(|(_, name)| name.clone())
                .or_else(|| screen.name())
                .unwrap_or_else(|| format!("Screen {}", index + 1));
            Screen {
                id,
                name,
                bounds: screen.bounds(),
                built_in: os::is_built_in(id),
            }
        })
        .collect()
}

/// Returns the width and the height of `screen` in pixels.
///
/// If the system does not say how many pixels the screen shows, this is the
/// size of its bounds.
pub fn pixels(screen: &Screen, cx: &App) -> (u32, u32) {
    os::pixels(screen.id)
        .or_else(|| display_pixels(screen.id, cx))
        .unwrap_or_else(|| {
            let size = screen.bounds.size;
            (
                f32::from(size.width).round() as u32,
                f32::from(size.height).round() as u32,
            )
        })
}

/// The pixels across and down that gpui says screen `id` shows, where it
/// says more than its bounds.
fn display_pixels(id: u32, cx: &App) -> Option<(u32, u32)> {
    let display = (cx.displays().into_iter()).find(|display| u32::from(display.id()) == id)?;
    let size = display.pixel_size()?;
    Some((
        u32::try_from(size.width.0).ok()?,
        u32::try_from(size.height.0).ok()?,
    ))
}

/// Returns `true` if `screen` shows HDR (high dynamic range).
///
/// Only macOS tells this. On other systems it is `false`, because Plays
/// converts HDR to SDR there. The value is from the last look of [`watch`]. If
/// nothing watches the screens, this asks the system.
pub fn shows_hdr(screen: &Screen, cx: &App) -> bool {
    cx.try_global::<Connected>().map_or_else(
        || os::shows_hdr(screen.id),
        |connected| connected.hdr.contains(&screen.id),
    )
}

/// The screens connected when last looked (`watch`), as asking for them is
/// too slow on X11 (a few round trips to the X server for each, and their
/// EDIDs) to do for every frame drawn, or as often as Black out looks
/// where the mouse is.
struct Connected {
    screens: Vec<Screen>,
    /// The ids of those that show HDR.
    hdr: BTreeSet<u32>,
}
impl Global for Connected {}

/// Returns the connected screens from the last look of [`watch`].
///
/// This is fast enough to call for each frame. If nothing watches the screens,
/// as in tests, this asks the system.
pub fn connected(cx: &App) -> Vec<Screen> {
    cx.try_global::<Connected>()
        .map_or_else(|| list(cx), |connected| connected.screens.clone())
}

/// Reads the connected screens now, and again each time the system reports a
/// change.
///
/// All windows draw again if a screen is connected or removed, moves, or turns
/// HDR on or off.
pub fn watch(cx: &mut App) {
    let screens = list(cx);
    let hdr = showing_hdr(&screens);
    cx.set_global(Connected { screens, hdr });
    cx.on_displays_change(look).detach();
}

/// Look at the screens again, as the system says they changed.
fn look(cx: &mut App) {
    let screens = list(cx);
    let hdr = showing_hdr(&screens);
    seen(screens, hdr, cx);
}

/// The ids of those of `screens` that show HDR, as the system says.
fn showing_hdr(screens: &[Screen]) -> BTreeSet<u32> {
    screens
        .iter()
        .map(|screen| screen.id)
        .filter(|&id| os::shows_hdr(id))
        .collect()
}

/// Take `screens`, of which those `hdr` names show HDR, as connected, if
/// they differ from those last looked at, and draw the windows again.
pub(crate) fn seen(screens: Vec<Screen>, hdr: BTreeSet<u32>, cx: &mut App) {
    let connected = cx.global::<Connected>();
    if connected.screens == screens && connected.hdr == hdr {
        return;
    }
    cx.set_global(Connected { screens, hdr });
    cx.refresh_windows();
}

/// Calls `then` each time the connected screens change, until the returned
/// subscription is dropped.
///
/// This includes a screen that moves, or that turns HDR on or off. It works
/// only after a call of [`watch`].
pub fn on_change(cx: &mut App, mut then: impl FnMut(&mut App) + 'static) -> Subscription {
    cx.observe_global::<Connected>(move |cx| then(cx))
}

/// Returns the id that a screen has now, if it had the id `id` before.
///
/// The system can give a screen a new id. The screen is then the only one with
/// the same `name`. Returns `None` if there is none in `connected`.
pub fn known_again(id: u32, name: Option<&str>, connected: &[Screen]) -> Option<u32> {
    if connected.iter().any(|screen| screen.id == id) {
        return Some(id);
    }
    let mut named = connected
        .iter()
        .filter(|screen| Some(&*screen.name) == name);
    match (named.next(), named.next()) {
        (Some(screen), None) => Some(screen.id),
        _ => None,
    }
}

/// Returns the gpui id of the screen `id`, or `None` if it is not connected.
pub fn find(id: u32, cx: &App) -> Option<DisplayId> {
    cx.displays()
        .into_iter()
        .map(|screen| screen.id())
        .find(|&found| u32::from(found) == id)
}

/// Returns the screen with the mouse, and the position of the mouse from its
/// top left corner.
///
/// Returns `None` on systems other than macOS, which do not tell the position.
pub fn with_mouse_at(cx: &App) -> Option<(Rc<dyn PlatformDisplay>, Point<Pixels>)> {
    let (id, at) = Hooked::mouse_at(cx).or_else(os::mouse)?;
    Some((cx.find_display(find(id, cx)?)?, at))
}

/// Returns the id of the screen that shows `window`, or `None` if no screen
/// does.
pub fn of(window: &Window, cx: &App) -> Option<u32> {
    window.display(cx).map(|screen| u32::from(screen.id()))
}

/// Shows `window` in full screen on the screen `id`. The window must not be in
/// full screen yet.
///
/// macOS uses the screen on which the window is, so the window first moves to
/// the center of the screen `id`. On Wayland, the compositor can choose
/// another screen. If the screen is not connected, the window goes to full
/// screen where it is.
pub fn full_screen_on(window: &Window, id: u32, cx: &App) {
    os::move_to(window, id, cx);
    match find(id, cx) {
        Some(screen) => window.fullscreen_on(screen),
        None if !window.is_fullscreen() => window.toggle_fullscreen(),
        None => {}
    }
}

/// Moves `window` to `bounds` on the screen `id`, in the coordinates that gpui
/// uses for windows.
///
/// The window must not be in full screen. On Wayland, this does nothing. On
/// macOS, the window moves after the current work of the app ends.
pub fn put(window: &Window, id: u32, bounds: Bounds<Pixels>, cx: &App) {
    os::put(window, id, bounds, cx);
}

/// Returns `true` if the compositor chooses the places of windows, as on
/// Wayland.
pub fn placed_by_compositor() -> bool {
    os::placed_by_compositor()
}

/// Returns the screen on which a new window opens.
///
/// This is the screen of the window in front, or else, on macOS, the screen
/// with the mouse. `None` means that the system chooses the screen.
///
/// Do not call this during an update of the window in front, because its
/// screen is then unknown. Use `App::defer` to call it afterward.
pub fn in_use(cx: &mut App) -> Option<DisplayId> {
    let front = cx.active_window().and_then(|handle| {
        handle
            .update(cx, |_, window, cx| {
                window.display(cx).map(|screen| screen.id())
            })
            .ok()
            .flatten()
    });
    front.or_else(|| {
        let mouse = os::with_mouse()?;
        cx.displays()
            .into_iter()
            .map(|screen| screen.id())
            .find(|&id| u32::from(id) == mouse)
    })
}

/// Returns the bounds for a window of the given `size` beside the window at
/// `from`, with the same top edge.
///
/// `room` is the bounds of the screen. The new window goes to the right, or
/// else to the left. If neither side has enough space, it goes to the
/// horizontal center of the screen. It always fits on the screen.
pub fn beside(from: Bounds<Pixels>, size: Size<Pixels>, room: Bounds<Pixels>) -> Bounds<Pixels> {
    let right = from.right() + WINDOW_GAP;
    let left = from.left() - WINDOW_GAP - size.width;
    let x = if right + size.width <= room.right() {
        right
    } else if left >= room.left() {
        left
    } else {
        room.center().x - size.width / 2.
    };
    inside(Bounds::new(point(x, from.top()), size), room)
}

/// Returns the bounds for a window of the given `size` near the window at
/// `from`.
///
/// This is the result of [`beside`]. If that has the same top left corner as
/// `from`, the window goes a step down and to the right instead. It always
/// fits on the screen. `room` is the bounds of the screen.
pub fn next_to(from: Bounds<Pixels>, size: Size<Pixels>, room: Bounds<Pixels>) -> Bounds<Pixels> {
    let bounds = beside(from, size, room);
    if bounds.origin != from.origin {
        return bounds;
    }
    let step = WINDOW_GAP * 2.;
    inside(
        Bounds::new(point(from.left() + step, from.top() + step), size),
        room,
    )
}

/// Returns the bounds for a window of the given `size` with its center at
/// `at`.
///
/// The window moves or gets smaller if it does not fit on the screen, whose
/// bounds are `room`.
pub fn centered_on(at: Point<Pixels>, size: Size<Pixels>, room: Bounds<Pixels>) -> Bounds<Pixels> {
    inside(Bounds::centered_at(at, size), room)
}

/// Returns `bounds` inside `room`, the bounds of a screen.
///
/// They move onto the screen, and get smaller only if they are larger than the
/// screen.
pub fn inside(bounds: Bounds<Pixels>, room: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = bounds.size.min(&room.size);
    let x = bounds
        .left()
        .min(room.right() - size.width)
        .max(room.left());
    let y = bounds
        .top()
        .min(room.bottom() - size.height)
        .max(room.top());
    Bounds::new(point(x, y), size)
}

pub mod blackout;
pub mod refresh_rate;

// What it asks of AppKit, the blackout asks too.
#[cfg(target_os = "macos")]
#[path = "mod+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "mod+linux.rs"]
mod os;

/// The hooks screens call: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// Where a test puts the mouse.
trait Hooks {
    /// The screen the mouse is on, and where on it: none put.
    fn mouse_at(_cx: &App) -> Option<(u32, Point<Pixels>)> {
        None
    }
}

#[cfg(test)]
#[path = "tests/mod_hooks.rs"]
pub(crate) mod hooks;

#[cfg(all(test, target_os = "linux"))]
#[path = "tests/xvfb.rs"]
mod xvfb;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "tests/mod_properties.rs"]
mod properties;
