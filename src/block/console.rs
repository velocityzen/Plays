//! The console, which shows technical details of what a block plays.
//!
//! It lists the streams of the file and the state of playback, and it updates
//! while it shows. The `~` key shows or hides it over the block in front. ⌥~
//! shows it in a window of its own (`console_window`).

use filters::{Deband, Deblock, Filters};
use gpui::Context;

use super::Block;
use crate::time::Seconds;
use media::decoder::MediaInfo;
use media::details::{AudioDetails, VideoDetails};
use media::fitting::Speed;
use media::hdr::ColorFormat;
use media::picture::Frame;
use media::player::PlaybackStats;
use media::raw::Developed;
use media::units::{bit_rate, decimals};
use media::{Effects, Picture, tracks::TrackKind};
use ui::theme::console::REFRESH;

/// A line of the console: what it is about, and what is known.
pub(in crate::block) type Row = (&'static str, String);

/// What a group of the console's lines is about, in the order they're
/// shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::block) enum Topic {
    File,
    Video,
    Audio,
    Subtitles,
}

/// A group of the console's lines, and what it's about.
pub(in crate::block) type Section = (Topic, Vec<Row>);

/// What the line of the sound's delay, or the subtitles', is about.
pub(in crate::block) const DELAY: &str = "Delay";

impl Block {
    /// Returns `true` if the console shows over the block.
    pub fn shows_console(&self) -> bool {
        self.console.is_some()
    }

    /// Shows or hides the console over the block.
    ///
    /// `turn` gets the current state and returns the new one.
    pub fn turn_console(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        let shown = self.shows_console();
        if turn(shown) == shown {
            return;
        }
        self.console = match self.console.take() {
            Some(_) => None,
            // What it shows changes while paused too (reading ahead, say),
            // when nothing else redraws the block.
            None => Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(REFRESH).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })),
        };
        cx.notify();
    }

    /// The console's lines, in groups, as what it plays says now.
    pub(in crate::block) fn console_sections(&self) -> Vec<Section> {
        let player = self.player();
        let info = player.info();
        sections(&Facts {
            source: player.source().to_string(),
            info: info.as_deref(),
            stats: player.stats(),
            position: player.position(),
            duration: player.duration().filter(|_| !player.is_live()),
            picture: player.frame().map(|frame| describe(&frame)),
            output_rate: player.mixer().map(|mixer| mixer.sample_rate()),
            audio_delay: player.audio_delay(),
            subtitle_delay: player.subtitle_delay(),
            subtitle_speed: player.subtitle_speed(),
            filters: self.filters(),
            colors: self.adjustments().colors,
            effects: self.effects(),
            buffering: player.is_buffering(),
            network: player.is_network(),
        })
    }
}

/// Everything the console shows, gathered from the player.
pub(in crate::block) struct Facts<'a> {
    pub(in crate::block) source: String,
    pub(in crate::block) info: Option<&'a MediaInfo>,
    pub(in crate::block) stats: PlaybackStats,
    pub(in crate::block) position: f64,
    pub(in crate::block) duration: Option<f64>,
    /// What the frame showing is in memory, and its size.
    pub(in crate::block) picture: Option<(&'static str, (u32, u32))>,
    pub(in crate::block) output_rate: Option<u32>,
    pub(in crate::block) audio_delay: f64,
    pub(in crate::block) subtitle_delay: f64,
    /// What the subtitles' times are multiplied by before their delay.
    pub(in crate::block) subtitle_speed: Speed,
    /// How frames are deinterlaced, deblocked and debanded as they're decoded.
    pub(in crate::block) filters: Filters,
    /// The color format picked in place of the label's.
    pub(in crate::block) colors: Option<ColorFormat>,
    /// How the sound is changed as it's played.
    pub(in crate::block) effects: Effects,
    pub(in crate::block) buffering: bool,
    pub(in crate::block) network: bool,
}

/// What a decoded frame is, as it goes to the GPU, and its size.
pub(in crate::block) fn describe(picture: &Picture) -> (&'static str, (u32, u32)) {
    let kind = match picture {
        Picture::Image(_) => "BGRA image",
        Picture::Frame(_) => Frame::KIND,
    };
    (kind, picture.size())
}

/// The console's lines, in groups: the file, or the stream at a URL, its
/// video, its sound, its subtitles.
pub(in crate::block) fn sections(facts: &Facts) -> Vec<Section> {
    let source = if facts.network { "URL" } else { "File" };
    let mut file = vec![(source, facts.source.clone())];
    let Some(info) = facts.info else {
        file.push(("State", "Opening…".to_owned()));
        return vec![(Topic::File, file)];
    };
    file.extend(file_rows(facts, info));
    let mut sections = vec![(Topic::File, file)];
    if let Some(video) = &info.video_details {
        sections.push((Topic::Video, video_rows(facts, info, video)));
    }
    if let Some(audio) = &info.audio_details {
        sections.push((Topic::Audio, audio_rows(facts, info, audio)));
    }
    sections.extend(subtitle_rows(facts, info).map(|rows| (Topic::Subtitles, rows)));
    sections
}

/// The file's format, where it plays, and how far ahead it is read.
fn file_rows(facts: &Facts, info: &MediaInfo) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut format = info.container.format.clone();
    if let Some(rate) = info.container.bit_rate {
        format = joined([format, bit_rate(rate)]);
    }
    rows.push(("Format", format));
    rows.push((
        "Time",
        match (info.live, facts.duration) {
            (true, _) => format!("{:.1} · live", Seconds(facts.position)),
            (false, Some(duration)) => {
                format!("{:.1} / {:.1}", Seconds(facts.position), Seconds(duration))
            }
            (false, None) => format!("{:.1}", Seconds(facts.position)),
        },
    ));
    let read_ahead = if facts.stats.read_ahead.is_infinite() {
        "to the end".to_owned()
    } else {
        format!("{:.1} s", facts.stats.read_ahead.max(0.0))
    };
    let read = if facts.buffering {
        format!("{read_ahead} · buffering")
    } else {
        read_ahead
    };
    rows.push((if facts.network { "Downloaded" } else { "Read" }, read));
    rows
}

/// The video's format and color, how it is decoded, and how it shows.
fn video_rows(facts: &Facts, info: &MediaInfo, video: &VideoDetails) -> Vec<Row> {
    let mut rows = Vec::new();
    let codec = info.video_codec.clone().unwrap_or_default();
    let (width, height) = video.coded_size;
    rows.push((
        "Video",
        joined(
            [
                Some(with_profile(codec, video.profile.as_deref())),
                Some(format!("{width}×{height}")),
                video.pixel_format.map(str::to_owned),
                info.frame_rate
                    .map(|fps| format!("{} fps", decimals(fps, 3))),
                video.bit_rate.map(bit_rate),
            ]
            .into_iter()
            .flatten(),
        ),
    ));
    let color = joined(colors(
        video.transfer,
        video.primaries,
        video.matrix,
        video.full_range,
    ));
    if !color.is_empty() {
        rows.push(("Color", color));
    }
    if let Some(colors) = facts.colors {
        rows.push(("Read as", colors.name().to_owned()));
    }
    if let Some(developed) = &video.developed {
        rows.push(("Developed", developed_row(developed)));
    }
    if let Some(filtered) = filters_row(facts.filters) {
        rows.push(("Filters", filtered));
    }
    let decoder = info.hardware.unwrap_or("software").to_owned();
    rows.push((
        "Decoder",
        match facts.picture {
            Some((kind, (width, height))) => format!("{decoder} → {width}×{height} {kind}"),
            None => decoder,
        },
    ));
    let stats = facts.stats;
    let mut shown = vec![
        format!("{} fps", decimals(stats.shown_fps, 1)),
        format!("{} dropped", stats.dropped),
    ];
    if let Some(lateness) = stats.lateness {
        shown.push(format!("{} vs clock", milliseconds(lateness)));
    }
    rows.push(("Shown", joined(shown)));
    rows.push((
        "Queued",
        match stats.queued_frames {
            1 => "1 frame".to_owned(),
            frames => format!("{frames} frames"),
        },
    ));
    rows
}

/// What frames are filtered by as they're decoded, as the console says
/// it; none where they aren't.
fn filters_row(filters: Filters) -> Option<String> {
    let deblocked = match filters.deblock {
        Deblock::Off => None,
        Deblock::Light => Some("deblocked lightly"),
        Deblock::Strong => Some("deblocked strongly"),
    };
    let debanded = match filters.deband {
        Deband::Off => None,
        Deband::Light => Some("debanded lightly"),
        Deband::Strong => Some("debanded strongly"),
    };
    let deinterlaced = filters.deinterlace.then_some("deinterlaced");
    let row = joined(
        [deinterlaced, deblocked, debanded]
            .into_iter()
            .flatten()
            .map(str::to_owned),
    );
    (!row.is_empty()).then_some(row)
}

/// How pictures code light and color, as the console says it: their
/// transfer, HDR's by its name, primaries, matrix and range.
fn colors(
    transfer: Option<&str>,
    primaries: Option<&str>,
    matrix: Option<&str>,
    full_range: Option<bool>,
) -> impl Iterator<Item = String> {
    let light = match transfer {
        Some("smpte2084") => Some("HDR PQ".to_owned()),
        Some("arib-std-b67") => Some("HDR HLG".to_owned()),
        other => other.map(str::to_owned),
    };
    let range = full_range.map(|full| if full { "full range" } else { "video range" }.to_owned());
    [
        light,
        primaries.map(str::to_owned),
        matrix.map(str::to_owned),
        range,
    ]
    .into_iter()
    .flatten()
}

/// What ProRes RAW develops into: its size, format, colors and peak.
fn developed_row(developed: &Developed) -> String {
    let size = format!("{}×{}", developed.width, developed.height);
    let colors = colors(
        Some(developed.transfer),
        Some(developed.primaries),
        Some(developed.matrix),
        Some(developed.range == "full"),
    );
    let peak = format!("MaxCLL {} nits", developed.max_cll);
    joined(
        [size, developed.pixel_format.to_owned()]
            .into_iter()
            .chain(colors)
            .chain([peak]),
    )
}

/// The sound's format, what it is played as, and its delay.
fn audio_rows(facts: &Facts, info: &MediaInfo, audio: &AudioDetails) -> Vec<Row> {
    let codec = info.audio_codec.clone().unwrap_or_default();
    let channels = audio
        .layout
        .clone()
        .unwrap_or_else(|| format!("{} channels", audio.channels));
    let mut rows = vec![(
        "Audio",
        joined(
            [
                Some(with_profile(codec, audio.profile.as_deref())),
                Some(sample_rate(audio.sample_rate)),
                Some(channels),
                audio.sample_format.map(str::to_owned),
                audio.bit_rate.map(bit_rate),
            ]
            .into_iter()
            .flatten(),
        ),
    )];
    let mut output = facts
        .output_rate
        .map(|rate| vec![format!("{} stereo", sample_rate(rate))])
        .unwrap_or_default();
    output.push(format!("{:.2} s queued", facts.stats.queued_audio));
    rows.push(("Output", joined(output)));
    rows.extend(effects_row(facts.effects, audio, info).map(|effects| ("Effects", effects)));
    rows.push((DELAY, seconds(facts.audio_delay, 2)));
    rows
}

/// The effects of the sound, as the console says them; none where it plays as
/// it is.
fn effects_row(effects: Effects, audio: &AudioDetails, info: &MediaInfo) -> Option<String> {
    let (loudness, live) = (info.loudness(), info.live);
    let same_loudness = || match loudness {
        Some(loudness) => format!("Same Loudness ({loudness:.1} LUFS)"),
        None => "Same Loudness (not known yet)".to_owned(),
    };
    let row = joined(
        [
            effects.night_mode.then(|| "Night Mode".to_owned()),
            // One without a center channel has nothing to boost.
            (effects.dialogue_boost && audio.center).then(|| "Dialogue Boost".to_owned()),
            effects.same_loudness.then(same_loudness),
            (effects.skip_silence && !live).then(|| "Skip Silence".to_owned()),
            effects.equalizer.on.then(|| "Equalizer".to_owned()),
        ]
        .into_iter()
        .flatten(),
    );
    (!row.is_empty()).then_some(row)
}

/// The subtitles showing, and their delay; and their speed, where they're
/// sped up or slowed down.
fn subtitle_rows(facts: &Facts, info: &MediaInfo) -> Option<Vec<Row>> {
    let subtitles = info
        .subtitle_track
        .and_then(|index| info.tracks.iter().find(|t| t.index == index))
        .filter(|track| track.kind == TrackKind::Subtitle);
    subtitles.map(|track| {
        let number = info
            .tracks(TrackKind::Subtitle)
            .position(|t| t.index == track.index)
            .map_or(1, |at| at + 1);
        let speed = facts.subtitle_speed.text().map(|speed| ("Speed", speed));
        [
            ("Subtitles", joined([track.label(number), track.detail()])),
            (DELAY, seconds(facts.subtitle_delay, 1)),
        ]
        .into_iter()
        .chain(speed)
        .collect()
    })
}

pub(in crate::block) fn joined(parts: impl IntoIterator<Item = String>) -> String {
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(in crate::block) fn with_profile(codec: String, profile: Option<&str>) -> String {
    match profile {
        Some(profile) => format!("{codec} {profile}"),
        None => codec,
    }
}

pub(in crate::block) fn sample_rate(rate: u32) -> String {
    format!("{} kHz", decimals(f64::from(rate) / 1e3, 1))
}

/// Seconds as signed milliseconds, such as `+2 ms`.
fn milliseconds(seconds: f64) -> String {
    let ms = (seconds * 1000.0).round();
    // Not "-0 ms".
    let ms = if ms == 0.0 { 0.0 } else { ms };
    format!("{ms:+} ms")
}

/// Signed seconds, such as `+0.25 s`.
fn seconds(seconds: f64, places: usize) -> String {
    let value = if seconds.abs() < 0.5 / 10f64.powi(places as i32) {
        0.0
    } else {
        seconds
    };
    format!("{value:+.places$} s")
}

#[cfg(test)]
#[path = "tests/console.rs"]
mod tests;
