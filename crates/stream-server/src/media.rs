//! The source of a cast, and the information about its streams.

use std::borrow::Cow;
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
use hdr::{ColorFormat, Transfer};

use crate::Error;
use crate::adjust::Adjustments;
use crate::profile::{AudioCodec, Container, Hdr, VideoCodec};

/// The source of the media of a cast.
#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    /// A file on this computer.
    File(std::path::PathBuf),
    /// A stream on the network.
    Stream {
        /// The URL of the stream.
        url: String,
        /// The certificate of the server at the URL, in PEM format, if no
        /// certificate authority has signed it.
        ///
        /// No device gets the URL of such a stream. The server fetches the
        /// stream for it.
        certificate: Option<String>,
        /// Whether the stream is live, so that it has no end and a device
        /// cannot seek in it.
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

/// A function that returns `true` when an [`Opener`] must stop.
///
/// Call it regularly while you read the source or wait for the network.
pub type Stopped = Arc<dyn Fn() -> bool + Send + Sync>;

/// A position in a stream, in seconds from the start of the stream.
///
/// The positions follow the times in the playlists of the stream. The server
/// gives a place to an [`Opener`] to open the stream near the segment that it
/// makes next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The position of the picture, and of the other streams in the same
    /// segments.
    pub picture: f64,
    /// The position of sound and subtitles that have segments of their own.
    ///
    /// It can be a little earlier than the position of the picture.
    pub sound: f64,
}

/// The start times of the segments of an HLS stream, from its playlist.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// The start of each segment, in seconds from the start of the stream.
    pub starts: Vec<f64>,
    /// Whether the playlist says that each segment starts with a keyframe.
    ///
    /// A keyframe is a picture that a decoder can decode without other
    /// pictures.
    pub independent: bool,
}

/// An open source.
pub struct Opened {
    /// The FFmpeg input to read from.
    pub input: Input,
    /// The segments of an HLS stream that has an end.
    ///
    /// `None` for any other source, and for a stream whose timestamps do not
    /// increase from its start to its end.
    pub listed: Option<Listed>,
    /// Whether the input starts at the [`Place`] that the server asked for.
    ///
    /// `false` if it starts at the beginning of the source.
    pub placed: bool,
}

impl From<Input> for Opened {
    /// Returns a source that is open at its beginning, without a list of
    /// segments.
    fn from(input: Input) -> Self {
        Self {
            input,
            listed: None,
            placed: false,
        }
    }
}

/// The function that opens the source of a cast.
///
/// The server calls it each time that it starts to read the source. The default
/// opens files and streams with FFmpeg. To open them in another way, give your
/// own function to [`Server::with_openers`](crate::Server::with_openers).
#[derive(Clone, Default)]
pub struct Opener(Option<Arc<Open>>);

/// Opens a source, reading it till it's `Stopped`, or says why it can't;
/// from a place in it where that's said and it can, else from its start.
type Open = dyn Fn(&Source, Option<Place>, Stopped) -> Result<Opened, String> + Send + Sync;

impl Opener {
    /// Creates an opener from a function.
    ///
    /// The function gets the source, the place to open it at, and a function
    /// that tells it when to stop. It opens the source at the beginning if
    /// there is no place, or if it cannot open the source there. In that case
    /// it sets [`Opened::placed`] to `false`. If it fails, it returns the
    /// reason as text.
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
            (
                None,
                Source::Stream {
                    url, certificate, ..
                },
            ) => ffmpeg_safe::input_stream(url, certificate.as_deref(), stopped)
                .map(Opened::from)
                .map_err(|err| err.to_string()),
        };
        opened.map_err(|err| Error::Source(format!("can't open {}: {err}", source.location())))
    }
}

/// `source`, opened with `opener` from its start, and what's in it. It's given
/// up on once `cancel` is set.
pub(crate) fn open(
    opener: &Opener,
    source: &Source,
    cancel: &Arc<AtomicBool>,
) -> Result<(Opened, MediaInfo), Error> {
    let mut opened = opener.open_at(source, None, Arc::clone(cancel))?;
    let mut info = MediaInfo::read(&opened.input, &source.location());
    info.find_enhancements(&mut opened.input);
    Ok((opened, info))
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

/// Information about a source and its streams.
#[derive(Clone, Debug)]
pub struct MediaInfo {
    /// The container format.
    pub container: Container,
    /// The duration in seconds, or `None` if it is not known.
    pub duration: Option<f64>,
    /// The first timestamp in seconds, where the timeline of the media starts.
    ///
    /// This is 0 if the source does not give it.
    pub start: f64,
    /// The bit rate of the whole source in bits per second, or `None` if it is
    /// not known.
    ///
    /// For an HLS stream, this is the bit rate from its master playlist.
    pub bit_rate: Option<u64>,
    /// The streams of the source.
    pub streams: Vec<StreamInfo>,
}

/// Information about one stream of a source.
#[derive(Clone, Debug)]
pub struct StreamInfo {
    /// The index of the stream in the source.
    pub index: usize,
    /// The kind of the stream, with the information for that kind.
    pub kind: StreamKind,
    /// The language of the stream, or `None` if the source does not give it.
    pub language: Option<String>,
    /// The title of the stream, or `None` if it has no title.
    pub title: Option<String>,
    /// Whether the source marks this stream as a default stream.
    pub default: bool,
}

/// A kind of stream.
#[derive(Clone, Debug)]
pub enum StreamKind {
    /// A video stream, or a still picture such as cover art.
    Video(VideoInfo),
    /// An audio stream.
    Audio(AudioInfo),
    /// A subtitle stream.
    Subtitle {
        /// Whether the subtitles are text.
        ///
        /// `false` for bitmaps, such as PGS and DVD subtitles.
        text: bool,
        /// Whether the subtitles are in the ASS or SSA format, which has its
        /// own positions, colors and movement.
        ///
        /// A device that gets these subtitles as plain text does not show the
        /// styles.
        styled: bool,
    },
    /// A stream of another kind, for example an attachment.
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

/// Information about a video stream.
#[derive(Clone, Debug)]
pub struct VideoInfo {
    /// The codec of the video.
    pub codec: VideoCodec,
    /// The width of the decoded picture in pixels.
    pub width: u32,
    /// The height of the decoded picture in pixels.
    pub height: u32,
    /// The number of bits for each color sample, or 8 if it is not known.
    pub bit_depth: u8,
    /// The number of frames per second, or `None` if it is not known.
    pub frame_rate: Option<f64>,
    /// The high dynamic range (HDR) format, or `None` for standard dynamic
    /// range (SDR).
    pub hdr: Option<Hdr>,
    /// The HDR format that a player without Dolby Vision shows.
    ///
    /// For Dolby Vision, this is the format of the base layer, the part that
    /// every decoder can show. For other video, it is the same as
    /// [`hdr`](Self::hdr). `None` for SDR, and if [`ipt`](Self::ipt) is
    /// `true`.
    pub base_hdr: Option<Hdr>,
    /// Whether the video is Dolby Vision that a player without Dolby Vision
    /// cannot show.
    ///
    /// The pictures use the IPT color space, in profiles 5, 10.0 and 20. They
    /// look correct only after the Dolby Vision metadata is applied. The
    /// server never sends such pictures without the metadata.
    pub ipt: bool,
    /// The Dolby Vision profile.
    ///
    /// `None` for other video, and if the stream does not say which profile it
    /// has.
    pub dolby_vision: Option<u8>,
    /// Whether the stream is a still picture, such as cover art, and not a
    /// video.
    pub picture: bool,
    /// Whether the stream is only the enhancement layer of Dolby Vision video.
    ///
    /// The base layer is in another stream. An enhancement layer cannot be
    /// shown alone.
    pub layer_only: bool,
    /// Whether the video is Dolby Vision profile 7 with a full enhancement
    /// layer.
    ///
    /// A full enhancement layer adds detail to the base layer. The server
    /// combines the two layers when it re-encodes the video. `false` for a
    /// minimal enhancement layer, which adds nothing.
    pub enhanced: bool,
    /// The changes to the picture that the file asks a player to make.
    ///
    /// These are the turns and the mirroring, and the aspect ratio if the
    /// pixels are not square. The crop and the gamma always have their
    /// defaults.
    pub own: Adjustments,
    /// Whether the container and the coded pictures give different aspect
    /// ratios.
    ///
    /// The one of the container is correct. A copy of the video in another
    /// container loses it.
    pub container_aspect: bool,
    /// Whether the frames are interlaced.
    ///
    /// An interlaced frame holds two fields, which show at different times.
    pub interlaced: bool,
    /// Whether the pictures can carry the parameter sets, the settings that a
    /// decoder needs.
    ///
    /// This is `true` for video in MP4 or MOV with the tag `avc3`, `avc4`,
    /// `hev1`, `dvhe` or `dvav`. With other tags, only the header of the file
    /// has the parameter sets.
    pub in_band: bool,
}

/// Information about an audio stream.
#[derive(Clone, Debug)]
pub struct AudioInfo {
    /// The codec of the sound.
    pub codec: AudioCodec,
    /// The number of channels.
    pub channels: u16,
    /// The sample rate in Hz.
    pub sample_rate: u32,
    /// The bit rate in bits per second, or `None` if the stream does not give
    /// it.
    pub bit_rate: Option<u64>,
    /// Whether the samples have more than 16 bits.
    ///
    /// This is also `true` for DSD, which has one bit for each sample but a
    /// much higher sample rate.
    pub deep: bool,
    /// Whether one of several channels is the center, where films have most of
    /// their dialogue.
    pub center: bool,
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
                        text: ffmpeg_safe::CodecDescription::of(parameters.id()).text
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
    /// (`enhancement::changes_picture`).
    pub(crate) fn find_enhancements(&mut self, input: &mut Input) {
        for stream in &mut self.streams {
            if let StreamKind::Video(video) = &mut stream.kind
                && video.codec == VideoCodec::Hevc
                && !video.layer_only
                && !video.picture
            {
                video.enhanced = enhancement::changes_picture(input, stream.index).unwrap_or(false);
            }
        }
    }

    /// Returns the stream with this index, or `None` if there is no such
    /// stream.
    pub fn stream(&self, index: usize) -> Option<&StreamInfo> {
        self.streams.iter().find(|stream| stream.index == index)
    }

    /// Returns the video stream with this index.
    ///
    /// Returns `None` if there is no such stream, or if it is not a video
    /// stream.
    pub fn video(&self, index: usize) -> Option<&VideoInfo> {
        match &self.stream(index)?.kind {
            StreamKind::Video(video) => Some(video),
            _ => None,
        }
    }

    /// Returns the audio stream with this index.
    ///
    /// Returns `None` if there is no such stream, or if it is not an audio
    /// stream.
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

impl VideoInfo {
    /// Returns what the video is if it is read as `colors`, in place of what
    /// its label says. `None` keeps the label.
    ///
    /// It is then no Dolby Vision, whose metadata is for the colors of the
    /// label.
    pub(crate) fn read_as(&self, colors: Option<ColorFormat>) -> Cow<'_, Self> {
        let Some(colors) = colors else {
            return Cow::Borrowed(self);
        };
        let hdr = colors.transfer().map(|transfer| match transfer {
            Transfer::Pq => Hdr::Hdr10,
            Transfer::Hlg => Hdr::Hlg,
        });
        Cow::Owned(Self {
            hdr,
            base_hdr: hdr,
            ipt: false,
            dolby_vision: None,
            enhanced: false,
            ..self.clone()
        })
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
const MAX_PIXEL_SHAPE: f64 = 16.0;

/// A stream's pixels' shape: its container's, else its pictures', as in
/// FFmpeg's own players, square where neither says.
fn pixel_shape(container: Option<f64>, coded: Option<f64>) -> f64 {
    container.or(coded).map_or(1.0, |shape| {
        shape.clamp(1.0 / MAX_PIXEL_SHAPE, MAX_PIXEL_SHAPE)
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
        center: ffmpeg_safe::Layout::of_parameters(parameters)
            .center()
            .is_some(),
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

#[cfg(test)]
#[path = "tests/media.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/media_samples.rs"]
mod samples;
