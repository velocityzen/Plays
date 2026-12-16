//! Deciding what a device gets: the least work that fits what it plays.
//! The file or stream as it is, if it can; else HLS or an MPEG-TS stream,
//! with each track copied when the device decodes it and re-encoded when
//! it doesn't. Bitmap subtitles picked from the media are drawn into the
//! video, and adjustments done to its picture, which is re-encoded for
//! them where it can be; where it can't, it's copied without them. A gamma
//! alone isn't worth Dolby Vision the device shows: that video goes with
//! it, unbent, and is bent only where it's re-encoded anyway. Text
//! subtitles are drawn in too where the video is re-encoded anyway, and
//! are re-encoded for as bitmaps are where the device can't show them as
//! here: styled ones (ASS, SSA), any to a device that shows none it's
//! given, and any at all where the request asks for them always to be. Video
//! re-encoded is turned and shaped as its file says, and so is video a
//! copy would show otherwise, where it can be. Video of another shape than
//! the screen of a device that stretches whatever it's given to fill it is
//! re-encoded fitted to it, with black around it, where it can be. A sound
//! delay has the media sent other than as it is, where it can be.

use ::hdr::ToneMapping;
use filters::{Deblock, Filters};

use crate::Error;
use crate::adjust::Adjustments;
use crate::encode;
use crate::media::{MediaInfo, Source, StreamKind, Track, VideoInfo};
use crate::mux::Format;
use crate::profile::{AudioCodec, Container, Hdr, Profile, Segments, VideoCodec};
use crate::server::CastRequest;
use crate::subtitles::SubtitleSource;

/// Which stream of a kind to play.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Pick {
    /// The one the file marks as default, else the first.
    #[default]
    Best,
    Stream(usize),
    /// None of this kind.
    Off,
}

/// How the device gets the media.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Delivery {
    /// The stream's own URL, which the device fetches itself.
    Direct,
    /// The file as it is, with Range requests.
    File,
    /// An HLS playlist of segments made as the device asks for them.
    Hls(Segments),
    /// A progressive MPEG-TS stream, from where the device asks.
    Stream,
    /// The sound alone, a progressive stream in this container (AAC or
    /// FLAC), from where the device asks.
    Sound(Container),
}

#[derive(Clone, PartialEq, Debug)]
pub enum VideoPlan {
    Copy {
        stream: usize,
        codec: VideoCodec,
        /// Repackaged with Dolby Vision's own signalling, its configuration
        /// in the init segment and each sample's RPU, for a device that
        /// shows its profile; else as its base layer. A file sent as it is
        /// keeps what it has.
        dolby_vision: bool,
    },
    Encode {
        stream: usize,
        from: VideoCodec,
        to: VideoCodec,
        /// FFmpeg's name for the hardware encoder.
        encoder: &'static str,
        width: u32,
        height: u32,
        ten_bit: bool,
        /// Kept, where the device shows it and the encoding is 10-bit:
        /// HDR10 or HLG, as Dolby Vision's base layer is too, its reshaping
        /// lost, or HDR10 that IPT is reshaped into. HDR not kept is fitted
        /// to SDR.
        hdr: Option<Hdr>,
        bit_rate: u64,
        /// Where the picture goes in each frame, its left, top, width and
        /// height, black around it: fitted to the screen of a device that
        /// stretches whatever it's given to fill it (`Profile::fills`).
        /// None, all of it.
        fitted: Option<[u32; 4]>,
        /// Dolby Vision profile 7's two layers composed into the master
        /// first, where its enhancement layer adds to its base layer
        /// (`VideoInfo::enhanced`).
        composed: bool,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub enum AudioPlan {
    Copy {
        stream: usize,
        codec: AudioCodec,
    },
    Encode {
        stream: usize,
        from: AudioCodec,
        to: AudioCodec,
        channels: u16,
        sample_rate: u32,
        bit_rate: u64,
    },
}

/// What a cast serves.
#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    pub delivery: Delivery,
    pub video: Option<VideoPlan>,
    pub audio: Option<AudioPlan>,
    /// The subtitles drawn into the video: bitmap ones, a stream of the
    /// media or of a file beside it, or text ones the request has drawn.
    pub subtitles: Option<SubtitleSource>,
    /// Seconds the sound is sent after the picture (negative: before it).
    pub audio_delay: f64,
    /// What's done to the picture as it's re-encoded.
    pub adjustments: Option<Adjustments>,
    /// How HDR is fitted to SDR as it's re-encoded, as the request asks:
    /// by the video's own curves only where PQ is so fitted; as by default
    /// where nothing is.
    pub tone: ToneMapping,
    /// What's done to the video's frames as it's re-encoded, as the request
    /// asks: deinterlaced, each field a frame, where they're interlaced;
    /// deblocked. Nothing where it isn't re-encoded.
    pub filters: Filters,
}

impl Plan {
    /// A few words on what happens to the media, for a person:
    /// "as is", "repackaged", "re-encoded to H.264, subtitles drawn in",
    /// "re-encoded to H.264, fitted to the screen".
    pub fn describe(&self) -> String {
        if matches!(self.delivery, Delivery::Direct | Delivery::File) {
            return "as is".into();
        }
        let mut said = self.what_is_done();
        if self.filters.deinterlace {
            said.push_str(", deinterlaced");
        }
        if self.filters.deblock != Deblock::Off {
            said.push_str(", deblocked");
        }
        if let Some(VideoPlan::Encode { composed: true, .. }) = self.video {
            said.push_str(", Dolby Vision's layers composed");
        }
        if let Some(VideoPlan::Encode {
            fitted: Some(_), ..
        }) = self.video
        {
            said.push_str(", fitted to the screen");
        }
        if self.subtitles.is_some() {
            said.push_str(", subtitles drawn in");
        }
        said
    }

    fn what_is_done(&self) -> String {
        match (&self.video, &self.audio) {
            (Some(VideoPlan::Encode { to, .. }), Some(AudioPlan::Encode { to: audio, .. })) => {
                format!(
                    "re-encoded to {} and {}",
                    video_name(*to),
                    audio_name(*audio)
                )
            }
            (Some(VideoPlan::Encode { to, .. }), _) => format!("re-encoded to {}", video_name(*to)),
            (_, Some(AudioPlan::Encode { to, .. })) => {
                format!("repackaged, sound re-encoded to {}", audio_name(*to))
            }
            _ => "repackaged".into(),
        }
    }

    /// The frames a second of the video sent: its own, twice that where
    /// it's deinterlaced, a field each.
    pub(crate) fn frame_rate(&self, media: &MediaInfo) -> Option<f64> {
        let rate = media.video(self.video_stream()?)?.frame_rate?;
        Some(if self.filters.deinterlace {
            rate * 2.0
        } else {
            rate
        })
    }

    /// Whether its video is re-encoded with Dolby Vision's two layers
    /// composed.
    pub(crate) fn composes(&self) -> bool {
        matches!(self.video, Some(VideoPlan::Encode { composed: true, .. }))
    }

    pub(crate) fn video_stream(&self) -> Option<usize> {
        self.video.as_ref().map(|video| match video {
            VideoPlan::Copy { stream, .. } | VideoPlan::Encode { stream, .. } => *stream,
        })
    }

    /// The HDR the video sent shows, repackaged or re-encoded, as
    /// `VIDEO-RANGE` names it: what an encoding keeps, or a copy's base
    /// layer's, Dolby Vision kept on an HDR10 or HLG one too, and Dolby
    /// Vision where it has none. None for SDR.
    pub(crate) fn shown_hdr(&self, media: &MediaInfo) -> Option<Hdr> {
        match self.video.as_ref()? {
            VideoPlan::Copy {
                stream,
                dolby_vision,
                ..
            } => {
                let base = media.video(*stream)?.base_hdr;
                if *dolby_vision {
                    base.or(Some(Hdr::DolbyVision))
                } else {
                    base
                }
            }
            VideoPlan::Encode { hdr, .. } => *hdr,
        }
    }

    /// Whether its video goes with its Dolby Vision, for the device to
    /// show: repackaged with it, or in its file, which only a device that
    /// shows it gets.
    fn sends_dolby_vision(&self, media: &MediaInfo) -> bool {
        match self.video {
            Some(VideoPlan::Copy {
                dolby_vision: true, ..
            }) => true,
            Some(VideoPlan::Copy { stream, .. }) => {
                matches!(self.delivery, Delivery::Direct | Delivery::File)
                    && media
                        .video(stream)
                        .is_some_and(|video| video.hdr == Some(Hdr::DolbyVision))
            }
            _ => false,
        }
    }

    pub(crate) fn audio_stream(&self) -> Option<usize> {
        self.audio.as_ref().map(|audio| match audio {
            AudioPlan::Copy { stream, .. } | AudioPlan::Encode { stream, .. } => *stream,
        })
    }

    pub(crate) fn segments(&self) -> Segments {
        match self.delivery {
            Delivery::Hls(segments) => segments,
            _ => Segments::Ts,
        }
    }

    /// What its jobs' muxer writes.
    pub(crate) fn format(&self) -> Format {
        format(self.delivery)
    }
}

/// What the muxer writes for `delivery`.
fn format(delivery: Delivery) -> Format {
    match delivery {
        Delivery::Hls(segments) => segments.into(),
        Delivery::Sound(container) => sound_format(container).unwrap_or(Format::Adts),
        Delivery::Direct | Delivery::File | Delivery::Stream => Format::Ts,
    }
}

/// What the muxer writes for a stream of sound in `container`, where it
/// can.
fn sound_format(container: Container) -> Option<Format> {
    match container {
        Container::Aac => Some(Format::Adts),
        Container::Flac => Some(Format::Flac),
        _ => None,
    }
}

/// The container a speaker gets the sound alone in: one that carries it
/// as it is, else the first it takes that sound can be re-encoded for.
fn sound_container(
    media: &MediaInfo,
    audio: Option<usize>,
    profile: &Profile,
) -> Option<Container> {
    let codec = audio
        .and_then(|index| media.audio(index))
        .map(|audio| audio.codec);
    let mut made = profile
        .sound_stream
        .iter()
        .copied()
        .filter(|container| sound_format(*container).is_some());
    made.clone()
        .find(|container| {
            codec.is_some_and(|codec| {
                profile.audio.contains(&codec)
                    && sound_format(*container).is_some_and(|format| format.carries_audio(codec))
            })
        })
        .or_else(|| made.next())
}

fn video_name(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::H264 => "H.264",
        VideoCodec::Hevc => "HEVC",
        VideoCodec::Vp8 => "VP8",
        VideoCodec::Vp9 => "VP9",
        VideoCodec::Av1 => "AV1",
        VideoCodec::Mpeg2 => "MPEG-2",
        VideoCodec::Other => "video",
    }
}

fn audio_name(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::Aac => "AAC",
        AudioCodec::Ac3 => "AC-3",
        AudioCodec::Eac3 => "E-AC-3",
        AudioCodec::Mp3 => "MP3",
        AudioCodec::Opus => "Opus",
        AudioCodec::Vorbis => "Vorbis",
        AudioCodec::Flac => "FLAC",
        AudioCodec::Alac => "ALAC",
        AudioCodec::Pcm => "PCM",
        AudioCodec::Other => "sound",
    }
}

/// The plan for playing the streams `request` picks of `media` on the
/// device it goes to, with as much of what else it asks as the device can
/// be given: bitmap subtitles, text ones the device can't show as here,
/// adjustments (but a gamma alone, for Dolby Vision it shows), and a shape
/// other than the screen's of a device that stretches it to fill that have
/// the video re-encoded for them, and a sound delay has the media sent
/// other than as it is.
pub(crate) fn plan(media: &MediaInfo, request: &CastRequest) -> Result<Plan, Error> {
    let draw = bitmaps(media, request.subtitles.as_ref()).is_some()
        || draws_text(media, request)
        || misshapen(media, request);
    // A gamma alone gives way to Dolby Vision the device shows: the video
    // goes with it, unbent.
    if !draw
        && request.adjustments.as_ref().is_some_and(bends_only)
        && let Ok(plan) = settled(media, request, false)
        && plan.sends_dolby_vision(media)
    {
        return Ok(plan);
    }
    settled(media, request, draw || request.adjustments.is_some())
}

/// Whether `adjustments` do no more than bend the picture's signal by a
/// gamma, its shape left as it is.
fn bends_only(adjustments: &Adjustments) -> bool {
    Adjustments {
        gamma: 1.0,
        ..*adjustments
    } == Adjustments::default()
}

/// The plan for `request`, its video re-encoded to be drawn into where
/// `draw` and it can be.
fn settled(media: &MediaInfo, request: &CastRequest, draw: bool) -> Result<Plan, Error> {
    let delay = request.audio_delay != 0.0;
    if draw
        && let Ok(plan) = planned(media, request, Asked { draw: true, delay })
        && matches!(plan.video, Some(VideoPlan::Encode { .. }))
    {
        return Ok(plan);
    }
    if delay && let Ok(plan) = planned(media, request, Asked::DELAY) {
        return Ok(plan);
    }
    planned(media, request, Asked::NONE)
}

/// What a plan is made for, beside the streams a request picks.
#[derive(Clone, Copy)]
struct Asked {
    /// The video re-encoded, to draw into.
    draw: bool,
    /// The sound delayed.
    delay: bool,
}

impl Asked {
    const NONE: Self = Self {
        draw: false,
        delay: false,
    };
    const DELAY: Self = Self {
        draw: false,
        delay: true,
    };
}

/// The plan for `plan`, made as `asked`.
fn planned(media: &MediaInfo, request: &CastRequest, asked: Asked) -> Result<Plan, Error> {
    let profile = &request.profile;
    let video = pick(media, request.video, Track::Video)?;
    let audio = pick(media, request.audio, Track::Audio)?;
    if video.is_none() && audio.is_none() {
        return Err(Error::Unsupported("there is nothing to play in it".into()));
    }
    let delayed = asked.delay && audio.is_some();
    if !asked.draw
        && !delayed
        && let Some(plan) = as_it_is(media, request, video, audio)
    {
        return Ok(plan);
    }

    let delivery = delivery(media, profile, video, audio)?;
    let segments = match delivery {
        Delivery::Hls(segments) => segments,
        _ => Segments::Ts,
    };
    let adjustments = video
        .and_then(|stream| media.video(stream))
        .and_then(|info| adjustments_for(info, request.adjustments));
    let video = video
        .map(|stream| {
            let encoding = Encoding {
                stream,
                segments,
                adjustments: adjustments.as_ref(),
                filters: request.filters,
            };
            match media.video(stream) {
                Some(info) if asked.draw => encoded_video(info, profile, encoding),
                _ => plan_video(media, profile, encoding),
            }
        })
        .transpose()?;
    Ok(Plan {
        delivery,
        subtitles: drawn(media, video.as_ref(), request),
        audio: audio
            .map(|stream| plan_audio(media, stream, profile, format(delivery)))
            .transpose()?,
        audio_delay: if delayed { request.audio_delay } else { 0.0 },
        adjustments: adjusted(video.as_ref(), adjustments),
        tone: fitted_tone(media, video.as_ref(), request.tone),
        filters: filtered(media, video.as_ref(), request.filters),
        video,
    })
}

/// Whether `url` names a user, and maybe a password, before its host.
fn names_a_user(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.contains('@')
}

/// The plan for the device to play the file, or fetch the stream, itself,
/// where it takes `video` and `audio` as they are, and they're the streams
/// it would play of it.
fn as_it_is(
    media: &MediaInfo,
    request: &CastRequest,
    video: Option<usize>,
    audio: Option<usize>,
) -> Option<Plan> {
    let profile = &request.profile;
    let video_fits = video.is_none_or(|index| {
        media
            .video(index)
            .is_some_and(|v| fits(v, profile, Copied::InItsFile))
    });
    let audio_fits = audio.is_none_or(|index| {
        media
            .audio(index)
            .is_some_and(|a| profile.audio.contains(&a.codec) && a.channels <= profile.max_channels)
    });
    // A device playing the file itself plays its default streams.
    let as_picked = video == media.first(Track::Video) && audio == media.first(Track::Audio);
    if !(video_fits && audio_fits && as_picked) {
        return None;
    }
    let delivery = match &request.source {
        // A password in the URL goes through the server instead: the
        // device would be told it, over plain HTTP to AirPlay, and keep it.
        Source::Stream { url, .. }
            if profile.fetches_urls
                && !names_a_user(url)
                && (profile.files.contains(&media.container)
                    || (media.container == crate::Container::Hls && profile.hls.is_some())) =>
        {
            Delivery::Direct
        }
        Source::File(_) if profile.files.contains(&media.container) => Delivery::File,
        _ => return None,
    };
    Some(Plan {
        delivery,
        subtitles: None,
        video: video.map(|stream| VideoPlan::Copy {
            stream,
            codec: media
                .video(stream)
                .map(|v| v.codec)
                .unwrap_or(VideoCodec::Other),
            dolby_vision: false,
        }),
        audio: audio.map(|stream| AudioPlan::Copy {
            stream,
            codec: media
                .audio(stream)
                .map(|a| a.codec)
                .unwrap_or(AudioCodec::Other),
        }),
        audio_delay: 0.0,
        adjustments: None,
        tone: ToneMapping::default(),
        filters: Filters::default(),
    })
}

/// How the device is sent `video` and `audio` of `media` where it doesn't
/// play the file itself: as HLS or a stream if it takes them, else sound
/// alone in a file it plays.
fn delivery(
    media: &MediaInfo,
    profile: &Profile,
    video: Option<usize>,
    audio: Option<usize>,
) -> Result<Delivery, Error> {
    Ok(match (profile.hls, profile.stream) {
        (Some(segments), _) => Delivery::Hls(segments),
        (None, true) => Delivery::Stream,
        (None, false)
            if let Some(container) =
                sound_container(media, audio, profile).filter(|_| video.is_none()) =>
        {
            Delivery::Sound(container)
        }
        (None, false) => {
            return Err(Error::Unsupported(
                "the device plays neither a file like this, HLS, nor an MPEG-TS stream".into(),
            ));
        }
    })
}

/// How `video` is fitted to SDR as `asked`: where it's HDR re-encoded to
/// SDR, by one of Plays' curves, and by the video's own only where it's PQ,
/// as HDR10+'s curves and Dolby Vision's fit it (HDR10, Dolby Vision's
/// HDR10 base layer, or its IPT reshaped); as by default where nothing is
/// fitted, so that asking otherwise changes nothing.
fn fitted_tone(media: &MediaInfo, video: Option<&VideoPlan>, asked: ToneMapping) -> ToneMapping {
    let Some(VideoPlan::Encode {
        stream, hdr: None, ..
    }) = video
    else {
        return ToneMapping::default();
    };
    let Some(info) = media.video(*stream) else {
        return ToneMapping::default();
    };
    if !info.ipt && info.base_hdr.is_none() {
        return ToneMapping::default();
    }
    ToneMapping {
        own: asked.own && (info.ipt || info.base_hdr == Some(Hdr::Hdr10)),
        curve: asked.curve,
    }
}

/// Whether `info`'s frames are made a frame each field, as `asked`: where
/// they're interlaced.
fn by_field(info: &VideoInfo, asked: Filters) -> bool {
    asked.deinterlace && info.interlaced
}

/// What's done to `video`'s frames as `asked`, where it's re-encoded:
/// deinterlaced where they're interlaced, deblocked; else nothing.
fn filtered(media: &MediaInfo, video: Option<&VideoPlan>, asked: Filters) -> Filters {
    let Some(VideoPlan::Encode { stream, .. }) = video else {
        return Filters::default();
    };
    Filters {
        deinterlace: media
            .video(*stream)
            .is_some_and(|info| by_field(info, asked)),
        deblock: asked.deblock,
    }
}

/// What's done to `info`'s picture where it's re-encoded: what `requested`
/// asks, which turns it as its file says already, at its own shape where
/// that asks none; else what its file asks, if anything.
fn adjustments_for(info: &VideoInfo, requested: Option<Adjustments>) -> Option<Adjustments> {
    match requested {
        Some(requested) => Some(Adjustments {
            aspect: requested.aspect.or(info.own.aspect),
            ..requested
        }),
        None => (info.own != Adjustments::default()).then_some(info.own),
    }
}

/// Whether the video `request` picks of `media` would be stretched by a
/// device that fills its screen with whatever it's given, of another shape.
fn misshapen(media: &MediaInfo, request: &CastRequest) -> bool {
    let Some(screen) = request.profile.fills else {
        return false;
    };
    let info = pick(media, request.video, Track::Video)
        .ok()
        .flatten()
        .and_then(|stream| media.video(stream));
    info.is_some_and(|info| {
        let (width, height) = shown(info, adjustments_for(info, request.adjustments).as_ref());
        padded(width, height, screen).is_some()
    })
}

/// The size `info`'s picture shows at, `adjustments` done.
fn shown(info: &VideoInfo, adjustments: Option<&Adjustments>) -> (f64, f64) {
    match adjustments {
        Some(adjustments) => adjustments.shown(info.width, info.height),
        None => (f64::from(info.width), f64::from(info.height)),
    }
}

/// A picture `width` × `height` with black added to make it `screen`'s
/// shape, where it's another, never made smaller.
fn padded(width: f64, height: f64, screen: f64) -> Option<(f64, f64)> {
    let shape = width / height;
    if !shape.is_finite() || !screen.is_finite() || screen <= 0.0 {
        return None;
    }
    if (shape / screen - 1.0).abs() <= 0.01 {
        return None;
    }
    Some(if shape < screen {
        (height * screen, height)
    } else {
        (width, width / screen)
    })
}

/// Where a picture of `shape` goes in a frame of `size`, as large as it
/// fits, centered: its left, top, width and height, in even numbers, as
/// 4:2:0 needs.
pub(crate) fn fitted_in(shape: f64, (width, height): (u32, u32)) -> [u32; 4] {
    let even = |value: f64| ((value / 2.0).round() as u32 * 2).max(2);
    let (across, down) = if shape > f64::from(width) / f64::from(height) {
        (width, even(f64::from(width) / shape).min(height))
    } else {
        (even(f64::from(height) * shape).min(width), height)
    };
    let half_even = |room: u32| room / 4 * 2;
    [
        half_even(width - across),
        half_even(height - down),
        across,
        down,
    ]
}

/// Whether `info` copied into `segments` shows otherwise than its file
/// says: MPEG-TS has no display matrix to turn it by, and neither keeps a
/// shape its container alone gives.
fn copy_misshapes(info: &VideoInfo, segments: Segments) -> bool {
    info.container_aspect
        || (segments == Segments::Ts && (info.own.turns != 0 || info.own.mirrored))
}

/// `adjustments`, where `video` is re-encoded for them to be done.
fn adjusted(video: Option<&VideoPlan>, adjustments: Option<Adjustments>) -> Option<Adjustments> {
    adjustments.filter(|_| matches!(video, Some(VideoPlan::Encode { .. })))
}

/// The subtitles `request` picks drawn into `video`, where it's
/// re-encoded: bitmap subtitles, or text ones it has drawn.
fn drawn(
    media: &MediaInfo,
    video: Option<&VideoPlan>,
    request: &CastRequest,
) -> Option<SubtitleSource> {
    let subtitles = request.subtitles.as_ref();
    let text = subtitles.filter(|subtitles| request.text.is_some() && is_text(media, subtitles));
    bitmaps(media, subtitles)
        .or_else(|| text.cloned())
        .filter(|_| matches!(video, Some(VideoPlan::Encode { .. })))
}

/// Whether `request` has the video re-encoded for its text subtitles to be
/// drawn in, where it draws them at all: where they're asked always to
/// be, or the device can't show them as here, styled ones or any.
fn draws_text(media: &MediaInfo, request: &CastRequest) -> bool {
    let Some(text) = &request.text else {
        return false;
    };
    request
        .subtitles
        .as_ref()
        .filter(|subtitles| is_text(media, subtitles))
        .is_some_and(|subtitles| {
            text.always || !request.profile.text_subtitles || is_styled(media, subtitles)
        })
}

/// Whether `subtitles` are styled, ASS or SSA: a stream of `media`, or a
/// file's.
fn is_styled(media: &MediaInfo, subtitles: &SubtitleSource) -> bool {
    match subtitles {
        SubtitleSource::Track(index) => matches!(
            media.stream(*index).map(|stream| &stream.kind),
            Some(StreamKind::Subtitle { styled: true, .. })
        ),
        SubtitleSource::File { path, stream, .. } => crate::media::is_styled_file(path, *stream),
        SubtitleSource::Bitmaps { .. }
        | SubtitleSource::Forced(_)
        | SubtitleSource::Captions(..) => false,
    }
}

/// Whether `subtitles` are text: a text subtitle stream of `media`, a
/// file's, or the captions a video stream's packets carry.
pub(crate) fn is_text(media: &MediaInfo, subtitles: &SubtitleSource) -> bool {
    match subtitles {
        SubtitleSource::Track(index) => matches!(
            media.stream(*index).map(|stream| &stream.kind),
            Some(StreamKind::Subtitle { text: true, .. })
        ),
        SubtitleSource::File { .. } | SubtitleSource::Captions(..) => true,
        SubtitleSource::Bitmaps { .. } | SubtitleSource::Forced(_) => false,
    }
}

/// `subtitles`, if they're bitmaps: a bitmap subtitle stream of
/// `media`, or of a file.
fn bitmaps(media: &MediaInfo, subtitles: Option<&SubtitleSource>) -> Option<SubtitleSource> {
    let bitmaps = match subtitles? {
        SubtitleSource::Track(index) => matches!(
            media.stream(*index).map(|stream| &stream.kind),
            Some(StreamKind::Subtitle { text: false, .. })
        ),
        SubtitleSource::Bitmaps { .. } | SubtitleSource::Forced(_) => true,
        SubtitleSource::File { .. } | SubtitleSource::Captions(..) => false,
    };
    bitmaps.then(|| subtitles.cloned()).flatten()
}

fn pick(media: &MediaInfo, pick: Pick, track: Track) -> Result<Option<usize>, Error> {
    match pick {
        Pick::Off => Ok(None),
        Pick::Best => Ok(media.first(track)),
        Pick::Stream(index) => match media.stream(index) {
            Some(stream) if track.plays(&stream.kind) => Ok(Some(index)),
            _ => Err(Error::Unsupported(format!(
                "stream {index} isn't {}",
                match track {
                    Track::Video => "a video",
                    Track::Audio => "sound",
                }
            ))),
        },
    }
}

/// How a video goes to a device without being re-encoded.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Copied {
    /// In the file it's in.
    InItsFile,
    /// Repackaged, keeping its Dolby Vision.
    WithDolbyVision,
    /// Repackaged as its base layer alone, which IPT's is no picture of,
    /// nor one a full enhancement layer adds to.
    BaseLayer,
}

/// Whether the device plays `video` as it is, `copied`: in its file or
/// with its Dolby Vision, Dolby Vision of a profile it shows.
fn fits(video: &VideoInfo, profile: &Profile, copied: Copied) -> bool {
    let hdr = if copied == Copied::BaseLayer {
        !video.ipt && !video.enhanced && video.base_hdr.is_none_or(|hdr| profile.hdr.contains(&hdr))
    } else {
        video.hdr.is_none_or(|hdr| profile.hdr.contains(&hdr)) && shows_profile(video, profile)
    };
    profile.video.contains(&video.codec)
        && video.bit_depth <= profile.max_bit_depth
        && profile
            .max_size
            .is_none_or(|(width, height)| video.width <= width && video.height <= height)
        && hdr
}

/// Whether repackaging `video` into `segments` keeps its Dolby Vision, for
/// a device that shows its profile: fragmented MP4 carries its
/// configuration and RPUs, and HLS names profile 5, and 8 on an HDR10 or
/// HLG base layer. Other profiles, and 8 on SDR, go as their base layer.
fn keeps_dolby_vision(video: &VideoInfo, profile: &Profile, segments: Segments) -> bool {
    let named = match video.dolby_vision {
        Some(5) => video.ipt,
        Some(8) => video.base_hdr.is_some(),
        _ => false,
    };
    named
        && segments == Segments::Fmp4
        && video.codec == VideoCodec::Hevc
        && profile.hdr.contains(&Hdr::DolbyVision)
        && shows_profile(video, profile)
}

/// Whether a device that shows Dolby Vision shows `video`'s profile as it
/// is: where it lists those it does, one of them.
fn shows_profile(video: &VideoInfo, profile: &Profile) -> bool {
    video.hdr != Some(Hdr::DolbyVision)
        || profile.dolby_vision.as_ref().is_none_or(|profiles| {
            video
                .dolby_vision
                .is_some_and(|shown| profiles.contains(&shown))
        })
}

/// The video stream a plan has re-encoded where it is, and what for.
#[derive(Clone, Copy)]
struct Encoding<'a> {
    stream: usize,
    segments: Segments,
    adjustments: Option<&'a Adjustments>,
    /// What's asked of its frames, which may make more of them.
    filters: Filters,
}

fn plan_video(
    media: &MediaInfo,
    profile: &Profile,
    encoding: Encoding<'_>,
) -> Result<VideoPlan, Error> {
    let Encoding {
        stream, segments, ..
    } = encoding;
    let info = media
        .video(stream)
        .ok_or_else(|| Error::Unsupported(format!("stream {stream} isn't a video")))?;
    let dolby_vision = keeps_dolby_vision(info, profile, segments);
    let copied = if dolby_vision {
        Copied::WithDolbyVision
    } else {
        Copied::BaseLayer
    };
    if fits(info, profile, copied) && segments.carries_video(info.codec) {
        let copy = VideoPlan::Copy {
            stream,
            codec: info.codec,
            dolby_vision,
        };
        // Re-encoded to show as its file says, where it can be.
        if copy_misshapes(info, segments) {
            return Ok(encoded_video(info, profile, encoding).unwrap_or(copy));
        }
        return Ok(copy);
    }
    let encoded = encoded_video(info, profile, encoding);
    // With no encoder for it, a full enhancement layer is left out: its
    // base layer goes alone, as a player without Dolby Vision shows it.
    let base = VideoInfo {
        enhanced: false,
        ..info.clone()
    };
    if info.enhanced
        && encoded.is_err()
        && fits(&base, profile, copied)
        && segments.carries_video(info.codec)
        && !copy_misshapes(info, segments)
    {
        return Ok(VideoPlan::Copy {
            stream,
            codec: info.codec,
            dolby_vision,
        });
    }
    encoded
}

/// Re-encode the video `plan` copies, with the subtitles and adjustments
/// `request` asks for it can now have, turned and shaped as its file
/// says: for video with keyframes too far apart to cut it at.
pub(crate) fn re_encode_video(
    plan: &mut Plan,
    media: &MediaInfo,
    request: &CastRequest,
) -> Result<(), Error> {
    let Some(VideoPlan::Copy { stream, .. }) = plan.video else {
        return Ok(());
    };
    let info = media
        .video(stream)
        .ok_or_else(|| Error::Unsupported(format!("stream {stream} isn't a video")))?;
    let adjustments = adjustments_for(info, request.adjustments);
    let encoding = Encoding {
        stream,
        segments: plan.segments(),
        adjustments: adjustments.as_ref(),
        filters: request.filters,
    };
    plan.video = Some(encoded_video(info, &request.profile, encoding)?);
    plan.subtitles = drawn(media, plan.video.as_ref(), request);
    plan.adjustments = adjusted(plan.video.as_ref(), adjustments);
    plan.filters = filtered(media, plan.video.as_ref(), request.filters);
    Ok(())
}

/// The video re-encoded at the size it shows at, its adjustments done,
/// fitted to the screen of a device that stretches it to fill that, at
/// a bit rate for the frames it's sent as.
fn encoded_video(
    info: &VideoInfo,
    profile: &Profile,
    encoding: Encoding<'_>,
) -> Result<VideoPlan, Error> {
    let Encoding {
        stream,
        segments,
        adjustments,
        filters,
    } = encoding;
    let frame_rate = info.frame_rate.map(|rate| {
        if by_field(info, filters) {
            rate * 2.0
        } else {
            rate
        }
    });
    let (shown_width, shown_height) = shown(info, adjustments);
    let padded = profile
        .fills
        .and_then(|screen| padded(shown_width, shown_height, screen));
    let (width, height) = padded.unwrap_or((shown_width, shown_height));
    let (width, height) = fit_size(
        width.round() as u32,
        height.round() as u32,
        profile.max_size,
    );
    let fitted = padded.map(|_| fitted_in(shown_width / shown_height, (width, height)));
    let deep = info.bit_depth > 8 || info.hdr.is_some();
    let mut candidates: Vec<VideoCodec> = profile
        .video
        .iter()
        .copied()
        .filter(|codec| matches!(codec, VideoCodec::H264 | VideoCodec::Hevc))
        .filter(|codec| segments.carries_video(*codec))
        .collect();
    // 10-bit and HDR video keep their depth in HEVC, where the device has it.
    if deep && profile.max_bit_depth >= 10 {
        candidates.sort_by_key(|codec| *codec != VideoCodec::Hevc);
    }
    if candidates.is_empty() {
        return Err(Error::Unsupported(
            "the device decodes no video codec this computer encodes".into(),
        ));
    }
    for to in candidates {
        let ten_bit = deep && to == VideoCodec::Hevc && profile.max_bit_depth >= 10;
        // IPT's reshaping makes HDR10.
        let hdr = info
            .base_hdr
            .or(info.ipt.then_some(Hdr::Hdr10))
            .filter(|hdr| ten_bit && profile.hdr.contains(hdr));
        if let Some(encoder) = encode::video_encoder(to, width, height, ten_bit) {
            return Ok(VideoPlan::Encode {
                stream,
                from: info.codec,
                to,
                encoder,
                width,
                height,
                ten_bit,
                hdr,
                bit_rate: video_bit_rate(width, height, frame_rate, to),
                fitted,
                composed: info.enhanced,
            });
        }
    }
    Err(Error::NoEncoder)
}

fn plan_audio(
    media: &MediaInfo,
    stream: usize,
    profile: &Profile,
    format: Format,
) -> Result<AudioPlan, Error> {
    let info = media
        .audio(stream)
        .ok_or_else(|| Error::Unsupported(format!("stream {stream} isn't sound")))?;
    if profile.audio.contains(&info.codec)
        && info.channels <= profile.max_channels
        && format.carries_audio(info.codec)
    {
        return Ok(AudioPlan::Copy {
            stream,
            codec: info.codec,
        });
    }
    // What this computer encodes: FLAC only for a stream of it.
    let encodes = |codec: AudioCodec| match format {
        Format::Flac => codec == AudioCodec::Flac,
        _ => matches!(codec, AudioCodec::Aac | AudioCodec::Ac3 | AudioCodec::Eac3),
    };
    let to = profile
        .audio
        .iter()
        .copied()
        .find(|codec| encodes(*codec) && format.carries_audio(*codec))
        .ok_or_else(|| {
            Error::Unsupported("the device decodes no audio codec this computer encodes".into())
        })?;
    let most = match to {
        AudioCodec::Ac3 => 6,
        _ => 8,
    };
    let channels = info.channels.clamp(1, profile.max_channels.clamp(1, most));
    let sample_rate = match (to, info.sample_rate) {
        (_, rate @ (44_100 | 48_000)) => rate,
        _ => 48_000,
    };
    let per_channel: u64 = if to == AudioCodec::Aac {
        64_000
    } else {
        96_000
    };
    Ok(AudioPlan::Encode {
        stream,
        from: info.codec,
        to,
        channels,
        sample_rate,
        bit_rate: (per_channel * u64::from(channels)).min(640_000),
    })
}

/// The size to encode at: the picture's, or as much of it as `max` holds,
/// in even numbers, as 4:2:0 needs.
pub(crate) fn fit_size(width: u32, height: u32, max: Option<(u32, u32)>) -> (u32, u32) {
    let (width, height) = (width.max(2), height.max(2));
    let scale = max.map_or(1.0, |(max_width, max_height)| {
        (f64::from(max_width) / f64::from(width))
            .min(f64::from(max_height) / f64::from(height))
            .min(1.0)
    });
    let even = |value: u32| ((f64::from(value) * scale / 2.0).round() as u32 * 2).max(2);
    (even(width), even(height))
}

/// Bits a second for re-encoded video: about a tenth of a bit a pixel for
/// H.264, less for HEVC, within sensible bounds.
fn video_bit_rate(width: u32, height: u32, frame_rate: Option<f64>, codec: VideoCodec) -> u64 {
    let pixels = f64::from(width) * f64::from(height) * frame_rate.unwrap_or(30.0).clamp(1.0, 60.0);
    let per_pixel = if codec == VideoCodec::Hevc { 0.07 } else { 0.1 };
    ((pixels * per_pixel) as u64).clamp(1_000_000, 40_000_000)
}

#[cfg(test)]
#[path = "tests/plan.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/plan_hardware.rs"]
mod hardware;
