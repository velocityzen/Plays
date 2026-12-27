//! Plays: X11's displays, each a RandR monitor rather than the X screen,
//! which spans every monitor of the desktop (see PLAYS.md).

use anyhow::Context as _;
use uuid::Uuid;
use x11rb::{
    connection::Connection as _,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{self, ConnectionExt as _},
    },
    xcb_ffi::XCBConnection,
};

use super::X11Display;
use crate::{Bounds, DevicePixels, DisplayId, Pixels, Size, point, px, size};

impl X11Display {
    /// The displays of X screen `x_screen_index`: its monitors, or
    /// itself where RandR doesn't say them.
    pub(crate) fn all(xcb: &XCBConnection, scale_factor: f32, x_screen_index: usize) -> Vec<Self> {
        let monitors = Self::monitors(xcb, scale_factor, x_screen_index).unwrap_or_default();
        if !monitors.is_empty() {
            return monitors;
        }
        Self::new(xcb, scale_factor, x_screen_index)
            .ok()
            .into_iter()
            .collect()
    }

    /// The monitors RandR has on the screen, by their names: the product
    /// name in the EDID of a monitor's first output, or else the monitor's
    /// own (its connector's, such as DP-1). Two of the same name are told
    /// apart by their connectors.
    fn monitors(
        xcb: &XCBConnection,
        scale_factor: f32,
        x_screen_index: usize,
    ) -> anyhow::Result<Vec<Self>> {
        let root = xcb
            .setup()
            .roots
            .get(x_screen_index)
            .context("no such screen")?
            .root;
        let monitors = xcb.randr_get_monitors(root, true)?.reply()?.monitors;
        let edid = xcb.intern_atom(true, b"EDID")?.reply()?.atom;
        // Asked all at once, then waited for.
        let asked = monitors
            .iter()
            .map(|monitor| {
                let connector = xcb.get_atom_name(monitor.name).ok();
                let product = monitor
                    .outputs
                    .first()
                    .filter(|_| edid != u32::from(xproto::AtomEnum::NONE))
                    .and_then(|&output| {
                        xcb.randr_get_output_property(
                            output,
                            edid,
                            xproto::AtomEnum::ANY,
                            0,
                            // In 32-bit units: 256 bytes, a base block and
                            // one extension.
                            64,
                            false,
                            false,
                        )
                        .ok()
                    });
                (monitor, connector, product)
            })
            .collect::<Vec<_>>();
        let mut displays = asked
            .into_iter()
            .map(|(monitor, connector, product)| {
                let connector = connector
                    .and_then(|cookie| cookie.reply().ok())
                    .map(|reply| String::from_utf8_lossy(&reply.name).into_owned());
                let product = product
                    .and_then(|cookie| cookie.reply().ok())
                    .and_then(|reply| edid_name(&reply.data));
                let (bounds, pixels) = Self::placed(
                    (monitor.x, monitor.y),
                    (monitor.width, monitor.height),
                    scale_factor,
                );
                (
                    Self {
                        id: DisplayId(monitor.name),
                        name: product.or_else(|| connector.clone()),
                        bounds,
                        pixels,
                        uuid: Uuid::new_v5(
                            &Uuid::NAMESPACE_DNS,
                            connector.as_deref().unwrap_or_default().as_bytes(),
                        ),
                        primary: monitor.primary,
                    },
                    connector,
                )
            })
            .collect::<Vec<_>>();
        tell_apart(&mut displays);
        Ok(displays.into_iter().map(|(display, _)| display).collect())
    }

    /// The bounds of a display `at` pixels across and down on its screen,
    /// `across` and down pixels in size, and that size, which its bounds are
    /// at the scale.
    pub(super) fn placed(
        at: (i16, i16),
        across: (u16, u16),
        scale_factor: f32,
    ) -> (Bounds<Pixels>, Size<DevicePixels>) {
        let scaled = |pixels: f32| px(pixels / scale_factor);
        let bounds = Bounds::new(
            point(scaled(at.0.into()), scaled(at.1.into())),
            size(scaled(across.0.into()), scaled(across.1.into())),
        );
        let pixels = size(DevicePixels(across.0.into()), DevicePixels(across.1.into()));
        (bounds, pixels)
    }

    /// A monitor, not primary, of id `id` at `bounds`, for tests of what
    /// is put on monitors.
    #[cfg(test)]
    pub(crate) fn monitor(id: u32, bounds: Bounds<Pixels>) -> Self {
        Self {
            id: DisplayId(id),
            name: None,
            bounds,
            pixels: bounds
                .size
                .map(|length| DevicePixels(f32::from(length) as i32)),
            uuid: Uuid::nil(),
            primary: false,
        }
    }

    /// The primary display of the screen: its primary monitor, or
    /// else its first.
    pub(crate) fn primary(displays: Vec<Self>) -> Option<Self> {
        let index = displays
            .iter()
            .position(|display| display.primary)
            .unwrap_or(0);
        displays.into_iter().nth(index)
    }

    /// The display of a window at `bounds`: the one with its middle,
    /// or else the one it covers most of, or else the first.
    pub(crate) fn of(displays: Vec<Self>, bounds: Bounds<Pixels>) -> Option<Self> {
        let center = bounds.center();
        // A display the window does not meet, it covers none of. What they
        // have in common then has a width or a height less than none, and
        // where both are, the two times each other are more than none.
        let area = |display: &Self| {
            if !display.bounds.intersects(&bounds) {
                return 0.;
            }
            let common = display.bounds.intersect(&bounds);
            f32::from(common.size.width) * f32::from(common.size.height)
        };
        let index = displays
            .iter()
            .position(|display| {
                let room = &display.bounds;
                (room.left()..room.right()).contains(&center.x)
                    && (room.top()..room.bottom()).contains(&center.y)
            })
            .or_else(|| {
                displays
                    .iter()
                    .enumerate()
                    .filter(|(_, display)| area(display) > 0.)
                    .max_by(|(_, a), (_, b)| area(a).total_cmp(&area(b)))
                    .map(|(index, _)| index)
            })
            .unwrap_or(0);
        displays.into_iter().nth(index)
    }
}

/// Each display's name, followed by its connector's where another display
/// has the same name, but for one named by its connector already.
fn tell_apart(displays: &mut [(X11Display, Option<String>)]) {
    let names = displays
        .iter()
        .map(|(display, _)| display.name.clone())
        .collect::<Vec<_>>();
    for (display, connector) in displays {
        let twins = names.iter().filter(|name| **name == display.name).count();
        if twins > 1
            && let (Some(name), Some(connector)) = (&display.name, connector)
            && name != connector
        {
            display.name = Some(format!("{name} ({connector})"));
        }
    }
}

/// The product name an EDID gives its display: the text of its "display
/// product name" descriptor, if it has one.
fn edid_name(edid: &[u8]) -> Option<String> {
    edid.get(54..126)?
        .chunks_exact(18)
        .find(|block| block[..3] == [0, 0, 0] && block[3] == 0xFC)
        .map(|block| {
            let text = &block[5..];
            let end = text.iter().position(|&b| b == b'\n').unwrap_or(text.len());
            String::from_utf8_lossy(&text[..end]).trim().to_owned()
        })
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
#[path = "tests/monitors.rs"]
mod tests;
