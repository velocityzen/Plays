//! One file, as its preview plays it.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use media::clock::Time;
use media::filtering::SharedFilters;
use media::framing::{Adjustments, Framing};
use media::nudge::Nudge;
use media::picking::Wanted;
use media::picture::{Frame, Look, Picture, SharedTone};
use media::player::os::PlayerFeed;
use media::time::Seconds;
use media::tracks::TrackKind;
use media::{Certificates, Effects, Mixer, Player, PlayerOptions, Resources, Source};
use subtitles::Showing;

use crate::badge::badge;
use crate::menus::{Item, Menu, Pick};

/// How long Quick Look shows its own spinner at most. The preview then shows,
/// and continues to open the file.
const LONGEST_WAIT: Duration = Duration::from_secs(2);

/// What a preview shows above its controls.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// The file is not open yet.
    Opening,
    /// A video, with the width and height of its picture, after its rotation.
    Video(f32, f32),
    /// A sound.
    Sound(Track),
    /// The file cannot play, for this reason.
    Failed(String),
}

/// What a sound file says about itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// The title, or the name of the file.
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// The cover as a JPEG or PNG file.
    pub cover: Option<Arc<[u8]>>,
}

impl Track {
    /// Returns the lines under the title: the artist and the album, as far as
    /// the file has them.
    pub fn details(&self) -> Vec<&str> {
        let details = [&self.artist, &self.album].into_iter();
        details.filter_map(|detail| detail.as_deref()).collect()
    }
}

/// The picture of a video that is on screen, and how to draw it.
pub struct Shown {
    pub frame: Frame,
    pub look: Look,
    pub framing: Framing,
    pub feed: Arc<PlayerFeed>,
}

/// Where a preview was when it closed.
#[derive(Debug)]
pub struct Stop {
    /// The position in seconds.
    pub position: f64,
    pub is_playing: bool,
    /// The tracks and the speed.
    pub picks: Vec<Pick>,
}

/// A file that plays in a preview.
pub struct Preview {
    player: Player,
    /// The files of the fonts that the subtitles bring.
    fonts: Receiver<Vec<Vec<u8>>>,
    tone: SharedTone,
    /// The path of the file, as an error names it, and the name of the file.
    path: String,
    name: String,
    opened: Instant,
}

impl Preview {
    /// Opens the file at `path`, at the time `now`. It stays on its first
    /// frame until [`play`](Self::play). Its sound goes to `mixer`, with the
    /// volume `volume` from 0 to 1.
    pub fn open(path: &Path, mixer: Arc<Mixer>, volume: f32, now: Instant) -> Self {
        // Without this, FFmpeg's errors have no text.
        if let Err(error) = ffmpeg_safe::init() {
            log::error!("FFmpeg does not start: {error}");
        }
        let source = Source::File(path.to_owned());
        let (path, name) = (source.to_string(), source.name());
        let tone = SharedTone::default();
        let (brings, fonts) = mpsc::channel();
        let options = PlayerOptions {
            autoplay: false,
            looping: false,
            volume,
            effects: Effects::default(),
            max_short_side: None,
            hardware_decoding: true,
            live_recording: 0,
            wanted: Wanted::default(),
            tone: tone.clone(),
            filters: SharedFilters::default(),
            // A preview is short: it keeps no frames around the playhead.
            prefetch: false,
            previews: false,
            time: Time::System,
            nudge: Nudge::default(),
            certificates: Certificates::default(),
            // One file plays at a time: nothing to share.
            resources: Resources {
                fonts: Some(Arc::new(brings)),
                ..Resources::new()
            },
        };
        Self {
            player: Player::open(source, Some(mixer), options),
            fonts,
            tone,
            path,
            name,
            opened: now,
        }
    }

    /// Moves the playback on. Call this regularly.
    pub fn tick(&mut self) {
        self.player.tick();
    }

    /// Returns `true` if there is something to show at `now`: a picture, a
    /// sound with its cover, or an error. After a while, it is always `true`.
    pub fn is_ready(&self, now: Instant) -> bool {
        let shows = match self.content() {
            Content::Opening => false,
            Content::Video(..) => self.player.frame().is_some(),
            Content::Sound(_) => self.player.cover_known(),
            Content::Failed(_) => true,
        };
        shows || waited_long(self.opened, now)
    }

    /// Returns what the preview shows.
    pub fn content(&self) -> Content {
        if let Some(reason) = self.player.error() {
            return Content::Failed(self::reason(&reason, &self.path, &self.name));
        }
        let Some(info) = self.player.info() else {
            return Content::Opening;
        };
        match info.upright_size() {
            Some((width, height)) if info.has_video => Content::Video(width as f32, height as f32),
            _ => Content::Sound(Track {
                title: (info.tags.title.as_ref()).map_or(self.name.clone(), ToString::to_string),
                artist: info.tags.artist_or_album_artist().map(str::to_owned),
                album: info.tags.album.clone(),
                cover: self.player.speaker_cover(),
            }),
        }
    }

    /// Returns the text of the badge for HDR, or `None` if the file has none.
    pub fn badge(&self) -> Option<String> {
        let info = self.player.info()?;
        badge(info.video_details.as_ref()?, self.player.offered())
    }

    /// Returns the menus that have something to choose from.
    pub fn menus(&self) -> Vec<Menu> {
        let Some(info) = self.player.info() else {
            return Vec::new();
        };
        let mut menus = Menu::ALL.to_vec();
        menus.retain(|menu| menu.is_offered(&info));
        menus
    }

    /// Returns the items of `menu`.
    pub fn items(&self, menu: Menu) -> Vec<Item> {
        (self.player.info()).map_or(Vec::new(), |info| menu.items(&info, self.player.speed()))
    }

    /// Changes what the user picked in a menu.
    pub fn pick(&mut self, pick: Pick) {
        match pick {
            Pick::Audio(index) => self.player.select_track(TrackKind::Audio, Some(index)),
            Pick::Subtitles(index) => self.player.select_track(TrackKind::Subtitle, index),
            Pick::Speed(speed) => self.player.set_speed(speed),
        }
    }

    /// Returns where the preview is now, and what the user picked.
    pub fn stop(&self) -> Stop {
        let items = Menu::ALL.into_iter().flat_map(|menu| self.items(menu));
        let picked = items.filter(|item| item.is_picked);
        Stop {
            // After its end, it starts again.
            position: match self.player.has_played_out() {
                true => 0.0,
                false => self.position(),
            },
            is_playing: self.is_playing(),
            picks: picked.map(|item| item.pick).collect(),
        }
    }

    /// Continues where another preview of the file was at `stop`. It does not
    /// play yet.
    pub fn continue_from(&mut self, stop: &Stop) {
        for &pick in &stop.picks {
            self.pick(pick);
        }
        self.seek(stop.position);
    }

    /// Returns the subtitles to show now.
    pub fn subtitles(&self) -> Showing {
        self.player.subtitles()
    }

    /// Returns the files of the fonts that the subtitles bring, as they come.
    /// Load them before you draw the subtitles.
    pub fn fonts(&self) -> &Receiver<Vec<Vec<u8>>> {
        &self.fonts
    }

    /// Returns the picture on screen, or `None` if there is none yet.
    pub fn shown(&self) -> Option<Shown> {
        let info = self.player.info()?;
        let Some(Picture::Frame(frame)) = self.player.frame() else {
            return None;
        };
        Some(Shown {
            frame,
            look: self.tone.look(),
            framing: Framing::new(info.video_size?, info.orientation, &Adjustments::default())?
                .with_sphere(&info.immersive, info.orientation, &Adjustments::default())
                .with_ycbcr(info.video_details.as_ref().and_then(|video| video.ycbcr)),
            feed: self.player.feed(),
        })
    }

    /// Starts the playback, or continues it.
    pub fn play(&mut self) {
        self.player.play();
    }

    /// Pauses the playback.
    pub fn pause(&mut self) {
        self.player.pause();
    }

    /// Shows the picture at `time` in seconds, while the user drags the slider.
    pub fn scrub(&mut self, time: f64) {
        self.player.scrub(Seconds(time));
    }

    /// Moves to `time` in seconds.
    pub fn seek(&mut self, time: f64) {
        self.player.seek(Seconds(time));
    }

    /// Returns `true` if the file plays.
    pub fn is_playing(&self) -> bool {
        self.player.is_playing()
    }

    /// Returns the position in seconds.
    pub fn position(&self) -> f64 {
        self.player.position()
    }

    /// Returns the length in seconds, if the file gives it.
    pub fn duration(&self) -> Option<f64> {
        self.player.duration()
    }

    /// Returns the position and the length as text, such as `00:12` and `03:45`.
    /// The second one is empty if the file does not give its length.
    pub fn times(&self) -> [String; 2] {
        times(self.position(), self.duration())
    }

    /// Moves by `seconds`, which are less than 0 to move back.
    pub fn skip(&mut self, seconds: f64) {
        self.player.seek_by(Seconds(seconds));
    }

    /// Returns `true` if the file has a sound, which has a volume.
    pub fn has_sound(&self) -> bool {
        (self.player.info()).is_some_and(|info| info.tracks(TrackKind::Audio).next().is_some())
    }

    /// Returns the volume, from 0 to 1.
    pub fn volume(&self) -> f32 {
        self.player.volume()
    }

    /// Sets the volume, from 0 to 1.
    pub fn set_volume(&mut self, volume: f32) {
        self.player.set_volume(volume.min(1.0));
    }
}

/// Returns `true` if a file that opened at `opened` kept Quick Look waiting
/// for long enough at `now`.
fn waited_long(opened: Instant, now: Instant) -> bool {
    now.saturating_duration_since(opened) >= LONGEST_WAIT
}

/// Returns the text of an error in one line, without the folder of the file.
fn reason(error: &str, path: &str, name: &str) -> String {
    let error = error.replace(path, name);
    let lines: Vec<_> = error.lines().map(str::trim).collect();
    lines.join(" ")
}

/// The position and the length as text, as macOS writes them. Both have hours
/// if one of them has.
fn times(position: f64, duration: Option<f64>) -> [String; 2] {
    const HOUR: u64 = 3600;
    let position = position.max(0.0) as u64;
    let duration = duration.map(|duration| duration.max(0.0) as u64);
    let has_hours = duration.unwrap_or(0).max(position) >= HOUR;
    let text = |time: u64| {
        let (minutes, seconds) = (time / 60, time % 60);
        match has_hours {
            true => format!("{:02}:{:02}:{seconds:02}", time / HOUR, minutes % 60),
            false => format!("{minutes:02}:{seconds:02}"),
        }
    };
    [text(position), duration.map(text).unwrap_or_default()]
}

#[cfg(test)]
#[path = "tests/preview.rs"]
mod tests;
