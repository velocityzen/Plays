//! A number's last minute, drawn as a line: now at the right edge, a
//! minute ago at the left, none at the bottom, and the most of the minute
//! at the top.

use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{Bounds, Path, PathBuilder, Pixels, Point, canvas, point};

use super::history::{History, MINUTE};
use crate::ui::theme::Theme;
use crate::ui::theme::telemetry::{GRAPH_LINE, GRAPH_SIZE};

/// `history`'s minute up to `now`, in the accent color, on the
/// background a minute takes.
pub fn graph(history: &History, now: Instant, theme: &Theme) -> impl IntoElement {
    let color = theme.accent;
    let values: Vec<(Duration, f64)> = history.minute(now).collect();
    let top = history.most().unwrap_or(0.);
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            // In from the edges, so the line at the top or bottom shows whole.
            let inside = bounds.inset(GRAPH_LINE * 2.);
            if let Some(line) = line(&points(&values, top, inside)) {
                window.paint_path(line, color);
            }
        },
    )
    .flex_none()
    .w(GRAPH_SIZE.width)
    .h(GRAPH_SIZE.height)
    .rounded_sm()
    .bg(theme.border)
}

/// Where each of `values`, each with how long ago it was, is in `bounds`:
/// across from a minute ago at the left edge to now at the right, and up
/// from none at the bottom to `top` at the top. With `top` none or less,
/// every value is at the bottom; one past it, or below none, is held to
/// the edge.
pub(super) fn points(
    values: &[(Duration, f64)],
    top: f64,
    bounds: Bounds<Pixels>,
) -> Vec<Point<Pixels>> {
    let size = bounds.size;
    values
        .iter()
        .map(|&(ago, value)| {
            let across = 1. - (ago.as_secs_f64() / MINUTE.as_secs_f64()).min(1.);
            let up = if top > 0. {
                (value / top).clamp(0., 1.)
            } else {
                0.
            };
            point(
                bounds.origin.x + size.width * across as f32,
                bounds.origin.y + size.height * (1. - up) as f32,
            )
        })
        .collect()
}

/// A line through `points`, in turn; none through fewer than two.
fn line(points: &[Point<Pixels>]) -> Option<Path<Pixels>> {
    let (first, rest) = points.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let mut path = PathBuilder::stroke(GRAPH_LINE);
    path.move_to(*first);
    for &to in rest {
        path.line_to(to);
    }
    path.build().ok()
}

#[cfg(test)]
#[path = "tests/graph_view.rs"]
mod tests;
