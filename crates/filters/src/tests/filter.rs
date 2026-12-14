use std::path::PathBuf;

use ffmpeg_next::format::Pixel;
use ffmpeg_next::{codec, media};
use hegel::TestCase;
use hegel::generators as gs;
use skipped::Need;

use super::*;
use crate::tests::reference::{
    self, FORMATS, Values, blockiness, comb, frame_deblocked, frame_fields, made, values,
};

/// How long a frame shows in these tests.
const DURATION: f64 = 0.04;

/// Whether there's a GPU to filter on here; the test is skipped if not.
fn gpu_here() -> bool {
    match Gpu::new() {
        Ok(_) => true,
        Err(err) => {
            skipped::skip(Need::Gpu, &err);
            false
        }
    }
}

fn deinterlacing(deblock: Deblock) -> Filters {
    Filters {
        deinterlace: true,
        deblock,
    }
}

fn deblocking(deblock: Deblock) -> Filters {
    Filters {
        deinterlace: false,
        deblock,
    }
}

/// `frames` filtered, a frame every `DURATION` from 0, then the rest.
fn filtered(filters: Filters, frames: &[frame::Video]) -> Vec<Filtered> {
    let times: Vec<f64> = (0..frames.len()).map(|at| at as f64 * DURATION).collect();
    filtered_at(filters, frames, &times)
}

/// `frames` filtered, each at its time, then the rest.
fn filtered_at(filters: Filters, frames: &[frame::Video], times: &[f64]) -> Vec<Filtered> {
    let mut filter = Filter::new(filters, DURATION);
    let mut out = Vec::new();
    for (frame, time) in frames.iter().zip(times) {
        out.extend(filter.push(frame, *time));
    }
    out.extend(filter.finish());
    out
}

/// What came out, as times, fields and planes.
fn shown(out: &[Filtered]) -> Vec<(f64, bool, Vec<Values>)> {
    out.iter()
        .map(|filtered| (filtered.time, filtered.second, values(&filtered.frame)))
        .collect()
}

/// A plane's values made by a little xorshift, from `seed`.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, most: i32) -> i32 {
        (self.next() % (most.max(0) as u64 + 1)) as i32
    }
}

/// What a test picture shows.
#[derive(Clone, Copy, Debug)]
enum Picture {
    /// Any value anywhere.
    Noise,
    /// Flat 8 × 8 blocks, a little apart, as blocking leaves them, and a
    /// little noise.
    Blocks,
    /// A gradient, its two fields apart, as a moving picture's are.
    Combs,
}

/// A frame of `picture`, varied by `seed`.
fn picture(
    format: Pixel,
    size: (u32, u32),
    fields: Option<bool>,
    picture: Picture,
    seed: u64,
) -> frame::Video {
    let mut noise = Noise(seed | 1);
    let bits = crate::layout::Layout::of(&frame::Video::new(format, 2, 2))
        .unwrap()
        .planes[0]
        .bits;
    let unit = 1 << (bits - 8);
    let base = noise.below(160) + 40;
    let lift = noise.below(60) - 30;
    made(format, size, fields, |plane, x, y, c| {
        let value = match picture {
            Picture::Noise => noise.below(255),
            Picture::Blocks => {
                let block = ((x / 8) * 7 + (y / 8) * 13 + plane * 5 + c * 3) as i32;
                base + (block % 5) * 3 + noise.below(2)
            }
            Picture::Combs => {
                let field = if y % 2 == 1 { lift } else { 0 };
                base + (x as i32 * 3 + y as i32 * 2) % 40 + field
            }
        };
        value * unit
    })
}

/// A stream of frames drawn as a property test draws one, and the times
/// they show at.
struct Stream {
    filters: Filters,
    frames: Vec<frame::Video>,
    times: Vec<f64>,
}

fn any_stream(tc: &TestCase) -> Stream {
    let format = tc.draw(gs::sampled_from(FORMATS.to_vec()));
    let size = (
        tc.draw(gs::integers::<u32>().min_value(1).max_value(40)),
        tc.draw(gs::integers::<u32>().min_value(1).max_value(40)),
    );
    let kind = tc.draw(gs::sampled_from(vec![
        Picture::Noise,
        Picture::Blocks,
        Picture::Combs,
    ]));
    let still = tc.draw(gs::booleans());
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(4));
    let seed = tc.draw(gs::integers::<u64>());
    let frames = (0..count)
        .map(|at| {
            let fields = tc.draw(gs::sampled_from(vec![None, Some(true), Some(false)]));
            let seed = if still {
                seed
            } else {
                seed.wrapping_add(at as u64 * 7919)
            };
            picture(format, size, fields, kind, seed)
        })
        .collect();
    let filters = Filters {
        deinterlace: tc.draw(gs::booleans()),
        deblock: tc.draw(gs::sampled_from(vec![
            Deblock::Off,
            Deblock::Light,
            Deblock::Strong,
        ])),
    };
    // Each a frame after the one before, or more or less: up to four
    // frames on, past that, at the same time, or before it.
    let mut times = vec![0.0];
    for _ in 1..count {
        let gap = tc.draw(hegel::one_of!(
            gs::just(DURATION),
            gs::floats::<f64>()
                .min_value_exclusive(0.0)
                .max_value(4.0 * DURATION),
            gs::just(4.0 * DURATION),
            gs::floats::<f64>()
                .min_value_exclusive(4.0 * DURATION)
                .max_value(10.0 * DURATION),
            gs::just(0.0),
            gs::floats::<f64>()
                .min_value(-DURATION)
                .max_value_exclusive(0.0),
        ));
        times.push(times.last().unwrap() + gap);
    }
    Stream {
        filters,
        frames,
        times,
    }
}

/// What filtering `stream` makes, done on the CPU: each frame deblocked,
/// those interlaced made a frame a field, between the frames either side,
/// or the frame itself at either end. The second field shows halfway to
/// the next frame; or half a frame on, after the last, or where the next
/// isn't after it, or is more than four frames on.
fn expected(stream: &Stream) -> Vec<(f64, bool, Vec<Values>)> {
    let deblocked: Vec<_> = (stream.frames.iter())
        .map(|frame| frame_deblocked(frame, stream.filters.deblock))
        .collect();
    let mut out = Vec::new();
    for (at, frame) in stream.frames.iter().enumerate() {
        let time = stream.times[at];
        let step = stream
            .times
            .get(at + 1)
            .map(|next| next - time)
            .filter(|step| *step > 0.0 && *step <= 4.0 * DURATION)
            .unwrap_or(DURATION);
        let now = &deblocked[at];
        match layout::fields(frame).filter(|_| stream.filters.deinterlace) {
            Some(top_first) => {
                let before = at.checked_sub(1).map_or(now, |before| &deblocked[before]);
                let after = deblocked.get(at + 1).unwrap_or(now);
                let [first, second] = frame_fields(before, now, after, top_first);
                out.push((time, false, first));
                out.push((time + step / 2.0, true, second));
            }
            None => out.push((time, false, now.clone())),
        }
    }
    out
}

/// Whatever the frames, their format, size and fields, and whatever's
/// asked, the GPU makes what yadif and the loop filter make on the CPU,
/// sample for sample, at the times they show.
#[hegel::test(test_cases = 200)]
fn any_frames_are_filtered_as_the_cpu_filters_them(tc: TestCase) {
    if !gpu_here() {
        return;
    }
    let stream = any_stream(&tc);
    let out = filtered_at(stream.filters, &stream.frames, &stream.times);
    for made in &out {
        let like = &stream.frames[0];
        assert_eq!(
            (made.frame.format(), made.frame.width(), made.frame.height()),
            (like.format(), like.width(), like.height())
        );
        if stream.filters.deinterlace {
            assert_eq!(layout::fields(&made.frame), None, "made progressive");
        }
    }
    assert_eq!(shown(&out), expected(&stream));
}

/// A still interlaced picture keeps both its fields' rows in each frame
/// made of one: the rows a field hasn't are its other field's, not made up
/// from the rows above and below, which would blur them.
#[test]
fn a_still_interlaced_picture_keeps_both_fields_rows() {
    if !gpu_here() {
        return;
    }
    for format in [Pixel::YUV420P, Pixel::NV12, Pixel::P010LE] {
        let unit = if format == Pixel::P010LE { 4 } else { 1 };
        // Rows in pairs, each pair a step brighter than the one above.
        let frame = made(format, (24, 16), Some(true), |_, x, y, _| {
            (100 + 4 * (y as i32 / 2) + (x as i32 % 3)) * unit
        });
        let frames = [frame.clone(), frame.clone(), frame.clone()];
        let out = filtered(deinterlacing(Deblock::Off), &frames);
        assert_eq!(out.len(), 6, "{format:?}");
        for made in &out {
            assert_eq!(values(&made.frame), values(&frame), "{format:?}");
        }
        let luma = &values(&frame)[0];
        let blurred = (luma.at(0, 0, 0) + luma.at(0, 2, 0)) >> 1;
        assert_ne!(blurred, luma.at(0, 1, 0), "a row made up would differ");
    }
}

/// Each field shows as a frame, the first at the frame's time, the second
/// halfway to the next frame, or, after the last, half a frame's duration
/// on; a frame long after the one before it is as good as none.
#[test]
fn fields_show_halfway_to_the_next_frame() {
    if !gpu_here() {
        return;
    }
    let frame = |seed| picture(Pixel::YUV420P, (16, 8), Some(true), Picture::Combs, seed);
    let mut filter = Filter::new(deinterlacing(Deblock::Off), DURATION);
    assert!(filter.push(&frame(1), 1.0).is_empty(), "held for the next");
    let times = |out: Vec<Filtered>| -> Vec<(f64, bool)> {
        out.iter().map(|made| (made.time, made.second)).collect()
    };
    assert_eq!(
        times(filter.push(&frame(2), 1.1)),
        [(1.0, false), (1.05, true)]
    );
    assert_eq!(
        times(filter.push(&frame(3), 9.0)),
        [(1.1, false), (1.1 + DURATION / 2.0, true)]
    );
    assert_eq!(
        times(filter.finish()),
        [(9.0, false), (9.0 + DURATION / 2.0, true)]
    );
    assert!(filter.finish().is_empty(), "nothing left");
}

/// A frame whose bottom field comes first shows that field first: its odd
/// rows as they are, the even ones made; then its top field.
#[test]
fn shows_the_field_that_comes_first_first() {
    if !gpu_here() {
        return;
    }
    for top_first in [true, false] {
        let frames: Vec<_> = (0..3)
            .map(|seed| {
                picture(
                    Pixel::YUV420P,
                    (16, 12),
                    Some(top_first),
                    Picture::Noise,
                    seed,
                )
            })
            .collect();
        let out = filtered(deinterlacing(Deblock::Off), &frames);
        let now = &values(&frames[1])[0];
        let first = &values(&out[2].frame)[0];
        let second = &values(&out[3].frame)[0];
        let kept = |made: &Values, parity: usize| {
            (0..now.height)
                .filter(|y| y % 2 == parity)
                .all(|y| made.row(y) == now.row(y))
        };
        let (first_rows, second_rows) = if top_first { (0, 1) } else { (1, 0) };
        assert!(
            kept(first, first_rows),
            "first keeps its rows ({top_first})"
        );
        assert!(
            kept(second, second_rows),
            "second keeps its rows ({top_first})"
        );
        assert!(
            !kept(first, second_rows),
            "and makes the others ({top_first})"
        );
    }
}

/// Progressive frames among interlaced ones pass as they are, one frame
/// each, in order, deblocked where that's asked.
#[test]
fn progressive_frames_pass_between_interlaced_ones() {
    if !gpu_here() {
        return;
    }
    let fields = [None, Some(true), None, None, Some(false)];
    let frames: Vec<_> = (fields.iter().enumerate())
        .map(|(at, &fields)| picture(Pixel::NV12, (24, 16), fields, Picture::Blocks, at as u64))
        .collect();
    for deblock in [Deblock::Off, Deblock::Strong] {
        let out = filtered(deinterlacing(deblock), &frames);
        let seconds: Vec<_> = out.iter().map(|made| made.second).collect();
        assert_eq!(
            seconds,
            [false, false, true, false, false, false, true],
            "{deblock:?}"
        );
        for (made, at) in out.iter().zip([0, 1, 1, 2, 3, 4, 4]) {
            assert_eq!(
                made.time,
                at as f64 * DURATION + if made.second { 0.02 } else { 0.0 }
            );
        }
        for (made, at) in [(&out[0], 0), (&out[3], 2), (&out[4], 3)] {
            assert_eq!(values(&made.frame), frame_deblocked(&frames[at], deblock));
        }
    }
    let blocky = &frames[0];
    assert_ne!(
        frame_deblocked(blocky, Deblock::Strong),
        values(blocky),
        "deblocking changes them"
    );
}

/// Deblocking smooths the small steps between flat blocks, lightly or
/// strongly, and leaves big ones, the picture's own edges, as they are.
#[test]
fn deblocking_smooths_small_steps_between_blocks_not_edges() {
    if !gpu_here() {
        return;
    }
    // Blocks a step of 6 apart across, and of 120 down.
    let frame = made(Pixel::YUV420P, (32, 16), None, |_, x, y, _| {
        60 + 6 * (x as i32 / 8) + 120 * (y as i32 / 8)
    });
    for deblock in [Deblock::Light, Deblock::Strong] {
        let out = filtered(deblocking(deblock), std::slice::from_ref(&frame));
        assert_eq!(out.len(), 1);
        let luma = &values(&out[0].frame)[0];
        let before = &values(&frame)[0];
        let step = |values: &Values, y| values.at(8, y, 0) - values.at(7, y, 0);
        assert!(
            step(luma, 3) < step(before, 3),
            "{deblock:?} smooths small steps"
        );
        let changed = |y: i32| {
            (0..32)
                .filter(|&x| luma.at(x, y, 0) != before.at(x, y, 0))
                .map(|x| x % 8)
                .collect::<Vec<_>>()
        };
        let reach = if deblock == Deblock::Strong {
            vec![5, 6, 7, 0, 1, 2]
        } else {
            vec![6, 7, 0, 1]
        };
        let mut near: Vec<_> = changed(3);
        near.sort_unstable();
        near.dedup();
        let mut expected = reach.clone();
        expected.sort_unstable();
        assert_eq!(near, expected, "{deblock:?} reaches so far");
        for x in 0..32 {
            let edge = |values: &Values| values.at(x, 8, 0) - values.at(x, 7, 0);
            assert_eq!(edge(luma), edge(before), "{deblock:?} keeps an edge");
        }
        assert_eq!(
            luma.row(3)[..5],
            before.row(3)[..5],
            "the picture's own edge"
        );
    }
}

/// Frames the filters can't take, RGB or with alpha, pass as they are, a
/// frame each, in order.
#[test]
fn frames_it_cant_take_pass_as_they_are() {
    if !gpu_here() {
        return;
    }
    for format in [Pixel::RGB24, Pixel::YUVA420P] {
        let frames: Vec<_> = (0..3)
            .map(|at| {
                let mut frame = frame::Video::new(format, 8, 8);
                ffmpeg_safe::plane_mut(&mut frame, 0).unwrap().0[0] = at;
                reference::set_fields(&mut frame, Some(true));
                frame
            })
            .collect();
        for filters in [deinterlacing(Deblock::Strong), deblocking(Deblock::Light)] {
            let out = filtered(filters, &frames);
            assert_eq!(out.len(), 3, "{format:?}");
            for (at, made) in out.iter().enumerate() {
                let (data, _) = ffmpeg_safe::plane(&made.frame, 0).unwrap();
                assert_eq!(data[0], at as u8, "{format:?}");
                assert_eq!(made.time, at as f64 * DURATION);
                assert!(!made.second);
            }
        }
    }
}

/// With nothing asked frames pass as they come, none held.
#[test]
fn passes_frames_at_once_with_nothing_asked() {
    let frame = picture(Pixel::YUV420P, (8, 8), Some(true), Picture::Noise, 3);
    let mut filter = Filter::new(Filters::default(), DURATION);
    let out = filter.push(&frame, 2.0);
    assert_eq!(out.len(), 1);
    assert_eq!((out[0].time, out[0].second), (2.0, false));
    assert_eq!(values(&out[0].frame), values(&frame));
    assert_eq!(layout::fields(&out[0].frame), Some(true), "left as it came");
    assert!(filter.finish().is_empty());
}

/// A reset lets go of the frame held, as a seek does; filters set as they
/// were keep it, and others let go of it.
#[test]
fn lets_go_of_the_frame_held_once_reset_or_asked_otherwise() {
    if !gpu_here() {
        return;
    }
    let frame = picture(Pixel::YUV420P, (8, 8), Some(true), Picture::Noise, 3);
    let mut filter = Filter::new(deinterlacing(Deblock::Off), DURATION);
    filter.push(&frame, 0.0);
    filter.reset();
    assert!(filter.finish().is_empty(), "reset");
    filter.push(&frame, 0.0);
    filter.set(deinterlacing(Deblock::Off));
    assert_eq!(filter.finish().len(), 2, "asked as before");
    filter.push(&frame, 0.0);
    filter.set(deinterlacing(Deblock::Light));
    assert_eq!(filter.filters(), deinterlacing(Deblock::Light));
    assert!(filter.finish().is_empty(), "asked otherwise");
}

/// A frame between frames of another size, as where a stream changes,
/// stands in for its neighbours itself.
#[test]
fn a_frame_between_others_of_another_size_stands_in_for_them() {
    if !gpu_here() {
        return;
    }
    let small = picture(Pixel::YUV420P, (8, 8), Some(true), Picture::Noise, 1);
    let big = picture(Pixel::YUV420P, (16, 12), Some(true), Picture::Noise, 2);
    let out = filtered(
        deinterlacing(Deblock::Off),
        &[small.clone(), big.clone(), small],
    );
    assert_eq!(out.len(), 6);
    let now = values(&big);
    let [first, second] = frame_fields(&now, &now, &now, true);
    assert_eq!(values(&out[2].frame), first);
    assert_eq!(values(&out[3].frame), second);
}

/// The frames of a sample of broadcast video, interlaced, top field first,
/// MPEG-2 at 1.5 Mbit/s, from `ignore/subtitles`, skipped where they
/// aren't there.
fn broadcast() -> Option<Vec<frame::Video>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ignore/subtitles/scte20.ts");
    if !path.exists() {
        skipped::skip(Need::Assets, "ignore/subtitles/scte20.ts isn't there");
        return None;
    }
    let _ = ffmpeg_safe::init();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let stream = input.streams().best(media::Type::Video).unwrap();
    let index = stream.index();
    let mut decoder = codec::context::Context::from_parameters(stream.parameters())
        .unwrap()
        .decoder()
        .video()
        .unwrap();
    let mut frames = Vec::new();
    let mut frame = frame::Video::empty();
    for (stream, packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        let _ = decoder.send_packet(&packet);
        while decoder.receive_frame(&mut frame).is_ok() {
            frames.push(layout::reference(&frame).unwrap());
        }
    }
    let _ = decoder.send_eof();
    while decoder.receive_frame(&mut frame).is_ok() {
        frames.push(layout::reference(&frame).unwrap());
    }
    Some(frames)
}

/// Where broadcast video combs as things move between its fields, the
/// frames made of its fields mostly don't (in this sample, nine in ten
/// pixels don't): still detail, thin lines of captions, combs as it is.
/// Each frame keeps its field's rows as they were.
#[test]
fn broadcast_video_deinterlaced_combs_far_less() {
    if !gpu_here() {
        return;
    }
    let Some(frames) = broadcast() else {
        return;
    };
    assert!(frames.len() > 150);
    assert!(
        frames
            .iter()
            .all(|frame| layout::fields(frame) == Some(true))
    );
    let out = filtered(deinterlacing(Deblock::Off), &frames);
    assert_eq!(out.len(), 2 * frames.len());
    let (mut combed, mut still) = (0usize, 0usize);
    for (at, made) in out.iter().enumerate() {
        let kept = usize::from(made.second);
        let made = &values(&made.frame)[0];
        let frame = &values(&frames[at / 2])[0];
        let before = &values(&frames[(at / 2).saturating_sub(1)])[0];
        let rows = |parity| (0..frame.height).filter(move |y| y % 2 == parity);
        assert!(
            rows(kept).all(|y| made.row(y) == frame.row(y)),
            "its field's rows"
        );
        for y in rows(1 - kept).filter(|&y| y > 0 && y + 1 < frame.height) {
            for x in 0..frame.width as i32 {
                let y = y as i32;
                let moving = (frame.at(x, y, 0) - before.at(x, y, 0)).abs() >= 20;
                if moving && comb(frame, x, y) >= 40 {
                    combed += 1;
                    still += usize::from(comb(made, x, y) >= 40);
                }
            }
        }
    }
    assert!(combed > 300, "the sample combs where it moves: {combed}");
    assert!(still * 5 < combed, "{still} of {combed} still comb");
}

/// Broadcast video deblocked is less blocky, its blocks' edges less of a
/// step than the steps inside them; strongly, more of it is changed than
/// lightly, and yet less than half.
#[test]
fn broadcast_video_deblocked_is_less_blocky() {
    if !gpu_here() {
        return;
    }
    let Some(frames) = broadcast() else {
        return;
    };
    let frames = &frames[..40];
    let blocky = |frames: &mut dyn Iterator<Item = &frame::Video>| {
        let (sum, count) = frames.fold((0.0, 0), |(sum, count), frame| {
            (sum + blockiness(&values(frame)[0]), count + 1)
        });
        sum / f64::from(count)
    };
    let before = blocky(&mut frames.iter());
    assert!(before > 1.1, "the sample is blocky: {before:.3}");
    let changed = |out: &[Filtered]| {
        let (mut changed, mut all) = (0usize, 0usize);
        for (made, frame) in out.iter().zip(frames) {
            let (made, frame) = (&values(&made.frame)[0], &values(frame)[0]);
            changed += (made.data.iter().zip(&frame.data))
                .filter(|(a, b)| a != b)
                .count();
            all += frame.data.len();
        }
        changed as f64 / all as f64
    };
    let light = filtered(deblocking(Deblock::Light), frames);
    let strong = filtered(deblocking(Deblock::Strong), frames);
    for (out, deblock) in [(&light, Deblock::Light), (&strong, Deblock::Strong)] {
        let after = blocky(&mut out.iter().map(|made| &made.frame));
        assert!(
            after < 1.0,
            "{deblock:?}: blockiness {before:.3} to {after:.3}"
        );
    }
    let (light, strong) = (changed(&light), changed(&strong));
    assert!(
        light < strong && strong < 0.5,
        "changed: {light:.3}, {strong:.3}"
    );
}
