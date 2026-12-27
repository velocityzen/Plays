use anyhow::Context as _;
use uuid::Uuid;
use x11rb::{connection::Connection as _, xcb_ffi::XCBConnection};

use crate::{Bounds, DevicePixels, DisplayId, Pixels, PlatformDisplay, Size};

// Plays: see `X11Display::all`.
mod monitors;

/// Plays: a display is a RandR monitor, as an X screen spans every monitor
/// of the desktop; the screen as a whole only where RandR doesn't say. A
/// monitor's id is its name's atom, which stays as long as the X server
/// does, and its bounds are where it is on the screen, as windows' are.
#[derive(Clone, Debug)]
pub(crate) struct X11Display {
    id: DisplayId,
    name: Option<String>,
    bounds: Bounds<Pixels>,
    pixels: Size<DevicePixels>,
    uuid: Uuid,
    primary: bool,
}

impl X11Display {
    /// X screen `x_screen_index` as a whole.
    pub(crate) fn new(
        xcb: &XCBConnection,
        scale_factor: f32,
        x_screen_index: usize,
    ) -> anyhow::Result<Self> {
        let screen = xcb
            .setup()
            .roots
            .get(x_screen_index)
            .with_context(|| format!("No screen found with index {x_screen_index}"))?;
        let (width, height) = (screen.width_in_pixels, screen.height_in_pixels);
        let (bounds, pixels) = Self::placed((0, 0), (width, height), scale_factor);
        Ok(Self {
            id: DisplayId(x_screen_index as u32),
            name: None,
            bounds,
            pixels,
            uuid: Uuid::from_bytes([0; 16]),
            primary: true,
        })
    }
}

impl PlatformDisplay for X11Display {
    fn id(&self) -> DisplayId {
        self.id
    }

    fn uuid(&self) -> anyhow::Result<Uuid> {
        Ok(self.uuid)
    }

    fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    // Plays.
    fn pixel_size(&self) -> Option<Size<DevicePixels>> {
        Some(self.pixels)
    }

    fn name(&self) -> Option<String> {
        self.name.clone()
    }
}
