//! Zoom into the picture of a block, and move the part that shows.
//!
//! The zoom belongs to the view of the picture, not to the file. It ends when
//! another file opens. Subtitles stay in their place and keep their size.

use gpui::{Bounds, Context, Pixels, Point, point, px, size};

use super::Block;
use media::zoom::{Room, Zoom};

/// The zooms that Zoom In and Zoom Out stop at, in percent.
const STOPS: [f32; 10] = [100., 125., 150., 200., 300., 400., 600., 800., 1200., 1600.];

/// How much of the block the picture moves by when the user looks to one
/// side.
const LOOK_STEP: f32 = 0.25;

/// The area that a picture fits in while its block was not drawn yet.
const NOT_DRAWN: Bounds<Pixels> = Bounds {
    origin: point(Pixels::ZERO, Pixels::ZERO),
    size: size(px(1000.), px(1000.)),
};

/// A side of the picture to look towards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Towards {
    Left,
    Right,
    Up,
    Down,
}

impl Block {
    /// Returns how far the block zooms into its picture, and where.
    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// Returns the zoom in whole percent. 100 is the picture as it fits the
    /// block, or fills it.
    pub fn zoom_percent(&self) -> f32 {
        percent(self.zoom)
    }

    /// Zooms to `percent`, and shows a note. The middle of the block stays in
    /// place.
    ///
    /// The zoom stays between 100% and 1600%. If the block shows no video
    /// here, a note says so and nothing changes.
    pub fn set_zoom(&mut self, percent: f32, cx: &mut Context<Self>) {
        // One that is as good as there already does not jump there.
        let zoom = if percent == self.zoom_percent() {
            self.zoom
        } else {
            self.zoom.at_scale(percent / 100.)
        };
        self.zoom_noting(zoom, cx);
    }

    /// Zooms in to the next stop.
    pub fn zoom_in(&mut self, cx: &mut Context<Self>) {
        let now = self.zoom_percent();
        let next = STOPS.into_iter().find(|stop| *stop > now);
        self.set_zoom(next.unwrap_or(now), cx);
    }

    /// Zooms out to the stop before.
    pub fn zoom_out(&mut self, cx: &mut Context<Self>) {
        let now = self.zoom_percent();
        let next = STOPS.into_iter().rfind(|stop| *stop < now);
        self.set_zoom(next.unwrap_or(now), cx);
    }

    /// Shows the picture without a zoom again.
    pub fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        self.zoom_noting(Zoom::default(), cx);
    }

    /// Shows more of the picture towards one side. If the block shows the
    /// picture without a zoom, a note says so and nothing changes.
    pub fn look_towards(&mut self, towards: Towards, cx: &mut Context<Self>) {
        let Some(room) = self.zoomable(cx) else {
            return;
        };
        if !self.zoom.is_zoomed() {
            self.note("Zoom in first", cx);
            return;
        }
        let step = room.bounds.size.map(|length| length * LOOK_STEP);
        // The picture goes the other way than the look.
        let by = match towards {
            Towards::Left => point(step.width, Pixels::ZERO),
            Towards::Right => point(-step.width, Pixels::ZERO),
            Towards::Up => point(Pixels::ZERO, step.height),
            Towards::Down => point(Pixels::ZERO, -step.height),
        };
        self.zoom = self.zoom.moved(by, &room);
        cx.notify();
    }

    /// Whether fingers or a mouse can zoom into its picture: it shows one
    /// here.
    pub(in crate::block) fn can_zoom(&self) -> bool {
        self.playback.local().has_video() && !self.casts_picture()
    }

    /// Zoom `factor` times as far as now, with what is at `at` in the window
    /// kept there, as fingers or a wheel go. A note says how far.
    pub(in crate::block) fn zoom_by(
        &mut self,
        factor: f32,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !self.can_zoom() {
            return;
        }
        let Some(room) = self.room() else {
            return;
        };
        let zoom = self.zoom.by(factor, at, &room);
        if percent(zoom) == self.zoom_percent() {
            self.zoom = zoom;
            cx.notify();
        } else {
            self.zoom_noting(zoom, cx);
        }
    }

    /// Move the picture it is zoomed into, as the mouse or fingers take it
    /// along.
    pub(in crate::block) fn move_picture(&mut self, by: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(room) = self.room().filter(|_| self.can_zoom()) else {
            return;
        };
        self.zoom = self.zoom.moved(by, &room);
        cx.notify();
    }

    /// Where its view draws it in the window, for the view to say.
    pub(in crate::block) fn drawn_in(&self) -> &std::rc::Rc<std::cell::Cell<Bounds<Pixels>>> {
        &self.drawn_in
    }

    fn zoom_noting(&mut self, zoom: Zoom, cx: &mut Context<Self>) {
        if self.zoomable(cx).is_none() {
            return;
        }
        self.zoom = zoom;
        self.note_change(format!("Zoom {}%", self.zoom_percent()), cx);
    }

    /// Where its picture goes without a zoom, if it shows one here. Where it
    /// does not, a note says why.
    fn zoomable(&mut self, cx: &mut Context<Self>) -> Option<Room> {
        if self.casts_picture() {
            self.note("The picture plays on the device it casts to", cx);
            return None;
        }
        let room = self.room().filter(|_| self.playback.local().has_video());
        if room.is_none() {
            self.note("No video", cx);
        }
        room
    }

    /// Where its picture goes without a zoom, once its size is known.
    ///
    /// A block in a window that was not drawn yet has no area. A command can
    /// reach it all the same, so it gets one of the shape of its picture. The
    /// zoom is kept in fractions of the picture, and goes for any area.
    fn room(&self) -> Option<Room> {
        let framing = self.framing()?;
        let bounds = self.drawn_in.get();
        if bounds.is_empty() {
            let fitted = framing.fit(NOT_DRAWN, false);
            return Some(Room {
                bounds: fitted,
                fitted,
            });
        }
        let fitted = framing.fit(bounds, self.fills());
        Some(Room { bounds, fitted })
    }
}

fn percent(zoom: Zoom) -> f32 {
    (zoom.scale() * 100.).round()
}

#[cfg(test)]
#[path = "tests/zoom.rs"]
mod tests;
