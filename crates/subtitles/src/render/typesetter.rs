//! Text drawn with gpui's text system, as the player draws it: laid out in
//! the settings' style and font, or as an ASS script has it, on the whole
//! of the pixels, then rasterized on the CPU (`raster`) or, on macOS,
//! painted as the player paints it and rendered by gpui's renderer.

use std::sync::Arc;

use gpui::{Bounds, ContentTransform, Pixels, SharedString, TextSystem, WindowTextSystem};

#[cfg(target_os = "macos")]
use gpui::OffscreenRenderer;

use super::{CueLayout, Framing, Places, raster};
use crate::typeset::{self, Picture, Target, Typeset};
use crate::{Showing, SubtitleStyle, YCbCr};

/// Lays text out with an app's text system, which has the fonts it shows
/// and those its files bring, in `font` where the style names none.
pub struct Typesetter {
    text_system: Arc<TextSystem>,
    font: SharedString,
}

impl Typesetter {
    pub fn new(text_system: Arc<TextSystem>, font: SharedString) -> Self {
        Self { text_system, font }
    }
}

impl typeset::Typesetter for Typesetter {
    fn typeset(&self, style: &SubtitleStyle, picture: Picture) -> Box<dyn Typeset> {
        Box::new(Typesetting {
            #[cfg(target_os = "macos")]
            fonts: Arc::clone(&self.text_system),
            text_system: WindowTextSystem::new(Arc::clone(&self.text_system)),
            style: style.clone(),
            font: self.font.clone(),
            picture: Framed(picture),
            places: Places::default(),
            #[cfg(target_os = "macos")]
            renderer: None,
        })
    }
}

/// Text drawn in a style, on a picture.
struct Typesetting {
    /// Rasterizes its glyphs, for gpui's renderer.
    #[cfg(target_os = "macos")]
    fonts: Arc<TextSystem>,
    /// Lays it out, keeping the lines laid out last.
    text_system: WindowTextSystem,
    style: SubtitleStyle,
    font: SharedString,
    picture: Framed,
    /// Where an ASS track's lines that collide went.
    places: Places,
    /// What renders it on the GPU, made when it first does.
    #[cfg(target_os = "macos")]
    renderer: Option<OffscreenRenderer>,
}

impl Typesetting {
    /// `showing` laid out on the picture.
    fn layout<'a>(&'a mut self, showing: &'a Showing) -> CueLayout<'a> {
        CueLayout {
            cues: showing,
            style: &self.style,
            font: &self.font,
            framing: Some(&self.picture),
            places: &mut self.places,
            text_system: &self.text_system,
        }
    }
}

impl Typeset for Typesetting {
    fn draw(&mut self, showing: &Showing, target: &mut dyn Target) {
        let (width, height) = target.size();
        let paints = raster::text_overlay(self.layout(showing), (width as f32, height as f32));
        raster::draw_text(target, &paints, &self.text_system);
        // Lines laid out before last time aren't kept.
        self.text_system.finish_frame();
    }

    #[cfg(target_os = "macos")]
    fn render(
        &mut self,
        showing: &Showing,
        size: (u32, u32),
    ) -> Result<&metal::TextureRef, String> {
        let mut renderer = match self.renderer.take() {
            Some(renderer) => renderer,
            None => OffscreenRenderer::new().map_err(|err| format!("there's no GPU: {err:#}"))?,
        };
        let mut painter = super::picture_painter(&renderer, Arc::clone(&self.fonts), size);
        super::paint_cues(self.layout(showing), &mut painter);
        let rendered = renderer.render(painter);
        self.text_system.finish_frame();
        let renderer = self.renderer.insert(renderer);
        rendered.map_err(|err| format!("the text wasn't rendered: {err:#}"))?;
        renderer
            .metal_texture()
            .ok_or_else(|| "nothing was rendered".to_owned())
    }
}

/// A picture framed as it's drawn: the whole of the pixels, upright.
struct Framed(Picture);

impl Framing for Framed {
    fn fit(&self, bounds: Bounds<Pixels>, _: bool) -> Bounds<Pixels> {
        bounds
    }

    fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32) {
        (f32::from(shown.size.width), f32::from(shown.size.height))
    }

    fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform) {
        (rect, ContentTransform::IDENTITY)
    }

    fn pixels(&self) -> Option<(f32, f32)> {
        let (width, height) = self.0.pixels;
        Some((width as f32, height as f32))
    }

    fn ycbcr(&self) -> Option<YCbCr> {
        Some(self.0.ycbcr)
    }
}

#[cfg(test)]
#[path = "tests/typesetter.rs"]
mod tests;
