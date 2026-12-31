//! Plays: each line of text a window draws, where, what it's clipped to,
//! where its baseline is and the color it starts in, for tests to read.

use crate::{Bounds, Hsla, Pixels, Point, SharedString, Window, WrappedLine};

/// A line of text a frame drew, which it keeps in the order it drew them.
#[derive(Clone)]
pub(crate) struct PaintedLine {
    text: SharedString,
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    baseline: Pixels,
    color: Hsla,
}

impl Window {
    /// Say `line` was painted at `origin`, `line_height` a row: within the
    /// content mask, its baseline where `paint_line` puts it, in the color
    /// of its first run, else in `color`.
    pub(crate) fn note_painted_line(
        &mut self,
        line: &WrappedLine,
        origin: Point<Pixels>,
        line_height: Pixels,
        color: Hsla,
    ) {
        let layout = &line.layout.unwrapped_layout;
        let padding_top = (line_height - layout.ascent - layout.descent) / 2.;
        let painted = PaintedLine {
            text: line.text.clone(),
            bounds: Bounds::new(origin, line.size(line_height)),
            clip: self.content_mask().bounds,
            baseline: origin.y + padding_top + layout.ascent,
            color: line.decoration_runs.first().map_or(color, |run| run.color),
        };
        self.next_frame.painted_text.push(painted);
    }

    /// The text of each line the window drew last, with what `read` reads
    /// of it.
    fn read_painted_text<T>(&self, read: impl Fn(&PaintedLine) -> T) -> Vec<(SharedString, T)> {
        let lines = self.rendered_frame.painted_text.iter();
        lines.map(|line| (line.text.clone(), read(line))).collect()
    }

    /// Each line of text the window drew last, for tests, with the bounds
    /// of its line: after any truncation, as it reads on screen.
    pub fn painted_text(&self) -> Vec<(SharedString, Bounds<Pixels>)> {
        self.read_painted_text(|line| line.bounds)
    }

    /// Each line of text the window drew last, as `painted_text` has them,
    /// with what it was clipped to, for tests.
    pub fn painted_text_clips(&self) -> Vec<(SharedString, Bounds<Pixels>)> {
        self.read_painted_text(|line| line.clip)
    }

    /// Each line of text the window drew last, as `painted_text` has them,
    /// with where its first row's baseline is, for tests.
    pub fn painted_text_baselines(&self) -> Vec<(SharedString, Pixels)> {
        self.read_painted_text(|line| line.baseline)
    }

    /// Each line of text the window drew last, as `painted_text` has them,
    /// with the color it starts in, for tests.
    pub fn painted_text_colors(&self) -> Vec<(SharedString, Hsla)> {
        self.read_painted_text(|line| line.color)
    }
}

#[cfg(test)]
#[path = "tests/painted_text.rs"]
mod tests;
