//! The state of a block as JSON, for the commands `block.ls` and
//! `block.inspect`, and for events.

use gpui::App;
use serde_json::{Map, Value, json};

use super::Block;
use super::skip::Skip;
use crate::api::events::{BlockSeen, TRACKS};
use crate::cast::Device;
use media::Source;
use media::fitting::Speed;
use media::hdr::ColorFormat;
use media::tracks::{Track, TrackKind};

/// The kinds of track, as `block.inspect` names them.
const KINDS: [(TrackKind, &str); 3] = [
    (TrackKind::Video, "video"),
    (TrackKind::Audio, "audio"),
    (TrackKind::Subtitle, "subtitles"),
];

impl Block {
    /// Returns a short description of the block.
    ///
    /// It has the id, the label, the file name, the path of the file or the
    /// URL of the stream, and whether the block plays. It also says whether
    /// the file is open, and why it failed, if it did. The URL has no user
    /// name, password or query.
    pub fn summary(&self) -> Map<String, Value> {
        let player = self.player();
        let (file, url) = match player.source() {
            Source::File(path) => (Some(media::source::address(path)), None),
            // As shown: without a user, password or query.
            source @ Source::Url(_) => (None, Some(source.to_string())),
        };
        let summary = json!({
            "id": self.id().to_string(),
            "label": self.label(),
            "title": self.title.to_string(),
            "file": file,
            "url": url,
            "playing": self.is_playing(),
            "opened": player.is_known(),
            "error": player.error(),
        });
        let Value::Object(summary) = summary else {
            unreachable!("an object")
        };
        summary
    }

    /// Returns the full description of the block for `block.inspect`.
    ///
    /// It has everything from [`summary`](Self::summary), and also:
    ///
    /// - The position, the length and the frame rate, and whether playback
    ///   ended or waits for data.
    /// - The volume in percent, the mute state, the speed and the loop state.
    /// - The tracks of each kind, counted from 1, and the selected ones.
    /// - The delays, the picture adjustments and the zoom.
    /// - The chapters, counted from 1, and the current one.
    /// - The device that the block casts to, and the output that was selected
    ///   for the block only.
    /// - The panels over the video.
    /// - What the Skip button does, and whether playback stays on this file at
    ///   its end.
    pub fn inspect(&self, cx: &App) -> Map<String, Value> {
        let player = self.player();
        let info = player.info();
        let tracks = |kind| -> Vec<&Track> {
            info.as_deref()
                .map(|info| info.tracks(kind).collect())
                .unwrap_or_default()
        };
        let adjustments = self.adjustments();
        let (across, down) = self.zoom().center();
        let facing = self.facing();
        let chapters: Vec<Value> = self
            .chapters()
            .iter()
            .enumerate()
            .map(|(at, chapter)| {
                json!({
                    "number": at + 1,
                    "name": chapter.name(at),
                    "start": chapter.start,
                    "end": chapter.end,
                })
            })
            .collect();
        let mut inspected = self.summary();
        let more = json!({
            "position": self.position(),
            "duration": self.duration(),
            "frame_rate": info.as_deref().and_then(|info| info.frame_rate),
            "ended": self.playback.has_ended(),
            "buffering": self.playback.is_buffering(),
            // In percent, as `block.audio.set_volume` takes it.
            "volume": (f64::from(player.volume()) * 100.0).round(),
            "muted": player.is_muted(),
            "speed": player.speed(),
            // Seconds behind its live edge, for a live stream.
            "behind_live": self.behind_live(),
            "looping": self.is_looping(),
            "ab_loop": match self.ab_loop().points() {
                (None, None) => Value::Null,
                (a, b) => json!({"a": a, "b": b, "on": self.ab_loop().is_on()}),
            },
            "tracks": KINDS
                .iter()
                .map(|&(kind, name)| {
                    let listed: Vec<Value> = tracks(kind)
                        .iter()
                        .enumerate()
                        .map(|(at, track)| track_json(track, at + 1))
                        .collect();
                    (name.to_owned(), Value::from(listed))
                })
                .collect::<Map<_, _>>(),
            "picked": KINDS
                .iter()
                .map(|&(kind, name)| (name.to_owned(), json!(self.picked(kind))))
                .collect::<Map<_, _>>(),
            "forced_subtitles": self.shows_forced_alone(),
            "delays": {
                "audio": milliseconds(player.audio_delay()),
                "subtitles": milliseconds(player.subtitle_delay()),
            },
            "subtitle_speed": match player.subtitle_speed() {
                Speed::AsTimed => Value::Null,
                Speed::Rates { from, to, .. } => json!({"from": from, "to": to}),
            },
            "effects": self.effects(),
            "picture": {
                "turns": adjustments.orientation.clockwise_turns(),
                "mirrored": adjustments.orientation.is_mirrored(),
                "aspect_ratio": adjustments.aspect.map(|ratio| ratio.name),
                "crop": adjustments.crop.map(|ratio| ratio.name),
                "fit": self.fit().key(),
                // In percent, as `block.video.set_zoom` takes it.
                "zoom": self.zoom_percent(),
                // The point of the picture in the middle of the block, in
                // percent of the picture.
                "center": {"x": in_percent(across), "y": in_percent(down)},
                "projection": self.projection().key(),
                "color_format": adjustments.colors.map(ColorFormat::key),
                // Degrees from the front of 360° video, right and up.
                "facing": {"yaw": facing.yaw.round(), "pitch": facing.pitch.round()},
                "upscaling": self.upscaling().key(),
                "deinterlace": self.deinterlaces(),
                "deblocking": self.deblocking().key(),
                "debanding": self.debanding().key(),
                "tone_mapping": self.tone().key(),
            },
            "chapter": self.chapter().map(|at| at + 1),
            "chapters": chapters,
            "casting": self.casting().map(device_json),
            "output": self.sound_device(),
            "visible": self.over_video().visible(),
            "skip": self.skip_now(cx).map(skip_json),
            "stays": self.stays(),
            "saving_clip": self.clip_done(),
        });
        if let Value::Object(more) = more {
            inspected.extend(more);
        }
        inspected
    }

    /// Returns the number of the selected track of `kind`, as the tracks menu
    /// counts them from 1.
    ///
    /// Returns `None` if no track of this kind is selected.
    pub fn picked(&self, kind: TrackKind) -> Option<usize> {
        let info = self.player().info()?;
        let selected = info.selected(kind)?;
        let at = info
            .tracks(kind)
            .position(|track| track.index == selected)?;
        Some(at + 1)
    }

    /// Returns the state of the block that events compare to find changes.
    ///
    /// `floats` is always `false` here. The window of the block sets it.
    pub fn seen(&self) -> BlockSeen {
        let player = self.player();
        let summary = self.summary();
        let opened = player.is_known().then(|| {
            json!({
                "title": summary["title"],
                "file": summary["file"],
                "url": summary["url"],
                "duration": self.duration(),
            })
        });
        let (seeks, sought) = self.playback.seeks();
        let track = |name| {
            let &(kind, _) = KINDS.iter().find(|&&(_, kind)| kind == name)?;
            self.picked(kind)
        };
        BlockSeen {
            id: self.id(),
            label: self.label().map(str::to_owned),
            title: self.header_title().to_string(),
            opening: self.playback.openings(),
            opened,
            failed: player.error(),
            playing: self.has_started(),
            ended: self.has_ended(),
            seeks,
            sought,
            position: self.position(),
            duration: self.duration(),
            frame_rate: player.info().and_then(|info| info.frame_rate),
            volume: (f64::from(player.volume()) * 100.0).round(),
            muted: player.is_muted(),
            speed: player.speed(),
            tracks: TRACKS.map(track),
            forced_subtitles: self.shows_forced_alone(),
            chapter: self.chapter().map(|at| at + 1),
            casting: self.casting().map(device_json),
            picture_in_picture: self.in_picture_in_picture(),
            floats: false,
            looping: self.is_looping(),
            ab_loop: self.ab_loop().points(),
            ab_loops: self.ab_loop().is_on(),
            deinterlace: self.deinterlaces(),
            effects: self.effects(),
            console: self.shows_console(),
            console_window: self.shows_console_window(),
            equalizer_window: self.shows_equalizer_window(),
            playlist: self.playlist_listed(),
            in_playlist: self.has_playlist(),
            playlist_window: self.shows_playlist_window(),
            over_video: self.over_video(),
        }
    }
}

/// A device it casts to, as `block.inspect` and events say.
fn device_json(device: &Device) -> Value {
    json!({
        "id": device.id,
        "kind": device.kind,
        "name": device.name,
    })
}

/// `seconds`, to the millisecond: a delay kept as `f32` shows as it was
/// set.
fn milliseconds(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// `fraction` in percent, to the hundredth of one.
fn in_percent(fraction: f32) -> f64 {
    (f64::from(fraction) * 10_000.).round() / 100.
}

/// A track, numbered `number` among those of its kind.
fn track_json(track: &Track, number: usize) -> Value {
    json!({
        "number": number,
        "label": track.label(number),
        "language": track.language,
        "title": track.title,
        "codec": track.codec,
        "format": track.format,
        "default": track.default,
        "forced": track.forced,
        "hearing_impaired": track.hearing_impaired,
        "file": track.file.as_ref().map(|file| media::source::address(&file.path)),
    })
}

/// Skip, as `block.inspect` says it: its label, and where it plays on from
/// or the seconds left of the countdown to the next file, null while it
/// doesn't count down.
fn skip_json(skip: Skip) -> Value {
    match skip {
        Skip::Past(_, to) => json!({"label": skip.label(), "to": to}),
        Skip::Next { countdown } => json!({"label": skip.label(), "countdown": countdown}),
    }
}

#[cfg(test)]
#[path = "tests/inspect.rs"]
mod tests;
