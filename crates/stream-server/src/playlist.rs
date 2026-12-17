//! HLS playlists: the master one, naming the stream and its subtitles, and
//! the media ones listing segments; and the RFC 6381 codec names the master
//! playlist gives, read from each stream's parameter sets.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::{Mutex, OnceLock};

use ffmpeg::codec;
use ffmpeg::codec::Id;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use network::lock;

use crate::encode::{Colors, VideoEncoder, VideoSettings};
use crate::job::LiveWindow;
use crate::media::MediaInfo;
use crate::plan::{AudioPlan, Plan, VideoPlan};
use crate::profile::{AudioCodec, Hdr, Segments, VideoCodec};
use crate::segments::{LONGEST_COPIED, Timeline};

/// What the master playlist says about the stream.
pub(crate) struct Variant {
    pub bandwidth: u64,
    /// Every stream's codec, when all of them are known: a partial list
    /// would tell a player there is less in it.
    pub codecs: Option<String>,
    /// Dolby Vision carried on a base layer that shows without it, as
    /// `SUPPLEMENTAL-CODECS` names it beside the base layer's codec.
    pub supplemental: Option<String>,
    pub resolution: Option<(u32, u32)>,
    pub frame_rate: Option<f64>,
    /// The HDR its video shows, as its `VIDEO-RANGE` says; none for SDR. An
    /// Apple TV plays HDR it's told of alone.
    pub hdr: Option<Hdr>,
}

/// The subtitles the master playlist offers.
pub(crate) struct SubtitlesRendition {
    pub language: Option<String>,
    pub name: String,
}

/// The master playlist: each version of the video, the cast's own first,
/// at `video.m3u8`, then lighter ones, under their numbers.
pub(crate) fn master(variants: &[Variant], subtitles: Option<&SubtitlesRendition>) -> String {
    let mut out = String::from("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n");
    if let Some(subtitles) = subtitles {
        let _ = write!(
            out,
            "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"{}\",",
            quoted(&subtitles.name)
        );
        if let Some(language) = &subtitles.language {
            let _ = write!(out, "LANGUAGE=\"{}\",", quoted(language));
        }
        out.push_str("DEFAULT=YES,AUTOSELECT=YES,FORCED=NO,URI=\"subs.m3u8\"\n");
    }
    for (version, variant) in variants.iter().enumerate() {
        let _ = write!(out, "#EXT-X-STREAM-INF:BANDWIDTH={}", variant.bandwidth);
        if let Some(codecs) = &variant.codecs {
            let _ = write!(out, ",CODECS=\"{codecs}\"");
            if let Some(supplemental) = &variant.supplemental {
                let _ = write!(out, ",SUPPLEMENTAL-CODECS=\"{supplemental}\"");
            }
        }
        if let Some((width, height)) = variant.resolution {
            let _ = write!(out, ",RESOLUTION={width}x{height}");
        }
        if let Some(rate) = variant.frame_rate {
            let _ = write!(out, ",FRAME-RATE={rate:.3}");
        }
        if let Some(hdr) = variant.hdr {
            let _ = write!(out, ",VIDEO-RANGE={}", video_range(hdr));
        }
        if subtitles.is_some() {
            out.push_str(",SUBTITLES=\"subs\"");
        }
        out.push_str(",CLOSED-CAPTIONS=NONE\n");
        if version > 0 {
            let _ = write!(out, "{version}/");
        }
        out.push_str("video.m3u8\n");
    }
    out
}

/// HDR's transfer, as `VIDEO-RANGE` names it: Dolby Vision's, with no base
/// layer of its own to go by, is PQ.
fn video_range(hdr: Hdr) -> &'static str {
    match hdr {
        Hdr::Hlg => "HLG",
        Hdr::Hdr10 | Hdr::DolbyVision => "PQ",
    }
}

/// What can't be in a quoted attribute.
fn quoted(text: &str) -> String {
    text.replace(['"', '\n', '\r'], "")
}

pub(crate) fn extension(kind: Segments) -> &'static str {
    match kind {
        Segments::Fmp4 => "m4s",
        Segments::Ts => "ts",
    }
}

fn header(out: &mut String, target: u64, sequence: usize, kind: Option<Segments>) {
    let _ = write!(
        out,
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{target}\n\
         #EXT-X-MEDIA-SEQUENCE:{sequence}\n"
    );
    if kind.is_some() {
        out.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
    }
    if kind == Some(Segments::Fmp4) {
        out.push_str("#EXT-X-MAP:URI=\"init.mp4\"\n");
    }
}

/// How much of a file its playlists list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Extent {
    /// All of it, known from the start: a VOD playlist.
    Whole,
    /// Its first `listed` segments while its keyframes are found, and all
    /// of them once `ended`: an event playlist, which grows, saying
    /// `target` throughout, as it may not change.
    Found {
        listed: usize,
        ended: bool,
        target: u64,
    },
}

impl Extent {
    /// Whether it's the last the playlist lists: all of the file.
    pub fn last(self) -> bool {
        !matches!(self, Self::Found { ended: false, .. })
    }
}

/// A file's media playlist, its segments as far as `extent` says.
pub(crate) fn vod(timeline: &Timeline, extent: Extent, kind: Segments) -> String {
    listing(timeline, extent, Some(kind), |segment| {
        format!("{segment}.{}", extension(kind))
    })
}

/// A file's playlist of `kind` segments (WebVTT's for none), each named
/// as `name` says, as far as `extent` says.
fn listing(
    timeline: &Timeline,
    extent: Extent,
    kind: Option<Segments>,
    name: impl Fn(usize) -> String,
) -> String {
    let (target, listed, ended) = match extent {
        Extent::Whole => (timeline.target(), timeline.len(), true),
        Extent::Found {
            listed,
            ended,
            target,
        } => (target, listed, ended),
    };
    let mut out = String::new();
    header(&mut out, target, 0, None);
    if extent == Extent::Whole {
        out.push_str("#EXT-X-PLAYLIST-TYPE:VOD\n");
    } else {
        out.push_str("#EXT-X-PLAYLIST-TYPE:EVENT\n#EXT-X-START:TIME-OFFSET=0\n");
    }
    if let Some(kind) = kind {
        header_tail(&mut out, kind);
    }
    for segment in 0..listed {
        let _ = write!(
            out,
            "#EXTINF:{:.3},\n{}\n",
            timeline.duration(segment),
            name(segment)
        );
    }
    if ended {
        out.push_str("#EXT-X-ENDLIST\n");
    }
    out
}

fn header_tail(out: &mut String, kind: Segments) {
    out.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
    if kind == Segments::Fmp4 {
        out.push_str("#EXT-X-MAP:URI=\"init.mp4\"\n");
    }
}

/// A live stream's media playlist, of segments about `segment` seconds
/// long: the last few. Its target is the longest a segment is cut, the
/// same however they slide, as RFC 8216 (§4.3.3.1) has it.
pub(crate) fn live(window: &LiveWindow, kind: Segments, segment: f64) -> String {
    let target = live_target(segment);
    let sequence = window.segments.first().map_or(0, |(sequence, _)| *sequence);
    let mut out = String::new();
    header(&mut out, target, sequence, Some(kind));
    for (sequence, duration) in &window.segments {
        let _ = write!(
            out,
            "#EXTINF:{duration:.3},\n{sequence}.{}\n",
            extension(kind)
        );
    }
    if window.ended {
        out.push_str("#EXT-X-ENDLIST\n");
    }
    out
}

/// A live playlist's target, for segments about `segment` seconds long:
/// as long as one is cut at the longest, a second at the least.
pub(crate) fn live_target(segment: f64) -> u64 {
    (segment * LONGEST_COPIED).ceil().max(1.0) as u64
}

/// The subtitles' playlist: a WebVTT file for each of the video's segments,
/// as far as `extent` says.
pub(crate) fn subtitles(timeline: &Timeline, extent: Extent) -> String {
    listing(timeline, extent, None, |segment| format!("s{segment}.vtt"))
}

/// A video stream's codec name, as `CODECS` takes it.
pub(crate) fn video_codec(parameters: &codec::Parameters) -> Option<String> {
    let extradata = ffmpeg_safe::extradata(parameters);
    match parameters.id() {
        Id::H264 => avc(extradata),
        Id::HEVC => hevc(extradata),
        _ => None,
    }
}

/// Dolby Vision's codec name, `dvh1.PP.LL`, by its configuration in
/// `parameters`, and the brand of the base layer it's on where that shows
/// without it: `db1p` for HDR10's, `db4h` for HLG's, as
/// `SUPPLEMENTAL-CODECS` names it. None for other video.
pub(crate) fn dolby_vision(
    parameters: &codec::Parameters,
) -> Option<(String, Option<&'static str>)> {
    let configuration = ffmpeg_safe::DolbyVision::of(parameters)?;
    let brand = match configuration.compatibility {
        0 => None,
        1 => Some("db1p"),
        4 => Some("db4h"),
        _ => return None,
    };
    Some((
        format!(
            "dvh1.{:02}.{:02}",
            configuration.profile, configuration.level
        ),
        brand,
    ))
}

/// An audio stream's codec name, as `CODECS` takes it.
pub(crate) fn audio_codec(parameters: &codec::Parameters) -> Option<String> {
    Some(match parameters.id() {
        Id::AAC => {
            // The object type: from the AudioSpecificConfig, else the
            // profile FFmpeg read (which counts from zero).
            let object = ffmpeg_safe::extradata(parameters)
                .first()
                .map(|byte| byte >> 3)
                .filter(|object| (1..31).contains(object))
                .map(i32::from)
                .unwrap_or_else(|| {
                    // SAFETY: the parameters are valid while borrowed.
                    let profile = unsafe { (*parameters.as_ptr()).profile };
                    if profile >= 0 { profile + 1 } else { 2 }
                });
            format!("mp4a.40.{object}")
        }
        Id::AC3 => "ac-3".into(),
        Id::EAC3 => "ec-3".into(),
        Id::MP3 => "mp4a.40.34".into(),
        Id::OPUS => "Opus".into(),
        Id::FLAC => "fLaC".into(),
        Id::ALAC => "alac".into(),
        _ => return None,
    })
}

/// `avc1.PPCCLL`, from an `avcC` record or an Annex B sequence parameter set.
pub(crate) fn avc(extradata: &[u8]) -> Option<String> {
    let bytes = if extradata.first() == Some(&1) {
        extradata.get(1..4)?
    } else {
        let sps = ffmpeg_safe::nal_units(extradata)
            .find(|nal| nal.first().is_some_and(|b| b & 0x1f == 7))?;
        sps.get(1..4)?
    };
    Some(format!(
        "avc1.{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2]
    ))
}

/// `hvc1.…`, from an `hvcC` record or an Annex B sequence parameter set.
pub(crate) fn hevc(extradata: &[u8]) -> Option<String> {
    let ptl: Vec<u8> = if extradata.first() == Some(&1) {
        extradata.get(1..13)?.to_vec()
    } else {
        let sps = ffmpeg_safe::nal_units(extradata)
            .find(|nal| nal.first().is_some_and(|b| (b >> 1) & 0x3f == 33))?;
        // After the two-byte header and the byte with the parameter set's
        // id and sub-layer count.
        unescape(sps).get(3..15)?.to_vec()
    };
    let space = ["", "A", "B", "C"][usize::from(ptl[0] >> 6)];
    let tier = if ptl[0] & 0x20 != 0 { 'H' } else { 'L' };
    let profile = ptl[0] & 0x1f;
    let compatibility = u32::from_be_bytes([ptl[1], ptl[2], ptl[3], ptl[4]]).reverse_bits();
    let level = ptl[11];
    let mut name = format!("hvc1.{space}{profile}.{compatibility:x}.{tier}{level}");
    let constraints = &ptl[5..11];
    let used = constraints
        .iter()
        .rposition(|byte| *byte != 0)
        .map_or(0, |last| last + 1);
    for byte in &constraints[..used] {
        let _ = write!(name, ".{byte:x}");
    }
    Some(name.to_uppercase().replacen("HVC1", "hvc1", 1))
}

/// A NAL unit's payload without its emulation prevention bytes.
fn unescape(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &byte in nal {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// A copied video's codec as the master playlist names it, and what it
/// names beside it: Dolby Vision kept is named as its own codec, or beside
/// its base layer's where that shows without it. None where it can't be.
fn copied_video(
    parameters: &ffmpeg::codec::Parameters,
    keeps_dolby_vision: bool,
) -> Option<(String, Option<String>)> {
    let kept = keeps_dolby_vision
        .then(|| dolby_vision(parameters))
        .flatten();
    match (video_codec(parameters), kept) {
        (_, Some((name, None))) => Some((name, None)),
        (Some(codec), Some((name, Some(brand)))) => Some((codec, Some(format!("{name}/{brand}")))),
        (codec, None) => codec.map(|codec| (codec, None)),
        (None, Some(_)) => None,
    }
}

/// What an encoded video's codec name is found by: its encoder, codec,
/// size, depth, bit rate and frame rate.
type Encoding = (
    &'static str,
    VideoCodec,
    (u32, u32),
    bool,
    u64,
    Option<(i32, i32)>,
);

/// The most encoded codecs' names kept, of every size and rate cast,
/// forgotten all at once past it.
const MOST_NAMED: usize = 64;

/// The encoded codecs' names found so far.
fn named_codecs() -> &'static Mutex<HashMap<Encoding, String>> {
    static NAMED: OnceLock<Mutex<HashMap<Encoding, String>>> = OnceLock::new();
    NAMED.get_or_init(Mutex::default)
}

/// What `key` is named, as `names` has it, or as `name` names it, and
/// kept, if it does: looked for without `names` held, which it's kept in
/// no more than `MOST_NAMED` of.
fn named<K: std::hash::Hash + Eq>(
    names: &Mutex<HashMap<K, String>>,
    key: K,
    name: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if let Some(named) = lock(names).get(&key) {
        return Some(named.clone());
    }
    let named = name()?;
    let mut names = lock(names);
    if names.len() >= MOST_NAMED {
        names.clear();
    }
    names.insert(key, named.clone());
    Some(named)
}

/// An encoded video's codec as the master playlist names it: as the
/// encoder's parameter sets name its profile and level, an encoder opened
/// to find them once for what it's encoded as, as each takes a session of
/// the hardware.
fn encoded_video(plan: &VideoPlan, frame_rate: Option<f64>) -> Option<String> {
    let VideoPlan::Encode {
        to,
        encoder,
        width,
        height,
        ten_bit,
        bit_rate,
        ..
    } = plan
    else {
        return None;
    };
    let settings = VideoSettings {
        encoder,
        codec: *to,
        width: *width,
        height: *height,
        ten_bit: *ten_bit,
        bit_rate: *bit_rate,
        time_base: ffmpeg::Rational::new(1, 90_000),
        frame_rate: frame_rate
            .map(|rate| ffmpeg::Rational::new((rate * 1000.0).round() as i32, 1000)),
        colors: (*ten_bit).then(Colors::default),
        reshapes: false,
        global_header: true,
    };
    let rate = settings
        .frame_rate
        .map(|rate| (rate.numerator(), rate.denominator()));
    let key = (*encoder, *to, (*width, *height), *ten_bit, *bit_rate, rate);
    named(named_codecs(), key, || {
        VideoEncoder::open(&settings)
            .ok()
            .and_then(|encoder| video_codec(&encoder.parameters()))
    })
}

/// The bit rate of copied sound that doesn't say its own: as much as
/// AC-3 has.
const COPIED_SOUND: u64 = 640_000;

/// What the master playlist says: bandwidth, codecs, size and rate. Its
/// bandwidth is the file's where its video is copied, else the encoder's
/// most and the sound's.
pub(crate) fn variant(input: &Input, info: &MediaInfo, plan: &Plan) -> Variant {
    let mut codecs = Vec::new();
    let mut known = true;
    let mut copied = false;
    let mut copied_sound = 0;
    let mut encoded = 0;
    let mut supplemental = None;
    let mut resolution = None;
    let mut frame_rate = None;
    match &plan.video {
        Some(VideoPlan::Copy {
            stream,
            dolby_vision,
            ..
        }) => {
            copied = true;
            match input
                .stream(*stream)
                .and_then(|s| copied_video(&s.parameters(), *dolby_vision))
            {
                Some((codec, beside)) => {
                    codecs.push(codec);
                    supplemental = beside;
                }
                None => known = false,
            }
            if let Some(video) = info.video(*stream) {
                resolution = Some((video.width, video.height));
                frame_rate = video.frame_rate;
            }
        }
        Some(
            video @ VideoPlan::Encode {
                width,
                height,
                bit_rate,
                ..
            },
        ) => {
            encoded += bit_rate * 2;
            resolution = Some((*width, *height));
            // A frame each field, where it's deinterlaced.
            frame_rate = plan.frame_rate(info);
            match encoded_video(video, frame_rate) {
                Some(codec) => codecs.push(codec),
                None => known = false,
            }
        }
        None => {}
    }
    match &plan.audio {
        Some(AudioPlan::Copy { stream, .. }) => {
            copied_sound = (info.audio(*stream))
                .and_then(|audio| audio.bit_rate)
                .unwrap_or(COPIED_SOUND);
            match input
                .stream(*stream)
                .and_then(|s| audio_codec(&s.parameters()))
            {
                Some(codec) => codecs.push(codec),
                None => known = false,
            }
        }
        Some(AudioPlan::Encode { to, bit_rate, .. }) => {
            encoded += bit_rate;
            codecs.push(
                match to {
                    AudioCodec::Ac3 => "ac-3",
                    AudioCodec::Eac3 => "ec-3",
                    _ => "mp4a.40.2",
                }
                .into(),
            );
        }
        None => {}
    }
    let copied = if copied {
        info.bit_rate.unwrap_or(8_000_000)
    } else {
        copied_sound
    };
    Variant {
        bandwidth: (copied + encoded) * 11 / 10,
        codecs: (known && !codecs.is_empty()).then(|| codecs.join(",")),
        supplemental,
        resolution,
        frame_rate,
        hdr: plan.shown_hdr(info),
    }
}

/// A version of a cast's video, for a log: its size, frame rate, codecs
/// and bandwidth.
impl std::fmt::Display for Variant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.resolution {
            Some((width, height)) => write!(f, "{width}x{height}")?,
            None => f.write_str("of a size unknown")?,
        }
        if let Some(rate) = self.frame_rate {
            write!(f, " at {rate:.3} fps")?;
        }
        if let Some(codecs) = &self.codecs {
            write!(f, " in {codecs}")?;
        }
        let megabits = self.bandwidth as f64 / 1e6;
        write!(f, ", {megabits:.1} Mbit/s at most")
    }
}

#[cfg(test)]
#[path = "tests/playlist.rs"]
mod tests;
