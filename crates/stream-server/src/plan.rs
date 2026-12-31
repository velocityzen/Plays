//! The choice of what a device gets, with the least work that fits its
//! profile.
//!
//! A file or a stream goes as it is, if the device can play it. Other media
//! goes as HLS or as an MPEG-TS stream. The server copies each track that the
//! device decodes, and re-encodes the others.
//!
//! These things make the server re-encode video that it can otherwise copy, if
//! there is an encoder:
//!
//! - Bitmap subtitles, which the server draws into the video.
//! - Text subtitles that the device cannot show, or that the request wants in
//!   the video.
//! - Adjustments to the picture. A gamma alone does not count if the device
//!   shows the Dolby Vision of the video.
//! - A display matrix or an aspect ratio that a copy loses.
//! - A device that stretches every picture to fill its screen, if the picture
//!   has another shape.
//!
//! A sound delay makes the server repackage the media instead of sending it as
//! it is. Sound effects make it re-encode the sound.

use ::hdr::ToneMapping;
use filters::{Deband, Deblock, Filters};

use crate::Error;
use crate::adjust::Adjustments;
use crate::encode::Encoders;
use crate::media::{MediaInfo, Source, StreamKind, Track, VideoInfo};
use crate::mux::Format;
use crate::profile::{AudioCodec, Container, Hdr, Profile, Segments, VideoCodec};
use crate::server::CastRequest;
use crate::sound::SoundEffects;
use crate::subtitles::SubtitleSource;
use crate::wav::Pcm;

/// The choice of a stream of one kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Pick {
    /// The stream that the source marks as the default, or the first one if it
    /// marks none.
    #[default]
    Best,
    /// The stream with this index, see
    /// [`StreamInfo::index`](crate::StreamInfo::index).
    Stream(usize),
    /// No stream of this kind.
    Off,
}

/// The way in which the device gets the media.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Delivery {
    /// The device fetches the stream from its own URL.
    Direct,
    /// The server sends the file without changes, and the device can request
    /// byte ranges. The server also passes a stream with a certificate on to
    /// a player in this way.
    File,
    /// The server sends an HLS playlist, and makes the segments while the
    /// device plays.
    Hls(Segments),
    /// The server sends one continuous MPEG-TS stream, from the time that the
    /// device asks for.
    Stream,
    /// The server sends only sound, in this container.
    ///
    /// AAC and FLAC are a continuous stream, from the time that the device
    /// asks for. A WAV file has a known length, and the device can request
    /// byte ranges.
    Sound(Container),
}

impl Delivery {
    /// Returns `true` if the URL must say at which time playback starts.
    ///
    /// This is the case for a continuous stream of sound,
    /// [`Sound`](Self::Sound) in any container except WAV. To start at another
    /// time, add the query parameter `start` with the time in seconds to
    /// [`Cast::url`](crate::Cast::url).
    pub fn starts_at_url(self) -> bool {
        matches!(self, Self::Sound(container) if container != Container::Wav)
    }
}

/// The way in which the server makes the video.
#[derive(Clone, PartialEq, Debug)]
pub enum VideoPlan {
    /// The server sends the video of the source without re-encoding it.
    Copy {
        /// The index of the video stream in the source.
        stream: usize,
        /// The codec of the video.
        codec: VideoCodec,
        /// Whether repackaged video keeps its Dolby Vision metadata.
        ///
        /// If `false`, the device gets the base layer. A file that the server
        /// sends as it is always keeps its Dolby Vision, and this field is
        /// `false` for it.
        dolby_vision: bool,
    },
    /// The server decodes the video and encodes it again on a hardware
    /// encoder.
    Encode {
        /// The index of the video stream in the source.
        stream: usize,
        /// The codec of the source.
        from: VideoCodec,
        /// The codec of the new video.
        to: VideoCodec,
        /// The FFmpeg name of the hardware encoder.
        encoder: &'static str,
        /// The width of the new video in pixels.
        width: u32,
        /// The height of the new video in pixels.
        height: u32,
        /// Whether the new video has 10 bits for each color sample, and not 8.
        ten_bit: bool,
        /// The HDR format of the new video, or `None` for SDR.
        ///
        /// The new video keeps HDR only if it has 10 bits and the device shows
        /// the format. Dolby Vision becomes HDR10 or HLG. In all other cases,
        /// the server converts HDR to SDR.
        hdr: Option<Hdr>,
        /// The bit rate of the new video in bits per second.
        bit_rate: u64,
        /// The position of the picture in each frame, as left, top, width and
        /// height in pixels.
        ///
        /// The rest of the frame is black. The server uses this for a device
        /// that stretches every picture, see [`Profile::fills`]. `None` if the
        /// picture fills the frame.
        fitted: Option<[u32; 4]>,
        /// Whether the server first combines the two layers of Dolby Vision
        /// profile 7.
        ///
        /// See [`VideoInfo::enhanced`].
        composed: bool,
        /// The number of times that the server halves the frame rate.
        ///
        /// Each time, it keeps one of two frames. The server halves the rate
        /// until it is not above 60 frames per second, which is the limit of
        /// HLS.
        halved: u32,
    },
}

/// The way in which the server makes the sound.
#[derive(Clone, PartialEq, Debug)]
pub enum AudioPlan {
    /// The server sends the sound of the source without re-encoding it.
    Copy {
        /// The index of the audio stream in the source.
        stream: usize,
        /// The codec of the sound.
        codec: AudioCodec,
    },
    /// The server decodes the sound and encodes it again.
    Encode {
        /// The index of the audio stream in the source.
        stream: usize,
        /// The codec of the source.
        from: AudioCodec,
        /// The codec of the new sound.
        to: AudioCodec,
        /// The number of channels of the new sound.
        channels: u16,
        /// The sample rate of the new sound in Hz.
        sample_rate: u32,
        /// The bit rate of the new sound in bits per second.
        bit_rate: u64,
    },
}

/// What the server sends for a cast, and how it makes it.
#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    /// The way in which the device gets the media.
    pub delivery: Delivery,
    /// The way in which the server makes the video, or `None` if the cast has
    /// no video.
    pub video: Option<VideoPlan>,
    /// The way in which the server makes the sound, or `None` if the cast has
    /// no sound.
    pub audio: Option<AudioPlan>,
    /// The subtitles that the server draws into the video, or `None` if it
    /// draws none.
    pub subtitles: Option<SubtitleSource>,
    /// The delay of the sound after the picture, in seconds.
    ///
    /// A negative value plays the sound before the picture. This is 0 if the
    /// server cannot apply the delay of the request.
    pub audio_delay: f64,
    /// The sound effects, or `None` if the server changes nothing in the sound.
    pub effects: Option<SoundEffects>,
    /// The changes to the picture, or `None` if the server changes nothing or
    /// does not re-encode the video.
    pub adjustments: Option<Adjustments>,
    /// The tone mapping, which converts HDR to SDR.
    ///
    /// This is the default if the server does not convert HDR to SDR. For HLG
    /// video, [`own`](ToneMapping::own) is always `false`.
    pub tone: ToneMapping,
    /// The filters for the frames, or the default if the server does not
    /// re-encode the video.
    ///
    /// The server deinterlaces only interlaced video, see
    /// [`VideoInfo::interlaced`].
    pub filters: Filters,
}

/// The bit rate of a file that doesn't say its own.
const FILE_RATE: u64 = 8_000_000;
/// The bit rate of copied sound that doesn't say its own: as much as
/// AC-3 has.
const COPIED_SOUND: u64 = 640_000;

impl Plan {
    /// The bits a second a master playlist says it takes: a tenth more
    /// than `media` has where its video is copied, else than the encoder's
    /// most and the sound's.
    pub(crate) fn bandwidth(&self, media: &MediaInfo) -> u64 {
        let video = match &self.video {
            Some(VideoPlan::Copy { .. }) => media.bit_rate.unwrap_or(FILE_RATE),
            Some(VideoPlan::Encode { bit_rate, .. }) => bit_rate * 2,
            None => 0,
        };
        let sound = match (&self.audio, &self.video) {
            // Of the media's, as its video is.
            (Some(AudioPlan::Copy { .. }), Some(VideoPlan::Copy { .. })) | (None, _) => 0,
            (Some(AudioPlan::Copy { stream, .. }), _) => (media.audio(*stream))
                .and_then(|audio| audio.bit_rate)
                .unwrap_or(COPIED_SOUND),
            (Some(AudioPlan::Encode { bit_rate, .. }), _) => *bit_rate,
        };
        (video + sound) * 11 / 10
    }

    /// Re-encode its video at fewer bits a second, where it takes more
    /// than `most` (`bandwidth`), so that it takes no more.
    fn lighten(&mut self, media: &MediaInfo, most: u64) {
        let over = self.bandwidth(media).saturating_sub(most);
        if let Some(VideoPlan::Encode { bit_rate, .. }) = &mut self.video {
            // Each bit of its rate is 2.2 bits of its bandwidth.
            let less = (over * 10).div_ceil(22);
            *bit_rate = bit_rate.saturating_sub(less).max((*bit_rate).min(MIN_RATE));
        }
    }

    /// Returns a short description of the plan, for a person to read.
    ///
    /// Two examples are "repackaged" and "re-encoded to H.264, subtitles drawn
    /// in".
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
        if self.filters.deband != Deband::Off {
            said.push_str(", debanded");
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
        if self.effects.is_some() {
            said.push_str(", with sound effects");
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
    /// it's deinterlaced, a field each, halved as often as it's encoded so.
    pub(crate) fn frame_rate(&self, media: &MediaInfo) -> Option<f64> {
        let rate = media.video(self.video_stream()?)?.frame_rate?;
        let rate = if self.filters.deinterlace {
            rate * 2.0
        } else {
            rate
        };
        Some(match self.video {
            Some(VideoPlan::Encode { halved, .. }) => halve(rate, halved),
            _ => rate,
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

    /// How long before a job starts it reads the sound, in seconds: for sound
    /// sent later, and for what its effects go by.
    pub(crate) fn sound_before(&self) -> f64 {
        let warm_up = self.effects.map_or(0.0, |effects| effects.warm_up());
        self.audio_delay.max(0.0) + warm_up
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
        Container::Wav => Some(Format::Wav),
        _ => None,
    }
}

/// The container a speaker gets the sound alone in: one that carries it
/// as it is, else the first it takes that sound can be re-encoded for. A
/// WAV says how long it is first, so sound with no end has none.
fn sound_container(
    media: &MediaInfo,
    audio: Option<usize>,
    request: &CastRequest,
) -> Option<Container> {
    let profile = &request.profile;
    let ends = media.duration.is_some() && !request.source.is_live();
    let codec = audio
        .and_then(|index| media.audio(index))
        .map(|audio| audio.codec);
    let mut made = profile
        .sound_stream
        .iter()
        .copied()
        .filter(|container| sound_format(*container).is_some())
        .filter(|container| *container != Container::Wav || ends);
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
        VideoCodec::ProRes(_) => "ProRes",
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
/// the video re-encoded for them, a sound delay has the media sent other than
/// as it is, and effects have the sound re-encoded.
pub(crate) fn plan(media: &MediaInfo, request: &CastRequest) -> Result<Plan, Error> {
    if request.profile.is_player {
        return to_a_player(media, request);
    }
    if request.profile.sends_as_is {
        // Its effects are made in the sound, where it takes that.
        if let Ok(plan) = settled(media, request, false)
            && plan.effects.is_some()
        {
            return Ok(plan);
        }
        if let Some(plan) = untouched(media, request) {
            return Ok(plan);
        }
    }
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
/// `draw` and it can be, and its sound for the effects where that can be.
fn settled(media: &MediaInfo, request: &CastRequest, draw: bool) -> Result<Plan, Error> {
    let delay = request.audio_delay != 0.0;
    // First with all that's asked, then with less and less of it.
    for (draw, effects) in [(draw, true), (draw, false), (false, true), (false, false)] {
        let asked = Asked {
            draw,
            delay,
            effects,
        };
        if let Ok(plan) = planned(media, request, asked)
            && (!draw || matches!(plan.video, Some(VideoPlan::Encode { .. })))
        {
            return Ok(plan);
        }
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
    /// The sound re-encoded, for the effects that change it.
    effects: bool,
}

impl Asked {
    const NONE: Self = Self {
        draw: false,
        delay: false,
        effects: false,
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
    let sound = audio.and_then(|stream| media.audio(stream));
    let effects = sound
        .filter(|_| asked.effects)
        .and_then(|info| SoundEffects::of(request.effects, request.loudness, info));
    if !asked.draw
        && !delayed
        && effects.is_none()
        && let Some(plan) = as_it_is(media, request, video, audio)
    {
        return Ok(plan);
    }

    let delivery = delivery(media, request, video, audio)?;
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
                halved: 0,
                encoders: &request.encoders,
            };
            match media.video(stream) {
                Some(info) if asked.draw => encoded_video(info, profile, encoding),
                _ => plan_video(media, profile, encoding),
            }
        })
        .transpose()?;
    let audio = audio
        .map(|stream| plan_audio(media, stream, request, delivery, effects.is_some()))
        .transpose()?;
    let effects = match (&audio, sound) {
        (Some(AudioPlan::Encode { channels, .. }), Some(info)) if *channels < info.channels => {
            effects.map(SoundEffects::mixed_down)
        }
        _ => effects,
    };
    Ok(Plan {
        delivery,
        subtitles: drawn(media, video.as_ref(), request),
        audio,
        audio_delay: if delayed { request.audio_delay } else { 0.0 },
        effects,
        adjustments: adjusted(video.as_ref(), adjustments),
        tone: fitted_tone(media, video.as_ref(), adjustments, request.tone),
        filters: filtered(media, video.as_ref(), request.filters),
        video,
    })
}

/// Whether the server here must fetch the stream at `url` for a device, which
/// is told nothing but its URL.
///
/// A URL with a user or a password would tell them to the device: over plain
/// HTTP to AirPlay, and the device would keep them. A server with a
/// `certificate` of its own is one that the device does not trust, so the
/// device cannot open the URL.
fn is_fetched_here(url: &str, certificate: Option<&str>) -> bool {
    certificate.is_some() || names_a_user(url)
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
/// where it takes `video` and `audio` as they are, they're the streams it
/// would play of it, and it shows the subtitles picked beside it.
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
    // Subtitles go beside the file, or in the playlist of HLS to a device
    // that takes them there alone.
    let subtitles_shown = request.subtitles.is_none() || profile.subtitles_beside;
    if !(video_fits && audio_fits && as_picked && subtitles_shown) {
        return None;
    }
    let delivery = match &request.source {
        Source::Stream {
            url, certificate, ..
        } if profile.fetches_urls
            && !is_fetched_here(url, certificate.as_deref())
            && (profile.files.contains(&media.container)
                || (media.container == crate::Container::Hls && profile.hls.is_some())) =>
        {
            Delivery::Direct
        }
        Source::File(_) if profile.files.contains(&media.container) => Delivery::File,
        _ => return None,
    };
    Some(sent_as_it_is(media, delivery, video, audio))
}

/// The plan for a player of its own (`Profile::is_player`): the file, or the
/// stream or its URL, as it is, whatever is asked, with the streams picked,
/// which it plays as it picks them itself. It shows the subtitles, sound
/// delay and picture changes asked for itself, so none is drawn here.
fn to_a_player(media: &MediaInfo, request: &CastRequest) -> Result<Plan, Error> {
    let video = pick(media, request.video, Track::Video)?;
    let audio = pick(media, request.audio, Track::Audio)?;
    let delivery = match &request.source {
        Source::File(_) => Delivery::File,
        // Another Plays casts it here, and its server answers only this
        // computer. The server here passes it on (`Relay`).
        Source::Stream {
            certificate: Some(_),
            ..
        } => Delivery::File,
        // Its own URL, a user and password in it too: unlike a TV told
        // over plain HTTP, another Plays is told over the connection that
        // pairing encrypts, and fetches the stream itself.
        Source::Stream { .. } => Delivery::Direct,
    };
    Ok(sent_as_it_is(media, delivery, video, audio))
}

/// The plan for a device sent all as it is (`Profile::sends_as_is`), whatever
/// is to be done to it: it plays the sound it would of the file. None where
/// that isn't the sound picked, where a stream comes as a playlist, and
/// where the server here must fetch it (`is_fetched_here`).
fn untouched(media: &MediaInfo, request: &CastRequest) -> Option<Plan> {
    let (video, audio) = (media.first(Track::Video), media.first(Track::Audio));
    let picked = pick(media, request.audio, Track::Audio).ok().flatten();
    if picked.is_none() || picked != audio {
        return None;
    }
    let delivery = match &request.source {
        Source::File(_) => Delivery::File,
        Source::Stream {
            url, certificate, ..
        } if is_fetched_here(url, certificate.as_deref())
            || media.container == crate::Container::Hls =>
        {
            return None;
        }
        Source::Stream { .. } => Delivery::Direct,
    };
    Some(sent_as_it_is(media, delivery, video, audio))
}

/// The plan for `media` sent by `delivery` as it is, its `video` and
/// `audio` played as they are.
fn sent_as_it_is(
    media: &MediaInfo,
    delivery: Delivery,
    video: Option<usize>,
    audio: Option<usize>,
) -> Plan {
    Plan {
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
        effects: None,
        adjustments: None,
        tone: ToneMapping::default(),
        filters: Filters::default(),
    }
}

/// How the device is sent `video` and `audio` of `media` where it doesn't
/// play the file itself: as HLS or a stream if it takes them, else sound
/// alone in a file it plays.
fn delivery(
    media: &MediaInfo,
    request: &CastRequest,
    video: Option<usize>,
    audio: Option<usize>,
) -> Result<Delivery, Error> {
    Ok(match (request.profile.hls, request.profile.stream) {
        (Some(segments), _) => Delivery::Hls(segments),
        (None, true) => Delivery::Stream,
        (None, false)
            if let Some(container) =
                sound_container(media, audio, request).filter(|_| video.is_none()) =>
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
fn fitted_tone(
    media: &MediaInfo,
    video: Option<&VideoPlan>,
    adjustments: Option<Adjustments>,
    asked: ToneMapping,
) -> ToneMapping {
    let Some(VideoPlan::Encode {
        stream, hdr: None, ..
    }) = video
    else {
        return ToneMapping::default();
    };
    let Some(info) = media.video(*stream) else {
        return ToneMapping::default();
    };
    let info = info.read_as(adjustments.and_then(|adjustments| adjustments.colors));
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
/// deinterlaced where they're interlaced, deblocked, debanded; else nothing.
fn filtered(media: &MediaInfo, video: Option<&VideoPlan>, asked: Filters) -> Filters {
    let Some(VideoPlan::Encode { stream, .. }) = video else {
        return Filters::default();
    };
    Filters {
        deinterlace: media
            .video(*stream)
            .is_some_and(|info| by_field(info, asked)),
        deblock: asked.deblock,
        deband: asked.deband,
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

/// Whether the device plays `video` as it is, `copied`: in its file, as
/// it's tagged there, or with its Dolby Vision, Dolby Vision of a profile
/// it shows.
fn fits(video: &VideoInfo, profile: &Profile, copied: Copied) -> bool {
    let hdr = if copied == Copied::BaseLayer {
        !video.ipt && !video.enhanced && video.base_hdr.is_none_or(|hdr| profile.hdr.contains(&hdr))
    } else {
        video.hdr.is_none_or(|hdr| profile.hdr.contains(&hdr)) && shows_profile(video, profile)
    };
    // Repackaged, it's tagged as every player takes it.
    let tagged = copied != Copied::InItsFile || profile.in_band || !video.in_band;
    tagged
        && profile.video.contains(&video.codec)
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
    /// Times its frame rate is halved beyond those that bring it to 60.
    halved: u32,
    /// What it can be encoded with.
    encoders: &'a Encoders,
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
        halved: 0,
        encoders: &request.encoders,
    };
    plan.video = Some(encoded_video(info, &request.profile, encoding)?);
    plan.subtitles = drawn(media, plan.video.as_ref(), request);
    plan.adjustments = adjusted(plan.video.as_ref(), adjustments);
    plan.filters = filtered(media, plan.video.as_ref(), request.filters);
    Ok(())
}

/// How a clip that starts and ends exactly at its points re-encodes video
/// `stream`: at its own size, frame rate, depth and HDR, with `adjustments`
/// and `filters`. None where this computer has no hardware encoder that
/// keeps those.
pub(crate) fn for_a_clip(
    media: &MediaInfo,
    stream: usize,
    adjustments: Option<Adjustments>,
    filters: Filters,
    encoders: &Encoders,
) -> Option<Plan> {
    let info = media.video(stream)?;
    let profile = Profile {
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        max_size: None,
        max_bit_depth: 10,
        hdr: vec![Hdr::Hdr10, Hdr::Hlg],
        ..Profile::default()
    };
    let adjustments = adjustments_for(info, adjustments);
    let encoding = Encoding {
        stream,
        segments: Segments::Fmp4,
        adjustments: adjustments.as_ref(),
        filters,
        halved: 0,
        encoders,
    };
    let mut video = encoded_video(info, &profile, encoding).ok()?;
    if let VideoPlan::Encode {
        to,
        width,
        height,
        hdr,
        bit_rate,
        halved,
        ..
    } = &mut video
    {
        let read_as = adjustments.and_then(|adjustments| adjustments.colors);
        if hdr.is_none() && info.read_as(read_as).hdr.is_some() {
            return None;
        }
        // A file is not cut into HLS's segments, nor sent over a network.
        *halved = 0;
        *bit_rate = clip_bit_rate(
            video_bit_rate(*width, *height, info.frame_rate, *to),
            media.bit_rate,
        );
    }
    let filters = filtered(media, Some(&video), filters);
    Some(Plan {
        delivery: Delivery::Hls(Segments::Fmp4),
        video: Some(video),
        audio: None,
        subtitles: None,
        audio_delay: 0.0,
        effects: None,
        adjustments,
        tone: ToneMapping::default(),
        filters,
    })
}

/// The bits a second of a clip's video, where a cast's has `cast`: half as
/// many again as its `file`, as it's kept, and encoded twice then. More than
/// four times a cast's gain nothing that shows.
fn clip_bit_rate(cast: u64, file: Option<u64>) -> u64 {
    let rate = file.map_or(cast * 2, |rate| rate.saturating_mul(3) / 2);
    rate.clamp(MIN_RATE, cast * 4)
}

/// The boxes the lighter versions of a ladder fit their pictures in,
/// largest first, as Apple's HLS Authoring Specification has them (1.25),
/// and whether H.264 is made at that size: few devices decode it at 4K.
const LADDER: [((u32, u32), bool); 5] = [
    ((3840, 2160), false),
    ((2560, 1440), true),
    ((1920, 1080), true),
    ((1280, 720), true),
    ((960, 540), true),
];
/// The box a version at half the frame rate fits its picture in, for
/// devices that play 1080p only at 30 frames a second or less.
const HALF_RATE: (u32, u32) = (1920, 1080);
/// The frames a second above which a ladder has a version at half them.
const MAX_FULL_RATE: f64 = 30.0;

/// The fewest bits a second a version is re-encoded at to say that it's
/// lighter than the one before it.
const MIN_RATE: u64 = 300_000;

/// Lighter versions of the video `top` sends over HLS, for a player that
/// can't play it to pick from: fitted in each box of `LADDER` at its frame
/// rate, no more than 60, and in `HALF_RATE` at half a rate above 30,
/// each smaller than it or of a lower rate, and unlike the others. Each is
/// re-encoded in its codec, H.264 or HEVC, keeping its depth and HDR
/// where the device shows them, with what `request` asks done to its
/// picture, and goes with its sound and the subtitles it draws in. Each
/// says a lower bandwidth than the one before it, as players take the one
/// that says the most for the best. None where it's sent otherwise, or
/// this computer encodes no such version.
///
/// Of a stream from a network there's the one in `HALF_RATE` alone, which
/// nearly every device decodes. A player measures how fast segments come,
/// and takes a lighter version where that's slow. Theirs come as fast as
/// the stream does, so a lighter one comes no faster, and the player waits
/// as Plays reads the stream again for it.
pub(crate) fn ladder(media: &MediaInfo, request: &CastRequest, top: &Plan) -> Vec<Plan> {
    let Delivery::Hls(segments) = top.delivery else {
        return Vec::new();
    };
    let (stream, codec) = match top.video {
        Some(VideoPlan::Copy { stream, codec, .. }) => (stream, codec),
        Some(VideoPlan::Encode { stream, to, .. }) => (stream, to),
        None => return Vec::new(),
    };
    let Some(info) = media.video(stream) else {
        return Vec::new();
    };
    if !matches!(codec, VideoCodec::H264 | VideoCodec::Hevc) {
        return Vec::new();
    }
    let adjustments = adjustments_for(info, request.adjustments);
    let profile = &request.profile;
    // In its codec, as much of it as `within` holds, as `planned` has it.
    let version = |within: Option<(u32, u32)>, halved: u32| {
        let max_size = match (within, profile.max_size) {
            (Some(within), Some(most)) => Some((within.0.min(most.0), within.1.min(most.1))),
            (within, most) => within.or(most),
        };
        let profile = Profile {
            max_size,
            video: vec![codec],
            ..profile.clone()
        };
        let encoding = Encoding {
            stream,
            segments,
            adjustments: adjustments.as_ref(),
            filters: request.filters,
            halved,
            encoders: &request.encoders,
        };
        let video = Some(encoded_video(info, &profile, encoding).ok()?);
        Some(Plan {
            delivery: top.delivery,
            subtitles: top.subtitles.clone(),
            audio: top.audio.clone(),
            audio_delay: top.audio_delay,
            effects: top.effects,
            adjustments: adjusted(video.as_ref(), adjustments),
            tone: fitted_tone(media, video.as_ref(), adjustments, request.tone),
            filters: filtered(media, video.as_ref(), request.filters),
            video,
        })
    };
    // As large as it is, which no version is.
    let Some(whole) = version(None, 0) else {
        return Vec::new();
    };
    let pixels = |plan: &Plan| match plan.video {
        Some(VideoPlan::Encode { width, height, .. }) => u64::from(width) * u64::from(height),
        _ => 0,
    };
    let rate = |plan: &Plan| plan.frame_rate(media);
    let slower = |rate: Option<f64>, than: Option<f64>| {
        rate.zip(than).is_some_and(|(rate, than)| rate < than)
    };
    let fast = rate(&whole).is_some_and(|rate| rate > MAX_FULL_RATE + ABOUT_A_FRAME_RATE);
    let mut boxes: Vec<((u32, u32), u32)> = LADDER
        .iter()
        .filter(|(_, h264)| *h264 || codec == VideoCodec::Hevc)
        .map(|(within, _)| (*within, 0))
        .collect();
    if let Source::Stream { .. } = request.source {
        boxes = vec![(HALF_RATE, u32::from(fast))];
    } else if fast {
        let after = boxes.iter().position(|(within, _)| *within == HALF_RATE);
        boxes.insert(after.map_or(boxes.len(), |at| at + 1), (HALF_RATE, 1));
    }
    let mut versions: Vec<Plan> = Vec::new();
    for (within, halved) in boxes {
        let Some(mut version) = version(Some(within), halved) else {
            continue;
        };
        let lighter = pixels(&version) < pixels(&whole) || slower(rate(&version), rate(top));
        let another = versions
            .iter()
            .all(|other| (pixels(other), rate(other)) != (pixels(&version), rate(&version)));
        if lighter && another {
            let before = versions.last().unwrap_or(top).bandwidth(media);
            version.lighten(media, before / 10 * 9);
            versions.push(version);
        }
    }
    versions
}

/// The video re-encoded at the size it shows at, its adjustments done,
/// fitted to the screen of a device that stretches it to fill that, at
/// a bit rate for the frames it's sent as: halved while more than 60 a
/// second, and as often again as `encoding` asks.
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
        halved,
        encoders,
    } = encoding;
    let info = &*info.read_as(adjustments.and_then(|adjustments| adjustments.colors));
    let rate = info.frame_rate.map(|rate| {
        if by_field(info, filters) {
            rate * 2.0
        } else {
            rate
        }
    });
    // Halved only where the rate is known.
    let halved = rate.map_or(0, |rate| halvings(rate) + halved);
    let frame_rate = rate.map(|rate| halve(rate, halved));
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
        if let Some(encoder) = encoders.video(to, width, height, ten_bit) {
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
                halved,
            });
        }
    }
    Err(Error::NoEncoder)
}

fn plan_audio(
    media: &MediaInfo,
    stream: usize,
    request: &CastRequest,
    delivery: Delivery,
    changed: bool,
) -> Result<AudioPlan, Error> {
    let (profile, format) = (&request.profile, format(delivery));
    let info = media
        .audio(stream)
        .ok_or_else(|| Error::Unsupported(format!("stream {stream} isn't sound")))?;
    // A WAV's is always made anew, as PCM comes in many kinds.
    if !changed
        && profile.audio.contains(&info.codec)
        && info.channels <= profile.max_channels
        && format.carries_audio(info.codec)
        && format != Format::Wav
    {
        return Ok(AudioPlan::Copy {
            stream,
            codec: info.codec,
        });
    }
    // What this computer encodes: FLAC and PCM only for a stream of it.
    let encodes = |codec: AudioCodec| match format {
        Format::Flac => codec == AudioCodec::Flac,
        Format::Wav => codec == AudioCodec::Pcm,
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
    if to == AudioCodec::Pcm {
        let duration = media.duration.unwrap_or_default();
        let pcm = Pcm::fitting(channels, info.sample_rate, info.deep, duration)
            .ok_or_else(|| Error::Unsupported("the sound is too long for a WAV".into()))?;
        return Ok(AudioPlan::Encode {
            stream,
            from: info.codec,
            to,
            channels: pcm.channels,
            sample_rate: pcm.rate,
            bit_rate: pcm.bit_rate(),
        });
    }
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

/// The most frames a second HLS allows (Apple's HLS Authoring
/// Specification, 1.19).
const MAX_FRAME_RATE: f64 = 60.0;
/// How far past a frame rate a video's may be and still be taken as at
/// it: a file's average can be a little off.
const ABOUT_A_FRAME_RATE: f64 = 0.5;

/// How many times `rate` is halved to be no more than `MAX_FRAME_RATE`.
fn halvings(rate: f64) -> u32 {
    let mut halved = 0;
    let mut rate = rate;
    while rate.is_finite() && rate > MAX_FRAME_RATE + ABOUT_A_FRAME_RATE {
        rate /= 2.0;
        halved += 1;
    }
    halved
}

/// `rate` halved `times` times.
pub(crate) fn halve(rate: f64, times: u32) -> f64 {
    (0..times).fold(rate, |rate, _| rate / 2.0)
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
