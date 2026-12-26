//! Opening a source and reading what is in it: the container, how long it
//! is, and each stream's codec, size, bit depth, HDR and channels.

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use decoders::subtitles::{demuxed_of, is_styled};
use ffmpeg::codec::Id;
use ffmpeg::ffi;
use ffmpeg::format::context::Input;
use ffmpeg::media::Type;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{DisplayMatrix, DolbyVision, tag};

use crate::Error;
use crate::adjust::Adjustments;
use crate::profile::{AudioCodec, Container, Hdr, VideoCodec};

/// Where a cast's media comes from.
#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    File(std::path::PathBuf),
    /// A stream's URL; `live` when it has no end to seek in.
    Stream {
        url: String,
        live: bool,
    },
}

impl Source {
    pub(crate) fn location(&self) -> String {
        match self {
            Self::File(path) => path.to_string_lossy().into_owned(),
            Self::Stream { url, .. } => url.clone(),
        }
    }

    pub(crate) fn is_live(&self) -> bool {
        matches!(self, Self::Stream { live: true, .. })
    }
}

/// Whether what opens a source is to stop reading it.
pub type Stopped = Arc<dyn Fn() -> bool + Send + Sync>;

/// Where a stream is read from, in seconds from its start, as its
/// playlists list it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Its picture, and what comes in the same segments.
    pub picture: f64,
    /// Sound and subtitles in segments of their own.
    pub sound: f64,
}

/// Where the segments of an HLS stream start, as its playlist lists them,
/// in seconds from its start.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub starts: Vec<f64>,
    /// Whether it says that each starts with a keyframe.
    pub independent: bool,
}

/// A source opened.
pub struct Opened {
    pub input: Input,
    /// Where its segments start, for an HLS stream that ends, whose times
    /// run on through all of it.
    pub listed: Option<Listed>,
    /// Whether it's read from the place asked for, not from its start.
    pub placed: bool,
}

impl From<Input> for Opened {
    /// Read from its start.
    fn from(input: Input) -> Self {
        Self {
            input,
            listed: None,
            placed: false,
        }
    }
}

/// What opens a cast's source, each time the server reads it: FFmpeg,
/// unless the app gives the server its own (`Server::opening`), which
/// reads an HLS stream's playlists as Plays reads them.
#[derive(Clone, Default)]
pub struct Opener(Option<Arc<Open>>);

/// Opens a source, reading it till it's `Stopped`, or says why it can't;
/// from a place in it where that's said and it can, else from its start.
type Open = dyn Fn(&Source, Option<Place>, Stopped) -> Result<Opened, String> + Send + Sync;

impl Opener {
    pub fn new(
        open: impl Fn(&Source, Option<Place>, Stopped) -> Result<Opened, String> + Send + Sync + 'static,
    ) -> Self {
        Self(Some(Arc::new(open)))
    }

    /// Open the source, from its start; network reads give up once `stop`
    /// is set (`stopping`). With FFmpeg, a file reaches only files
    /// (`ffmpeg_safe::input_file_with`), a stream waits on the network as
    /// Plays does (`ffmpeg_safe::input_stream`).
    pub(crate) fn open(&self, source: &Source, stop: Arc<AtomicBool>) -> Result<Input, Error> {
        Ok(self.open_at(source, None, stop)?.input)
    }

    /// As `open`, from `place` if it's said and the source can be opened
    /// there.
    pub(crate) fn open_at(
        &self,
        source: &Source,
        place: Option<Place>,
        stop: Arc<AtomicBool>,
    ) -> Result<Opened, Error> {
        let stopped = move || stopping(&stop);
        let opened = match (&self.0, source) {
            (Some(open), _) => open(source, place, Arc::new(stopped)),
            (None, Source::File(path)) => {
                ffmpeg_safe::input_file_with(path, stopped, ffmpeg::Dictionary::new())
                    .map(Opened::from)
                    .map_err(|err| err.to_string())
            }
            (None, Source::Stream { url, .. }) => ffmpeg_safe::input_stream(url, stopped)
                .map(Opened::from)
                .map_err(|err| err.to_string()),
        };
        opened.map_err(|err| Error::Source(format!("can't open {}: {err}", source.location())))
    }
}

/// Whether what reads with `stop` is to stop. In tests, each time it's
/// told to is counted for its flag (`told`): they see a read end because
/// it was told, not on a timeout of its own.
pub(crate) fn stopping(stop: &Arc<AtomicBool>) -> bool {
    let stopped = stop.load(Ordering::Relaxed);
    #[cfg(test)]
    if stopped {
        told::add(stop);
    }
    stopped
}

/// How many times reads were told to stop by each flag, for the tests to
/// see.
#[cfg(test)]
pub(crate) mod told {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, LazyLock, Weak};

    use network::sync::Watched;

    /// Each flag, held weakly, so no other is made where it was while
    /// it's here, and how many times it told reads to stop.
    type Told = Vec<(Weak<AtomicBool>, usize)>;

    /// The flags that told reads to stop. Those let go of are dropped as
    /// another is counted.
    static TOLD: LazyLock<Watched<Told>> = LazyLock::new(Watched::default);

    /// How many times `stop` told reads to stop, in `told`.
    fn of(told: &Told, stop: &Arc<AtomicBool>) -> usize {
        told.iter()
            .find(|(flag, _)| std::ptr::eq(flag.as_ptr(), Arc::as_ptr(stop)))
            .map_or(0, |(_, times)| *times)
    }

    /// `stop` told a read to stop once more.
    pub(super) fn add(stop: &Arc<AtomicBool>) {
        let mut told = TOLD.lock();
        told.retain(|(flag, _)| flag.strong_count() > 0);
        let flag = told
            .iter_mut()
            .find(|(flag, _)| std::ptr::eq(flag.as_ptr(), Arc::as_ptr(stop)));
        match flag {
            Some((_, times)) => *times += 1,
            None => told.push((Arc::downgrade(stop), 1)),
        }
    }

    /// How many times `stop` told reads to stop.
    pub(crate) fn times(stop: &Arc<AtomicBool>) -> usize {
        of(&TOLD.lock(), stop)
    }

    /// Once `stop` has told a read to stop, however long that takes.
    pub(crate) fn until(stop: &Arc<AtomicBool>) {
        drop(TOLD.wait_until(|told| of(told, stop) > 0));
    }
}

/// What a source holds.
#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub container: Container,
    /// Seconds, when known.
    pub duration: Option<f64>,
    /// The first timestamp, in seconds: where the timeline starts.
    pub start: f64,
    /// Bits a second of all of it, where it says, or where the master
    /// playlist of an HLS stream does.
    pub bit_rate: Option<u64>,
    pub streams: Vec<StreamInfo>,
}

#[derive(Clone, Debug)]
pub struct StreamInfo {
    pub index: usize,
    pub kind: StreamKind,
    pub language: Option<String>,
    pub title: Option<String>,
    /// Marked as the one to play by default.
    pub default: bool,
}

#[derive(Clone, Debug)]
pub enum StreamKind {
    Video(VideoInfo),
    Audio(AudioInfo),
    Subtitle {
        /// Text, rather than pictures (PGS, DVD).
        text: bool,
        /// ASS or SSA, placed, colored and moved as only drawing them
        /// shows: a device given them as text loses all that.
        styled: bool,
    },
    Other,
}

/// What a device is sent a stream of: video or sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Track {
    Video,
    Audio,
}

impl Track {
    /// Whether a stream of `kind` is one to play of these: a video, but a
    /// picture or a layer alone, or sound.
    pub(crate) fn plays(self, kind: &StreamKind) -> bool {
        match (self, kind) {
            (Track::Video, StreamKind::Video(info)) => !info.picture && !info.layer_only,
            (Track::Audio, StreamKind::Audio(_)) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct VideoInfo {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub frame_rate: Option<f64>,
    pub hdr: Option<Hdr>,
    /// HDR10 or HLG, as a player without Dolby Vision shows the picture: as
    /// `hdr` is, or Dolby Vision's base layer's, by its colors. None for
    /// SDR, and for a picture in IPT, which only its reshaping makes HDR.
    pub base_hdr: Option<Hdr>,
    /// Dolby Vision whose pictures are IPT, with nothing a player without
    /// it can show (profiles 5, 10.0 and 20): only reshaped by its RPU do
    /// they look right, never sent without their signalling as they are.
    pub ipt: bool,
    /// Dolby Vision's profile, as its configuration says: none for other
    /// video, and where the configuration is too short to say.
    pub dolby_vision: Option<u8>,
    /// Cover art in an audio file, not a video.
    pub picture: bool,
    /// Dolby Vision's enhancement layer alone, a track of its own beside
    /// its base layer's, which never shows alone.
    pub layer_only: bool,
    /// Dolby Vision profile 7 whose enhancement layer adds to its base
    /// layer (FEL), as the RPU of its first picture says: re-encoded, the
    /// master is composed of the two, which the base layer alone is no
    /// picture of. False for a minimal one (MEL), which adds nothing, and
    /// until `MediaInfo::find_enhancements` looks.
    pub enhanced: bool,
    /// What a player does to show it as its file says: turns and mirrors
    /// it as its display matrix asks, and shows it at the shape its pixels
    /// make where they aren't square, by its container's else its coded
    /// pictures'. Nothing else.
    pub own: Adjustments,
    /// Its pixels' shape is its container's alone, its coded pictures
    /// giving another: a copy into a stream loses it.
    pub container_aspect: bool,
    /// Its frames are interlaced, as its stream says: each two fields,
    /// taken a field's time apart.
    pub interlaced: bool,
    /// Its parameter sets may come in its pictures, not only in its file's
    /// header, as its tag in an MP4 or MOV says: `avc3` or `avc4` for
    /// H.264, `hev1` for HEVC, `dvhe` or `dvav` for Dolby Vision.
    pub in_band: bool,
}

#[derive(Clone, Debug)]
pub struct AudioInfo {
    pub codec: AudioCodec,
    pub channels: u16,
    pub sample_rate: u32,
    /// Bits a second, where its stream says.
    pub bit_rate: Option<u64>,
    /// Whether its samples are more than 16 bits deep, as its stream says.
    pub deep: bool,
}

/// The bits a second the master playlist of an HLS stream says that its
/// version opened as `input` takes.
fn listed_rate(input: &Input) -> Option<u64> {
    input
        .streams()
        .filter_map(|stream| tag(&stream.metadata(), c"variant_bitrate")?.parse().ok())
        .filter(|rate| *rate > 0)
        .max()
}

impl MediaInfo {
    /// Read what `input` holds; `path` tells WebM from Matroska.
    pub(crate) fn read(input: &Input, path: &str) -> Self {
        let streams = input
            .streams()
            .map(|stream| {
                let parameters = stream.parameters();
                let metadata = stream.metadata();
                let disposition = stream.disposition();
                let kind = match parameters.medium() {
                    Type::Video => StreamKind::Video(video_info(&stream)),
                    Type::Audio => StreamKind::Audio(audio_info(&parameters)),
                    // Text the `subtitles` crate reads, where FFmpeg can't.
                    _ if ffmpeg_safe::is_subtitles(&parameters) => StreamKind::Subtitle {
                        text: ffmpeg_safe::Described::of(parameters.id()).text
                            || demuxed_of(&parameters).is_some(),
                        styled: is_styled(parameters.id()),
                    },
                    _ => StreamKind::Other,
                };
                StreamInfo {
                    index: stream.index(),
                    kind,
                    language: ffmpeg_safe::language(&metadata),
                    title: tag(&metadata, c"title"),
                    default: disposition.contains(ffmpeg::format::stream::Disposition::DEFAULT),
                }
            })
            .collect();
        // SAFETY: the context is open while `input` is.
        let (start, bit_rate) = unsafe {
            let context = &*input.as_ptr();
            (context.start_time, context.bit_rate)
        };
        let duration = input.duration();
        let container = container(input.format().name(), path);
        Self {
            container,
            duration: (duration > 0).then(|| duration as f64 / f64::from(ffi::AV_TIME_BASE)),
            start: if start == ffi::AV_NOPTS_VALUE {
                0.0
            } else {
                start as f64 / f64::from(ffi::AV_TIME_BASE)
            },
            bit_rate: if container == Container::Hls {
                // FFmpeg's is of the playlist's own bytes.
                listed_rate(input)
            } else {
                u64::try_from(bit_rate).ok().filter(|rate| *rate > 0)
            },
            streams,
        }
    }

    /// Find which of its HEVC videos have an enhancement layer that adds
    /// to them (`VideoInfo::enhanced`), from their first pictures
    /// (`enhancement::adds_to`).
    pub(crate) fn find_enhancements(&mut self, input: &mut Input) {
        for stream in &mut self.streams {
            if let StreamKind::Video(video) = &mut stream.kind
                && video.codec == VideoCodec::Hevc
                && !video.layer_only
                && !video.picture
            {
                video.enhanced = enhancement::adds_to(input, stream.index);
            }
        }
    }

    pub fn stream(&self, index: usize) -> Option<&StreamInfo> {
        self.streams.iter().find(|stream| stream.index == index)
    }

    pub fn video(&self, index: usize) -> Option<&VideoInfo> {
        match &self.stream(index)?.kind {
            StreamKind::Video(video) => Some(video),
            _ => None,
        }
    }

    pub fn audio(&self, index: usize) -> Option<&AudioInfo> {
        match &self.stream(index)?.kind {
            StreamKind::Audio(audio) => Some(audio),
            _ => None,
        }
    }

    /// The stream of `track` a device playing the file itself would pick:
    /// the one marked default, else the first.
    pub(crate) fn first(&self, track: Track) -> Option<usize> {
        let of_kind = |stream: &&StreamInfo| track.plays(&stream.kind);
        self.streams
            .iter()
            .filter(of_kind)
            .find(|stream| stream.default)
            .or_else(|| self.streams.iter().find(of_kind))
            .map(|stream| stream.index)
    }
}

fn container(name: &str, path: &str) -> Container {
    let lower = path.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or_default();
    match name {
        "mov,mp4,m4a,3gp,3g2,mj2" => Container::Mp4,
        "matroska,webm" if Path::new(path).extension().is_some_and(|ext| ext == "webm") => {
            Container::WebM
        }
        "matroska,webm" => Container::Matroska,
        "mpegts" => Container::MpegTs,
        "avi" => Container::Avi,
        "mp3" => Container::Mp3,
        "aac" => Container::Aac,
        "flac" => Container::Flac,
        "ogg" => Container::Ogg,
        "wav" => Container::Wav,
        "hls" => Container::Hls,
        _ => Container::Other,
    }
}

fn video_info(stream: &ffmpeg::format::stream::Stream) -> VideoInfo {
    let parameters = stream.parameters();
    let ffmpeg_safe::Tags {
        transfer, space, ..
    } = ffmpeg_safe::Tags::of_parameters(&parameters);
    // Its profile, its base layer's compatibility, and whether it's only
    // an enhancement layer, if its configuration is long enough to say.
    let dolby_vision = DolbyVision::is_tagged(&parameters).then(|| DolbyVision::of(&parameters));
    // SAFETY: the parameters belong to an open stream. They are read through
    // the pointer, never a reference, and the field order as the number it
    // is: a file can make it one that `AVFieldOrder` has no variant for.
    let (width, height, format, picture, fields) = unsafe {
        let raw = parameters.as_ptr();
        let disposition = (*stream.as_ptr()).disposition;
        (
            (*raw).width.max(0) as u32,
            (*raw).height.max(0) as u32,
            (*raw).format,
            disposition & ffi::AV_DISPOSITION_ATTACHED_PIC != 0,
            (&raw const (*raw).field_order).cast::<u32>().read(),
        )
    };
    let container_shape = ffmpeg_safe::container_aspect(stream).map(f64::from);
    let coded_shape = ffmpeg_safe::coded_aspect(&parameters).map(f64::from);
    let (turns, mirrored) = ffmpeg_safe::coded::<DisplayMatrix>(&parameters)
        .and_then(|matrix| matrix.turns())
        .unwrap_or((0, false));
    let pixel = pixel_shape(container_shape, coded_shape);
    let own = Adjustments {
        turns,
        mirrored,
        aspect: ((pixel - 1.0).abs() > 1e-9 && height > 0)
            .then(|| f64::from(width) * pixel / f64::from(height)),
        ..Adjustments::default()
    };
    let pq = transfer == ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084 as u32;
    let hlg = transfer == ffi::AVColorTransferCharacteristic::AVCOL_TRC_ARIB_STD_B67 as u32;
    let hdr = if dolby_vision.is_some() {
        Some(Hdr::DolbyVision)
    } else if pq {
        Some(Hdr::Hdr10)
    } else if hlg {
        Some(Hdr::Hlg)
    } else {
        None
    };
    // A base layer with nothing to fall back on, as its configuration
    // says, or as its colors do where that doesn't: tagged IPT, or not HDR.
    let ipt = match dolby_vision {
        Some(Some(configuration)) => configuration.compatibility == 0,
        Some(None) => space == ffi::AVColorSpace::AVCOL_SPC_IPT_C2 as u32 || !(pq || hlg),
        None => false,
    };
    let base_hdr = match hdr {
        Some(Hdr::DolbyVision) if ipt => None,
        Some(Hdr::DolbyVision) if pq => Some(Hdr::Hdr10),
        Some(Hdr::DolbyVision) if hlg => Some(Hdr::Hlg),
        Some(Hdr::DolbyVision) => None,
        other => other,
    };
    VideoInfo {
        codec: video_codec(&parameters),
        width,
        height,
        bit_depth: bit_depth(format),
        frame_rate: ffmpeg_safe::frame_rate(stream).map(f64::from),
        hdr,
        base_hdr,
        ipt,
        dolby_vision: dolby_vision
            .flatten()
            .map(|configuration| configuration.profile),
        picture,
        layer_only: dolby_vision
            .flatten()
            .is_some_and(DolbyVision::is_layer_only),
        enhanced: false,
        own,
        container_aspect: container_shape
            .is_some_and(|shape| (shape - coded_shape.unwrap_or(1.0)).abs() > 1e-9),
        interlaced: is_interlaced(fields),
        in_band: in_band(ffmpeg_safe::codec_tag(&parameters)),
    }
}

/// Whether a stream tagged `tag` may carry its parameter sets in its
/// pictures: `avc3`, `avc4`, `hev1`, `dvhe` or `dvav`, whose sample entry
/// need not hold them, as `avc1`, `hvc1` and `dvh1`'s does.
pub(crate) fn in_band(tag: u32) -> bool {
    [b"avc3", b"avc4", b"hev1", b"dvhe", b"dvav"]
        .iter()
        .any(|named| u32::from_le_bytes(**named) == tag)
}

/// Whether frames of a stream with this field order are interlaced: only
/// where FFmpeg names the order of its fields, never where it has no name
/// for the number.
fn is_interlaced(order: u32) -> bool {
    use ffi::AVFieldOrder::*;
    [AV_FIELD_TT, AV_FIELD_BB, AV_FIELD_TB, AV_FIELD_BT]
        .into_iter()
        .any(|named| named as u32 == order)
}

/// How many times wider or narrower than square a pixel is taken to be at
/// most, as the player takes it.
const MOST_PIXEL_SHAPE: f64 = 16.0;

/// A stream's pixels' shape: its container's, else its pictures', as in
/// FFmpeg's own players, square where neither says.
fn pixel_shape(container: Option<f64>, coded: Option<f64>) -> f64 {
    container.or(coded).map_or(1.0, |shape| {
        shape.clamp(1.0 / MOST_PIXEL_SHAPE, MOST_PIXEL_SHAPE)
    })
}

/// Bits per sample of a pixel format, by its first component; 8 when unknown.
fn bit_depth(format: i32) -> u8 {
    // Only a format the Rust enum has a variant for is made one.
    if !(0..ffi::AVPixelFormat::AV_PIX_FMT_NB as i32).contains(&format) {
        return 8;
    }
    // SAFETY: the enum's variants run without a gap from NONE (-1) to NB,
    // and FFmpeg's descriptor table is for any of them.
    unsafe {
        let descriptor =
            ffi::av_pix_fmt_desc_get(std::mem::transmute::<i32, ffi::AVPixelFormat>(format));
        if descriptor.is_null() {
            8
        } else {
            (*descriptor).comp[0].depth.clamp(1, 16) as u8
        }
    }
}

fn audio_info(parameters: &ffmpeg::codec::Parameters) -> AudioInfo {
    // SAFETY: the parameters belong to an open stream. They are read
    // through the pointer, never a reference, as `video_info` says.
    let (channels, sample_rate, bit_rate, bits) = unsafe {
        let raw = parameters.as_ptr();
        (
            (*raw).ch_layout.nb_channels.max(0) as u16,
            (*raw).sample_rate.max(0) as u32,
            (*raw).bit_rate,
            (*raw).bits_per_raw_sample.max((*raw).bits_per_coded_sample),
        )
    };
    AudioInfo {
        codec: audio_codec(parameters.id()),
        channels,
        sample_rate,
        bit_rate: u64::try_from(bit_rate).ok().filter(|rate| *rate > 0),
        // DSD's one bit, at a rate far higher, is worth more than 16.
        deep: bits > 16
            || matches!(
                parameters.id(),
                Id::DSD_LSBF | Id::DSD_MSBF | Id::DSD_LSBF_PLANAR | Id::DSD_MSBF_PLANAR
            ),
    }
}

/// The codec of the video of `parameters`: ProRes by its kind, as its
/// FourCC says, or as it's decoded where its container gives none.
pub(crate) fn video_codec(parameters: &ffmpeg::codec::Parameters) -> VideoCodec {
    match parameters.id() {
        Id::H264 => VideoCodec::H264,
        Id::HEVC => VideoCodec::Hevc,
        Id::VP8 => VideoCodec::Vp8,
        Id::VP9 => VideoCodec::Vp9,
        Id::AV1 => VideoCodec::Av1,
        Id::MPEG2VIDEO => VideoCodec::Mpeg2,
        Id::PRORES | Id::PRORES_RAW => {
            decoders::ProRes::of(parameters).map_or(VideoCodec::Other, VideoCodec::ProRes)
        }
        _ => VideoCodec::Other,
    }
}

pub(crate) fn audio_codec(id: Id) -> AudioCodec {
    match id {
        Id::AAC => AudioCodec::Aac,
        Id::AC3 => AudioCodec::Ac3,
        Id::EAC3 => AudioCodec::Eac3,
        Id::MP3 => AudioCodec::Mp3,
        Id::OPUS => AudioCodec::Opus,
        Id::VORBIS => AudioCodec::Vorbis,
        Id::FLAC => AudioCodec::Flac,
        Id::ALAC => AudioCodec::Alac,
        Id::PCM_S16LE
        | Id::PCM_S16BE
        | Id::PCM_S24LE
        | Id::PCM_S24BE
        | Id::PCM_S32LE
        | Id::PCM_F32LE
        | Id::PCM_U8 => AudioCodec::Pcm,
        _ => AudioCodec::Other,
    }
}

/// Whether the subtitle stream `stream` of the file at `path` is styled;
/// not, where it can't be read. A playlist's subtitles, HLS's WebVTT,
/// aren't, and FFmpeg isn't let read the playlist to say so.
pub(crate) fn is_styled_file(path: &Path, stream: usize) -> bool {
    let mut start = [0; 7];
    let read = std::fs::File::open(path).and_then(|mut file| file.read(&mut start));
    if read.is_ok_and(|read| start[..read].starts_with(b"#EXTM3U")) {
        return false;
    }
    ffmpeg_safe::input_file(path).is_ok_and(|input| {
        input
            .stream(stream)
            .is_some_and(|stream| is_styled(stream.parameters().id()))
    })
}

/// Subtitles whose cues are text, as FFmpeg's table says.
#[cfg(test)]
#[path = "tests/media.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/media_samples.rs"]
mod samples;
