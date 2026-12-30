//! What the shaders are tested against: their sums done on the CPU, as
//! yadif and H.264's loop filter do them, on planes read out of frames;
//! and frames to filter, of any format the filters take.

use ffmpeg_next::format::Pixel;
use ffmpeg_next::{ffi, frame};

use crate::layout::{Layout, Plane};
use crate::{Bands, Deband, Deblock, Edges};

/// A plane's values, each pixel's channels in turn, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Values {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub data: Vec<i32>,
}

impl Values {
    /// Channel `c` of the pixel at (x, y), the nearest within the plane.
    pub fn at(&self, x: i32, y: i32, c: usize) -> i32 {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        self.data[(y * self.width + x) * self.channels + c]
    }

    fn set(&mut self, x: usize, y: usize, c: usize, value: i32) {
        self.data[(y * self.width + x) * self.channels + c] = value;
    }

    /// Row `y`'s values.
    pub fn row(&self, y: usize) -> &[i32] {
        let length = self.width * self.channels;
        &self.data[y * length..][..length]
    }
}

/// `frame`'s planes' values, as its layout says they lie, a frame in
/// memory.
pub fn values(frame: &frame::Video) -> Vec<Values> {
    let layout = Layout::of(frame).expect("a frame the filters take");
    (layout.planes.iter().enumerate())
        .map(|(index, plane)| {
            let (data, stride) = ffmpeg_safe::plane(frame, index).unwrap();
            read(data, stride, plane)
        })
        .collect()
}

/// A plane's values out of its bytes, rows `stride` apart.
pub fn read(data: &[u8], stride: usize, plane: &Plane) -> Values {
    let (width, height) = (plane.width as usize, plane.height as usize);
    let channels = plane.channels as usize;
    let mut values = Vec::with_capacity(width * height * channels);
    for y in 0..height {
        let row = &data[y * stride..][..plane.row_bytes()];
        for sample in row.chunks(plane.bytes as usize) {
            let code = match sample {
                [low, high] => u32::from(u16::from_le_bytes([*low, *high])),
                [byte] => u32::from(*byte),
                _ => unreachable!(),
            };
            values.push((code >> plane.shift) as i32);
        }
    }
    Values {
        width,
        height,
        channels,
        data: values,
    }
}

/// The frame of the field of `now` whose rows are `keep`'s parity, the
/// frame's `second` or not, between `before` and `after`: as yadif makes
/// it, sending a frame a field.
pub fn field(before: &Values, now: &Values, after: &Values, keep: usize, second: bool) -> Values {
    let mut made = now.clone();
    for y in 0..now.height {
        if y % 2 == keep {
            continue;
        }
        for x in 0..now.width {
            for c in 0..now.channels {
                let value = filled(before, now, after, second, x as i32, y as i32, c);
                made.set(x, y, c, value);
            }
        }
    }
    made
}

/// A sample of a row the field doesn't have, as yadif makes it.
fn filled(
    before: &Values,
    now: &Values,
    after: &Values,
    second: bool,
    x: i32,
    y: i32,
    c: usize,
) -> i32 {
    let (earlier, later) = if second { (now, after) } else { (before, now) };
    let height = now.height as i32;
    let width = now.width as i32;
    let up = if y > 0 { -1 } else { 1 };
    let down = if y + 1 < height { 1 } else { -1 };
    let above = now.at(x, y + up, c);
    let below = now.at(x, y + down, c);
    let (was, will) = (earlier.at(x, y, c), later.at(x, y, c));
    let temporal = (was + will) >> 1;
    let moved = (was - will).abs();
    let moved_before =
        ((before.at(x, y + up, c) - above).abs() + (before.at(x, y + down, c) - below).abs()) >> 1;
    let moved_after =
        ((after.at(x, y + up, c) - above).abs() + (after.at(x, y + down, c) - below).abs()) >> 1;
    let mut diff = (moved >> 1).max(moved_before).max(moved_after);
    let mut spatial = (above + below) >> 1;
    let up_at = |dx: i32| now.at(x + dx, y + up, c);
    let down_at = |dx: i32| now.at(x + dx, y + down, c);
    if x >= 3 && x < width - 3 {
        let mut score =
            (up_at(-1) - down_at(-1)).abs() + (above - below).abs() + (up_at(1) - down_at(1)).abs()
                - 1;
        let slant = |j: i32| {
            (up_at(j - 1) - down_at(-j - 1)).abs()
                + (up_at(j) - down_at(-j)).abs()
                + (up_at(j + 1) - down_at(1 - j)).abs()
        };
        for way in [-1, 1] {
            let near = slant(way);
            if near < score {
                score = near;
                spatial = (up_at(way) + down_at(-way)) >> 1;
                let far = slant(2 * way);
                if far < score {
                    score = far;
                    spatial = (up_at(2 * way) + down_at(-2 * way)) >> 1;
                }
            }
        }
    }
    if y != 1 && y + 2 != height {
        let b = (earlier.at(x, y + 2 * up, c) + later.at(x, y + 2 * up, c)) >> 1;
        let f = (earlier.at(x, y + 2 * down, c) + later.at(x, y + 2 * down, c)) >> 1;
        let most = (temporal - below)
            .max(temporal - above)
            .max((b - above).min(f - below));
        let least = (temporal - below)
            .min(temporal - above)
            .min((b - above).max(f - below));
        diff = diff.max(least).max(-most);
    }
    if spatial > temporal + diff {
        temporal + diff
    } else if spatial < temporal - diff {
        temporal - diff
    } else {
        spatial
    }
}

/// `values` with the edges between its blocks smoothed, side by side
/// ones', then those one above another's.
pub fn deblocked(values: &Values, edges: &Edges) -> Values {
    let columns = deblocked_along(values, edges, true);
    deblocked_along(&columns, edges, false)
}

fn deblocked_along(values: &Values, edges: &Edges, across: bool) -> Values {
    let mut made = values.clone();
    let length = if across { values.width } else { values.height };
    for y in 0..values.height {
        for x in 0..values.width {
            let at = if across { x } else { y } as i32;
            let Some((edge, from, after)) = near_edge(at, length as i32) else {
                continue;
            };
            for c in 0..values.channels {
                let sample = |i: i32| {
                    if across {
                        values.at(i, y as i32, c)
                    } else {
                        values.at(x as i32, i, c)
                    }
                };
                let p = [0, 1, 2, 3].map(|i| sample(edge - 1 - i));
                let q = [0, 1, 2, 3].map(|i| sample(edge + i));
                let (p, q) = smoothed(p, q, edges);
                made.set(x, y, c, if after { q[from] } else { p[from] });
            }
        }
    }
    made
}

/// The edge a sample at `at` along a row or column `length` long is
/// beside, how far from it and whether after it, if it's near enough one
/// whole either side.
fn near_edge(at: i32, length: i32) -> Option<(i32, usize, bool)> {
    let offset = at & 7;
    let (edge, from, after) = match offset {
        0..=2 => (at - offset, offset as usize, true),
        5.. => (at - offset + 8, (7 - offset) as usize, false),
        _ => return None,
    };
    (edge >= 8 && edge + 4 <= length).then_some((edge, from, after))
}

/// An edge's sides smoothed, as H.264's loop filter smooths them.
pub fn smoothed(p: [i32; 4], q: [i32; 4], edges: &Edges) -> ([i32; 4], [i32; 4]) {
    let [p0, p1, p2, p3] = p;
    let [q0, q1, q2, q3] = q;
    let within = |v: i32, least: i32, most: i32| v.clamp(least, most);
    if !((p0 - q0).abs() < edges.alpha
        && (p1 - p0).abs() < edges.beta
        && (q1 - q0).abs() < edges.beta)
    {
        return (p, q);
    }
    let (mut p, mut q) = (p, q);
    if edges.chroma != 0 {
        if edges.strong != 0 {
            p[0] = (2 * p1 + p0 + q1 + 2) >> 2;
            q[0] = (2 * q1 + q0 + p1 + 2) >> 2;
        } else {
            let tc = edges.tc0 + 1;
            let delta = within(((q0 - p0) * 4 + (p1 - q1) + 4) >> 3, -tc, tc);
            p[0] = within(p0 + delta, 0, edges.most);
            q[0] = within(q0 - delta, 0, edges.most);
        }
        return (p, q);
    }
    let flat_p = (p2 - p0).abs() < edges.beta;
    let flat_q = (q2 - q0).abs() < edges.beta;
    if edges.strong != 0 {
        let small = (p0 - q0).abs() < (edges.alpha >> 2) + 2;
        if flat_p && small {
            p[0] = (p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3;
            p[1] = (p2 + p1 + p0 + q0 + 2) >> 2;
            p[2] = (2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3;
        } else {
            p[0] = (2 * p1 + p0 + q1 + 2) >> 2;
        }
        if flat_q && small {
            q[0] = (p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3;
            q[1] = (p0 + q0 + q1 + q2 + 2) >> 2;
            q[2] = (2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3;
        } else {
            q[0] = (2 * q1 + q0 + p1 + 2) >> 2;
        }
        return (p, q);
    }
    let tc = edges.tc0 + i32::from(flat_p) + i32::from(flat_q);
    let delta = within(((q0 - p0) * 4 + (p1 - q1) + 4) >> 3, -tc, tc);
    p[0] = within(p0 + delta, 0, edges.most);
    q[0] = within(q0 - delta, 0, edges.most);
    let middle = (p0 + q0 + 1) >> 1;
    let nudge = |v: i32| within(v, -edges.tc0, edges.tc0);
    if flat_p {
        p[1] = within(p1 + nudge((p2 + middle - (p1 << 1)) >> 1), 0, edges.most);
    }
    if flat_q {
        q[1] = within(q1 + nudge((q2 + middle - (q1 << 1)) >> 1), 0, edges.most);
    }
    (p, q)
}

/// The planes of `frame` deblocked as `deblock` says.
pub fn frame_deblocked(frame: &frame::Video, deblock: Deblock) -> Vec<Values> {
    let layout = Layout::of(frame).unwrap();
    (values(frame).iter().zip(&layout.planes))
        .map(
            |(values, plane)| match Edges::of(deblock, plane.bits, plane.chroma) {
                Some(edges) => deblocked(values, &edges),
                None => values.clone(),
            },
        )
        .collect()
}

/// `values` with its flat areas smoothed: each becomes the average of four
/// around it, if all are within the limit of it, a round after another.
pub fn debanded(values: &Values, bands: &Bands) -> Values {
    let mut made = values.clone();
    for y in 0..values.height {
        for x in 0..values.width {
            for c in 0..values.channels {
                made.set(x, y, c, debanded_at(values, bands, (x as i32, y as i32), c));
            }
        }
    }
    made
}

fn debanded_at(values: &Values, bands: &Bands, (x, y): (i32, i32), c: usize) -> i32 {
    let mut quarters = values.at(x, y, c) * 4;
    let rounds = bands.limits.into_iter().take_while(|limit| *limit > 0);
    for (round, limit) in (1..).zip(rounds) {
        let h = scattered(x as u32, y as u32, round);
        let within = |part: u32| ((part * (16 * round + 1)) >> 16) as i32;
        let (dx, dy) = (within(h & 0xffff), within(h >> 16));
        let around = [(dx, dy), (-dx, -dy), (dy, -dx), (-dy, dx)]
            .map(|(dx, dy)| values.at(x + dx, y + dy, c));
        if around.iter().all(|at| (at * 4 - quarters).abs() <= limit) {
            quarters = around.iter().sum();
        }
    }
    let lift = [[0, 2], [3, 1]][y as usize % 2][x as usize % 2];
    (quarters + lift) >> 2
}

/// A number that looks random, the same for a place and a round each time.
fn scattered(x: u32, y: u32, round: u32) -> u32 {
    let mut h =
        x.wrapping_mul(0x9E3779B1) ^ y.wrapping_mul(0x85EBCA77) ^ round.wrapping_mul(0xC2B2AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A2D39);
    h ^ (h >> 15)
}

/// `planes`, of a frame like `frame`, debanded as `deband` says.
pub fn planes_debanded(planes: Vec<Values>, frame: &frame::Video, deband: Deband) -> Vec<Values> {
    let layout = Layout::of(frame).unwrap();
    (planes.into_iter().zip(&layout.planes))
        .map(|(values, plane)| match Bands::of(deband, plane.bits) {
            Some(bands) => debanded(&values, &bands),
            None => values,
        })
        .collect()
}

/// The two frames of `now`'s fields, top first if `top_first`, between
/// `before` and `after`, plane by plane.
pub fn frame_fields(
    before: &[Values],
    now: &[Values],
    after: &[Values],
    top_first: bool,
) -> [Vec<Values>; 2] {
    [false, true].map(|second| {
        let keep = usize::from(top_first == second);
        (before.iter().zip(now).zip(after))
            .map(|((before, now), after)| field(before, now, after, keep, second))
            .collect()
    })
}

/// The formats frames in memory are tested in: planar and interleaved
/// chroma, 4:2:0, 4:2:2, 4:4:4, 4:1:1 and 4:4:0, grey, 8 bits, 10, 12
/// and 16, low in two bytes or high.
pub const FORMATS: [Pixel; 13] = [
    Pixel::YUV420P,
    Pixel::NV12,
    Pixel::YUV422P,
    Pixel::YUV444P,
    Pixel::YUV411P,
    Pixel::YUV440P,
    Pixel::GRAY8,
    Pixel::YUV420P10LE,
    Pixel::YUV420P12LE,
    Pixel::P010LE,
    Pixel::P016LE,
    Pixel::YUV422P10LE,
    Pixel::NV16,
];

/// A frame of `format` and `size`, each plane's values made by
/// `value(plane, x, y, channel)`, kept within its bits; interlaced, top
/// field first or not, if `fields` says so.
pub fn made(
    format: Pixel,
    (width, height): (u32, u32),
    fields: Option<bool>,
    mut value: impl FnMut(usize, usize, usize, usize) -> i32,
) -> frame::Video {
    let mut frame = frame::Video::new(format, width, height);
    let layout = Layout::of(&frame).expect("a format the filters take");
    for (index, plane) in layout.planes.iter().enumerate() {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, index).unwrap();
        let most = (1 << plane.bits) - 1;
        for y in 0..plane.height as usize {
            let row = &mut data[y * stride..][..plane.row_bytes()];
            let samples = row.chunks_mut(plane.bytes as usize).enumerate();
            for (at, sample) in samples {
                let (x, c) = (at / plane.channels as usize, at % plane.channels as usize);
                let code = (value(index, x, y, c).clamp(0, most) as u32) << plane.shift;
                match sample {
                    [low, high] => [*low, *high] = (code as u16).to_le_bytes(),
                    [byte] => *byte = code as u8,
                    _ => unreachable!(),
                }
            }
        }
    }
    set_fields(&mut frame, fields);
    frame
}

/// Mark `frame` interlaced, top field first or not, or progressive.
pub fn set_fields(frame: &mut frame::Video, fields: Option<bool>) {
    let mut flags = 0;
    if let Some(top_first) = fields {
        flags |= ffi::AV_FRAME_FLAG_INTERLACED;
        if top_first {
            flags |= ffi::AV_FRAME_FLAG_TOP_FIELD_FIRST;
        }
    }
    // SAFETY: the frame is valid and borrowed mutably; its flags a number.
    unsafe {
        let raw = frame.as_mut_ptr();
        (*raw).flags = ((*raw).flags
            & !(ffi::AV_FRAME_FLAG_INTERLACED | ffi::AV_FRAME_FLAG_TOP_FIELD_FIRST))
            | flags;
    }
}

/// How far the row at (x, y) stands out from the rows above and below,
/// past how far those are from each other, in luma: rows of one field
/// between rows of another taken at another moment stand out from both
/// where things move.
pub fn comb(luma: &Values, x: i32, y: i32) -> i32 {
    let (above, here, below) = (luma.at(x, y - 1, 0), luma.at(x, y, 0), luma.at(x, y + 1, 0));
    (here - above).abs() + (here - below).abs() - (above - below).abs()
}

/// How blocky a picture is: how big the steps between its 8 × 8 blocks
/// are, on average, against the steps between the pixels inside them, in
/// luma.
pub fn blockiness(luma: &Values) -> f64 {
    let (mut edge, mut edges, mut inside, mut insides) = (0i64, 0i64, 0i64, 0i64);
    for y in 0..luma.height as i32 {
        for x in 1..luma.width as i32 {
            let step = i64::from((luma.at(x, y, 0) - luma.at(x - 1, y, 0)).abs());
            if x % 8 == 0 {
                edge += step;
                edges += 1;
            } else {
                inside += step;
                insides += 1;
            }
        }
    }
    let edge = edge as f64 / edges.max(1) as f64;
    let inside = inside as f64 / insides.max(1) as f64;
    edge / inside.max(f64::EPSILON)
}
