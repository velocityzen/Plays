//! The video and audio formats that Plays opens.
//!
//! [`FORMATS`] lists the formats with their file extensions, and [`format_of`]
//! finds the format for an extension. [`STREAM_SCHEMES`] lists the URL schemes
//! for network streams.
//!
//! The operating system must know the formats too, so that it can offer Plays
//! for a file. The modules [`macos`] and [`linux`] create the necessary
//! descriptions. The program `file-types` writes them to files, together with
//! an icon for each format. It needs the feature `tool`, which is on by
//! default.
//!
//! # Examples
//!
//! ```
//! use file_types::{Kind, format_of};
//!
//! let format = format_of("MKV").expect("Plays opens Matroska files");
//! assert_eq!(format.name, "Matroska video");
//! assert_eq!(format.kind, Kind::Video);
//! assert_eq!(format.extension(), "mkv");
//! assert!(format_of("txt").is_none());
//! ```

#![forbid(unsafe_code)]

pub mod linux;
pub mod macos;

/// The URL schemes of the network streams that Plays opens, in lower case.
///
/// The list never contains a scheme for local files. Plays also uses it for
/// the URLs that another device sends, and such a URL must not open a file on
/// this computer.
pub const STREAM_SCHEMES: &[&str] = &[
    "http", "https", "rtmp", "rtmps", "rtmpe", "rtmpt", "rtmpte", "rtmpts", "rtsp", "rtsps", "rtp",
    "srt", "udp", "tcp", "mms", "mmsh", "mmst", "ftp",
];

/// Returns the names of all icons that `file-types write` creates, without the
/// extension `.svg`.
///
/// Each format that [is claimed](Format::is_claimed) has an icon with the name
/// of its first extension. The last two names are `video` and `audio`, for the
/// icons without a label.
pub fn icon_names() -> Vec<&'static str> {
    FORMATS
        .iter()
        .filter(|format| format.is_claimed())
        .map(Format::extension)
        .chain([Kind::Video.name(), Kind::Audio.name()])
        .collect()
}

/// The kind of media in a format. It selects the picture on the icon.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Video, with or without audio.
    Video,
    /// Only audio.
    Audio,
}

impl Kind {
    /// Returns `video` or `audio`, which is also the name of the icon without
    /// a label.
    pub fn name(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }
}

/// The type identifier of a format on macOS.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MacType {
    /// An identifier that macOS defines.
    System(&'static str),
    /// An identifier that Plays declares, because macOS does not always know
    /// it. If macOS or another app also declares it, that declaration is used.
    Declared(&'static str),
}

impl MacType {
    /// Returns the identifier, such as `public.mpeg-4`.
    pub fn id(self) -> &'static str {
        match self {
            Self::System(id) | Self::Declared(id) => id,
        }
    }
}

/// A file format that Plays opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Format {
    /// The file extensions in lower case, without the dot. The first one is on
    /// the icon.
    pub extensions: &'static [&'static str],
    /// Whether the files contain video or only audio.
    pub kind: Kind,
    /// The name of the format, as Finder shows it.
    pub name: &'static str,
    /// The MIME types of the format on Linux.
    ///
    /// The names are those of the database `shared-mime-info`, with the names
    /// of its older versions at the end. The list is empty if Linux does not
    /// offer Plays for this format.
    pub mime: &'static [&'static str],
    /// The type identifier on macOS, or `None` if macOS does not offer Plays
    /// for this format.
    pub mac: Option<MacType>,
}

impl Format {
    /// Returns the extension on the icon, which is also the name of the icon
    /// file.
    pub fn extension(&self) -> &'static str {
        self.extensions[0]
    }

    /// Returns `true` if macOS or Linux offers Plays for files of this format.
    ///
    /// Only these formats have an icon. Plays also finds files of the other
    /// formats when it opens a folder.
    pub fn is_claimed(&self) -> bool {
        !self.mime.is_empty() || self.mac.is_some()
    }
}

/// Returns the format for a file extension without the dot, or `None` if Plays
/// does not know it.
///
/// Upper and lower case make no difference.
pub fn format_of(extension: &str) -> Option<&'static Format> {
    FORMATS.iter().find(|format| {
        format
            .extensions
            .iter()
            .any(|known| known.eq_ignore_ascii_case(extension))
    })
}

/// All formats that Plays opens. The video formats come first, then the audio
/// formats.
///
/// When Plays opens a folder, it shows the files of these formats. It also
/// selects the previous and the next file from them.
pub const FORMATS: &[Format] = &[
    video(&["3gp"], "3GPP video", &["video/3gpp"], sys("public.3gpp")),
    video(
        &["avi"],
        "AVI video",
        &["video/vnd.avi", "video/x-msvideo"],
        sys("public.avi"),
    ),
    video(
        &["flv"],
        "Flash video",
        &["video/x-flv"],
        ours("com.adobe.flash.video"),
    ),
    // Plays reads it, but it's an image, and Plays claims none.
    video(&["gif"], "GIF image", &[], None),
    // Typed video/mp2t on Linux, as .ts files are.
    video(
        &["m2ts", "mts"],
        "AVCHD video",
        &[],
        sys("public.avchd-mpeg-2-transport-stream"),
    ),
    // Typed video/mp4 on Linux now; video/x-m4v before.
    video(
        &["m4v"],
        "MPEG-4 video",
        &["video/x-m4v"],
        sys("com.apple.m4v-video"),
    ),
    video(
        &["mkv"],
        "Matroska video",
        &["video/x-matroska"],
        ours("org.matroska.mkv"),
    ),
    video(
        &["mov"],
        "QuickTime movie",
        &["video/quicktime"],
        sys("com.apple.quicktime-movie"),
    ),
    video(
        &["mp4"],
        "MPEG-4 video",
        &["video/mp4"],
        sys("public.mpeg-4"),
    ),
    video(
        &["mpg", "mpeg"],
        "MPEG video",
        &["video/mpeg"],
        sys("public.mpeg"),
    ),
    video(
        &["mxf"],
        "MXF video",
        &["application/mxf"],
        ours("org.smpte.mxf"),
    ),
    video(
        &["ogv"],
        "Ogg video",
        &["video/ogg", "video/x-theora+ogg"],
        ours("org.xiph.ogv"),
    ),
    video(
        &["ts"],
        "MPEG transport stream",
        &["video/mp2t"],
        sys("public.mpeg-2-transport-stream"),
    ),
    // Typed video/mpeg on Linux; no type on macOS.
    video(&["vob"], "DVD video", &[], None),
    video(
        &["webm"],
        "WebM video",
        &["video/webm"],
        ours("org.webmproject.webm"),
    ),
    video(
        &["wmv"],
        "Windows Media video",
        &["video/x-ms-wmv"],
        ours("com.microsoft.windows-media-wmv"),
    ),
    audio(
        &["aac"],
        "AAC audio",
        &["audio/aac"],
        sys("public.aac-audio"),
    ),
    audio(
        &["aiff", "aif"],
        "AIFF audio",
        &["audio/x-aiff"],
        sys("public.aiff-audio"),
    ),
    // ALAC is usually in .m4a; neither system has a type for .alac.
    audio(&["alac"], "ALAC audio", &[], None),
    audio(
        &["ape"],
        "Monkey's Audio",
        &["audio/x-ape"],
        ours("com.monkeysaudio.ape"),
    ),
    audio(
        &["flac"],
        "FLAC audio",
        &["audio/flac", "audio/x-flac"],
        ours("org.xiph.flac"),
    ),
    audio(
        &["m4a"],
        "MPEG-4 audio",
        &["audio/mp4"],
        sys("com.apple.m4a-audio"),
    ),
    audio(
        &["m4b"],
        "MPEG-4 audiobook",
        &["audio/x-m4b"],
        sys("com.apple.protected-mpeg-4-audio-b"),
    ),
    audio(
        &["mka"],
        "Matroska audio",
        &["audio/x-matroska"],
        ours("org.matroska.mka"),
    ),
    audio(&["mp2"], "MP2 audio", &["audio/mp2"], sys("public.mp2")),
    audio(&["mp3"], "MP3 audio", &["audio/mpeg"], sys("public.mp3")),
    // Linux types an Ogg file by what's in it.
    audio(
        &["ogg", "oga"],
        "Ogg audio",
        &[
            "audio/ogg",
            "audio/x-vorbis+ogg",
            "audio/x-flac+ogg",
            "audio/x-speex+ogg",
        ],
        ours("org.xiph.ogg-audio"),
    ),
    audio(
        &["opus"],
        "Opus audio",
        &["audio/x-opus+ogg"],
        ours("org.xiph.opus"),
    ),
    audio(
        &["wav"],
        "WAVE audio",
        &["audio/vnd.wave", "audio/x-wav"],
        sys("com.microsoft.waveform-audio"),
    ),
    audio(
        &["weba"],
        "WebM audio",
        &["audio/webm"],
        ours("org.webmproject.weba"),
    ),
    audio(
        &["wma"],
        "Windows Media audio",
        &["audio/x-ms-wma"],
        ours("com.microsoft.windows-media-wma"),
    ),
    audio(
        &["wv"],
        "WavPack audio",
        &["audio/x-wavpack"],
        ours("com.wavpack.wv"),
    ),
];

const fn video(
    extensions: &'static [&'static str],
    name: &'static str,
    mime: &'static [&'static str],
    mac: Option<MacType>,
) -> Format {
    Format {
        extensions,
        kind: Kind::Video,
        name,
        mime,
        mac,
    }
}

const fn audio(
    extensions: &'static [&'static str],
    name: &'static str,
    mime: &'static [&'static str],
    mac: Option<MacType>,
) -> Format {
    Format {
        kind: Kind::Audio,
        ..video(extensions, name, mime, mac)
    }
}

const fn sys(id: &'static str) -> Option<MacType> {
    Some(MacType::System(id))
}

const fn ours(id: &'static str) -> Option<MacType> {
    Some(MacType::Declared(id))
}

#[cfg(test)]
#[path = "tests/file_types.rs"]
mod tests;
