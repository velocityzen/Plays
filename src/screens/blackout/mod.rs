//! Covers the other screens in black while a player window is in full screen.
//!
//! This is for projectors, TVs and dark rooms. The setting is Settings →
//! Windows → Black out other screens. The covers disappear when full screen
//! ends or another app comes to the front. If the mouse moves or clicks on a
//! covered screen, that screen shows again until the mouse rests for 3
//! seconds.
//!
//! The covers are windows of the system and not of gpui, because they are only
//! black and must never get the focus:
//!
//! - On macOS, they are above the menu bar and the Dock, on every Space.
//! - On X11, there is one for each monitor, and the window manager ignores
//!   them.
//! - On Wayland, there is one layer for each output. This needs a compositor
//!   with the layer-shell protocol, such as Sway, KDE or Hyprland. GNOME does
//!   not have it.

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

/// A screen that a cover can go over.
#[derive(Clone, PartialEq, Debug)]
pub struct Area {
    /// The id of the screen in gpui.
    pub screen: u32,
    /// The bounds of the screen in gpui.
    pub bounds: Bounds<Pixels>,
}

/// A place on a screen.
///
/// `at` is the point in the coordinates of gpui, or `None` if only the screen
/// is known.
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

    /// Returns `true` if the point `at` is on the screen.
    ///
    /// The left and the top edges belong to the screen. The right and the
    /// bottom edges belong to the screens beside it.
    pub fn has_point(&self, at: Point<Pixels>) -> bool {
        let bounds = &self.bounds;
        (bounds.left()..bounds.right()).contains(&at.x)
            && (bounds.top()..bounds.bottom()).contains(&at.y)
    }
}

/// Returns the screens to cover.
///
/// These are all `screens` except those with a window in full screen and the
/// one that the mouse shows. The list is empty if `full_screen` is empty.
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

/// The state of the mouse, as the system tells it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mouse {
    /// The screen with the mouse, and the point on it if that is known.
    pub spot: Spot,
    /// The position on the desktop in the units of the system. It is only for
    /// comparison, to notice that the mouse moved.
    pub at: (f64, f64),
    /// Whether the mouse counts as in use although it does not move, because a
    /// button is down.
    ///
    /// On Wayland, this is also `true` after a cover disappears, until the
    /// user stops all input. The app cannot see the mouse there without the
    /// cover.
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

/// Starts to cover screens while the setting is on.
///
/// While it is on, this looks at the mouse and at the windows in full screen
/// every 100 milliseconds, and also when the screens change. `plays` returns
/// `true` for a player window. Other windows in full screen do not count.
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

/// Covers exactly the screens that must be black now, and removes all other
/// covers.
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
