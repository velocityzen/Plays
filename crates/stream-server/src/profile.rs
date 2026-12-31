//! The capabilities of a device: containers, codecs, picture sizes and HDR
//! formats.

/// A container format of a file or a stream.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Container {
    /// MP4, and the related formats such as MOV and M4A.
    Mp4,
    /// Matroska (MKV).
    Matroska,
    /// WebM.
    WebM,
    /// An MPEG transport stream (MPEG-TS).
    MpegTs,
    /// AVI.
    Avi,
    /// MP3.
    Mp3,
    /// A plain AAC stream with ADTS headers.
    Aac,
    /// FLAC.
    Flac,
    /// Ogg.
    Ogg,
    /// WAV.
    Wav,
    /// An HLS playlist.
    Hls,
    /// Any other container.
    Other,
}

/// A video codec.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum VideoCodec {
    /// H.264, also called AVC.
    H264,
    /// HEVC, also called H.265.
    Hevc,
    /// VP8.
    Vp8,
    /// VP9.
    Vp9,
    /// AV1.
    Av1,
    /// MPEG-2 video.
    Mpeg2,
    /// Apple ProRes of this kind.
    ProRes(decoders::ProRes),
    /// Any other video codec.
    Other,
}

/// An audio codec.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum AudioCodec {
    /// AAC.
    Aac,
    /// AC-3, also called Dolby Digital.
    Ac3,
    /// E-AC-3, also called Dolby Digital Plus.
    Eac3,
    /// MP3.
    Mp3,
    /// Opus.
    Opus,
    /// Vorbis.
    Vorbis,
    /// FLAC.
    Flac,
    /// Apple Lossless (ALAC).
    Alac,
    /// Uncompressed samples (PCM).
    Pcm,
    /// Any other audio codec.
    Other,
}

/// A high dynamic range (HDR) format.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Hdr {
    /// HDR10, which uses the PQ brightness curve.
    Hdr10,
    /// HLG (hybrid log-gamma).
    Hlg,
    /// Dolby Vision.
    DolbyVision,
}

/// The format of the segments in an HLS playlist.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Segments {
    /// Fragmented MP4 (CMAF), which Apple players need for HEVC and HDR.
    Fmp4,
    /// MPEG-TS, which older players support.
    Ts,
}

/// The capabilities of a device.
///
/// The server uses them to choose how it sends the media. The default is
/// correct for almost all TVs and streaming sticks.
#[derive(Clone, PartialEq, Debug)]
pub struct Profile {
    /// The containers that the device plays as files.
    pub files: Vec<Container>,
    /// The format of the HLS segments that the device plays, or `None` if it
    /// does not play HLS.
    pub hls: Option<Segments>,
    /// Whether the HLS playlist lists the subtitles.
    ///
    /// Set this to `false` for a device that gets the subtitles beside the
    /// media, such as a Chromecast. Otherwise it can show the subtitles twice.
    pub hls_subtitles: bool,
    /// Whether the device shows text subtitles, from the playlist or beside
    /// the media.
    ///
    /// If `false`, the server draws them into the video. This needs
    /// [`CastRequest::text`](crate::CastRequest::text).
    pub text_subtitles: bool,
    /// Whether the device shows subtitles beside a file that it plays without
    /// changes.
    ///
    /// If `false`, media with subtitles goes to the device repackaged, not as
    /// a file. An AirPlay TV needs this, because it takes subtitles only from
    /// an HLS playlist.
    pub subtitles_beside: bool,
    /// Whether the device plays one continuous MPEG-TS stream, as DLNA TVs do.
    pub stream: bool,
    /// The containers in which the device plays a continuous stream of sound.
    ///
    /// The server can make AAC, FLAC and WAV, and it ignores other containers.
    /// It chooses the first one that can carry the sound without re-encoding,
    /// or else the first one in the list. A WAV file starts with its length,
    /// so the server does not use it for sound without an end.
    ///
    /// The server uses this list only for sound without video, for a device
    /// that plays neither HLS nor an MPEG-TS stream.
    pub sound_stream: Vec<Container>,
    /// Whether the device can fetch an HTTP or HTTPS URL itself.
    ///
    /// If `true`, a stream that the device can play goes to it as its own URL.
    /// If that URL has a user name or a password, or if the stream has a
    /// certificate, the server sends the stream instead.
    pub fetches_urls: bool,
    /// The video codecs that the device decodes, with the preferred codec
    /// first.
    ///
    /// The server re-encodes only to H.264 and HEVC. For HDR and 10-bit video
    /// it prefers HEVC, if the device decodes 10 bits.
    pub video: Vec<VideoCodec>,
    /// The audio codecs that the device decodes, with the preferred codec
    /// first.
    ///
    /// The server re-encodes to the first codec that it can encode.
    pub audio: Vec<AudioCodec>,
    /// The width and height in pixels of the largest picture that the device
    /// shows.
    ///
    /// `None` if there is no limit.
    pub max_size: Option<(u32, u32)>,
    /// The largest number of bits for each color sample that the device
    /// decodes, 8 or 10.
    pub max_bit_depth: u8,
    /// The HDR formats that the device shows.
    ///
    /// If the list is empty, the device shows only SDR.
    pub hdr: Vec<Hdr>,
    /// The Dolby Vision profiles that the device shows, or `None` if it shows
    /// all of them.
    ///
    /// This has an effect only if [`hdr`](Self::hdr) contains
    /// [`Hdr::DolbyVision`].
    pub dolby_vision: Option<Vec<u8>>,
    /// Whether the device plays a file whose pictures can carry the parameter
    /// sets.
    ///
    /// See [`VideoInfo::in_band`](crate::VideoInfo::in_band). If `false`, the
    /// server repackages such a file, because Apple players show no picture
    /// for it.
    pub in_band: bool,
    /// The largest number of audio channels that the device plays.
    pub max_channels: u16,
    /// The aspect ratio of the screen, for a device that stretches every
    /// picture to fill it.
    ///
    /// The value is the width divided by the height. The server re-encodes
    /// video of another shape, and adds black borders. `None` for a device
    /// that keeps the shape of the picture.
    pub fills: Option<f64>,
    /// Whether the device is a complete media player, for example another copy
    /// of Plays.
    ///
    /// The server sends the file as it is, or gives the player the URL of the
    /// stream. If the stream has a certificate, the server fetches it and
    /// sends it as it is. The player chooses the streams itself. It also
    /// applies the subtitles, the sound delay and the picture adjustments. A
    /// file goes over TLS, see
    /// [`Cast::certificate_of`](crate::Cast::certificate_of).
    pub is_player: bool,
    /// Whether the server sends every file as it is, without a comparison with
    /// this profile.
    ///
    /// For a stream, the device gets its URL. The server still follows the
    /// rest of the profile in these cases:
    ///
    /// - The request picks no sound, or not the default sound.
    /// - The stream is an HLS playlist.
    /// - The URL has a user name or a password.
    /// - The stream has a certificate.
    ///
    /// If the device refuses the media, add the cast again with this field set
    /// to `false`.
    pub sends_as_is: bool,
}

/// The width and height of a Full HD (1080p) picture, in pixels.
pub const FULL_HD: (u32, u32) = (1920, 1080);
/// The width and height of a 4K UHD (2160p) picture, in pixels.
pub const UHD: (u32, u32) = (3840, 2160);

impl Default for Profile {
    /// Returns the capabilities that almost all TVs and streaming sticks have.
    ///
    /// These are H.264 video up to 1080p and stereo AAC sound. The device
    /// plays them in MP4 files, and in HLS with MPEG-TS segments.
    fn default() -> Self {
        Self {
            files: vec![Container::Mp4],
            hls: Some(Segments::Ts),
            hls_subtitles: true,
            text_subtitles: true,
            subtitles_beside: true,
            stream: false,
            sound_stream: Vec::new(),
            fetches_urls: true,
            video: vec![VideoCodec::H264],
            audio: vec![AudioCodec::Aac],
            max_size: Some(FULL_HD),
            max_bit_depth: 8,
            hdr: Vec::new(),
            dolby_vision: None,
            in_band: true,
            max_channels: 2,
            fills: None,
            is_player: false,
            sends_as_is: false,
        }
    }
}

impl Profile {
    /// Returns the profile of a complete media player, which gets all media as
    /// it is.
    ///
    /// Its `is_player` field is `true`, and the other fields have their
    /// defaults.
    pub fn player() -> Self {
        Self {
            is_player: true,
            ..Self::default()
        }
    }
}

impl Container {
    /// Returns the MIME type of a file in this container.
    ///
    /// `has_video` selects the `video/` or the `audio/` type for MP4, Matroska
    /// and WebM.
    pub fn mime(self, has_video: bool) -> &'static str {
        match (self, has_video) {
            (Self::Mp4, true) => "video/mp4",
            (Self::Mp4, false) => "audio/mp4",
            (Self::Matroska, true) => "video/x-matroska",
            (Self::Matroska, false) => "audio/x-matroska",
            (Self::WebM, true) => "video/webm",
            (Self::WebM, false) => "audio/webm",
            (Self::MpegTs, _) => "video/mp2t",
            (Self::Avi, _) => "video/x-msvideo",
            (Self::Mp3, _) => "audio/mpeg",
            (Self::Aac, _) => "audio/aac",
            (Self::Flac, _) => "audio/flac",
            (Self::Ogg, _) => "audio/ogg",
            (Self::Wav, _) => "audio/wav",
            (Self::Hls, _) => HLS_MIME,
            (Self::Other, _) => "application/octet-stream",
        }
    }
}

pub(crate) const HLS_MIME: &str = "application/vnd.apple.mpegurl";

impl Segments {
    /// Whether segments of this kind can carry the video codec as it is.
    pub(crate) fn carries_video(self, codec: VideoCodec) -> bool {
        match self {
            Self::Fmp4 => matches!(
                codec,
                VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Av1 | VideoCodec::Vp9
            ),
            Self::Ts => matches!(
                codec,
                VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Mpeg2
            ),
        }
    }

    /// Whether segments of this kind can carry the audio codec as it is.
    pub(crate) fn carries_audio(self, codec: AudioCodec) -> bool {
        match self {
            Self::Fmp4 => matches!(
                codec,
                AudioCodec::Aac
                    | AudioCodec::Ac3
                    | AudioCodec::Eac3
                    | AudioCodec::Mp3
                    | AudioCodec::Opus
                    | AudioCodec::Flac
                    | AudioCodec::Alac
            ),
            Self::Ts => matches!(
                codec,
                AudioCodec::Aac | AudioCodec::Ac3 | AudioCodec::Eac3 | AudioCodec::Mp3
            ),
        }
    }
}
