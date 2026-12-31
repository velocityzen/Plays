//! Draws text into the frames of a video with the text system of gpui.

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{Bounds, ContentTransform, Pixels, SharedString, TextSystem, WindowTextSystem};

#[cfg(target_os = "macos")]
use gpui::OffscreenRenderer;

use super::{CueLayout, Framing, Places, raster};
use crate::typeset::{self, Picture, Target, Typeset};
use crate::{FontLoader, Showing, SubtitleStyle, YCbCr};

/// A [`typeset::Typesetter`] that uses the text system of an app.
///
/// It has the fonts of the app and the fonts that subtitle files bring.
pub struct Typesetter {
    text_system: Arc<TextSystem>,
    font: SharedString,
}

impl Typesetter {
    /// Creates a typesetter.
    ///
    /// `font` is the font family to use if the style does not name one.
    pub fn new(text_system: Arc<TextSystem>, font: SharedString) -> Self {
        Self { text_system, font }
    }
}

/// The text system remembers which fonts it has. It frees a file that it has
/// already, and it keeps a font as long as the app runs.
impl FontLoader for TextSystem {
    fn load(&self, files: Vec<Vec<u8>>) {
        // One at a time, so one that won't load keeps none of the others out.
        for file in files {
            if let Err(err) = self.add_fonts(vec![Cow::Owned(file)]) {
                log::warn!("a subtitle track's font won't load: {err:#}");
            }
        }
    }
}

impl FontLoader for Typesetter {
    fn load(&self, files: Vec<Vec<u8>>) {
        self.text_system.load(files);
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
            controls_top: None,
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
