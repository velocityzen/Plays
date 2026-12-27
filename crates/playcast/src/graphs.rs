//! Graphs of the player of a device over the last 2 minutes.
//!
//! There are three graphs with one time axis:
//!
//! - the measured throughput, with the speed limit of the network
//! - the seconds of media that are loaded ahead
//! - the bandwidth of the fetched version
//!
//! A vertical line marks each change of version. The time in which the network
//! was cut is shaded.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Div, Hsla, InteractiveElement, ParentElement, PathBuilder, Pixels, Styled, Window,
    canvas, div, fill, point, px,
};
use ui::theme::Theme;

use crate::speed::rate;

/// The time that the graphs cover.
pub const KEPT: Duration = Duration::from_secs(120);

/// How tall a graph is.
const HEIGHT: f32 = 44.;

/// The state of the player at one moment.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sample {
    /// The time of the sample.
    pub at: Instant,
    /// The measured throughput in bits per second, or `None` if nothing is
    /// measured yet.
    pub throughput: Option<f64>,
    /// The speed limit of the network in bits per second, or `None` if there
    /// is no limit.
    pub limit: Option<f64>,
    /// Whether the network is cut.
    pub cut: bool,
    /// The seconds of media that are loaded after the playback position.
    pub ahead: f64,
    /// The index of the fetched version, or `None` if the media has no
    /// versions.
    pub version: Option<usize>,
    /// The bandwidth of the version, or the bit rate of a file, in bits per
    /// second. `None` if it is not known.
    pub bandwidth: Option<f64>,
}

/// A change from one version to another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Move {
    /// The time of the first sample with the new version.
    pub at: Instant,
    /// The index of the version before the change.
    pub from: usize,
    /// The index of the version after the change.
    pub to: usize,
}

/// The samples of the last 2 minutes.
#[derive(Default)]
pub struct History {
    samples: VecDeque<Sample>,
}

impl History {
    /// Adds `sample`, and removes the samples that are more than 2 minutes
    /// older.
    pub fn record(&mut self, sample: Sample) {
        while self
            .samples
            .front()
            .is_some_and(|first| sample.at.saturating_duration_since(first.at) > KEPT)
        {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    /// Returns the samples, with the oldest first.
    pub fn samples(&self) -> &VecDeque<Sample> {
        &self.samples
    }

    /// Returns the changes of version, with the oldest first.
    pub fn moves(&self) -> Vec<Move> {
        self.samples
            .iter()
            .zip(self.samples.iter().skip(1))
            .filter_map(|(before, after)| match (before.version, after.version) {
                (Some(from), Some(to)) if from != to => Some(Move {
                    at: after.at,
                    from,
                    to,
                }),
                _ => None,
            })
            .collect()
    }

    /// Returns the start and the end of each time that the network was cut.
    ///
    /// The end is `None` if the network is still cut.
    pub fn cuts(&self) -> Vec<(Instant, Option<Instant>)> {
        let mut cuts = Vec::new();
        let mut since = None;
        for sample in &self.samples {
            match (sample.cut, since) {
                (true, None) => since = Some(sample.at),
                (false, Some(from)) => {
                    cuts.push((from, Some(sample.at)));
                    since = None;
                }
                _ => {}
            }
        }
        cuts.extend(since.map(|from| (from, None)));
        cuts
    }

    /// Returns the three graphs at the time `now`: throughput, loaded media
    /// and version.
    pub fn graphs(&self, now: Instant) -> [Graph; 3] {
        let line = |value: fn(&Sample) -> Option<f64>| -> Vec<(Instant, Option<f64>)> {
            self.samples
                .iter()
                .map(|sample| (sample.at, value(sample)))
                .collect()
        };
        let last = self.samples.back();
        let throughput = Graph::new(
            "Throughput",
            vec![
                Line::limit(line(|sample| sample.limit)),
                Line::of(line(|sample| sample.throughput)),
            ],
            last.map(|sample| match (sample.throughput, sample.limit) {
                (Some(measured), Some(limit)) => {
                    format!("{}, limit {}", rate(measured), rate(limit))
                }
                (Some(measured), None) => rate(measured),
                (None, Some(limit)) => format!("limit {}", rate(limit)),
                (None, None) => String::new(),
            }),
            rate,
        );
        let ahead = Graph::new(
            "Ahead",
            vec![Line::of(line(|sample| Some(sample.ahead)))],
            last.map(|sample| seconds(sample.ahead)),
            seconds,
        );
        let version = Graph::new(
            "Version",
            vec![Line::of(line(|sample| sample.bandwidth))],
            last.and_then(|sample| sample.bandwidth).map(rate),
            rate,
        );
        [throughput, ahead, version].map(|graph| graph.at(now, self))
    }
}

/// One graph, with its lines and marks.
#[derive(Clone)]
pub struct Graph {
    /// The title above the graph.
    pub title: &'static str,
    /// The current value, as a text. It is empty if there is none.
    pub now: String,
    /// The value at the top of the scale.
    pub top: f64,
    /// The value at the top of the scale, as a text.
    pub said_top: String,
    lines: Vec<Line>,
    /// How long ago each move was.
    moves: Vec<Duration>,
    /// How long ago each cut began and ended.
    cuts: Vec<(Duration, Duration)>,
}

/// A line of values, each at a moment: none where there's none.
#[derive(Clone)]
struct Line {
    values: Vec<(Instant, Option<f64>)>,
    /// How long ago each value was, once placed.
    ago: Vec<(Duration, Option<f64>)>,
    /// Whether it's a limit, which is dashed in the theme's dim color:
    /// others are whole, in its accent.
    limit: bool,
}

impl Line {
    fn of(values: Vec<(Instant, Option<f64>)>) -> Self {
        Self {
            values,
            ago: Vec::new(),
            limit: false,
        }
    }

    fn limit(values: Vec<(Instant, Option<f64>)>) -> Self {
        Self {
            limit: true,
            ..Self::of(values)
        }
    }
}

impl Graph {
    fn new(
        title: &'static str,
        lines: Vec<Line>,
        now: Option<String>,
        said: fn(f64) -> String,
    ) -> Self {
        let largest = lines
            .iter()
            .flat_map(|line| line.values.iter().filter_map(|(_, value)| *value))
            .fold(0.0, f64::max);
        let top = top(largest);
        Self {
            title,
            now: now.unwrap_or_default(),
            top,
            said_top: said(top),
            lines,
            moves: Vec::new(),
            cuts: Vec::new(),
        }
    }

    /// Placed at `now`, with `history`'s marks.
    fn at(mut self, now: Instant, history: &History) -> Self {
        let ago = |at: Instant| now.saturating_duration_since(at);
        for line in &mut self.lines {
            line.ago = line
                .values
                .iter()
                .map(|&(at, value)| (ago(at), value))
                .collect();
        }
        self.moves = history.moves().iter().map(|moved| ago(moved.at)).collect();
        self.cuts = history
            .cuts()
            .iter()
            .map(|&(from, to)| (ago(from), to.map_or(Duration::ZERO, ago)))
            .collect();
        self
    }

    /// Returns the height of `value` in the graph, from 0 at the bottom to 1
    /// at the top of the scale.
    pub fn height_of(&self, value: f64) -> f64 {
        (value / self.top).clamp(0.0, 1.0)
    }

    /// Draws the graph in the colors of `theme`.
    ///
    /// The title, the current value and the top of the scale are above the
    /// graph.
    pub fn view(self, theme: &Theme) -> Div {
        let header = div()
            .flex()
            .gap_2()
            .text_xs()
            .child(div().text_color(theme.text_muted).child(self.title))
            .child(div().flex_1().min_w_0().child(self.now.clone()))
            .child(
                div()
                    .text_color(theme.text_muted)
                    .child(format!("to {}", self.said_top)),
            );
        let inks = Inks::of(theme);
        let title = self.title;
        let drawn = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| self.paint(bounds, &inks, window),
        )
        .flex_1();
        // Stretched across the column, not a share of its width: in a block
        // in a flex column, as a card's rows are, a share of it is laid out
        // as nothing where the header wraps.
        let plot = div()
            .debug_selector(move || format!("graph-{title}"))
            .flex()
            .h(px(HEIGHT))
            .bg(theme.background)
            .child(drawn);
        div().flex().flex_col().gap_0p5().child(header).child(plot)
    }

    fn paint(&self, bounds: Bounds<Pixels>, inks: &Inks, window: &mut Window) {
        let width = f64::from(bounds.size.width);
        let height = f64::from(bounds.size.height);
        let x = |ago: Duration| {
            let share = 1.0 - ago.as_secs_f64() / KEPT.as_secs_f64();
            bounds.origin.x + px((share.max(0.0) * width) as f32)
        };
        let y = |share: f64| bounds.origin.y + px(((1.0 - share) * height) as f32);
        for &(from, to) in &self.cuts {
            let shade = inks.cut;
            let cut = Bounds::from_corners(
                point(x(from), bounds.origin.y),
                point(x(to), bounds.origin.y + bounds.size.height),
            );
            window.paint_quad(fill(cut, shade));
        }
        for &moved in &self.moves {
            let mut line = PathBuilder::stroke(px(1.)).dash_array(&[px(2.), px(2.)]);
            line.move_to(point(x(moved), y(0.0)));
            line.line_to(point(x(moved), y(1.0)));
            if let Ok(path) = line.build() {
                window.paint_path(path, inks.moved);
            }
        }
        for line in &self.lines {
            let points = line
                .ago
                .iter()
                .filter(|(ago, _)| *ago <= KEPT)
                .map(|&(ago, value)| {
                    let value = value.filter(|value| value.is_finite())?;
                    Some(point(x(ago), y(self.height_of(value))))
                });
            let mut path = PathBuilder::stroke(px(1.5));
            if line.limit {
                path = path.dash_array(&[px(4.), px(3.)]);
            }
            for run in runs(points) {
                path.move_to(run[0]);
                for &at in &run[1..] {
                    path.line_to(at);
                }
            }
            if let Ok(built) = path.build() {
                window.paint_path(built, inks.line(line));
            }
        }
    }
}

/// The runs of a line's points, broken where it has none. A lone point is
/// no run: it draws nothing, and lyon can't dash a path that starts with
/// one.
fn runs<T>(points: impl IntoIterator<Item = Option<T>>) -> Vec<Vec<T>> {
    let mut runs = Vec::new();
    let mut run = Vec::new();
    for point in points.into_iter().chain([None]) {
        match point {
            Some(point) => run.push(point),
            None if run.len() > 1 => runs.push(std::mem::take(&mut run)),
            None => run.clear(),
        }
    }
    runs
}

/// The colors of a graph.
pub struct Inks {
    /// The color of the line that shows the speed limit.
    pub limit: Hsla,
    /// The color of all other lines.
    pub value: Hsla,
    /// The shade over the time in which the network was cut. It is a faint
    /// form of the theme color for errors.
    pub cut: Hsla,
    /// The color of the vertical line that marks a change of version.
    pub moved: Hsla,
}

impl Inks {
    /// Returns the graph colors of `theme`.
    pub fn of(theme: &Theme) -> Self {
        Self {
            limit: theme.text_muted,
            value: theme.accent,
            cut: theme.danger.opacity(0.25),
            moved: theme.text,
        }
    }

    fn line(&self, line: &Line) -> Hsla {
        match line.limit {
            true => self.limit,
            false => self.value,
        }
    }
}

/// Returns the top of a scale that fits the value `largest`.
///
/// The top is the smallest value of 1, 2 or 5 times a power of ten that is not
/// below `largest`. It is 1 if `largest` is not above 0.
pub fn top(largest: f64) -> f64 {
    if !largest.is_finite() || largest <= 0.0 {
        return 1.0;
    }
    let power = 10f64.powf(largest.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|step| step * power)
        .find(|&top| top >= largest * (1.0 - 1e-9))
        .unwrap_or(10.0 * power)
}

fn seconds(seconds: f64) -> String {
    format!("{seconds:.1} s")
}

/// Draws the labels of the time axis under the graphs.
pub fn axis(theme: &Theme) -> Div {
    div()
        .flex()
        .justify_between()
        .text_xs()
        .text_color(theme.text_muted)
        .child(format!("{} s ago", KEPT.as_secs()))
        .child("now")
}

#[cfg(test)]
#[path = "tests/graphs.rs"]
mod tests;
