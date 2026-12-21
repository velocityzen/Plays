use std::{
    fmt::Debug,
    hash::{Hash, Hasher},
};

use anyhow::Context as _;
use uuid::Uuid;
use wayland_backend::client::ObjectId;

use super::client::Output;
use crate::{Bounds, DevicePixels, DisplayId, Pixels, PlatformDisplay, Size};

#[derive(Debug, Clone)]
pub(crate) struct WaylandDisplay {
    /// The ID of the wl_output object
    pub id: ObjectId,
    pub name: Option<String>,
    /// Plays.
    pub description: Option<String>,
    pub bounds: Bounds<Pixels>,
    /// Plays: its mode in use, in pixels.
    pub pixels: Size<DevicePixels>,
}

impl WaylandDisplay {
    /// Plays: `output`, the global `id`, its bounds at `scale`.
    pub(crate) fn of(id: ObjectId, output: &Output, scale: f32) -> Self {
        Self {
            id,
            name: output.name.clone(),
            description: output.description.clone(),
            bounds: output.bounds.to_pixels(scale),
            pixels: output.bounds.size,
        }
    }
}

impl Hash for WaylandDisplay {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl PlatformDisplay for WaylandDisplay {
    fn id(&self) -> DisplayId {
        DisplayId(self.id.protocol_id())
    }

    fn uuid(&self) -> anyhow::Result<Uuid> {
        let name = self
            .name
            .as_ref()
            .context("Wayland display does not have a name")?;
        Ok(Uuid::new_v5(&Uuid::NAMESPACE_DNS, name.as_bytes()))
    }

    fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    // Plays.
    fn pixel_size(&self) -> Option<Size<DevicePixels>> {
        Some(self.pixels)
    }

    // Plays: as the compositor describes it, with its connector's name,
    // which tells two of the same model apart, unless it says it already.
    fn name(&self) -> Option<String> {
        match (&self.description, &self.name) {
            (Some(description), Some(name)) if !description.contains(name.as_str()) => {
                Some(format!("{description} ({name})"))
            }
            (Some(description), _) => Some(description.clone()),
            (None, name) => name.clone(),
        }
    }
}

// Plays
#[cfg(test)]
#[path = "tests/display.rs"]
mod tests;
