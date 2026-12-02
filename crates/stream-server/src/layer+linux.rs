//! The layer drawn and blended on the CPU (`blend`): a display set's images
//! scaled into patches of the frames, text drawn into tiles of them, and
//! those blended into each frame while they show.

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use subtitles::render::raster;

use super::{Drawn, Text};
use crate::blend::{self, Patch, Tiles};
use crate::overlay::{Coding, Image};

/// A cast's subtitles drawn into patches of its frames, to blend into
/// each.
pub(crate) struct Layer {
    size: (usize, usize),
    /// Where it goes in the frames: their top left corner, or the picture's
    /// where it's fitted in them, bars around it.
    at: (usize, usize),
    /// What's drawn, and its patches, where they go in the frames.
    drawn: Option<(Drawn, Vec<Patch>)>,
    /// Whether it shows over the next frame.
    shows: bool,
    /// How many times it's been drawn into.
    #[cfg(test)]
    pub draws: usize,
}

impl Layer {
    /// For frames `size` big.
    pub fn new(size: (u32, u32)) -> Self {
        Self::over([0, 0, size.0, size.1])
    }

    /// Over the part of the frames `picture` says, its left and top even,
    /// width and height: where the picture's fitted in them, bars around
    /// it.
    pub fn over([left, top, width, height]: [u32; 4]) -> Self {
        Self {
            size: (width as usize, height as usize),
            at: (left as usize, top as usize),
            drawn: None,
            shows: false,
            #[cfg(test)]
            draws: 0,
        }
    }

    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    /// Nothing shows over the next frame.
    pub fn clear(&mut self) {
        self.shows = false;
    }

    /// Whether `drawn` is what's drawn, which then shows over the next
    /// frame.
    pub fn show(&mut self, drawn: &Drawn) -> bool {
        self.shows = self.drawn.as_ref().is_some_and(|(held, _)| held.is(drawn));
        self.shows
    }

    /// Whether anything shows over the next frame.
    #[cfg(test)]
    pub fn shows(&self) -> bool {
        self.shows
    }

    /// Draw `images`, a display set's, whose canvas goes as `placement`
    /// has it (`overlay::placed`), in the frames' colors, `coding`; they
    /// show over the next frame.
    pub fn draw_images(
        &mut self,
        drawn: Drawn,
        images: &[Image],
        placement: ((u32, u32), [f64; 2]),
        coding: &Coding,
    ) {
        let patches = images
            .iter()
            .filter_map(|image| blend::patch(image, placement, self.size, coding))
            .collect();
        self.drew(drawn, patches);
    }

    /// Draw `text` in the frames' colors, `coding`; it shows over the next
    /// frame.
    pub fn draw_text(&mut self, text: Text, coding: &Coding) {
        let (width, height) = self.size;
        let paints = raster::text_overlay(
            &text.showing,
            text.style,
            text.font,
            (width as f32, height as f32),
            Some(text.picture),
            text.places,
            text.text_system,
        );
        let mut tiles = Tiles::new(self.size, *coding);
        raster::draw_text(&mut tiles, &paints, text.text_system);
        self.drew(Drawn::Text(text.showing), tiles.patches());
    }

    fn drew(&mut self, drawn: Drawn, mut patches: Vec<Patch>) {
        // Even, so each patch's chroma stays as it was worked out.
        for patch in &mut patches {
            patch.x += self.at.0;
            patch.y += self.at.1;
        }
        self.drawn = Some((drawn, patches));
        self.shows = true;
        #[cfg(test)]
        {
            self.draws += 1;
        }
    }

    /// Blend what shows into `frame`, NV12 or P010.
    pub fn blend(&self, frame: &mut frame::Video) {
        if let Some((_, patches)) = self.drawn.as_ref().filter(|_| self.shows) {
            blend::blend(frame, patches);
        }
    }

    /// As `blend`, as macOS's blends through pixel buffers.
    #[cfg(test)]
    pub fn blend_into(&self, frame: &mut frame::Video) -> Result<(), crate::Error> {
        self.blend(frame);
        Ok(())
    }
}
