//! What Spotlight stores about a file, as text and numbers.
//!
//! macOS defines attributes such as the dimensions, and it formats them itself.
//! The others belong to Plays. `resources/macos/schema.xml` lists all of them.

use media::details::Enhancement;
use media::probe::{AudioProbe, Kind, Probe, StreamProbe, VideoProbe};
use media::tracks::{codec_display_name, language_name};
use media::units::{bit_rate, decimals};

/// The value of an attribute.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A number.
    Number(f64),
    /// A text, which can have several lines.
    Text(String),
    /// Several texts, which can be searched one by one.
    Texts(Vec<String>),
}

/// An attribute, by its name in the schema, and its value.
pub type Attribute = (&'static str, Value);

/// Returns the attributes of a file.
///
/// Attributes that the file says nothing about are left out.
pub fn attributes(probe: &Probe) -> Vec<Attribute> {
    let mut found: Vec<Attribute> = Vec::new();
    let title = probe
        .tags
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("title"))
        .map(|(_, title)| title.trim());
    if let Some(title) = title.filter(|title| !title.is_empty()) {
        found.push(("kMDItemTitle", Value::Text(title.to_owned())));
    }
    if let Some(duration) = probe.duration {
        found.push(("kMDItemDurationSeconds", Value::Number(duration)));
    }
    if let Some(rate) = probe.bit_rate {
        found.push(("kMDItemTotalBitRate", Value::Number(rate as f64)));
    }
    let codecs = codecs(probe);
    if !codecs.is_empty() {
        found.push(("kMDItemCodecs", Value::Texts(codecs)));
    }
    found.push(("com_2dubs_plays_container", Value::Text(container(probe))));
    if let Some((stream, video)) = picture(probe) {
        found.extend(video_attributes(probe, stream, video));
    }
    let sounds = lines(numbered(
        tracks(probe, Kind::Audio).map(audio_line).collect(),
    ));
    found.extend(sounds.map(|sounds| ("com_2dubs_plays_audio", sounds)));
    let subtitles = lines(subtitle_lines(probe));
    found.extend(subtitles.map(|subtitles| ("com_2dubs_plays_subtitles", subtitles)));
    if !probe.chapters.is_empty() {
        let chapters = Value::Number(probe.chapters.len() as f64);
        found.push(("com_2dubs_plays_chapters", chapters));
    }
    found
}

/// The size, the codec, the colors and the HDR of the video.
fn video_attributes(probe: &Probe, stream: &StreamProbe, video: &VideoProbe) -> Vec<Attribute> {
    let mut found = Vec::new();
    if video.width > 0 && video.height > 0 {
        let (width, height) = match video.rotation {
            90 | 270 => (video.display_height, video.display_width),
            _ => (video.display_width, video.display_height),
        };
        found.push(("kMDItemPixelWidth", Value::Number(width.into())));
        found.push(("kMDItemPixelHeight", Value::Number(height.into())));
    }
    if let Some(profile) = color_profile(video) {
        found.push(("kMDItemProfileName", Value::Text(profile)));
    }
    let line = video_line(stream, video);
    found.push(("com_2dubs_plays_video", Value::Text(line)));
    if let Some(hdr) = hdr_line(probe, video) {
        found.push(("com_2dubs_plays_hdr", Value::Text(hdr)));
    }
    found
}

/// The video that plays, which is not a cover picture and not the enhancement
/// layer of another one.
fn picture(probe: &Probe) -> Option<(&StreamProbe, &VideoProbe)> {
    tracks(probe, Kind::Video)
        .filter(|stream| !stream.cover)
        .filter_map(|stream| Some((stream, stream.video.as_ref()?)))
        .find(|(_, video)| {
            let vision = video.dolby_vision.as_ref();
            vision.is_none_or(|vision| vision.base_layer || !vision.enhancement_layer)
        })
}

fn tracks(probe: &Probe, kind: Kind) -> impl Iterator<Item = &StreamProbe> {
    probe
        .streams
        .iter()
        .filter(move |stream| stream.kind == kind)
}

/// The names of the codecs of the video, the sound and the subtitles, each
/// once.
fn codecs(probe: &Probe) -> Vec<String> {
    let played = [Kind::Video, Kind::Audio, Kind::Subtitle];
    let mut names = Vec::new();
    for stream in played.into_iter().flat_map(|kind| tracks(probe, kind)) {
        let name = codec_display_name(&stream.codec);
        if !stream.cover && stream.codec != "none" && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The format of the file and its bit rate: `Matroska / WebM · 23.9 Mb/s`.
fn container(probe: &Probe) -> String {
    let brand = probe.tags.get("major_brand").map(|brand| brand.trim());
    let format = match brand {
        // FFmpeg has one name for all of these.
        Some(brand) if probe.format == "QuickTime / MOV" && brand != "qt" => {
            if brand.starts_with("3gp") {
                "3GP"
            } else if brand.starts_with("3g2") {
                "3G2"
            } else {
                "MP4"
            }
        }
        _ => &probe.format,
    };
    joined([Some(format.to_owned()), probe.bit_rate.map(bit_rate)])
}

/// The colors as macOS names them for other videos: `BT.2020 PQ`.
fn color_profile(video: &VideoProbe) -> Option<String> {
    let primaries = match video.primaries? {
        "bt709" => "BT.709",
        "bt2020" => "BT.2020",
        "smpte170m" => "SMPTE-C",
        "bt470bg" => "EBU",
        "bt470m" => "NTSC",
        "smpte432" => "P3-D65",
        "smpte431" => "P3-DCI",
        other => other,
    };
    let light = match video.transfer {
        Some("smpte2084") => Some("PQ"),
        Some("arib-std-b67") => Some("HLG"),
        // The usual light of SDR goes without saying.
        _ => None,
    };
    Some(match light {
        Some(light) => format!("{primaries} {light}"),
        None => primaries.to_owned(),
    })
}

/// `HEVC Main 10 · 23.976 fps · 4:2:0 10-bit · 22.1 Mb/s`
fn video_line(stream: &StreamProbe, video: &VideoProbe) -> String {
    let format = video.pixel_format.as_deref().unwrap_or_default();
    let sampling = [("420", "4:2:0"), ("422", "4:2:2"), ("444", "4:4:4")]
        .into_iter()
        .find(|(digits, _)| format.contains(digits))
        .map(|(_, sampling)| sampling.to_owned());
    let depth = video.bit_depth.map(|bits| format!("{bits}-bit"));
    let samples: Vec<String> = [sampling, depth].into_iter().flatten().collect();
    joined([
        Some(codec(stream)),
        video
            .frame_rate
            .map(|rate| format!("{} fps", decimals(rate, 3))),
        Some(samples.join(" ")),
        video.first_field.map(|_| "interlaced".to_owned()),
        stream.bit_rate.map(bit_rate),
    ])
}

/// The kinds of HDR, and on a second line how bright the pictures are:
/// `Dolby Vision 7 FEL · HDR10`. `None` for SDR.
fn hdr_line(probe: &Probe, video: &VideoProbe) -> Option<String> {
    // A layer with a track of its own has the configuration.
    let vision = tracks(probe, Kind::Video)
        .filter_map(|stream| stream.video.as_ref()?.dolby_vision.as_ref())
        .next();
    let layer = match video.enhancement {
        Some(Enhancement::Full) => " FEL",
        Some(Enhancement::Minimal) => " MEL",
        None => "",
    };
    // Plays develops ProRes RAW into HDR.
    let developed = video.developed.as_ref().map(|_| "HDR".to_owned());
    let kinds = joined([
        vision.map(|vision| format!("Dolby Vision {}{layer}", vision.name)),
        video.hdr.map(str::to_owned).or(developed),
    ]);
    if kinds.is_empty() {
        return None;
    }
    let light = joined([
        video
            .mastering_peak
            .map(|nits| format!("Mastered at {} nits", decimals(nits, 1))),
        video.max_cll.map(|nits| format!("MaxCLL {nits}")),
        video.max_fall.map(|nits| format!("MaxFALL {nits}")),
    ]);
    Some(if light.is_empty() {
        kinds
    } else {
        format!("{kinds}\n{light}")
    })
}

/// `English · TrueHD Atmos 7.1 · 48 kHz · 24-bit`
fn audio_line(stream: &StreamProbe) -> String {
    let audio = stream.audio.as_ref();
    let rate = audio
        .map(|audio| audio.sample_rate)
        .filter(|rate| *rate > 0);
    let codec = codec(stream);
    let said = joined([
        stream.language.as_deref().map(language_name),
        Some(match audio.and_then(channels) {
            Some(channels) => format!("{codec} {channels}"),
            None => codec,
        }),
        rate.map(|rate| format!("{} kHz", decimals(f64::from(rate) / 1e3, 3))),
        audio
            .and_then(|audio| audio.bits)
            .map(|bits| format!("{bits}-bit")),
        stream.bit_rate.map(bit_rate),
    ]);
    match own_words(stream.title.as_deref(), &said) {
        Some(title) => format!("{said} · {title}"),
        None => said,
    }
}

/// `5.1`, `Stereo` or `3 channels`.
fn channels(audio: &AudioProbe) -> Option<String> {
    let Some(layout) = &audio.layout else {
        return (audio.channels > 0).then(|| format!("{} channels", audio.channels));
    };
    // Where the speakers at the side stand does not matter here.
    let name = layout.split('(').next().unwrap_or(layout).trim_end();
    Some(match name {
        "mono" => "Mono".to_owned(),
        "stereo" => "Stereo".to_owned(),
        name => name.to_owned(),
    })
}

/// A subtitle track by its language and title: `English (SDH)`.
fn subtitle_name(stream: &StreamProbe) -> String {
    let language = stream.language.as_deref().map(language_name);
    let title = own_words(
        stream.title.as_deref(),
        language.as_deref().unwrap_or_default(),
    );
    let mut name = match (language, title) {
        (Some(language), Some(title)) => format!("{language} – {title}"),
        (Some(language), None) => language,
        (None, Some(title)) => title,
        (None, None) => "Unknown".to_owned(),
    };
    let named = name.to_lowercase();
    if stream.forced && !named.contains("forced") {
        name.push_str(" (Forced)");
    }
    if stream.hearing_impaired && !named.contains("sdh") && !named.contains("hearing") {
        name.push_str(" (SDH)");
    }
    name
}

/// A line for each kind of subtitles, as a film can have many of one kind:
/// `SRT: English, French (Forced)`.
fn subtitle_lines(probe: &Probe) -> Vec<String> {
    let mut kinds: Vec<(String, Vec<String>)> = Vec::new();
    for stream in tracks(probe, Kind::Subtitle) {
        let kind = codec(stream);
        let name = subtitle_name(stream);
        match kinds.iter_mut().find(|(known, _)| *known == kind) {
            Some((_, names)) => names.push(name),
            None => kinds.push((kind, vec![name])),
        }
    }
    kinds
        .into_iter()
        .map(|(kind, names)| format!("{kind}: {}", names.join(", ")))
        .collect()
}

/// The codec with its profile, unless one of them says what the other does:
/// `HEVC Main 10`, `DTS-HD MA`, `TrueHD Atmos`.
fn codec(stream: &StreamProbe) -> String {
    let codec = match (stream.codec.as_str(), &stream.codec_tag) {
        ("none", Some(tag)) => tag.clone(),
        ("none", None) => "Unknown".to_owned(),
        (codec, _) => codec_display_name(codec),
    };
    match &stream.profile {
        Some(profile) if profile.contains("Atmos") => format!("{codec} Atmos"),
        Some(profile) if profile.to_lowercase().contains(&codec.to_lowercase()) => profile.clone(),
        Some(profile) => format!("{codec} {profile}"),
        None => codec,
    }
}

/// The title of a track, unless each of its words is in `said` already, as in
/// the title "DTS-HD MA 7.1".
fn own_words(title: Option<&str>, said: &str) -> Option<String> {
    let title = title?.trim();
    let said = said.to_lowercase();
    let said: Vec<&str> = said.split_whitespace().collect();
    title
        .to_lowercase()
        .split_whitespace()
        .any(|word| !said.contains(&word))
        .then(|| title.to_owned())
}

/// The lines with their numbers, if there are several. Finder breaks long lines,
/// and the numbers show where each one starts.
fn numbered(lines: Vec<String>) -> Vec<String> {
    if lines.len() < 2 {
        return lines;
    }
    let numbered = lines.iter().zip(1..);
    numbered
        .map(|(line, number)| format!("{number}. {line}"))
        .collect()
}

/// The lines as one text, or `None` if there are none.
fn lines(lines: impl IntoIterator<Item = String>) -> Option<Value> {
    let lines: Vec<String> = lines.into_iter().collect();
    (!lines.is_empty()).then(|| Value::Text(lines.join("\n")))
}

/// The parts that are not empty, with a dot between them.
fn joined(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
#[path = "tests/attributes.rs"]
mod tests;
