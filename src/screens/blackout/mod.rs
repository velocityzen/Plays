//! Settings → Appearance → Black out other screens: while a player window
//! is full screen, every other screen is covered in black, for
//! projectors, TVs and dark rooms. The covers go as soon as full screen
//! ends or another app is in front. Moving the mouse on a covered screen,
//! or clicking it, brings it back until the mouse has rested a moment.
//!
//! The covers are plain black windows of the system's own rather than
//! gpui's, as nothing is drawn in them and they must never take the focus:
//! on macOS above the menu bar and Dock, on every Space; on X11 one per
//! monitor, which gpui counts as a screen, that the window manager leaves
//! alone; on Wayland, which lets no app place windows, a layer over each
//! output, where the compositor has layer-shell (Sway, KDE, Hyprland; not
//! GNOME).

#[cfg(all(target_os = "macos", not(test)))]
#[path = "mod+macos.rs"]
mod macos;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;

use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, App, Bounds, Global, Pixels, Point};

use crate::screens;
use crate::settings::Settings;

/// What a cover can go over: a screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Area {
    /// The screen it is on, as gpui numbers them.
    pub screen: u32,
    /// Where it is on the screen, as gpui has bounds there.
    pub bounds: Bounds<Pixels>,
}

/// Somewhere on a screen: at a point, where that is known.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub screen: u32,
    pub at: Option<Point<Pixels>>,
}

impl Area {
    /// Whether `spot` is on it.
    fn has(&self, spot: &Spot) -> bool {
        self.screen == spot.screen && spot.at.is_none_or(|at| self.has_point(at))
    }

    /// Whether `at` is on it. A screen has its left and top edges, and
    /// leaves its right and bottom ones to its neighbors.
    pub fn has_point(&self, at: Point<Pixels>) -> bool {
        let bounds = &self.bounds;
        (bounds.left()..bounds.right()).contains(&at.x)
            && (bounds.top()..bounds.bottom()).contains(&at.y)
    }
}

/// The screens to cover: every one but those with a window full screen on
/// them, and the one the mouse is showing; none while no window is.
pub fn to_cover(screens: &[Area], full_screen: &[Spot], shown: Option<Spot>) -> Vec<Area> {
    if full_screen.is_empty() {
        return Vec::new();
    }
    screens
        .iter()
        .filter(|screen| {
            !full_screen.iter().any(|spot| screen.has(spot))
                && !shown.is_some_and(|spot| screen.has(&spot))
        })
        .cloned()
        .collect()
}

/// Where the mouse is, as the system says.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mouse {
    /// The screen it is on, and where, as gpui has it.
    pub spot: Spot,
    /// Where it is on the whole desktop, in the system's own terms, to tell
    /// it moved.
    pub at: (f64, f64),
    /// It's in use though it may not move: a button is down; or, on
    /// Wayland, where a cover sees it only while it's over it, input that
    /// hasn't rested once the cover went.
    pub busy: bool,
}

/// Which screen the mouse shows: the one it is on, from when it moves or
/// clicks there until it has rested `PEEK`.
#[derive(Default)]
struct Peek {
    last: Option<(f64, f64)>,
    stirred: Option<Instant>,
}

impl Peek {
    fn showing(&mut self, mouse: Option<Mouse>, now: Instant) -> Option<Spot> {
        let mouse = mouse?;
        if mouse.busy || self.last.is_some_and(|last| last != mouse.at) {
            self.stirred = Some(now);
        }
        self.last = Some(mouse.at);
        self.stirred
            .is_some_and(|stirred| now - stirred < PEEK)
            .then_some(mouse.spot)
    }
}

/// The covers up, and how to put them up.
#[derive(Default)]
struct Blackout {
    covered: Vec<Area>,
    peek: Peek,
    native: Native,
    /// Something looks, every `POLL`, at what to cover.
    watching: bool,
    /// Whether a window is one that covers go up for, full screen: a player
    /// window. None are till it's watched.
    plays: Option<fn(AnyWindowHandle) -> bool>,
}

impl Global for Blackout {}

/// Look, every `POLL` while the setting is on, at what to cover, for the
/// mouse and windows full screen, those that `plays` says are player
/// windows; and at once as the screens change: while it's off, nothing
/// wakes for it.
pub fn watch(plays: fn(AnyWindowHandle) -> bool, cx: &mut App) {
    cx.default_global::<Blackout>().plays = Some(plays);
    cx.observe_global::<Settings>(start_watching).detach();
    screens::on_change(cx, follow_screens).detach();
    start_watching(cx);
}

/// Cover the screens as they are now, one come, gone or moved, while
/// the setting is on.
fn follow_screens(cx: &mut App) {
    if cx.global::<Settings>().black_out_screens {
        update(cx);
    }
}

/// Start looking, when the setting is on and nothing looks yet. Turned
/// off, it looks once more, to take the covers away, and stops.
fn start_watching(cx: &mut App) {
    if !cx.global::<Settings>().black_out_screens || cx.default_global::<Blackout>().watching {
        return;
    }
    cx.global_mut::<Blackout>().watching = true;
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(POLL).await;
            let on = cx.update(|cx| {
                update(cx);
                let on = cx.global::<Settings>().black_out_screens;
                cx.global_mut::<Blackout>().watching = on;
                on
            });
            if !on.unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}

/// Cover the screens to cover now, and only those.
pub fn update(cx: &mut App) {
    let (full_screen, scale) =
        if cx.global::<Settings>().black_out_screens && cx.active_window().is_some() {
            full_screen(cx)
        } else {
            (Vec::new(), 1.)
        };
    let screens = if full_screen.is_empty() {
        Vec::new()
    } else {
        screens(cx)
    };
    let now = ui::now(cx);
    let blackout = cx.default_global::<Blackout>();
    let wanted = if full_screen.is_empty() {
        blackout.peek = Peek::default();
        blackout.native.forget();
        Vec::new()
    } else {
        let shown = blackout
            .peek
            .showing(blackout.native.mouse(&screens, scale), now);
        to_cover(&screens, &full_screen, shown)
    };
    if wanted != blackout.covered {
        blackout.native.show(&wanted, scale);
        blackout.covered = wanted;
    }
}

/// Where Plays' windows full screen are, and the scale of the first,
/// which on X11 is every window's.
fn full_screen(cx: &mut App) -> (Vec<Spot>, f32) {
    let plays = cx.default_global::<Blackout>().plays;
    let mut scale = 1.;
    let spots = cx
        .windows()
        .into_iter()
        .filter(|&window| plays.is_some_and(|plays| plays(window)))
        .filter_map(|handle| {
            handle
                .update(cx, |_, window, cx| {
                    if !window.is_fullscreen() {
                        return None;
                    }
                    scale = window.scale_factor();
                    Some(Spot {
                        screen: screens::of(window, cx)?,
                        at: Some(window.bounds().center()),
                    })
                })
                .ok()
                .flatten()
        })
        .collect();
    (spots, scale)
}

/// The screens, each one a cover can go over, as last looked at
/// (`screens::connected`): asking the system as often as the mouse is
/// looked at is too slow on X11.
fn screens(cx: &App) -> Vec<Area> {
    screens::connected(cx)
        .into_iter()
        .map(|screen| Area {
            screen: screen.id,
            bounds: screen.bounds,
        })
        .collect()
}

#[cfg(all(target_os = "macos", not(test)))]
use macos::Covers as Native;

/// How often it looks at what to cover while it's on, for the mouse and
/// windows full screen, which nothing tells of.
pub(crate) const POLL: Duration = Duration::from_millis(100);
/// How long a covered screen shows after the mouse moved or clicked on it,
/// as it rests there.
const PEEK: Duration = Duration::from_secs(3);

/// On Linux, X11's covers or Wayland's, as gpui runs on either.
#[cfg(all(target_os = "linux", not(test)))]
#[derive(Default)]
struct Native {
    x11: x11::Covers,
    wayland: wayland::Covers,
}

#[cfg(all(target_os = "linux", not(test)))]
impl Native {
    fn mouse(&mut self, screens: &[Area], scale: f32) -> Option<Mouse> {
        if screens::placed_by_compositor() {
            self.wayland.mouse()
        } else {
            self.x11.mouse(screens, scale)
        }
    }

    fn show(&mut self, covers: &[Area], scale: f32) {
        if screens::placed_by_compositor() {
            self.wayland.show(covers);
        } else {
            self.x11.show(covers, scale);
        }
    }

    /// Nothing is full screen: X11 says where the mouse is when asked.
    fn forget(&mut self) {
        self.wayland.forget();
    }
}

/// Tests, and systems without covers, put none up; where the mouse is
/// they know only as a test says.
#[cfg(any(test, not(any(target_os = "macos", target_os = "linux"))))]
#[derive(Default)]
struct Native {
    mouse: Option<Mouse>,
}

#[cfg(any(test, not(any(target_os = "macos", target_os = "linux"))))]
impl Native {
    fn mouse(&mut self, _: &[Area], _: f32) -> Option<Mouse> {
        self.mouse
    }

    fn show(&mut self, _: &[Area], _: f32) {}

    fn forget(&mut self) {}
}

#[cfg(test)]
#[path = "tests/mod_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
