//! ASS drawings: the shapes of `\p`, and of `\clip` and `\iclip` with a
//! drawing.
//!
//! They are read, measured and filled as libass does it.

/// A shape made of straight lines and cubic Bézier curves, in script units.
///
/// Each contour of the shape is closed with a straight line to its start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    segments: Vec<Segment>,
    /// Around the points it's drawn through, as left, top, right and
    /// bottom; none without any.
    bounds: Option<[f32; 4]>,
}

/// A straight edge from one point to another, each as `[x, y]`.
pub type Edge = [[f32; 2]; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Segment {
    /// A contour starts here, closing the one before.
    Start([f32; 2]),
    Line([f32; 2]),
    /// To its last point, drawn toward its first two.
    Cubic([[f32; 2]; 3]),
}

/// What a point in a drawing's commands is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `m`: a contour starts.
    Move,
    /// `n`: the pen moves, closing nothing.
    MoveOn,
    Line,
    Cubic,
    /// `s`, and `p` after it: a uniform cubic B-spline.
    Spline,
}

#[derive(Clone, Copy, Debug)]
struct Token {
    kind: Kind,
    point: [i32; 2],
}

impl Drawing {
    /// Reads the drawing commands in `source`.
    ///
    /// The coordinates are divided by 2 to the power of `scale - 1`, where
    /// `scale` is the value of `\p`. A `scale` below 1 counts as 1. The
    /// drawing is empty if its first command is `n`.
    pub fn parse(source: &str, scale: i32) -> Self {
        let tokens = tokens(source).unwrap_or_default();
        let unit = Self::unit(scale);
        let (segments, bounds) = segments(&tokens, unit);
        Self { segments, bounds }
    }

    /// Returns the size of one drawing coordinate at `scale`, in script units.
    ///
    /// It is 1 divided by 2 to the power of `scale - 1`. A `scale` below 1
    /// counts as 1.
    pub fn unit(scale: i32) -> f32 {
        0.5_f32.powi(scale.max(1) - 1)
    }

    /// Returns `true` if the drawing has nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Returns the left, top, right and bottom of the drawing, in script
    /// units.
    ///
    /// The box also contains the control points of the curves, as in libass,
    /// so it can be larger than the visible shape. Returns `None` if there are
    /// no points.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        self.bounds
    }

    /// Cuts the drawing into straight edges and adds them to `edges`.
    ///
    /// `map` changes the position of each point. It must be an affine map,
    /// such as a scale and a move. `tolerance` is the largest distance between
    /// a curve and its edges, in the units after `map`.
    ///
    /// If the result has more than [`MAX_EDGES`] edges, the curves are cut
    /// less exactly.
    pub fn edges(&self, map: impl Fn([f32; 2]) -> [f32; 2], tolerance: f32, edges: &mut Vec<Edge>) {
        let from = edges.len();
        let mut tolerance = tolerance;
        while !self.cut(&map, tolerance, edges, from + MAX_EDGES) {
            edges.truncate(from);
            tolerance *= 4.0;
        }
    }

    /// Its edges, cut as `edges` says, until there are more than `most`
    /// and a curve's been cut into more than one line: whether it was cut
    /// through.
    fn cut(
        &self,
        map: &impl Fn([f32; 2]) -> [f32; 2],
        tolerance: f32,
        edges: &mut Vec<Edge>,
        most: usize,
    ) -> bool {
        let mut straight = true;
        let mut start: Option<[f32; 2]> = None;
        let mut last = [0.0; 2];
        let to = |edges: &mut Vec<Edge>, last: &mut [f32; 2], point: [f32; 2]| {
            if point != *last {
                edges.push([*last, point]);
            }
            *last = point;
        };
        for segment in &self.segments {
            if !straight && edges.len() > most {
                return false;
            }
            match *segment {
                Segment::Start(point) => {
                    if let Some(start) = start {
                        to(edges, &mut last, start);
                    }
                    let point = map(point);
                    start = Some(point);
                    last = point;
                }
                Segment::Line(point) => to(edges, &mut last, map(point)),
                Segment::Cubic(points) => {
                    let [c1, c2, end] = points.map(map);
                    let from = last;
                    let pieces = pieces([from, c1, c2, end], tolerance);
                    straight &= pieces == 1;
                    for i in 1..pieces {
                        let point = bezier([from, c1, c2, end], i as f32 / pieces as f32);
                        to(edges, &mut last, point);
                    }
                    to(edges, &mut last, end);
                }
            }
        }
        if let Some(start) = start {
            to(edges, &mut last, start);
        }
        straight || edges.len() <= most
    }
}

/// Number of edges above which the curves of a drawing are cut less exactly.
///
/// The limit keeps the time to fill a drawing with thousands of curves short.
pub const MAX_EDGES: usize = 16_384;

/// How many lines a cubic Bézier through `points` is cut into to be
/// within `tolerance` of it: its chords are no further from it than 3/4
/// of its control polygon's sharpest bend over the square of how many.
fn pieces([p0, p1, p2, p3]: [[f32; 2]; 4], tolerance: f32) -> usize {
    let bend = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1])
    };
    let most = bend(p0, p1, p2).max(bend(p1, p2, p3));
    let pieces = (0.75 * most / tolerance).sqrt().ceil();
    // A straight one, or one too far off to tell, is one line; no more
    // than libass would draw finely.
    if pieces >= 1.0 {
        pieces.min(256.0) as usize
    } else {
        1
    }
}

/// The point `t` along the cubic Bézier through `points`.
fn bezier([p0, p1, p2, p3]: [[f32; 2]; 4], t: f32) -> [f32; 2] {
    let s = 1.0 - t;
    let [a, b, c, d] = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
    [0, 1].map(|i| a * p0[i] + b * p1[i] + c * p2[i] + d * p3[i])
}

/// The points `source` gives, as libass tokenizes them: anything but a
/// command or a number skipped, numbers paired into points whatever is
/// between them, each of the last command before it; nothing but `m` and
/// `n` until the first, none at all if that's an `n`'s; and at a `c` the
/// B-spline since it was last closed closed, its first three points
/// again.
fn tokens(source: &str) -> Option<Vec<Token>> {
    let bytes = source.as_bytes();
    let mut tokens: Vec<Token> = Vec::new();
    let mut kind = None;
    let mut x = None;
    // The point before the B-spline being drawn, which it starts from.
    let mut spline_start: Option<usize> = None;
    let mut at = 0;
    while at < bytes.len() {
        let mut point = None;
        if bytes[at] == b'c'
            && let Some(start) = spline_start
        {
            let splines = tokens.get(start + 1..start + 3);
            if splines.is_some_and(|run| run.iter().all(|token| token.kind == Kind::Spline)) {
                let from = tokens.len();
                tokens.extend_from_within(start..start + 3);
                for token in &mut tokens[from..] {
                    token.kind = Kind::Spline;
                }
                spline_start = None;
            }
            at += 1;
        } else if let Some((value, len)) = number(&source[at..]) {
            let value = super::tags::dtoi32(value);
            match x.take() {
                None => x = Some(value),
                Some(x) => point = Some([x, value]),
            }
            at += len;
        } else {
            match bytes[at] {
                b'm' => kind = Some(Kind::Move),
                b'n' => kind = Some(Kind::MoveOn),
                b'l' => kind = Some(Kind::Line),
                b'b' => kind = Some(Kind::Cubic),
                b's' => kind = Some(Kind::Spline),
                // `p` goes on with the B-spline, as any other command's
                // points go on with it.
                _ => {}
            }
            // Past the whole of a character of more than a byte.
            at += source[at..].chars().next().map_or(1, char::len_utf8);
        }
        let (Some(kind), Some(point)) = (kind, point) else {
            continue;
        };
        if tokens.is_empty() {
            match kind {
                Kind::Move => {}
                Kind::MoveOn => return None,
                _ => continue,
            }
        }
        tokens.push(Token { kind, point });
        if kind == Kind::Spline && spline_start.is_none() {
            spline_start = Some(tokens.len() - 2);
        }
    }
    Some(tokens)
}

/// A number as libass reads a drawing's: a sign, digits, a fraction and
/// an exponent, as far as they go; and how many bytes it takes up. None
/// without a digit. Spaces before it are passed over as anything else is.
fn number(source: &str) -> Option<(f64, usize)> {
    let len = super::tags::double_len(source);
    let value = source[..len].parse::<f64>().ok()?;
    Some((value, len))
}

/// What `tokens` draw, `unit` to each of their whole numbers, as libass
/// draws them: lines from the pen, or on from where the contour's got to;
/// cubic Béziers of three points each from the one before, and B-splines
/// of each four points in a row, drawn on from the one before, and of
/// fewer nothing; a contour closed where an `m` moves the pen, and at the
/// end. And around the points they're drawn through, as libass sizes them.
fn segments(tokens: &[Token], unit: f32) -> (Vec<Segment>, Option<[f32; 4]>) {
    let at = |i: usize| tokens[i].point.map(i64::from);
    let unit_of = |point: [i64; 2]| point.map(|n| n as f32 * unit);
    let mut bounds: Option<[i64; 4]> = None;
    let mut around = |[x, y]: [i64; 2]| {
        bounds = Some(bounds.map_or([x, y, x, y], |[left, top, right, bottom]| {
            [left.min(x), top.min(y), right.max(x), bottom.max(y)]
        }));
    };
    let three = |from: usize, kind: Kind| {
        tokens
            .get(from..from + 3)
            .is_some_and(|run| run.iter().all(|token| token.kind == kind))
    };
    let mut segments = Vec::new();
    let mut pen = [0; 2];
    let mut started = false;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].kind {
            Kind::MoveOn => {
                pen = at(i);
                around(pen);
            }
            Kind::Move => {
                pen = at(i);
                around(pen);
                started = false;
            }
            Kind::Line => {
                around(at(i));
                if !started {
                    segments.push(Segment::Start(unit_of(pen)));
                    started = true;
                }
                segments.push(Segment::Line(unit_of(at(i))));
            }
            kind @ (Kind::Cubic | Kind::Spline) if i > 0 && three(i, kind) => {
                let mut points = [at(i - 1), at(i), at(i + 1), at(i + 2)];
                points.into_iter().for_each(&mut around);
                if kind == Kind::Spline {
                    points = from_spline(points);
                }
                if !started {
                    segments.push(Segment::Start(unit_of(points[0])));
                    started = true;
                }
                segments.push(Segment::Cubic(
                    [points[1], points[2], points[3]].map(unit_of),
                ));
                // A Bézier takes its three points; a B-spline goes on
                // from its next.
                if kind == Kind::Cubic {
                    i += 2;
                }
            }
            Kind::Cubic | Kind::Spline => {}
        }
        i += 1;
    }
    let bounds = bounds.map(|[left, top, right, bottom]| {
        let [left, top] = unit_of([left, top]);
        let [right, bottom] = unit_of([right, bottom]);
        [left, top, right, bottom]
    });
    (segments, bounds)
}

/// The cubic Bézier a uniform cubic B-spline's four `points` make, in
/// whole numbers as libass works it out.
fn from_spline([p0, p1, p2, p3]: [[i64; 2]; 4]) -> [[i64; 2]; 4] {
    let third = |a: [i64; 2], b: [i64; 2]| [0, 1].map(|i| (b[i] - a[i]) / 3);
    let (d01, d12, d23) = (third(p0, p1), third(p1, p2), third(p2, p3));
    [
        [0, 1].map(|i| p1[i] + ((d12[i] - d01[i]) >> 1)),
        [0, 1].map(|i| p1[i] + d12[i]),
        [0, 1].map(|i| p2[i] - d12[i]),
        [0, 1].map(|i| p2[i] + ((d23[i] - d12[i]) >> 1)),
    ]
}

/// Returns how much of one pixel the shape inside `edges` covers, from 0 to 1.
///
/// `x` and `y` are the top left corner of the pixel. Contours in the same
/// direction add up to at most 1 where they overlap. Contours in opposite
/// directions cancel each other, which makes a hole.
pub fn coverage(edges: &[Edge], x: f32, y: f32) -> f32 {
    edges
        .iter()
        .map(|edge| right_of(*edge, x + 1.0, y))
        .sum::<f32>()
        .abs()
        .min(1.0)
}

/// Returns how much of each pixel in a box the shape inside `edges` covers,
/// from 0 to 1.
///
/// The values are in rows from the top, each from left to right. The result is
/// the same as that of [`coverage`] for each pixel, but the calculation is
/// faster.
pub fn coverage_mask(
    edges: &[Edge],
    [left, top]: [i64; 2],
    (width, height): (usize, usize),
) -> Vec<f32> {
    let mut mask = vec![0.0_f32; width * height];
    if width == 0 {
        return mask;
    }
    let last = width as i64 - 1;
    for &edge in edges {
        let [[_, y0], [_, y1]] = edge;
        // Level, it crosses no row.
        if y0 == y1 {
            continue;
        }
        let rows = ((y0.min(y1).floor() as i64).saturating_sub(top)).max(0)
            ..((y0.max(y1).ceil() as i64).saturating_sub(top)).min(height as i64);
        for row in rows {
            let y = (top + row) as f32;
            // Left of the first column, none of a pixel is right of it; from
            // the last on, all of it is: the columns the edge crosses in the
            // row.
            let (from, to) = across(edge, y);
            let first = (from.floor() as i64).saturating_sub(left).max(0);
            if first > last {
                continue;
            }
            let end = (to.ceil() as i64).saturating_sub(left).clamp(first, last);
            let at = row as usize * width;
            let mut before = 0.0;
            for column in first..=end {
                #[cfg(test)]
                LOOKED.with(|looked| looked.set(looked.get() + 1));
                let covered = right_of(edge, (left + column) as f32 + 1.0, y);
                mask[at + column as usize] += covered - before;
                before = covered;
            }
        }
    }
    for row in mask.chunks_mut(width) {
        let mut sum = 0.0;
        for pixel in row {
            sum += *pixel;
            *pixel = sum.abs().min(1.0);
        }
    }
    mask
}

/// How far left and right a slanting `edge` goes along the row from `y`
/// to `y + 1`.
fn across([[x0, y0], [x1, y1]]: Edge, y: f32) -> (f32, f32) {
    let x_at = |at: f32| {
        let at = at.clamp(y0.min(y1), y0.max(y1));
        let x = x0 + (x1 - x0) * ((at - y0) / (y1 - y0));
        x0.min(x1).max(x.min(x0.max(x1)))
    };
    let (a, b) = (x_at(y), x_at(y + 1.0));
    (a.min(b), a.max(b))
}

#[cfg(test)]
thread_local! {
    /// How many pixels' coverage a mask has worked out, edge by edge.
    pub(crate) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How much of the row of a pixel from `y` to `y + 1` is right of `edge`
/// and left of `right`, the pixel's right side: positive where it goes
/// down, negative where it goes up.
pub(crate) fn right_of([from, to]: Edge, right: f32, y: f32) -> f32 {
    let ([x0, y0], [x1, y1], direction) = if from[1] < to[1] {
        (from, to, 1.0)
    } else {
        (to, from, -1.0)
    };
    let (top, bottom) = (y0.max(y), y1.min(y + 1.0));
    let height = bottom - top;
    if height <= 0.0 {
        return 0.0;
    }
    // How far left of `right` the edge is down the row, found by how far
    // down it that is, which a slope too steep to hold can't give; what of
    // the pixel is right of it is that, no less than none and no more than
    // all of it.
    let left_of = |y: f32| right - (x0 + (x1 - x0) * ((y - y0) / (y1 - y0)));
    direction * height * covered(left_of(top), left_of(bottom))
}

/// How much of a pixel is covered on average from its right side, as how
/// far that is goes evenly from `a` to `b`: none to all of it. Worked out
/// over what of it is within the pixel and what is past it apart, so no
/// two near numbers are taken from each other, as they would be for an
/// edge that hardly moves across its row.
fn covered(a: f32, b: f32) -> f32 {
    let (from, to) = (a.min(b), a.max(b));
    let (first, last) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
    if from >= to {
        return first;
    }
    let within = (last - first) * (first + last) / 2.0;
    let past = if to > 1.0 { to - from.max(1.0) } else { 0.0 };
    (within + past) / (to - from)
}

#[cfg(test)]
#[path = "tests/drawing.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/drawing_properties.rs"]
mod properties;
