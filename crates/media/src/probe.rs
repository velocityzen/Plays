//! A description of a file or stream, read without playing it.
//!
//! [`Probe::of`] returns the format, the tags, the chapters and every stream,
//! with its codec and properties. For a file, it also returns the subtitle
//! files next to it. The types can be serialized, for example to JSON.

use std::collections::BTreeMap;
use std::ffi::c_int;
use std::path::Path;
use std::ptr;

use anyhow::Result;
use decoders::subtitles::demuxed_of;
use ffmpeg::format::context::Input;
use ffmpeg::format::stream::{Disposition, Stream};
use ffmpeg::util::color;
use ffmpeg::util::format::Sample;
use ffmpeg::{Rational, codec, ffi, frame, media};
use ffmpeg_next as ffmpeg;
use serde::Serialize;
use subtitles::demuxed::Demuxed;

use super::certificates::Certificates;
use super::chapters::Chapter;
use super::decoder;
use super::details::Enhancement;
use super::orientation::Orientation;
use super::raw::Developed;
use super::source::Source;
use super::tracks::Track;
use super::{details, external};
use ffmpeg_safe::{Colors, sys};

/// FFmpeg's time base for a file's duration.
const AV_TIME_BASE: f64 = 1_000_000.0;

/// The contents of a file or stream.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Probe {
    /// The path of the file, or the address of the stream without its password
    /// and query.
    pub source: String,
    /// The name of the format from FFmpeg, such as "QuickTime / MOV".
    pub format: String,
    /// The duration in seconds. `None` means a live stream, or a file that
    /// does not state its duration.
    pub duration: Option<f64>,
    /// The size of the file in bytes. `None` for a stream.
    pub size: Option<u64>,
    /// The bit rate of the whole file in bits per second, if it is known.
    pub bit_rate: Option<u64>,
    /// The tags of the file by name, such as `title` or `encoder`.
    pub tags: BTreeMap<String, String>,
    /// Every stream of the file, in the order of the file.
    pub streams: Vec<StreamProbe>,
    /// The chapters in order. Their times are the times in the file.
    pub chapters: Vec<Chapter>,
    /// The subtitle files next to the file that belong to it.
    pub subtitle_files: Vec<SubtitleFile>,
}

/// The kind of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Video, or a cover picture.
    Video,
    /// Sound.
    Audio,
    /// Subtitles.
    Subtitle,
    /// A file inside the file, such as a font.
    Attachment,
    /// Any other data, such as timecodes.
    Data,
}

/// One stream of a file.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StreamProbe {
    /// The index of the stream in the file, from 0.
    pub index: usize,
    /// The kind of the stream.
    pub kind: Kind,
    /// The short name of the codec from FFmpeg, such as `hevc`.
    pub codec: String,
    /// The full name of the codec, such as "H.265 / HEVC (High Efficiency
    /// Video Coding)".
    pub codec_name: Option<String>,
    /// The four-character code of the codec in the container, such as `hvc1`,
    /// if it has one.
    pub codec_tag: Option<String>,
    /// The profile of the codec, such as "Main 10".
    pub profile: Option<String>,
    /// The bit rate in bits per second, if the file states it.
    pub bit_rate: Option<u64>,
    /// The language from the tags, usually an ISO 639-2 code such as `eng`.
    pub language: Option<String>,
    /// The title of the stream, or the file name of an attachment.
    pub title: Option<String>,
    /// Whether the file marks the stream as a default stream.
    pub default: bool,
    /// Whether the file marks the stream as forced. Forced subtitles must
    /// always show, for example for foreign lines.
    pub forced: bool,
    /// Whether the file marks the stream as made for people with a hearing
    /// impairment.
    pub hearing_impaired: bool,
    /// Whether the stream is a cover picture and not video.
    pub cover: bool,
    /// The properties of a video stream. `None` for other kinds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoProbe>,
    /// The properties of an audio stream. `None` for other kinds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioProbe>,
    /// The properties of a subtitle stream. `None` for other kinds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<SubtitleProbe>,
}

/// The properties of a video stream.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VideoProbe {
    /// The coded width in pixels.
    pub width: u32,
    /// The coded height in pixels.
    pub height: u32,
    /// The width in pixels after the correction for pixels that are not
    /// square, and before any rotation.
    pub display_width: u32,
    /// The height in pixels to show the video at, before any rotation.
    pub display_height: u32,
    /// The shape of the pixels if they are not square, such as "4:3". The
    /// value of the container comes before the value in the video data.
    pub pixel_aspect: Option<String>,
    /// The average number of frames per second, if the file states it.
    pub frame_rate: Option<f64>,
    /// The pixel format from FFmpeg, such as "yuv420p10le".
    pub pixel_format: Option<String>,
    /// The number of bits in each sample of a pixel.
    pub bit_depth: Option<u32>,
    /// The matrix that converts Y'CbCr to RGB, by its name in FFmpeg. `None`
    /// if the video does not state it.
    pub matrix: Option<&'static str>,
    /// The color primaries, by their name in FFmpeg. `None` if the video does
    /// not state them.
    pub primaries: Option<&'static str>,
    /// The transfer function between light and signal, by its name in FFmpeg.
    /// `None` if the video does not state it.
    pub transfer: Option<&'static str>,
    /// The range of the sample values, "full" or "limited". `None` if the
    /// video does not state it.
    pub range: Option<&'static str>,
    /// The HDR format that a player without Dolby Vision shows: "HDR10" for
    /// the PQ transfer function, or "HLG". `None` if such a player shows no
    /// HDR.
    pub hdr: Option<&'static str>,
    /// The Dolby Vision configuration, if the video has one.
    pub dolby_vision: Option<DolbyVision>,
    /// The peak brightness of the display that the video was mastered on, in
    /// nits (candela per square meter).
    pub mastering_peak: Option<f64>,
    /// The brightness of the brightest pixel in the video (MaxCLL), in nits.
    pub max_cll: Option<u32>,
    /// The highest average brightness of a frame in the video (MaxFALL), in
    /// nits.
    pub max_fall: Option<u32>,
    /// The clockwise rotation to show the video with, in degrees: 0, 90, 180
    /// or 270. The video is mirrored first if `mirrored` is `true`.
    pub rotation: u16,
    /// Whether the video is mirrored from left to right.
    pub mirrored: bool,
    /// The field of interlaced video that shows first: "top" or "bottom".
    /// `None` for progressive video, and if the video does not state it.
    pub first_field: Option<&'static str>,
    /// The kind of the enhancement layer of Dolby Vision profile 7, from its
    /// first picture. The layer can be in a track of its own. `None` for other
    /// videos, and if Plays cannot combine the layer with the video.
    pub enhancement: Option<Enhancement>,
    /// The pictures that ProRes RAW video is developed into, from its first
    /// frame. `None` for other codecs.
    pub developed: Option<Developed>,
}

/// The Dolby Vision configuration of a video stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DolbyVision {
    /// The usual name of the profile, such as "7", "8.1" or "10.4". In
    /// profiles 8 to 10, the number after the dot is the compatibility of the
    /// base layer.
    pub name: String,
    /// The number of the profile.
    pub profile: u8,
    /// The level, which limits the resolution and the frame rate.
    pub level: u8,
    /// The id of the format that the base layer is compatible with. The value
    /// 0 means that only Dolby Vision players can show it.
    pub compatibility: u8,
    /// Whether the stream contains the base layer, which is the main picture.
    pub base_layer: bool,
    /// Whether the video has an enhancement layer, which adds detail in
    /// profile 7.
    pub enhancement_layer: bool,
}

/// The properties of an audio stream.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudioProbe {
    /// The sample rate in Hz.
    pub sample_rate: u32,
    /// The number of channels.
    pub channels: u32,
    /// The layout of the channels, such as "stereo" or "5.1(side)".
    pub layout: Option<String>,
    /// The sample format from FFmpeg, such as "fltp".
    pub sample_format: Option<&'static str>,
    /// The number of bits per sample. `None` for lossy codecs, which do not
    /// keep the samples.
    pub bits: Option<u32>,
}

/// The properties of a subtitle stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SubtitleProbe {
    /// Whether the subtitles are text and not pictures.
    pub text: bool,
}

/// A subtitle file next to the file that belongs to it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SubtitleFile {
    /// The path of the subtitle file.
    pub path: String,
    /// The short name of the codec from FFmpeg, such as `subrip`.
    pub codec: String,
    /// The language, from the file name or from the file itself.
    pub language: Option<String>,
    /// The title of the subtitles.
    pub title: Option<String>,
    /// Whether the subtitles are forced, so that they must always show.
    pub forced: bool,
    /// Whether the subtitles are made for people with a hearing impairment.
    pub hearing_impaired: bool,
}

impl Probe {
    /// Reads the contents of `source`, which is opened in the same way as for
    /// playback.
    ///
    /// This reads the disk or the network. Do not call it on the UI thread.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg cannot open the source.
    pub fn of(source: &Source) -> Result<Self> {
        let mut probe = Self::opened(source)?;
        if let Source::File(path) = source {
            probe.subtitle_files = external::tracks(path)
                .iter()
                .map(SubtitleFile::of)
                .collect();
        }
        Ok(probe)
    }

    /// Reads the contents of the file at `path` as [`Probe::of`] does, but
    /// leaves [`subtitle_files`](Self::subtitle_files) empty. The files next
    /// to it are not read.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg cannot open the file.
    pub fn of_file_alone(path: &Path) -> Result<Self> {
        Self::opened(&Source::File(path.to_owned()))
    }

    /// The contents of `source`, without the files next to it.
    fn opened(source: &Source) -> Result<Self> {
        let mut input = decoder::open_input(source, &Certificates::default(), None, || false)?;
        let size = match source {
            Source::File(path) => std::fs::metadata(path).ok().map(|file| file.len()),
            Source::Url(_) => None,
        };
        let mut probe = Self {
            source: source.to_string(),
            format: input.format().description().to_owned(),
            duration: (input.duration() > 0).then(|| input.duration() as f64 / AV_TIME_BASE),
            size,
            bit_rate: details::positive(input.bit_rate()),
            tags: ffmpeg_safe::tags(&input.metadata()).into_iter().collect(),
            streams: input
                .streams()
                .map(|stream| StreamProbe::of(&stream))
                .collect(),
            chapters: decoder::chapters(&input, 0.0),
            subtitle_files: Vec::new(),
        };
        if let Some((index, layer)) = enhancement(&mut input, &probe.streams)
            && let Some(video) = probe.video_mut(index)
        {
            video.enhancement = Some(layer);
        }
        for (index, developed) in developed(&mut input) {
            if let Some(video) = probe.video_mut(index) {
                video.developed = Some(developed);
            }
        }
        Ok(probe)
    }

    /// The pictures of the stream with the index `index`, if it is a video.
    fn video_mut(&mut self, index: usize) -> Option<&mut VideoProbe> {
        self.streams
            .iter_mut()
            .find(|stream| stream.index == index)?
            .video
            .as_mut()
    }
}

/// The enhancement layer of the video of `input`, whose streams are `streams`,
/// by the index of that video: `None` without one. Its first picture is
/// decoded, and `input` is at its start again after.
fn enhancement(input: &mut Input, streams: &[StreamProbe]) -> Option<(usize, Enhancement)> {
    let visions = || {
        streams.iter().filter_map(|stream| {
            let video = stream.video.as_ref().filter(|_| !stream.cover)?;
            Some((stream.index, video.dolby_vision.as_ref()))
        })
    };
    visions().find(|(_, vision)| vision.is_some_and(|vision| vision.enhancement_layer))?;
    // Not the layer's own track.
    let (index, _) = visions().find(|(_, vision)| vision.is_none_or(|vision| vision.base_layer))?;
    let changes = enhancement::changes_picture(input, index)?;
    let layer = if changes {
        Enhancement::Full
    } else {
        Enhancement::Minimal
    };
    Some((index, layer))
}

/// What each ProRes RAW stream of `input` develops into, by its index, as
/// its first frame says: decoded, reading from where `input` is.
fn developed(input: &mut Input) -> Vec<(usize, Developed)> {
    let mut decoders: Vec<_> = input
        .streams()
        .filter(|stream| stream.parameters().id() == codec::Id::PRORES_RAW)
        .filter_map(|stream| {
            let (decoder, _) = decoder::open_video(&stream.parameters(), None).ok()?;
            Some((stream.index(), decoder))
        })
        .collect();
    let mut developed = Vec::new();
    let mut frame = frame::Video::empty();
    if decoders.is_empty() {
        return developed;
    }
    for (stream, packet) in input.packets() {
        let Some(at) = decoders
            .iter()
            .position(|(index, _)| *index == stream.index())
        else {
            continue;
        };
        let (index, decoder) = &mut decoders[at];
        if decoder.send_packet(&packet).is_ok() {
            if decoder.receive_frame(&mut frame).is_err() {
                // Its first frame is still to come.
                continue;
            }
            developed.extend(Developed::of(&frame).map(|developed| (*index, developed)));
        }
        // Read, or not to be decoded.
        decoders.remove(at);
        if decoders.is_empty() {
            return developed;
        }
    }
    // Those holding their first frame back till the end.
    for (index, mut decoder) in decoders {
        if decoder.send_eof().is_ok() && decoder.receive_frame(&mut frame).is_ok() {
            developed.extend(Developed::of(&frame).map(|developed| (index, developed)));
        }
    }
    developed
}

impl StreamProbe {
    fn of(stream: &Stream) -> Self {
        let parameters = stream.parameters();
        let disposition = stream.disposition();
        let metadata = stream.metadata();
        let tag = |key| ffmpeg_safe::tag(&metadata, key);
        // SAFETY: the parameters belong to the stream, which outlives this
        // call.
        let (codec, tag_code, profile, bit_rate) = unsafe {
            let raw = parameters.as_ptr();
            (
                (*raw).codec_id,
                (*raw).codec_tag,
                (*raw).profile,
                (*raw).bit_rate,
            )
        };
        let kind = match parameters.medium() {
            media::Type::Video => Kind::Video,
            media::Type::Audio => Kind::Audio,
            _ if ffmpeg_safe::is_subtitles(&parameters) => Kind::Subtitle,
            media::Type::Attachment => Kind::Attachment,
            _ => Kind::Data,
        };
        let cover = disposition.contains(Disposition::ATTACHED_PIC);
        // Subtitles FFmpeg can't decode, by the codec they're read as.
        let demuxed = (kind == Kind::Subtitle)
            .then(|| demuxed_of(&parameters))
            .flatten();
        let ffmpeg_safe::CodecDescription {
            long_name: codec_name,
            text,
            ..
        } = ffmpeg_safe::CodecDescription::of(parameters.id());
        Self {
            index: stream.index(),
            kind,
            codec: demuxed
                .as_ref()
                .map_or_else(|| parameters.id().name(), Demuxed::codec)
                .to_owned(),
            codec_name,
            codec_tag: fourcc(tag_code),
            profile: details::profile_name(codec, profile),
            bit_rate: details::positive(bit_rate),
            language: ffmpeg_safe::language(&metadata),
            title: tag(c"title").or_else(|| tag(c"filename")),
            default: disposition.contains(Disposition::DEFAULT),
            forced: disposition.contains(Disposition::FORCED),
            hearing_impaired: disposition.contains(Disposition::HEARING_IMPAIRED),
            cover,
            video: (kind == Kind::Video).then(|| VideoProbe::of(stream, &parameters)),
            audio: (kind == Kind::Audio).then(|| AudioProbe::of(&parameters)),
            subtitle: (kind == Kind::Subtitle).then_some(SubtitleProbe {
                text: text || demuxed.is_some(),
            }),
        }
    }
}

impl VideoProbe {
    fn of(stream: &Stream, parameters: &codec::Parameters) -> Self {
        // SAFETY: as for the stream's codec.
        let (width, height, format) = unsafe {
            let raw = parameters.as_ptr();
            ((*raw).width, (*raw).height, (*raw).format)
        };
        let (width, height) = (
            u32::try_from(width).unwrap_or(0),
            u32::try_from(height).unwrap_or(0),
        );
        let aspect = ffmpeg_safe::container_aspect(stream)
            .or_else(|| ffmpeg_safe::coded_aspect(parameters))
            .filter(|aspect| aspect.numerator() != aspect.denominator());
        let display_width = aspect.map_or(width, |aspect| {
            (f64::from(width) * f64::from(aspect)).round() as u32
        });
        let (pixel_format, bit_depth) = pixel_format(format);
        let colors = Colors::of_parameters(parameters);
        let dolby_vision = ffmpeg_safe::DolbyVision::of(parameters).map(DolbyVision::of);
        let orientation = Orientation::of(parameters);
        let (mastering_peak, max_cll, max_fall) = light(parameters);
        Self {
            width,
            height,
            display_width,
            display_height: height,
            pixel_aspect: aspect
                .map(|aspect| format!("{}:{}", aspect.numerator(), aspect.denominator())),
            frame_rate: ratio(stream.avg_frame_rate()),
            pixel_format,
            bit_depth,
            // None where it's unspecified.
            matrix: colors.space.name(),
            primaries: colors.primaries.name(),
            transfer: colors.transfer.name(),
            range: match colors.range {
                color::Range::JPEG => Some("full"),
                color::Range::MPEG => Some("limited"),
                color::Range::Unspecified => None,
            },
            hdr: hdr_name(colors.transfer, dolby_vision.as_ref()),
            dolby_vision,
            mastering_peak,
            max_cll,
            max_fall,
            rotation: u16::from(orientation.clockwise_turns()) * 90,
            mirrored: orientation.is_mirrored(),
            first_field: first_field(ffmpeg_safe::field_order(parameters)),
            enhancement: None,
            developed: None,
        }
    }
}

/// A container's code for a codec as the four characters it is, if they
/// are characters.
fn fourcc(code: u32) -> Option<String> {
    let characters = code.to_le_bytes();
    characters
        .iter()
        .all(|c| c.is_ascii_graphic() || *c == b' ')
        .then(|| String::from_utf8_lossy(&characters).trim_end().to_owned())
}

/// `rational` as a number, if it is one above nothing.
fn ratio(rational: Rational) -> Option<f64> {
    (rational.numerator() > 0 && rational.denominator() > 0).then(|| f64::from(rational))
}

/// The pixel format numbered `format`, by its name, and the bits its first
/// component has, if FFmpeg knows of one by that number.
fn pixel_format(format: c_int) -> (Option<String>, Option<u32>) {
    let mut descriptor = ptr::null();
    // SAFETY: FFmpeg's table of pixel formats lives as long as the
    // program, and each is looked at by its id, a number, so a file's
    // number that names none names none of them.
    unsafe {
        loop {
            descriptor = ffi::av_pix_fmt_desc_next(descriptor);
            if descriptor.is_null() {
                return (None, None);
            }
            if ffi::av_pix_fmt_desc_get_id(descriptor) as c_int == format {
                let depth = (*descriptor).comp[0].depth;
                return (
                    details::string((*descriptor).name),
                    u32::try_from(depth).ok().filter(|depth| *depth > 0),
                );
            }
        }
    }
}

/// Which field of an interlaced picture shows first, by FFmpeg's field
/// order: none for progressive video, or video that doesn't say.
pub(super) fn first_field(order: u32) -> Option<&'static str> {
    use ffi::AVFieldOrder::*;
    match order {
        _ if order == AV_FIELD_TT as u32 || order == AV_FIELD_BT as u32 => Some("top"),
        _ if order == AV_FIELD_BB as u32 || order == AV_FIELD_TB as u32 => Some("bottom"),
        _ => None,
    }
}

/// What a player without Dolby Vision shows the video as: HDR10 for PQ
/// and HLG, unless its Dolby Vision has a base layer nothing else shows.
fn hdr_name(
    transfer: color::TransferCharacteristic,
    dolby_vision: Option<&DolbyVision>,
) -> Option<&'static str> {
    if dolby_vision.is_some_and(|dolby_vision| dolby_vision.compatibility == 0) {
        return None;
    }
    match transfer {
        color::TransferCharacteristic::SMPTE2084 => Some("HDR10"),
        color::TransferCharacteristic::ARIB_STD_B67 => Some("HLG"),
        _ => None,
    }
}

impl DolbyVision {
    pub(crate) fn of(configuration: ffmpeg_safe::DolbyVision) -> Self {
        // Profiles 8 to 10 have a base layer of a choice of kinds.
        let name = match configuration.profile {
            8..=10 => format!("{}.{}", configuration.profile, configuration.compatibility),
            profile => profile.to_string(),
        };
        Self {
            name,
            profile: configuration.profile,
            level: configuration.level,
            compatibility: configuration.compatibility,
            base_layer: configuration.base,
            enhancement_layer: configuration.enhancement,
        }
    }
}

/// The peak of the display the video was mastered on, and its MaxCLL and
/// MaxFALL, as its stream's HDR10 metadata says.
fn light(parameters: &codec::Parameters) -> (Option<f64>, Option<u32>, Option<u32>) {
    let display = ffmpeg_safe::coded::<sys::MasteringDisplay>(parameters);
    let light = ffmpeg_safe::coded::<sys::ContentLightLevel>(parameters);
    let peak = display
        .filter(|display| display.has_luminance != 0)
        .and_then(|display| ratio(display.max_luminance.into()));
    let level = |nits: u32| (nits > 0).then_some(nits);
    (
        peak,
        light.as_ref().and_then(|light| level(light.max_cll)),
        light.as_ref().and_then(|light| level(light.max_fall)),
    )
}

impl AudioProbe {
    fn of(parameters: &codec::Parameters) -> Self {
        // SAFETY: as for the stream's codec; its sample format is read as
        // the number it is.
        unsafe {
            let raw = parameters.as_ptr();
            Self {
                sample_rate: u32::try_from((*raw).sample_rate).unwrap_or(0),
                channels: u32::try_from((*raw).ch_layout.nb_channels).unwrap_or(0),
                layout: details::layout_name(&(*raw).ch_layout),
                sample_format: sample_format((*raw).format),
                bits: details::sample_bits((*raw).bits_per_raw_sample, (*raw).codec_id),
            }
        }
    }
}

/// The sample format numbered `format`, by its name.
fn sample_format(format: c_int) -> Option<&'static str> {
    use ffi::AVSampleFormat::*;
    let named = [
        AV_SAMPLE_FMT_U8,
        AV_SAMPLE_FMT_S16,
        AV_SAMPLE_FMT_S32,
        AV_SAMPLE_FMT_FLT,
        AV_SAMPLE_FMT_DBL,
        AV_SAMPLE_FMT_U8P,
        AV_SAMPLE_FMT_S16P,
        AV_SAMPLE_FMT_S32P,
        AV_SAMPLE_FMT_FLTP,
        AV_SAMPLE_FMT_DBLP,
        AV_SAMPLE_FMT_S64,
        AV_SAMPLE_FMT_S64P,
    ];
    let found = named.into_iter().find(|&named| named as c_int == format)?;
    Some(Sample::from(found).name())
}

impl SubtitleFile {
    fn of(track: &Track) -> Self {
        Self {
            path: track
                .file
                .as_ref()
                .map(|file| file.path.display().to_string())
                .unwrap_or_default(),
            codec: track.codec.clone(),
            language: track.language.clone(),
            title: track.title.clone(),
            forced: track.forced,
            hearing_impaired: track.hearing_impaired,
        }
    }
}

#[cfg(test)]
#[path = "tests/probe.rs"]
pub mod tests;

#[cfg(test)]
#[path = "tests/probe_samples.rs"]
mod samples;
