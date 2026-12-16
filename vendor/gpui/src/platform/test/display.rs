use crate::{Bounds, DevicePixels, DisplayId, Pixels, PlatformDisplay, Point, Size, px};
use anyhow::{Ok, Result};

#[derive(Debug)]
pub(crate) struct TestDisplay {
    id: DisplayId,
    uuid: uuid::Uuid,
    bounds: Bounds<Pixels>,
    /// Plays: its size in pixels, where its bounds aren't that.
    pixels: Option<Size<DevicePixels>>,
}

impl TestDisplay {
    pub fn new() -> Self {
        TestDisplay {
            id: DisplayId(1),
            uuid: uuid::Uuid::new_v4(),
            bounds: Bounds::from_corners(Point::default(), Point::new(px(1920.), px(1080.))),
            pixels: None,
        }
    }

    /// Plays: another display, as `TestAppContext::add_display` connects it,
    /// of `pixels` where its bounds aren't its size in pixels.
    pub fn at(id: DisplayId, bounds: Bounds<Pixels>, pixels: Option<Size<DevicePixels>>) -> Self {
        TestDisplay {
            id,
            uuid: uuid::Uuid::new_v4(),
            bounds,
            pixels,
        }
    }
}

impl PlatformDisplay for TestDisplay {
    fn id(&self) -> crate::DisplayId {
        self.id
    }

    fn uuid(&self) -> Result<uuid::Uuid> {
        Ok(self.uuid)
    }

    fn bounds(&self) -> crate::Bounds<crate::Pixels> {
        self.bounds
    }

    fn pixel_size(&self) -> Option<Size<DevicePixels>> {
        self.pixels
    }
}
