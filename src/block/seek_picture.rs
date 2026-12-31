//! The preview picture over the seek bar.
//!
//! It shows the frame at the pointer, rotated and cropped as the block shows
//! its own picture. It does not show during a drag, because the picture of the
//! block follows the drag. The previous preview stays until the next one is
//! ready. A picture from far away shows only in place of another one. If there
//! is no picture for a position, no preview shows. Old previews are removed
//! from the texture atlas of gpui.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ContentTransform, Corners, Entity, RenderImage, Upscaling, Window, canvas, div,
};

use super::block::Block;
use super::graveyard::Graveyard;
use media::Picture;
use media::decoder::{Previewed, Thumbnail};
use media::framing::Framing;
use ui::components::ComponentSize;
use ui::theme::controls::SEEK_PICTURE;
use ui::theme::radius;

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
    /// there, which `asked` is asked for, the same block, while the bar
    /// isn't `dragging`. Pictures it no longer draws are buried in
    /// `graveyard`. None for a stream, or a file without video.
    pub(super) fn over_tip(
        &self,
        block: &Block,
        asked: Entity<Block>,
        duration: Option<f64>,
        dragging: Rc<Cell<bool>>,
        graveyard: Graveyard,
    ) -> Option<impl Fn(f32, &mut Window, &mut App) -> Option<AnyElement> + 'static> {
        let duration = duration.filter(|_| block.player().has_previews())?;
        let framing = block.framing();
        let drawn = self.0.clone();
        Some(move |at: f32, window: &mut Window, cx: &mut App| {
            if dragging.get() {
                return None;
            }
            let time = f64::from(at) * duration;
            let previewed = asked.update(cx, |block, _| block.preview_at(time));
            let mut drawn = drawn.borrow_mut();
            drawn.now = true;
            if drawn.follow(previewed, &graveyard) {
                window.request_animation_frame();
            }
            let image = drawn.shown.as_ref()?.image.clone();
            Some(render(image, framing))
        })
    }
}

impl Drawn {
    /// Draw what's `previewed` where the pointer is from now on: whether a
    /// better picture's to come. One from far away isn't drawn where none
    /// is, as the pointer comes to the bar.
    fn follow(&mut self, previewed: Previewed, graveyard: &Graveyard) -> bool {
        match previewed {
            Previewed::Coming => return true,
            Previewed::Near(near) => {
                self.show(near, graveyard);
                return true;
            }
            Previewed::Far(far) => {
                if self.shown.is_some() {
                    self.show(far, graveyard);
                }
                return true;
            }
            Previewed::Exact(exact) => self.show(exact, graveyard),
            Previewed::Nothing => self.clear(graveyard),
        }
        false
    }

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
        Some(framing) => (framing.content_size(), framing.content()),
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
