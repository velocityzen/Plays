//! Stills: a frame of a video decoded again on its own, at its full size,
//! for a screenshot. A player decodes ahead of the playhead, maybe on the
//! GPU and maybe scaled down to the resolution limit, and keeps only what
//! it shows; this opens the file again, finds the frame by its timestamp
//! and converts it on the CPU, however the player decoded it. A live
//! stream can't be opened again where it was: its still is the picture the
//! player shows, read back from the GPU if it's there. Dolby Vision profile
//! 7's frames are composed with their enhancement layer, as they play.

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use ffmpeg::software::scaling;
use ffmpeg::util::format::Pixel;
use ffmpeg::{Packet, Rational, codec, frame};
use ffmpeg_next as ffmpeg;
use gpui::RenderImage;

use super::Orientation;
use super::decoder::{
    Threading, best_video, convert_pixels, open_input, open_video, output_size, set_aspect,
    set_colors, set_colorspace, thread_count,
};
use super::dovi::{self, Reshaping};
use super::hdr::{self, ToneMapper, Transfer};
use super::picture::{self, Picture, rows};
use super::raw::Developer;
use super::source::Source;
use enhancement::{Composer, Found, Layers};
use ffmpeg_safe::Colors;

#[cfg(target_os = "macos")]
#[path = "still+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "still+linux.rs"]
mod os;

/// Seeking lands on a keyframe before the frame; if a file's index puts it
/// after, try again this much earlier, in seconds.
const SEEK_BACK: [f64; 3] = [0.0, 5.0, 30.0];
/// Packets read past the frame for its enhancement layer, at most.
const LAYER_PACKETS: usize = 256;

/// A picture in memory.
pub struct Still {
    pub width: u32,
    pub height: u32,
    /// Red, green and blue, 16 bits each, row after row.
    pub pixels: Vec<[u16; 3]>,
    /// How opaque each pixel is, 16 bits, its color not multiplied by it:
    /// `None` for video without alpha.
    pub alpha: Option<Vec<u16>>,
    /// How the samples encode light: `None` for sRGB, otherwise BT.2020
    /// with this transfer.
    pub hdr: Option<Transfer>,
}

/// Where in a file a still is taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// Seconds from where it starts playing.
    Time(f64),
    /// A frame, by its number from 0.
    Frame(u64),
}

/// A frame of a file, found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Located {
    /// The video track that plays, by stream index.
    pub stream: usize,
    /// When the frame shows: in the stream's time base, and in seconds
    /// from where the file starts playing.
    pub timestamp: i64,
    pub position: f64,
    /// How the file says to turn its pictures.
    pub orientation: Orientation,
}

/// Where the frame `at` is in `source`'s video, the track the player
/// plays, at the positions it shows: from where the file starts playing,
/// the earlier of its video and sound where both say; a frame at its
/// number over the video's frame rate.
pub fn locate(source: &Source, at: At) -> Result<Located> {
    let input = open_input(source, None, || false)?;
    let video = best_video(&input).with_context(|| format!("{source} has no video"))?;
    let starts = |stream: &ffmpeg::format::stream::Stream| {
        (stream.start_time() != i64::MIN)
            .then(|| stream.start_time() as f64 * f64::from(stream.time_base()))
    };
    let sound = input.streams().best(ffmpeg::media::Type::Audio);
    let start = match (starts(&video), sound.as_ref().map(starts)) {
        (Some(video), None) => video,
        (Some(video), Some(Some(sound))) => video.min(sound),
        _ => 0.0,
    };
    let position = match at {
        At::Time(time) => time,
        At::Frame(frame) => {
            let rate = ffmpeg_safe::frame_rate(&video).with_context(|| {
                format!("{source}'s video doesn't say its frame rate: give a time")
            })?;
            frame as f64 / f64::from(rate)
        }
    };
    let time_base = f64::from(video.time_base());
    Ok(Located {
        stream: video.index(),
        timestamp: ((start + position) / time_base).round() as i64,
        position,
        orientation: Orientation::of(&video.parameters()),
    })
}

/// The frame of `stream` at `timestamp` (in the stream's time base), at
/// its display size (corrected for non-square pixels). HDR video is tone
/// mapped for an SDR screen as players show it, unless `keep_hdr`. A stream
/// is opened as it plays, with the resolution limit it opened with,
/// `max_short_side`: its HLS playlist cut down to the same variant.
pub fn grab(
    source: &Source,
    max_short_side: Option<u32>,
    stream: usize,
    timestamp: i64,
    keep_hdr: bool,
) -> Result<Still> {
    let frame = decode(source, max_short_side, stream, timestamp)?;
    of_frame(&frame, keep_hdr)
}

/// The picture a player shows, as it shows it, at the size it plays at:
/// for a live stream, which can't be opened again where it was. HDR video
/// is tone mapped as `grab` does, unless `keep_hdr`; a picture in memory
/// already was.
pub fn shown(picture: &Picture, keep_hdr: bool) -> Result<Still> {
    match picture {
        Picture::Image(image) => in_memory(image),
        Picture::Frame(frame) => os::shown(frame, keep_hdr),
    }
}

/// `frame`'s samples, read back into memory as decoded, for converting
/// at another size: none where it needs more than its samples to show as
/// it plays, as Dolby Vision read back from the GPU does.
pub fn read_back(frame: &super::picture::Frame) -> Result<Option<frame::Video>> {
    os::read_back(frame)
}

/// A frame of `format` samples, `size` in pixels, copied from `planes`
/// (each its samples and the bytes from one row to the next) and tagged
/// with `colors`.
pub(super) fn frame_of(
    format: Pixel,
    (width, height): (u32, u32),
    planes: &[(&[u8], usize)],
    colors: Colors,
) -> Result<frame::Video> {
    let mut frame = frame::Video::new(format, width, height);
    ensure!(
        frame.planes() == planes.len(),
        "{format:?} has {} planes, not {}",
        frame.planes(),
        planes.len()
    );
    for (index, &(samples, stride)) in planes.iter().enumerate() {
        let (into, into_stride) = ffmpeg_safe::plane_mut(&mut frame, index)
            .with_context(|| format!("{format:?} has no plane {index} to write"))?;
        // The picture's bytes a row: all the last row has.
        let rows = into.len().div_ceil(into_stride);
        let row = into.len() - (rows - 1) * into_stride;
        ensure!(
            row <= stride && samples.len() >= (rows - 1) * stride + row,
            "plane {index} is short"
        );
        for y in 0..rows {
            into[y * into_stride..][..row].copy_from_slice(&samples[y * stride..][..row]);
        }
    }
    frame.set_color_range(colors.range);
    frame.set_color_space(colors.space);
    frame.set_color_primaries(colors.primaries);
    frame.set_color_transfer_characteristic(colors.transfer);
    Ok(frame)
}

/// `frame` as a still: tone mapped for an SDR screen, unless `keep_hdr`.
fn of_frame(frame: &frame::Video, keep_hdr: bool) -> Result<Still> {
    let transfer = Transfer::of(frame);
    let reshaping = dovi::reshaping(frame);
    match (keep_hdr, reshaping, transfer) {
        (true, Some(reshaping), _) => dolby_vision(frame, &reshaping),
        (true, None, Some(transfer)) => hdr(frame, transfer),
        _ => sdr(frame),
    }
}

/// A picture in memory, BGRA, as a player converted it for an SDR screen.
fn in_memory(image: &RenderImage) -> Result<Still> {
    let size = image.size(0);
    let (width, height) = (size.width.0.max(0) as u32, size.height.0.max(0) as u32);
    let bgra = image.as_bytes(0).context("the picture has no pixels")?;
    ensure!(
        bgra.len() == width as usize * height as usize * 4,
        "the picture has the wrong size"
    );
    Ok(from_bgra(width, height, bgra, true))
}

/// Tightly packed BGRA, as sRGB, with its alpha if `alpha` and it isn't
/// opaque all over, as a 4444 picture can be.
fn from_bgra(width: u32, height: u32, bgra: &[u8], alpha: bool) -> Still {
    let (bgra, _) = bgra.as_chunks::<4>();
    let pixels = bgra
        .iter()
        .map(|&[b, g, r, _]| [r, g, b].map(|c| u16::from(c) * 257))
        .collect();
    let clear = alpha && bgra.iter().any(|pixel| pixel[3] != u8::MAX);
    let alpha = clear.then(|| bgra.iter().map(|pixel| u16::from(pixel[3]) * 257).collect());
    Still {
        width,
        height,
        pixels,
        alpha,
        hdr: None,
    }
}

/// Decode the frame at `timestamp`, or the nearest one.
fn decode(
    source: &Source,
    max_short_side: Option<u32>,
    stream: usize,
    timestamp: i64,
) -> Result<frame::Video> {
    let mut input = open_input(source, max_short_side, || false)?;
    let (parameters, time_base, aspect) = {
        let found = input
            .stream(stream)
            .ok_or_else(|| anyhow!("the file no longer has this video track"))?;
        let aspect = ffmpeg_safe::container_aspect(&found);
        (found.parameters(), f64::from(found.time_base()), aspect)
    };
    let (mut decoder, _) = open_video(&parameters, false)?;
    let mut layer = Layer::of(&input, stream);
    for (attempt, back) in SEEK_BACK.into_iter().enumerate() {
        let micros = ((timestamp as f64 * time_base - back) * 1_000_000.0) as i64;
        input
            .seek(micros, ..micros)
            .context("seeking to the frame")?;
        decoder.flush();
        if let Some(layer) = &mut layer {
            layer.layers.reset();
        }
        let last = attempt + 1 == SEEK_BACK.len();
        let mut reading = Reading {
            input: &mut input,
            stream,
            layer: layer.as_mut(),
        };
        if let Some(frame) = find(&mut reading, &mut decoder, timestamp, last)? {
            let mut frame = reading.composed(frame);
            Developer::default().develop(&mut frame)?;
            set_aspect(&mut frame, aspect);
            set_colors(&mut frame, Colors::of_parameters(&parameters));
            return Ok(frame);
        }
    }
    bail!("the frame can't be found in the file")
}

/// Dolby Vision profile 7's enhancement layer, decoded with the video.
struct Layer {
    layers: Layers,
    /// Its own stream's time base, and the video's, to take its packets'
    /// times to.
    from: Rational,
    to: Rational,
}

impl Layer {
    /// The enhancement layer of `input`'s video `stream`, if it has one.
    fn of(input: &ffmpeg::format::context::Input, stream: usize) -> Option<Self> {
        type StreamOf = (usize, codec::Parameters, Rational, Rational);
        let streams: Vec<StreamOf> = input
            .streams()
            .map(|s| (s.index(), s.parameters(), s.time_base(), s.avg_frame_rate()))
            .collect();
        fn view((index, parameters, time_base, _): &StreamOf) -> enhancement::Stream<'_> {
            enhancement::Stream {
                index: *index,
                parameters,
                time_base: *time_base,
            }
        }
        let views: Vec<_> = streams.iter().map(view).collect();
        let (_, _, to, rate) = streams.iter().find(|s| s.0 == stream)?;
        let frame_duration = if rate.numerator() > 0 && rate.denominator() > 0 {
            f64::from(rate.invert())
        } else {
            1.0 / 25.0
        };
        let base = streams.iter().find(|s| s.0 == stream)?;
        let threads = thread_count(&base.1, Threading::Playback, false);
        let layers = Layers::of(view(base), frame_duration, &views, threads)?;
        let from = layers
            .stream
            .and_then(|index| streams.iter().find(|s| s.0 == index))
            .map_or(*to, |s| s.2);
        Some(Self {
            layers,
            from,
            to: *to,
        })
    }
}

/// A file being read for a frame of its video `stream`, and of its
/// enhancement layer.
struct Reading<'a> {
    input: &'a mut ffmpeg::format::context::Input,
    stream: usize,
    layer: Option<&'a mut Layer>,
}

impl Reading<'_> {
    /// The next packet of the video, giving the enhancement layer what it
    /// has of it on the way; `None` at the end.
    fn next(&mut self, packet: &mut Packet) -> Result<Option<()>> {
        loop {
            match packet.read(self.input) {
                Ok(()) => {}
                Err(ffmpeg::Error::Eof) => {
                    if let Some(layer) = &mut self.layer {
                        layer.layers.finish();
                    }
                    return Ok(None);
                }
                Err(err) => return Err(err).context("reading the file"),
            }
            let index = packet.stream();
            if let Some(layer) = &mut self.layer {
                if index == self.stream && layer.layers.stream.is_none() {
                    layer.layers.decode(packet);
                } else if layer.layers.stream == Some(index) {
                    packet.rescale_ts(layer.from, layer.to);
                    layer.layers.decode(packet);
                }
            }
            if index == self.stream {
                return Ok(Some(()));
            }
        }
    }

    /// `frame` composed with its enhancement layer, read on for until it's
    /// there; as it is if it never is.
    fn composed(&mut self, frame: frame::Video) -> frame::Video {
        let Some(timestamp) = frame.timestamp() else {
            return frame;
        };
        let mut packet = Packet::empty();
        for _ in 0..LAYER_PACKETS {
            let Some(layer) = &mut self.layer else {
                return frame;
            };
            match layer.layers.take(timestamp) {
                Found::Frame(enhancement) => return compose(&frame, &enhancement).unwrap_or(frame),
                Found::Missing => return frame,
                Found::Later => {}
            }
            if !matches!(self.next(&mut packet), Ok(Some(()))) {
                // The end, which leaves the layer finished, or a read error.
                if let Some(layer) = &mut self.layer
                    && let Found::Frame(enhancement) = layer.layers.take(timestamp)
                {
                    return compose(&frame, &enhancement).unwrap_or(frame);
                }
                return frame;
            }
        }
        frame
    }
}

/// A frame of Dolby Vision profile 7 composed of its two layers.
fn compose(base: &frame::Video, enhancement: &frame::Video) -> Option<frame::Video> {
    let composer = Composer::of(base).or_else(|| Composer::of(enhancement))?;
    let mut composed = frame::Video::empty();
    picture::in_pool(|| composer.compose(base, enhancement, &mut composed))
        .inspect_err(|err| log::warn!("a screenshot of the base layer: {err:#}"))
        .ok()?;
    Some(composed)
}

/// Decode from where `input` is until the frame at `timestamp`. `None` if
/// the first frame is already past it (seeking landed too late), unless
/// `or_later`, which takes it then.
fn find(
    reading: &mut Reading,
    decoder: &mut ffmpeg::decoder::Video,
    timestamp: i64,
    or_later: bool,
) -> Result<Option<frame::Video>> {
    let mut frame = frame::Video::empty();
    // The last frame before `timestamp`.
    let mut before: Option<frame::Video> = None;
    let mut packet = Packet::empty();
    let mut ended = false;
    loop {
        while decoder.receive_frame(&mut frame).is_ok() {
            match frame.timestamp() {
                Some(ts) if ts < timestamp => {
                    std::mem::swap(before.get_or_insert_with(frame::Video::empty), &mut frame);
                }
                Some(ts) if ts > timestamp => {
                    let Some(before) = before else {
                        return Ok(or_later.then_some(frame));
                    };
                    // Not exactly there: whichever is nearer.
                    let gap = before.timestamp().map_or(i64::MAX, |b| timestamp - b);
                    return Ok(Some(if gap < ts - timestamp { before } else { frame }));
                }
                _ => return Ok(Some(frame)),
            }
        }
        if ended {
            return Ok(before);
        }
        match reading.next(&mut packet)? {
            Some(()) => {
                if let Err(err) = decoder.send_packet(&packet) {
                    log::debug!("screenshot decode error: {err}");
                }
            }
            None => {
                let _ = decoder.send_eof();
                ended = true;
            }
        }
    }
}

/// As a player shows it on an SDR screen.
fn sdr(frame: &frame::Video) -> Result<Still> {
    let (width, height, bgra) = convert_pixels(&mut None, None, frame)?;
    Ok(from_bgra(
        width,
        height,
        &bgra,
        ffmpeg_safe::has_alpha(frame),
    ))
}

/// HDR10 or HLG as it is: BT.2020 RGB, still PQ or HLG, with its alpha
/// where it has it.
fn hdr(frame: &frame::Video, transfer: Transfer) -> Result<Still> {
    let depth = ffmpeg_safe::alpha_depth(frame);
    let format = if depth.is_some() {
        Pixel::RGBA64LE
    } else {
        Pixel::RGB48LE
    };
    let (output, width, height) = scale(frame, format, true)?;
    let (data, stride) = ffmpeg_safe::plane(&output, 0).context("the scaled picture has none")?;
    let channels = if depth.is_some() { 4 } else { 3 };
    let sample = |pixel: &[u8], i: usize| u16::from_le_bytes([pixel[2 * i], pixel[2 * i + 1]]);
    let row =
        |y: usize| data[y * stride..][..width as usize * channels * 2].chunks_exact(channels * 2);
    let pixels = rows(width as usize, height as usize, |y, out| {
        for (pixel, out) in row(y).zip(out) {
            *out = [0, 1, 2].map(|i| sample(pixel, i));
        }
    });
    let alpha = depth
        .map(|depth| {
            rows(width as usize, height as usize, |y, out| {
                for (pixel, out) in row(y).zip(out) {
                    *out = stretched(sample(pixel, 3), depth);
                }
            })
        })
        .filter(|alpha| alpha.iter().any(|&a| a != u16::MAX));
    Ok(Still {
        width,
        height,
        pixels,
        alpha,
        hdr: Some(transfer),
    })
}

/// A `depth`-bit sample that swscale moved up into 16 bits, stretched to
/// all 16: its bits repeated below it, so that the most opaque is 65535
/// and not 65520, as 12-bit alpha would otherwise be.
fn stretched(sample: u16, depth: u8) -> u16 {
    let (mut stretched, mut bits) = (sample, u32::from(depth));
    while (1..16).contains(&bits) {
        stretched |= stretched >> bits;
        bits *= 2;
    }
    stretched
}

/// Dolby Vision profile 5 or 20, reshaped into BT.2020 light and then PQ.
fn dolby_vision(frame: &frame::Video, reshaping: &Reshaping) -> Result<Still> {
    // Dolby Vision's samples aren't YCbCr: they are only scaled.
    let (output, width, height) = scale(frame, Pixel::YUV444P16LE, false)?;
    let plane = |index| ffmpeg_safe::plane(&output, index).context("a scaled plane is missing");
    let planes = [plane(0)?, plane(1)?, plane(2)?];
    let pq = ToneMapper::new(Transfer::Pq);
    let pixels = rows(width as usize, height as usize, |y, out| {
        let rows = planes.map(|(data, stride)| &data[y * stride..][..out.len() * 2]);
        for (x, out) in out.iter_mut().enumerate() {
            let samples = rows
                .map(|row| f32::from(u16::from_le_bytes([row[2 * x], row[2 * x + 1]])) / 65536.0);
            let lms = reshaping.lms_signal(samples).map(|s| pq.pq_light(s));
            let signal = hdr::encode(reshaping.lms_to_rgb(lms), Transfer::Pq);
            *out = signal.map(|s| (s.clamp(0.0, 1.0) * 65535.0).round() as u16);
        }
    });
    Ok(Still {
        width,
        height,
        pixels,
        alpha: None,
        hdr: Some(Transfer::Pq),
    })
}

/// The frame in `format` at its display size, converted from YCbCr with
/// its own matrix and range if `colorspace`; scaled as `convert_pixels`
/// does, so kept HDR matches what is tone mapped.
fn scale(
    frame: &frame::Video,
    format: Pixel,
    colorspace: bool,
) -> Result<(frame::Video, u32, u32)> {
    let (width, height) = output_size(frame.width(), frame.height(), frame.aspect_ratio(), None);
    let mut context = scaling::Context::get(
        frame.format(),
        frame.width(),
        frame.height(),
        format,
        width,
        height,
        scaling::Flags::BILINEAR,
    )
    .context("creating the pixel converter")?;
    if colorspace {
        set_colorspace(&mut context, frame);
    }
    let mut output = frame::Video::empty();
    context.run(frame, &mut output)?;
    Ok((output, width, height))
}

#[cfg(test)]
#[path = "tests/still.rs"]
mod tests;
