//! Still pictures of a video, for screenshots.
//!
//! A player keeps only the frames that it shows, and it can scale them down.
//! This module therefore opens the file again, finds a frame by its timestamp,
//! and converts it at full size on the CPU. If the video is Dolby Vision
//! profile 7, it adds the enhancement layer, as playback does. It also
//! deinterlaces, deblocks and debands the frame as the player does ([`Filtering`]).
//!
//! A live stream cannot be opened again at an earlier position. For such a
//! stream, [`shown`] copies the picture that the player shows.

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use ffmpeg::software::scaling;
use ffmpeg::util::format::Pixel;
use ffmpeg::{Packet, Rational, frame};
use ffmpeg_next as ffmpeg;
use gpui::RenderImage;

use super::Orientation;
use super::certificates::Certificates;
use super::decoder::{
    Threading, best_video, convert_pixels, open_input, open_video, output_size, set_aspect,
    set_colors, set_colorspace, thread_count,
};
use super::dovi::{self, Reshaping};
use super::hdr::{self, ColorFormat, Primaries, ToneMapper, Transfer};
use super::picture::{self, Look, Picture, rows};
use super::raw::Developer;
use super::source::Source;
use enhancement::{Composer, Found, Layers};
use ffmpeg_safe::Colors;
use filters::{Filter, Filters};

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

/// A still picture in memory.
pub struct Still {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The pixels as red, green and blue with 16 bits each, row after row from
    /// the top.
    pub pixels: Vec<[u16; 3]>,
    /// The opacity of each pixel, from 0 for transparent to 65,535 for opaque.
    /// The colors are not multiplied by it. `None` if the whole picture is
    /// opaque.
    pub alpha: Option<Vec<u16>>,
    /// The transfer function of the samples, in the color space BT.2020.
    /// `None` means that the picture is SDR, in sRGB.
    pub hdr: Option<Transfer>,
}

/// How a player filters the picture that a still shows. By default, it does not
/// filter it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filtering {
    /// The filters.
    pub filters: Filters,
    /// Whether the picture is made of the second field of its frame, not of
    /// the first one. This has an effect only if the frame is deinterlaced.
    pub second_field: bool,
}

/// The place in a video to take a still from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// The time in seconds from the start of playback.
    Time(f64),
    /// The number of the frame, from 0.
    Frame(u64),
}

/// The location of a frame in a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Located {
    /// The index of the video stream in the file. It is the stream that a
    /// player selects.
    pub stream: usize,
    /// The time of the frame in the time base of the stream. Pass it to
    /// [`grab`].
    pub timestamp: i64,
    /// The time of the frame in seconds from the start of playback.
    pub position: f64,
    /// The orientation that the file requests for its pictures.
    pub orientation: Orientation,
}

/// Finds the frame at `at` in the video that a player selects.
///
/// The positions are the same as in a player. Position 0 is the earlier start
/// of the video and the sound. For a frame number, the position is the number
/// divided by the frame rate. It can therefore be wrong if the frame rate of
/// the video changes.
///
/// # Errors
///
/// Returns an error if the source cannot be opened or has no video. Also
/// returns an error for a frame number if the video does not state its frame
/// rate.
pub fn locate(source: &Source, at: At) -> Result<Located> {
    let input = open_input(source, &Certificates::default(), None, || false)?;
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

/// A frame to decode again from its source, for [`grab`].
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    /// The source of the frame.
    pub source: Source,
    /// The certificates that the player opened the source with.
    pub certificates: Certificates,
    /// The resolution limit that the player opened the source with.
    ///
    /// It selects the same variant of a network stream. It does not scale the
    /// still.
    pub max_short_side: Option<u32>,
    /// The index of the video stream.
    pub stream: usize,
    /// The time of the frame in the time base of the stream.
    pub timestamp: i64,
    /// How to filter the frame.
    pub filtering: Filtering,
}

impl Shot {
    /// Creates a shot of the frame at `timestamp` in the video stream with the
    /// index `stream`, with no filter, no resolution limit and no certificate.
    pub fn new(source: Source, stream: usize, timestamp: i64) -> Self {
        Self {
            source,
            certificates: Certificates::default(),
            max_short_side: None,
            stream,
            timestamp,
            filtering: Filtering::default(),
        }
    }
}

/// Decodes the frame of `shot`, or the nearest frame, and returns it at its
/// display size.
///
/// The picture has the gamma and the tone mapping of `look`, and is read as its
/// color format. HDR video is tone
/// mapped for an SDR screen, unless `keep_hdr` is `true`. As in a player,
/// ProRes RAW and Dolby Vision profile 7 with both layers are not filtered.
///
/// # Errors
///
/// Returns an error if the source cannot be opened, if it does not have the
/// stream, or if the frame cannot be found or converted.
pub fn grab(shot: &Shot, look: Look, keep_hdr: bool) -> Result<Still> {
    of_frame(&decode(shot, look.colors)?, look, keep_hdr)
}

/// Copies the picture that a player shows, at the size that it plays at.
///
/// Use it for a live stream, and use [`grab`] for other sources. The picture
/// has the gamma and the tone mapping of `look`. HDR video is tone mapped for an
/// SDR screen, unless `keep_hdr` is `true`. A [`Picture::Image`] is already
/// converted, so `look` and `keep_hdr` have no effect on it.
///
/// # Errors
///
/// Returns an error if the picture cannot be read back from the GPU or
/// converted.
pub fn shown(picture: &Picture, look: Look, keep_hdr: bool) -> Result<Still> {
    match picture {
        Picture::Image(image) => in_memory(image),
        Picture::Frame(frame) => os::shown(frame, look, keep_hdr),
    }
}

/// Copies the samples of `frame` to main memory in the format of the video,
/// for a conversion to another size.
///
/// Returns `None` if the samples alone are not enough to show the frame. This
/// is the case for a frame of Dolby Vision on macOS that the GPU must reshape
/// first.
///
/// # Errors
///
/// Returns an error if the samples cannot be read.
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

/// `frame` as a still: tone mapped for an SDR screen as `look` says, unless
/// `keep_hdr`.
fn of_frame(frame: &frame::Video, look: Look, keep_hdr: bool) -> Result<Still> {
    let transfer = Transfer::of(frame);
    let reshaping = dovi::reshaping(frame);
    match (keep_hdr, reshaping, transfer) {
        (true, Some(reshaping), _) => dolby_vision(frame, &reshaping),
        (true, None, Some(transfer)) => hdr(frame, transfer),
        _ => sdr(frame, look),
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

/// Decode the frame of `shot`, or the nearest one, filtered as it says and
/// labeled as `colors`, or as its file says.
fn decode(shot: &Shot, colors: Option<ColorFormat>) -> Result<frame::Video> {
    let &Shot {
        ref source,
        ref certificates,
        max_short_side,
        stream,
        timestamp,
        filtering,
    } = shot;
    let mut input = open_input(source, certificates, max_short_side, || false)?;
    let (parameters, time_base, aspect) = {
        let found = input
            .stream(stream)
            .ok_or_else(|| anyhow!("the file no longer has this video track"))?;
        let aspect = ffmpeg_safe::container_aspect(&found);
        (found.parameters(), f64::from(found.time_base()), aspect)
    };
    let (mut decoder, _) = open_video(&parameters, None)?;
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
        let mut decoding = Decoding::new(&mut reading, &mut decoder);
        if let Some(found) = decoding.find(timestamp, last)? {
            // One of two layers is shown as it is, as is ProRes RAW, below.
            let filtered = filtering.filters.any() && decoding.reading.layer.is_none();
            // Fields are made from the frames either side too.
            let around = if filtered && filtering.filters.deinterlace {
                [found.before, decoding.after(found.after)?]
            } else {
                [None, None]
            };
            // The layer is Dolby Vision's, which the format picked replaces.
            let mut frame = match colors {
                Some(_) => found.frame,
                None => reading.composed(found.frame),
            };
            let mut developer = Developer::default();
            let raw = developer.develop(&mut frame)?.is_some();
            set_aspect(&mut frame, aspect);
            set_colors(&mut frame, Colors::of_parameters(&parameters));
            if !raw && let Some(colors) = colors {
                colors.relabel(&mut frame);
            }
            if filtered && !raw {
                frame = filter(frame, around, filtering);
            }
            return Ok(frame);
        }
    }
    bail!("the frame can't be found in the file")
}

/// `frame` as a player that filters as `filtering` says shows it, the frames
/// before and after it `around` it.
fn filter(
    frame: frame::Video,
    [before, after]: [Option<frame::Video>; 2],
    filtering: Filtering,
) -> frame::Video {
    // Times in frames: this one at 1, its second field at 1.5.
    let mut filter = Filter::new(filtering.filters, 1.0);
    let mut made = Vec::new();
    if let Some(before) = before {
        made.extend(filter.push(&before, 0.0));
    }
    made.extend(filter.push(&frame, 1.0));
    if let Some(after) = after {
        made.extend(filter.push(&after, 2.0));
    }
    made.extend(filter.finish());
    (made.into_iter())
        .filter(|field| (1.0..2.0).contains(&field.time))
        .rfind(|field| filtering.second_field || !field.second)
        .map_or(frame, |field| field.frame)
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
        let video = input.stream(stream)?;
        let rate = video.avg_frame_rate();
        let frame_duration = if rate.numerator() > 0 && rate.denominator() > 0 {
            f64::from(rate.invert())
        } else {
            1.0 / 25.0
        };
        let threads = thread_count(&video.parameters(), Threading::Playback, false);
        let (layers, from) = Layers::of_input(input, stream, frame_duration, threads)?;
        Some(Self {
            layers,
            from,
            to: video.time_base(),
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

/// The frames of a file's video, decoded from where it's read.
struct Decoding<'a, 'b> {
    reading: &'a mut Reading<'b>,
    decoder: &'a mut ffmpeg::decoder::Video,
    packet: Packet,
    /// The packets have ended, and the decoder knows.
    ended: bool,
}

/// The frame looked for, and those either side of it, as far as they were
/// decoded on the way.
struct Around {
    before: Option<frame::Video>,
    frame: frame::Video,
    after: Option<frame::Video>,
}

impl<'a, 'b> Decoding<'a, 'b> {
    fn new(reading: &'a mut Reading<'b>, decoder: &'a mut ffmpeg::decoder::Video) -> Self {
        Self {
            reading,
            decoder,
            packet: Packet::empty(),
            ended: false,
        }
    }

    /// Decode the next frame `into` it; whether there was one.
    fn next(&mut self, into: &mut frame::Video) -> Result<bool> {
        loop {
            if self.decoder.receive_frame(into).is_ok() {
                return Ok(true);
            }
            if self.ended {
                return Ok(false);
            }
            match self.reading.next(&mut self.packet)? {
                Some(()) => {
                    if let Err(err) = self.decoder.send_packet(&self.packet) {
                        log::debug!("screenshot decode error: {err}");
                    }
                }
                None => {
                    let _ = self.decoder.send_eof();
                    self.ended = true;
                }
            }
        }
    }

    /// Decode until the frame at `timestamp`. `None` if the first frame is
    /// already past it (seeking landed too late), unless `or_later`, which
    /// takes it then.
    fn find(&mut self, timestamp: i64, or_later: bool) -> Result<Option<Around>> {
        let mut frame = frame::Video::empty();
        // The last frame before `timestamp`.
        let mut before: Option<frame::Video> = None;
        while self.next(&mut frame)? {
            match frame.timestamp() {
                Some(ts) if ts < timestamp => {
                    std::mem::swap(before.get_or_insert_with(frame::Video::empty), &mut frame);
                }
                Some(ts) if ts > timestamp => {
                    let Some(before) = before else {
                        return Ok(or_later.then_some(Around {
                            before: None,
                            frame,
                            after: None,
                        }));
                    };
                    // Not exactly there: whichever is nearer.
                    let gap = before.timestamp().map_or(i64::MAX, |b| timestamp - b);
                    return Ok(Some(if gap < ts - timestamp {
                        Around {
                            before: None,
                            frame: before,
                            after: Some(frame),
                        }
                    } else {
                        Around {
                            before: Some(before),
                            frame,
                            after: None,
                        }
                    }));
                }
                _ => {
                    return Ok(Some(Around {
                        before,
                        frame,
                        after: None,
                    }));
                }
            }
        }
        Ok(before.map(|frame| Around {
            before: None,
            frame,
            after: None,
        }))
    }

    /// The frame after the one found: `known`, or the next decoded, if any.
    fn after(&mut self, known: Option<frame::Video>) -> Result<Option<frame::Video>> {
        if known.is_some() {
            return Ok(known);
        }
        let mut frame = frame::Video::empty();
        Ok(self.next(&mut frame)?.then_some(frame))
    }
}

/// As a player with `look` shows it on an SDR screen.
fn sdr(frame: &frame::Video, look: Look) -> Result<Still> {
    let (width, height, bgra) = convert_pixels(&mut None, None, frame, look)?;
    Ok(from_bgra(
        width,
        height,
        &bgra,
        ffmpeg_safe::has_alpha(frame),
    ))
}

/// HDR10 or HLG as it is: BT.2020 RGB, whatever its own primaries, still PQ
/// or HLG, with its alpha where it has it.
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
    let primaries = Primaries::of(frame);
    let pixels = rows(width as usize, height as usize, |y, out| {
        for (pixel, out) in row(y).zip(out) {
            let own = [0, 1, 2].map(|i| sample(pixel, i));
            *out = if primaries == Primaries::Bt2020 {
                own
            } else {
                in_bt2020(own, primaries, transfer)
            };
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

/// A pixel of `transfer`'s signals in `primaries`, as BT.2020 has its color.
fn in_bt2020(pixel: [u16; 3], primaries: Primaries, transfer: Transfer) -> [u16; 3] {
    let light = hdr::decode(pixel.map(|c| f32::from(c) / 65535.0), transfer);
    let signal = hdr::encode(hdr::by_rows(primaries.to_bt2020(), light), transfer);
    signal.map(|s| (s.clamp(0.0, 1.0) * 65535.0).round() as u16)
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
