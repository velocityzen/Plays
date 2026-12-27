//! Plays: how often a window draws: as often as the monitor it is on
//! refreshes, also once that monitor has another rate.

use std::time::Duration;

use x11rb::connection::Connection as _;
use x11rb::protocol::{
    randr::{self, ConnectionExt as _},
    xproto::{self, ConnectionExt as _},
};

use super::{RefreshState, X11Client, X11ClientState, mode_refresh_rate};

/// The time between two frames where RandR says no rate: 60 Hz.
const UNKNOWN: Duration = Duration::from_micros(1_000_000 / 60);

/// A monitor's place on the X screen, and the time between its refreshes.
type Refreshing = (xproto::Rectangle, Duration);

impl X11ClientState {
    /// The time between two refreshes of the monitor with the middle of
    /// `x_window`, or else of the first.
    pub(super) fn refresh_rate_of(&self, x_window: xproto::Window) -> Duration {
        let monitors = self.monitors_refreshing().unwrap_or_default();
        let middle = self.middle_of(x_window);
        rate_at(middle, &monitors).unwrap_or_else(|| {
            log::error!("RandR says no refresh rate: drawing at 60 Hz");
            UNKNOWN
        })
    }

    /// Look again how often each window's monitor refreshes, as the displays
    /// changed. The refresh loops running take it from their next frame on.
    pub(super) fn update_refresh_rates(&mut self) {
        let Ok(monitors) = self.monitors_refreshing() else {
            return;
        };
        let windows: Vec<xproto::Window> = self.windows.keys().copied().collect();
        for x_window in windows {
            let Some(now) = rate_at(self.middle_of(x_window), &monitors) else {
                continue;
            };
            let state = self.windows.get_mut(&x_window);
            match state.and_then(|window| window.refresh_state.as_mut()) {
                Some(
                    RefreshState::Hidden { refresh_rate }
                    | RefreshState::PeriodicRefresh { refresh_rate, .. },
                ) => *refresh_rate = now,
                None => {}
            }
        }
    }

    fn monitors_refreshing(&self) -> anyhow::Result<Vec<Refreshing>> {
        let xcb = &self.xcb_connection;
        let root = xcb.setup().roots[self.x_root_index].root;
        let resources = xcb.randr_get_screen_resources_current(root)?.reply()?;
        let asked: Vec<_> = (resources.crtcs.iter())
            .map(|&crtc| xcb.randr_get_crtc_info(crtc, resources.config_timestamp))
            .collect::<Result<_, _>>()?;
        Ok((asked.into_iter())
            .filter_map(|asked| {
                let crtc = asked.reply().ok()?;
                let mode: &randr::ModeInfo =
                    resources.modes.iter().find(|mode| mode.id == crtc.mode)?;
                let place = xproto::Rectangle {
                    x: crtc.x,
                    y: crtc.y,
                    width: crtc.width,
                    height: crtc.height,
                };
                Some((place, mode_refresh_rate(mode)))
            })
            .collect())
    }

    /// The middle of `x_window`, on the X screen.
    fn middle_of(&self, x_window: xproto::Window) -> Option<(i32, i32)> {
        let xcb = &self.xcb_connection;
        let root = xcb.setup().roots[self.x_root_index].root;
        let size = xcb.get_geometry(x_window).ok()?.reply().ok()?;
        let at = xcb.translate_coordinates(x_window, root, 0, 0).ok()?;
        let at = at.reply().ok()?;
        Some((
            i32::from(at.dst_x) + i32::from(size.width) / 2,
            i32::from(at.dst_y) + i32::from(size.height) / 2,
        ))
    }
}

impl X11Client {
    /// The time between two frames of `x_window` now, or `before` once it has
    /// gone.
    pub(super) fn window_refresh_rate(
        &self,
        x_window: xproto::Window,
        before: Duration,
    ) -> Duration {
        let state = self.0.borrow();
        let window = state.windows.get(&x_window);
        match window.and_then(|window| window.refresh_state.as_ref()) {
            Some(
                RefreshState::Hidden { refresh_rate }
                | RefreshState::PeriodicRefresh { refresh_rate, .. },
            ) => *refresh_rate,
            None => before,
        }
    }
}

/// The time between two refreshes of the monitor with `middle`, or else of
/// the first of `monitors`.
fn rate_at(middle: Option<(i32, i32)>, monitors: &[Refreshing]) -> Option<Duration> {
    let has = |place: &xproto::Rectangle, (x, y): (i32, i32)| {
        let (left, top) = (i32::from(place.x), i32::from(place.y));
        (left..left + i32::from(place.width)).contains(&x)
            && (top..top + i32::from(place.height)).contains(&y)
    };
    let on = middle.and_then(|middle| monitors.iter().find(|(place, _)| has(place, middle)));
    on.or(monitors.first()).map(|&(_, rate)| rate)
}

#[cfg(test)]
#[path = "../tests/refresh_rate.rs"]
mod tests;
