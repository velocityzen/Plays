//! Graphs of what a device's player does over the last 2 minutes, on one
//! time axis: the throughput measured beside the network's speed, the
//! seconds loaded ahead, and the bandwidth of the version fetched. A line
//! marks each move between versions, and where the network was cut is
//! shaded.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Div, Hsla, InteractiveElement, ParentElement, PathBuilder, Pixels, Styled, Window,
    canvas, div, fill, point, px,
};
use ui::theme::Theme;

use crate::speed::rate;

/// How long the graphs go back.
pub const KEPT: Duration = Duration::from_secs(120);

/// How tall a graph is.
const HEIGHT: f32 = 44.;

/// What the player does at a moment.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sample {
    pub at: Instant,
    /// The throughput measured, in bits a second.
    pub throughput: Option<f64>,
    /// The network's speed, in bits a second: none for no limit.
    pub limit: Option<f64>,
    pub cut: bool,
    /// How much is loaded ahead of where it plays, in seconds.
    pub ahead: f64,
    /// The version fetched.
    pub version: Option<usize>,
    /// The version's bandwidth, or a file's bitrate, in bits a second.
    pub bandwidth: Option<f64>,
}

/// A move between versions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Move {
    pub at: Instant,
    pub from: usize,
    pub to: usize,
}

/// The samples of the last 2 minutes, the first first.
#[derive(Default)]
pub struct History {
    samples: VecDeque<Sample>,
}

impl History {
    /// Keep `sample`, and let go of what's more than 2 minutes before it.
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

    pub fn samples(&self) -> &VecDeque<Sample> {
        &self.samples
    }

    /// Where the version fetched moved.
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

    /// Where the network was cut: from when, and till when, if it's
    /// connected again.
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

    /// The graphs of it at `now`.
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

/// One graph: its title, what it says now, the top of its scale, its
/// lines, and the marks over them.
#[derive(Clone)]
pub struct Graph {
    pub title: &'static str,
    pub now: String,
    pub top: f64,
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

    /// Where a value is, from 0 at the bottom to 1 at the top of its scale.
    pub fn height_of(&self, value: f64) -> f64 {
        (value / self.top).clamp(0.0, 1.0)
    }

    /// Drawn in `theme`'s colors, under its title, what it says now and
    /// its scale's top.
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

/// What a graph's drawn in, from its theme.
pub struct Inks {
    /// A limit's line.
    pub limit: Hsla,
    /// Any other line.
    pub value: Hsla,
    /// Where the network was cut: the color of what's wrong, faint.
    pub cut: Hsla,
    /// The line that marks a move between versions.
    pub moved: Hsla,
}

impl Inks {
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

/// The top of a scale that fits `largest`: 1, 2 or 5 times a power of ten,
/// the least at or above it. 1 where there's nothing above 0.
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

/// Under the graphs: how far back they go.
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
