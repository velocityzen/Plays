//! The screens a player window can show on, for Output Device (Video →
//! Output Device, and the block's cast menu), and where new windows open. On
//! macOS an AirPlay screen is one of them once it is connected (Control
//! Center → Screen Mirroring, as a separate screen), and macOS sends the
//! sound to it too; names and moves there go to AppKit. On X11 each monitor
//! is a screen, by its product's name (EDID), and gpui moves windows; on
//! Wayland a screen is an output, by the compositor's description of it,
//! and the compositor places windows, so a window goes full screen on one
//! only as far as it agrees.
//!
//! New windows open on the screen in use, not always on the main one: a
//! block's own window beside the window it left, or where it was dropped,
//! and others on the screen of Plays' window in front, or with the mouse
//! when none is. A window's
//! bounds are relative to its screen, as gpui opens and reports them.

use std::rc::Rc;

use gpui::{
    App, Bounds, DisplayId, Global, Pixels, PlatformDisplay, Point, Size, Subscription, Window,
    point,
};

use crate::ui::theme::layout::WINDOW_GAP;

/// A screen, as the system names it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Screen {
    /// gpui's id for it: on macOS, its `CGDirectDisplayID`.
    pub id: u32,
    pub name: String,
    /// Where it is, as gpui has screens' bounds.
    pub bounds: Bounds<Pixels>,
    /// It's the computer's own, a laptop's: as macOS says; never elsewhere.
    pub built_in: bool,
}

/// The screens connected, in the system's order.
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

/// The screens connected when last looked (`watch`), as asking for them is
/// too slow on X11 (a few round trips to the X server for each, and their
/// EDIDs) to do for every frame drawn, or as often as Black out looks
/// where the mouse is.
struct Connected(Vec<Screen>);
impl Global for Connected {}

/// The screens connected, as last looked (`watch`); looked at now where
/// nothing watches them, as in tests.
pub fn connected(cx: &App) -> Vec<Screen> {
    cx.try_global::<Connected>()
        .map_or_else(|| list(cx), |connected| connected.0.clone())
}

/// Take `screens` as the ones last looked at, as `watch` does.
#[cfg(test)]
pub fn remember(screens: Vec<Screen>, cx: &mut App) {
    cx.set_global(Connected(screens));
}

/// Look at the screens now, and again whenever the system says they
/// changed (on macOS AppKit, on X11 RandR, on Wayland the outputs), drawing
/// the windows again when one comes, goes or moves.
pub fn watch(cx: &mut App) {
    let now = list(cx);
    cx.set_global(Connected(now));
    cx.on_displays_change(look).detach();
}

/// Look at the screens again, as they changed.
fn look(cx: &mut App) {
    let now = list(cx);
    if cx.global::<Connected>().0 != now {
        cx.set_global(Connected(now));
        cx.refresh_windows();
    }
}

/// Run `then` whenever the screens connected change: one comes, goes or
/// moves, as `watch` sees it.
pub fn on_change(cx: &mut App, mut then: impl FnMut(&mut App) + 'static) -> Subscription {
    cx.observe_global::<Connected>(move |cx| then(cx))
}

/// gpui's id for screen `id`, while it is connected.
pub fn find(id: u32, cx: &App) -> Option<DisplayId> {
    cx.displays()
        .into_iter()
        .map(|screen| screen.id())
        .find(|&found| u32::from(found) == id)
}

/// The screen with the mouse and where on it the mouse is, relative to it,
/// as windows' bounds are: on macOS, which says; none elsewhere, nor in
/// tests but where they put it (`MouseAt`).
pub fn with_mouse_at(cx: &App) -> Option<(Rc<dyn PlatformDisplay>, Point<Pixels>)> {
    #[cfg(test)]
    let put = cx.try_global::<MouseAt>().map(|mouse| (mouse.0, mouse.1));
    #[cfg(not(test))]
    let put = None;
    let (id, at) = put.or_else(os::mouse)?;
    Some((cx.find_display(find(id, cx)?)?, at))
}

/// Where `with_mouse_at` says the mouse is, in tests: on screen `.0`, at
/// `.1` on it.
#[cfg(test)]
pub struct MouseAt(pub u32, pub Point<Pixels>);

#[cfg(test)]
impl Global for MouseAt {}

/// The screen `window` is on.
pub fn of(window: &Window, cx: &App) -> Option<u32> {
    window.display(cx).map(|screen| u32::from(screen.id()))
}

/// Put `window`, out of full screen, full screen on screen `id`. macOS
/// goes full screen where a window is, so it moves there first, centered,
/// at its size or as much of it as fits; on X11 gpui moves it, and Wayland
/// asks the compositor, which may keep it where it is.
pub fn full_screen_on(window: &Window, id: u32, cx: &App) {
    os::move_to(window, id, cx);
    match find(id, cx) {
        Some(screen) => window.fullscreen_on(screen),
        None if !window.is_fullscreen() => window.toggle_fullscreen(),
        None => {}
    }
}

/// Put `window` at `bounds` on screen `id`, as gpui opens windows there.
/// Not on Wayland, which places windows itself, and not for a window that
/// is full screen. On macOS, once Plays is done with what it's doing.
pub fn put(window: &Window, id: u32, bounds: Bounds<Pixels>, cx: &App) {
    os::put(window, id, bounds, cx);
}

/// Whether the compositor places windows, rather than Plays: on Wayland,
/// where gpui runs when there is a Wayland display.
pub fn placed_by_compositor() -> bool {
    os::placed_by_compositor()
}

/// The screen a new window opens on: the one with Plays' window in front,
/// or else, on macOS, the one with the mouse. `None` leaves it to the
/// system, which opens it on the main screen. Ask it once whatever asked
/// for the window is done with its own (`App::defer`), or the window in
/// front can't say where it is.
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

/// Where a window of `size` goes beside the window at `from` on a screen
/// of `room` (bounds relative to the screen): to its right, or else to its
/// left, the tops level, or centered where neither side has room. On the
/// screen, as far as it fits.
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

/// Where a window of `size` goes beside the window at `from`, as `beside`
/// has it, but a step down and to the right of it where that would cover
/// it from its very corner, as windows opened one after another would
/// all in the middle of the screen.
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

/// Where a window of `size` goes centered on `at`, on a screen of `room`
/// (bounds relative to the screen), as far as it fits.
pub fn centered_on(at: Point<Pixels>, size: Size<Pixels>, room: Bounds<Pixels>) -> Bounds<Pixels> {
    inside(Bounds::centered_at(at, size), room)
}

/// `bounds` moved onto a screen of `room`, and made smaller where it is
/// bigger than that.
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

// What it asks of AppKit, the blackout asks too.
#[cfg(target_os = "macos")]
#[path = "mod+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "mod+linux.rs"]
mod os;

#[cfg(test)]
mod tests;
