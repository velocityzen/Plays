//! The subtitle layer on the CPU.
//!
//! It keeps the subtitles as patches, and blends them into each frame, see
//! `blend`.

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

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
    /// Creates an empty layer for frames of a size in pixels.
    pub fn new(size: (u32, u32)) -> Self {
        Self::over([0, 0, size.0, size.1])
    }

    /// Creates an empty layer over a part of the frames.
    ///
    /// The values are the left, top, width and height of the part in pixels.
    /// The left and the top must be even.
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

    /// Returns the width and height of the layer in pixels.
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    /// Hides the layer in the next frame.
    pub fn clear(&mut self) {
        self.shows = false;
    }

    /// Shows the layer in the next frame if it holds `drawn`, and hides it
    /// otherwise.
    ///
    /// Returns `true` if the layer shows. If it returns `false`, draw the new
    /// content.
    pub fn show(&mut self, drawn: &Drawn) -> bool {
        self.shows = self.drawn.as_ref().is_some_and(|(held, _)| held.is(drawn));
        self.shows
    }

    /// Returns `true` if the layer shows in the next frame.
    #[cfg(test)]
    pub fn shows(&self) -> bool {
        self.shows
    }

    /// Draws the images of a bitmap subtitle, and shows the layer in the next
    /// frame.
    ///
    /// `placement` has the size of the canvas of the images. It also has the
    /// left and the width of the canvas, as fractions of the layer width.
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

    /// Draws text, and shows the layer in the next frame.
    pub fn draw_text(&mut self, text: Text, coding: &Coding) {
        let mut tiles = Tiles::new(self.size, *coding);
        text.typeset.draw(&text.showing, &mut tiles);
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

    /// Blends the layer into an NV12 or P010 frame, if the layer shows.
    pub fn blend(&self, frame: &mut frame::Video) {
        if let Some((_, patches)) = self.drawn.as_ref().filter(|_| self.shows) {
            blend::blend(frame, patches);
        }
    }

    /// Blends the layer into a frame, with the same signature as on macOS, for
    /// tests.
    #[cfg(test)]
    pub fn blend_into(&self, frame: &mut frame::Video) -> Result<(), crate::Error> {
        self.blend(frame);
        Ok(())
    }
}
