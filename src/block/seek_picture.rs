//! The picture of the frame where the pointer is along the seek bar, over
//! the bar's tip, turned and cropped as the block shows its own, while the
//! pointer's over the bar: not while the bar's dragged, the block's own
//! picture following it then. While the spot's picture is on its way, the
//! one drawn last stays; once it's known there's none, none shows.
//! Pictures drawn go from gpui's atlas once they no longer are.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ContentTransform, Corners, RenderImage, Upscaling, Window, canvas, div,
};

use super::block::Block;
use super::graveyard::Graveyard;
use crate::media::Picture;
use crate::media::decoder::{Previewed, Thumbnail};
use crate::media::framing::Framing;
use crate::ui::components::ComponentSize;
use crate::ui::theme::controls::SEEK_PICTURE;
use crate::ui::theme::radius;

/// The picture over the seek bar's tip, shared by the frames that draw it.
#[derive(Clone, Default)]
pub(super) struct SeekPicture(Rc<RefCell<Drawn>>);

#[derive(Default)]
struct Drawn {
    /// The picture drawn over the tip last.
    shown: Option<Thumbnail>,
    /// Whether it's drawn in the frame drawn last.
    now: bool,
}

impl SeekPicture {
    /// Before a frame's drawn: the picture not drawn in the one before it
    /// goes, buried in `graveyard`.
    pub(super) fn settle(&self, graveyard: &Graveyard) {
        let mut drawn = self.0.borrow_mut();
        if !std::mem::take(&mut drawn.now) {
            drawn.clear(graveyard);
        }
    }

    /// The picture drawn over the tip last.
    #[cfg(test)]
    fn shown(&self) -> Option<Thumbnail> {
        self.0.borrow().shown.clone()
    }

    /// What shows over the seek bar's tip at each point along it, from 0
    /// to 1, of `block`'s file, `duration` long: the picture of the frame
    /// there, while the bar isn't `dragging`. Pictures it no longer draws
    /// are buried in `graveyard`. None for a stream, or a file without
    /// video.
    pub(super) fn over_tip(
        &self,
        block: &Block,
        duration: Option<f64>,
        dragging: Rc<Cell<bool>>,
        graveyard: Graveyard,
    ) -> Option<impl Fn(f32, &mut Window, &mut App) -> Option<AnyElement> + 'static> {
        let duration = duration?;
        let previews = block.player().previews()?;
        let framing = block.framing();
        let drawn = self.0.clone();
        Some(move |at: f32, window: &mut Window, _: &mut App| {
            if dragging.get() {
                return None;
            }
            let previewed = previews.at(f64::from(at) * duration);
            let mut drawn = drawn.borrow_mut();
            drawn.now = true;
            match previewed {
                Previewed::Coming => window.request_animation_frame(),
                Previewed::Near(near) => {
                    window.request_animation_frame();
                    drawn.show(near, &graveyard);
                }
                Previewed::Exact(exact) => drawn.show(exact, &graveyard),
                Previewed::Nothing => drawn.clear(&graveyard),
            }
            let image = drawn.shown.as_ref()?.image.clone();
            Some(render(image, framing))
        })
    }
}

impl Drawn {
    /// Draw `thumbnail` from now on, burying the picture drawn before it:
    /// taken back out of `graveyard` where it was buried a moment ago, as
    /// a picture kept is when the pointer turns back onto its frame.
    fn show(&mut self, thumbnail: Thumbnail, graveyard: &Graveyard) {
        let id = thumbnail.image.id;
        graveyard.unbury(id);
        if let Some(old) = self.shown.replace(thumbnail)
            && old.image.id != id
        {
            graveyard.bury(Picture::Image(old.image));
        }
    }

    /// Draw no picture from now on, burying the one drawn before.
    fn clear(&mut self, graveyard: &Graveyard) {
        if let Some(old) = self.shown.take() {
            graveyard.bury(Picture::Image(old.image));
        }
    }
}

/// `image`, its longer side `SEEK_PICTURE` across, as `framing` shows a
/// block's picture, with rounded corners.
fn render(image: Arc<RenderImage>, framing: Option<Framing>) -> AnyElement {
    let size = image.size(0);
    let own = (size.width.0.max(1) as f32, size.height.0.max(1) as f32);
    let (shape, content) = match framing {
        Some(framing) => (framing.size, framing.content()),
        None => (own, ContentTransform::IDENTITY),
    };
    let scale = f32::from(SEEK_PICTURE) / shape.0.max(shape.1).max(1.0);
    let radius = ComponentSize::Medium.pick(radius::MENU);
    div()
        .debug_selector(|| "seek-picture".into())
        .w(gpui::px(shape.0 * scale))
        .h(gpui::px(shape.1 * scale))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let _ = window.paint_image_upscaled(
                        bounds,
                        Corners::all(radius),
                        0.,
                        image,
                        0,
                        false,
                        content,
                        Upscaling::Smooth,
                    );
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "tests/seek_picture.rs"]
mod tests;
