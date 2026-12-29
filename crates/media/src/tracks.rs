//! The tracks of a file that the user can select, and the names to show for
//! them.
//!
//! A track is a video, audio or subtitle stream of the file. It can also come
//! from another file, such as a subtitle file next to the video.

use std::ffi::CStr;
use std::path::PathBuf;

use decoders::subtitles::demuxed_of;
use ffmpeg::format::stream::{Disposition, Stream};
use ffmpeg::media;
use ffmpeg_next as ffmpeg;

use ffmpeg_safe::DolbyVision;
use subtitles::captions::Kind;

use super::loudness;

/// The kind of a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrackKind {
    /// Video.
    Video,
    /// Sound.
    Audio,
    /// Subtitles.
    Subtitle,
}

/// A stream in a separate file that a track plays from, such as a subtitle
/// file next to the video.
#[derive(Clone, Debug, PartialEq)]
pub struct FileStream {
    /// The path of the file.
    pub path: PathBuf,
    /// The index of the stream in that file.
    pub stream: usize,
}

/// A track that the user can select.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// The index of the track. For a stream of the file, this is the index of
    /// the stream. Tracks from other files have the numbers after the streams.
    pub index: usize,
    /// The kind of the track.
    pub kind: TrackKind,
    /// The language as it is written in the file, usually an ISO 639-2 code
    /// such as `eng`.
    pub language: Option<String>,
    /// The title of the track.
    pub title: Option<String>,
    /// The short name of the codec from FFmpeg, such as `eac3` or `subrip`.
    pub codec: String,
    /// The size of the video or the channels of the sound, as text to show to
    /// the user.
    pub format: Option<String>,
    /// Whether the file marks the track as a default track.
    pub default: bool,
    /// Whether the file marks the track as forced. Forced subtitles must
    /// always show, for example for foreign lines.
    pub forced: bool,
    /// Whether the file marks the track as made for people with a hearing
    /// impairment.
    pub hearing_impaired: bool,
    /// The separate file that the track plays from. `None` for a stream of the
    /// file itself.
    pub file: Option<FileStream>,
    /// The loudness of the sound in LUFS, as the tags of the file state it or
    /// as it was measured ([`loudness`](crate::loudness)). `None` if it is not
    /// known, and for other kinds of tracks.
    pub loudness: Option<f32>,
    /// The class of the paragraphs that the track shows, if a SAMI file has
    /// several classes. A class is usually one language.
    pub class: Option<String>,
    /// The source of captions that are stored inside the video: the index of
    /// the video stream, and the kind of the captions. `None` for other
    /// tracks.
    pub captions: Option<(usize, Kind)>,
}

impl Track {
    /// Creates a track from a stream of a file.
    ///
    /// Returns `None` if the stream cannot be played as a track. These are
    /// cover art, the enhancement layer of Dolby Vision, and a stream without
    /// a decoder.
    pub fn of(stream: &Stream) -> Option<Self> {
        let parameters = stream.parameters();
        let disposition = stream.disposition();
        let kind = match parameters.medium() {
            media::Type::Video
                if !disposition.contains(Disposition::ATTACHED_PIC)
                    && !DolbyVision::of(&parameters).is_some_and(DolbyVision::is_layer_only) =>
            {
                TrackKind::Video
            }
            media::Type::Audio => TrackKind::Audio,
            _ if ffmpeg_safe::is_subtitles(&parameters) => TrackKind::Subtitle,
            _ => return None,
        };
        let demuxed = (kind == TrackKind::Subtitle)
            .then(|| demuxed_of(&parameters))
            .flatten();
        if demuxed.is_none() {
            ffmpeg::decoder::find(parameters.id())?;
        }
        let metadata = stream.metadata();
        let tag = |key: &CStr| ffmpeg_safe::tag(&metadata, key);
        // SAFETY: the parameters belong to the stream, which outlives this
        // call. Read through the pointer, never a reference: a file can hold
        // numbers their Rust enums have no variant for.
        let (width, height, channels) = unsafe {
            let raw = parameters.as_ptr();
            ((*raw).width, (*raw).height, (*raw).ch_layout.nb_channels)
        };
        let format = match kind {
            TrackKind::Video if width > 0 && height > 0 => Some(format!("{width}×{height}")),
            TrackKind::Audio => channels_name(channels),
            _ => None,
        };
        Some(Self {
            index: stream.index(),
            kind,
            language: ffmpeg_safe::language(&metadata),
            title: tag(c"title"),
            codec: demuxed
                .map_or_else(|| parameters.id().name(), |demuxed| demuxed.codec())
                .to_owned(),
            format,
            default: disposition.contains(Disposition::DEFAULT),
            forced: disposition.contains(Disposition::FORCED),
            hearing_impaired: disposition.contains(Disposition::HEARING_IMPAIRED),
            file: None,
            loudness: (kind == TrackKind::Audio)
                .then(|| loudness::tagged(tag))
                .flatten(),
            class: None,
            captions: None,
        })
    }

    /// Creates a track with this `index` for the captions inside the video
    /// stream with the index `video`.
    pub fn captions(index: usize, video: usize, kind: Kind) -> Self {
        let (title, codec) = match kind {
            Kind::Cea608 => ("Closed captions", "eia_608"),
            Kind::Cea708 => ("Closed captions (CEA-708)", "cea_708"),
        };
        Self {
            index,
            kind: TrackKind::Subtitle,
            language: None,
            title: Some(title.into()),
            codec: codec.into(),
            format: None,
            default: false,
            forced: false,
            hearing_impaired: false,
            file: None,
            loudness: None,
            class: None,
            captions: Some((video, kind)),
        }
    }

    /// Creates the only track of a TTML subtitle file, with the language that
    /// the file states. FFmpeg cannot read such a file, so there is no stream
    /// to create it from.
    pub fn ttml(language: Option<String>) -> Self {
        Self {
            index: 0,
            kind: TrackKind::Subtitle,
            language,
            title: None,
            codec: "ttml".into(),
            format: None,
            default: false,
            forced: false,
            hearing_impaired: false,
            file: None,
            loudness: None,
            class: None,
            captions: None,
        }
    }

    /// Returns the name of the track for a menu: its language and its title.
    ///
    /// `number` is the number of the track among the tracks of its kind. The
    /// first track has the number 1. The name contains the number if the track
    /// has no language and no title. Forced tracks get the ending "(Forced)",
    /// and tracks for people with a hearing impairment get "(SDH)".
    pub fn label(&self, number: usize) -> String {
        let language = self.language.as_deref().map(language_name);
        let mut label = match (&language, &self.title) {
            (Some(language), Some(title)) if !title.eq_ignore_ascii_case(language) => {
                format!("{language} – {title}")
            }
            (Some(language), _) => language.clone(),
            (None, Some(title)) => title.clone(),
            (None, None) => format!("Track {number}"),
        };
        let named = label.to_lowercase();
        if self.forced && !named.contains("forced") {
            label.push_str(" (Forced)");
        }
        if self.hearing_impaired && !named.contains("sdh") && !named.contains("hearing") {
            label.push_str(" (SDH)");
        }
        label
    }

    /// Returns `true` for a subtitle track that contains text and not bitmaps.
    pub fn is_text(&self) -> bool {
        ffmpeg_safe::CodecDescription::named(&self.codec).text
    }

    /// Returns `true` for a subtitle track whose forced events can be shown
    /// alone. These are the bitmap formats PGS and VobSub.
    pub fn marks_forced(&self) -> bool {
        self.kind == TrackKind::Subtitle
            && matches!(self.codec.as_str(), "hdmv_pgs_subtitle" | "dvd_subtitle")
    }

    /// Returns the codec and the format as text to show to the user, such as
    /// "E-AC-3 · 5.1". For a track from a separate file, it ends with
    /// "External".
    pub fn detail(&self) -> String {
        let mut parts = vec![codec_display_name(&self.codec)];
        parts.extend(self.format.clone());
        if self.file.is_some() {
            parts.push("External".to_owned());
        }
        parts.join(" · ")
    }
}

fn channels_name(channels: i32) -> Option<String> {
    Some(match channels {
        ..=0 => return None,
        1 => "Mono".to_owned(),
        2 => "Stereo".to_owned(),
        6 => "5.1".to_owned(),
        8 => "7.1".to_owned(),
        n => format!("{n} channels"),
    })
}

/// Returns the usual name of a codec, such as "E-AC-3" for the FFmpeg name
/// `eac3`.
pub fn codec_display_name(codec: &str) -> String {
    let name = match codec {
        "h264" => "H.264",
        "hevc" => "HEVC",
        "av1" => "AV1",
        "vp8" => "VP8",
        "vp9" => "VP9",
        "mpeg2video" => "MPEG-2",
        "mpeg4" => "MPEG-4",
        "prores" => "ProRes",
        "aac" => "AAC",
        "ac3" => "AC-3",
        "eac3" => "E-AC-3",
        "truehd" => "TrueHD",
        "mlp" => "MLP",
        "dts" => "DTS",
        "flac" => "FLAC",
        "alac" => "ALAC",
        "opus" => "Opus",
        "vorbis" => "Vorbis",
        "mp2" => "MP2",
        "mp3" => "MP3",
        "subrip" | "srt" => "SRT",
        "ass" | "ssa" => "ASS",
        "webvtt" => "WebVTT",
        "mov_text" => "Timed Text",
        "text" => "Text",
        "hdmv_pgs_subtitle" => "PGS",
        "dvd_subtitle" => "VobSub",
        "dvb_subtitle" => "DVB",
        "eia_608" => "CEA-608",
        "realtext" => "RealText",
        "jacosub" => "JACOsub",
        "rawvideo" => "Uncompressed",
        other if other.starts_with("pcm_") => "PCM",
        other if other.starts_with("adpcm_") => "ADPCM",
        other => return other.to_uppercase(),
    };
    name.to_owned()
}

/// Language codes (ISO 639-2, both forms, and 639-1) and their English names.
const LANGUAGES: &[(&[&str], &str)] = &[
    (&["eng", "en"], "English"),
    (&["fre", "fra", "fr"], "French"),
    (&["ger", "deu", "de"], "German"),
    (&["spa", "es"], "Spanish"),
    (&["ita", "it"], "Italian"),
    (&["por", "pt"], "Portuguese"),
    (&["rus", "ru"], "Russian"),
    (&["jpn", "ja"], "Japanese"),
    (&["chi", "zho", "zh"], "Chinese"),
    (&["cmn"], "Mandarin"),
    (&["yue"], "Cantonese"),
    (&["kor", "ko"], "Korean"),
    (&["ara", "ar"], "Arabic"),
    (&["heb", "he"], "Hebrew"),
    (&["hin", "hi"], "Hindi"),
    (&["dut", "nld", "nl"], "Dutch"),
    (&["swe", "sv"], "Swedish"),
    (&["nor", "no"], "Norwegian"),
    (&["nob", "nb"], "Norwegian Bokmål"),
    (&["nno", "nn"], "Norwegian Nynorsk"),
    (&["dan", "da"], "Danish"),
    (&["fin", "fi"], "Finnish"),
    (&["ice", "isl", "is"], "Icelandic"),
    (&["pol", "pl"], "Polish"),
    (&["cze", "ces", "cs"], "Czech"),
    (&["slo", "slk", "sk"], "Slovak"),
    (&["hun", "hu"], "Hungarian"),
    (&["rum", "ron", "ro"], "Romanian"),
    (&["gre", "ell", "el"], "Greek"),
    (&["tur", "tr"], "Turkish"),
    (&["ukr", "uk"], "Ukrainian"),
    (&["bul", "bg"], "Bulgarian"),
    (&["hrv", "hr"], "Croatian"),
    (&["srp", "sr"], "Serbian"),
    (&["bos", "bs"], "Bosnian"),
    (&["slv", "sl"], "Slovenian"),
    (&["mac", "mkd", "mk"], "Macedonian"),
    (&["alb", "sqi", "sq"], "Albanian"),
    (&["est", "et"], "Estonian"),
    (&["lav", "lv"], "Latvian"),
    (&["lit", "lt"], "Lithuanian"),
    (&["tha", "th"], "Thai"),
    (&["vie", "vi"], "Vietnamese"),
    (&["ind", "id"], "Indonesian"),
    (&["may", "msa", "ms"], "Malay"),
    (&["fil"], "Filipino"),
    (&["tgl", "tl"], "Tagalog"),
    (&["per", "fas", "fa"], "Persian"),
    (&["urd", "ur"], "Urdu"),
    (&["ben", "bn"], "Bengali"),
    (&["tam", "ta"], "Tamil"),
    (&["tel", "te"], "Telugu"),
    (&["mar", "mr"], "Marathi"),
    (&["kan", "kn"], "Kannada"),
    (&["mal", "ml"], "Malayalam"),
    (&["pan", "pa"], "Punjabi"),
    (&["guj", "gu"], "Gujarati"),
    (&["cat", "ca"], "Catalan"),
    (&["baq", "eus", "eu"], "Basque"),
    (&["glg", "gl"], "Galician"),
    (&["wel", "cym", "cy"], "Welsh"),
    (&["gle", "ga"], "Irish"),
    (&["lat", "la"], "Latin"),
    (&["afr", "af"], "Afrikaans"),
    (&["swa", "sw"], "Swahili"),
    (&["geo", "kat", "ka"], "Georgian"),
    (&["arm", "hye", "hy"], "Armenian"),
    (&["aze", "az"], "Azerbaijani"),
    (&["kaz", "kk"], "Kazakh"),
    (&["mul"], "Multiple languages"),
];

/// Returns the English name of a language code from ISO 639-1 or ISO 639-2.
///
/// A region is added to the name, as in "Portuguese (BR)" for `pt-BR`. A code
/// that is not known is returned as it is.
pub fn language_name(code: &str) -> String {
    let name = |code: &str| {
        let lower = code.to_ascii_lowercase();
        LANGUAGES
            .iter()
            .find(|(codes, _)| codes.contains(&lower.as_str()))
            .map(|(_, name)| *name)
    };
    if let Some(name) = name(code) {
        return name.to_owned();
    }
    match code.split_once(['-', '_']) {
        Some((base, region)) if !region.is_empty() => match name(base) {
            Some(name) => format!("{name} ({region})"),
            None => code.to_owned(),
        },
        _ => code.to_owned(),
    }
}

/// Returns the BCP 47 tag of a language code, as web pages and cast devices
/// expect it.
///
/// It uses the two letters of ISO 639-1 if the language has them. Otherwise it
/// returns the code in lower case. A region after the code stays as it is.
pub fn language_tag(code: &str) -> String {
    let (base, region) = match code.split_once(['-', '_']) {
        Some((base, region)) if !region.is_empty() => (base, Some(region)),
        _ => (code, None),
    };
    let lower = base.to_ascii_lowercase();
    let base = LANGUAGES
        .iter()
        .find(|(codes, _)| codes.contains(&lower.as_str()))
        .and_then(|(codes, _)| codes.iter().find(|code| code.len() == 2))
        .map_or(lower.as_str(), |code| code);
    match region {
        Some(region) => format!("{base}-{region}"),
        None => base.to_owned(),
    }
}

/// Returns the language code for a word that is a known code or the English
/// name of a language.
///
/// A code is returned in lower case and in the form that it has. A name such as
/// "english" becomes the ISO 639-2 code. Use [`canonical_language_code`] to get
/// the same code for each form.
pub fn language_code(word: &str) -> Option<String> {
    let lower = word.to_ascii_lowercase();
    LANGUAGES.iter().find_map(|(codes, name)| {
        if codes.contains(&lower.as_str()) {
            Some(lower.clone())
        } else if name.eq_ignore_ascii_case(word) {
            Some(codes[0].to_owned())
        } else {
            None
        }
    })
}

/// Returns the ISO 639-2 code for a word that is a known code or the English
/// name of a language.
///
/// The result is the same for each form. For example, it is `eng` for `en`,
/// `eng` and "English". Returns `None` for a word that is not known.
pub fn canonical_language_code(word: &str) -> Option<&'static str> {
    let lower = word.to_ascii_lowercase();
    LANGUAGES
        .iter()
        .find(|(codes, name)| codes.contains(&lower.as_str()) || name.eq_ignore_ascii_case(word))
        .map(|(codes, _)| codes[0])
}

/// Returns every known language as its ISO 639-2 code and its English name,
/// sorted by name. The code `mul` for multiple languages is not in the list.
pub fn languages() -> Vec<(&'static str, &'static str)> {
    let mut all: Vec<_> = LANGUAGES
        .iter()
        .filter(|(codes, _)| codes[0] != "mul")
        .map(|(codes, name)| (codes[0], *name))
        .collect();
    all.sort_by_key(|(_, name)| *name);
    all
}

/// Returns `true` if two codes mean the same language in any form. The region
/// is ignored, so `eng`, `en` and `en-GB` are the same.
pub fn same_language(a: &str, b: &str) -> bool {
    let base = |code: &str| {
        let tag = language_tag(code);
        tag.split('-').next().unwrap_or_default().to_owned()
    };
    base(a) == base(b)
}

#[cfg(test)]
#[path = "tests/tracks.rs"]
mod tests;
