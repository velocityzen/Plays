use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{App, BorrowAppContext, Global};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use subtitles::{
    Rgb, SUBTITLE_COLORS, SUBTITLE_POSITION_RANGE, SUBTITLE_SIZE_RANGE, SubtitleArea, SubtitleEdge,
    SubtitleStyle, SubtitleWeight,
};

use crate::cast::Protocol;
use crate::files::{self, Folder};
use crate::hotkeys::Hotkeys;
use crate::media::picture::Tone;
pub use crate::ui::theme::{PanelLook, ThemeMode};

pub mod fields;
pub mod fonts;
pub mod window;

/// Which Plays' settings a file holds, written in it as `version`, so a
/// file from a later Plays isn't saved over by this one.
pub const VERSION: u64 = 2;
/// The settings' file, in the app's folder.
const FILE: &str = "settings.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoFit {
    /// Show the whole picture, letterboxed.
    Fit,
    /// Fill the block, cropping the edges.
    Fill,
}

impl VideoFit {
    pub const ALL: [Self; 2] = [Self::Fit, Self::Fill];

    /// What commands and the settings file call it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::Fill => "fill",
        }
    }

    /// The other way.
    pub fn other(self) -> Self {
        match self {
            Self::Fit => Self::Fill,
            Self::Fill => Self::Fit,
        }
    }

    /// The one commands call `key`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|fit| fit.key() == key)
    }
}

/// How a picture drawn bigger than the video is scaled up: softly, or in
/// blocks, as pixel art wants. One drawn smaller is mixed smoothly
/// whichever it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Upscaling {
    /// Each screen pixel mixed from the video's pixels around it.
    Smooth,
    /// Each of the video's pixels a block, its edges mixed over a screen
    /// pixel, so blocks look as wide as each other at any size.
    Sharp,
    /// Each of the video's pixels a block with hard edges, some a screen
    /// pixel wider than others where the size isn't a whole multiple.
    Nearest,
}

impl Upscaling {
    pub const ALL: [Self; 3] = [Self::Smooth, Self::Sharp, Self::Nearest];

    /// What commands and the settings file call it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Sharp => "sharp",
            Self::Nearest => "nearest",
        }
    }

    /// The one commands call `key`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|upscaling| upscaling.key() == key)
    }

    /// The next of `ALL` (`back`, the one before), the first after the
    /// last.
    pub fn step(self, back: bool) -> Self {
        let at = Self::ALL.iter().position(|each| *each == self).unwrap_or(0);
        let count = Self::ALL.len();
        let next = if back { at + count - 1 } else { at + 1 };
        Self::ALL[next % count]
    }

    /// As gpui draws it.
    pub fn drawn(self) -> gpui::Upscaling {
        match self {
            Self::Smooth => gpui::Upscaling::Smooth,
            Self::Sharp => gpui::Upscaling::Sharp,
            Self::Nearest => gpui::Upscaling::Nearest,
        }
    }
}

/// The color of Plays' icon (`app::icon`): in the Dock and Finder on
/// macOS, in the desktop's launchers on Linux.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconColor {
    /// The app's own, as it's built.
    #[default]
    Pink,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Grey,
    Black,
    White,
}

impl IconColor {
    /// The square's color at its top and two thirds of the way down, as
    /// macOS draws the icon, it the same below.
    pub fn gradient(self) -> (Rgb, Rgb) {
        let (top, bottom) = match self {
            Self::Pink => (0xff008a, 0xff005e),
            Self::Red => (0xff605b, 0xff0a19),
            Self::Orange => (0xffac00, 0xff8400),
            Self::Yellow => (0xffca00, 0xffbe00),
            Self::Green => (0x00e47c, 0x00ca48),
            Self::Blue => (0x00a6ff, 0x007cff),
            Self::Purple => (0xe078ff, 0xbe4ae5),
            Self::Grey => (0xb5b5ba, 0x8f8f95),
            Self::Black => (0x505052, 0x1c1c1f),
            Self::White => (0xfafafa, 0xe9e8e9),
        };
        (Rgb(top), Rgb(bottom))
    }

    /// The glyph's color: white, but dark on White.
    pub fn glyph(self) -> Rgb {
        match self {
            Self::White => Rgb(0x1c1c1e),
            _ => Rgb(0xffffff),
        }
    }
}

/// How hard the edges are smoothed of the 8 × 8 blocks older codecs leave
/// at low bitrates, as video's decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deblocking {
    Off,
    /// The samples either side of an edge nudged together.
    Light,
    /// Three samples either side averaged, where both sides are flat.
    Strong,
}

impl Deblocking {
    pub const ALL: [Self; 3] = [Self::Off, Self::Light, Self::Strong];

    /// What commands and the settings file call it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Light => "light",
            Self::Strong => "strong",
        }
    }

    /// The one commands call `key`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|deblocking| deblocking.key() == key)
    }

    /// The next of `ALL` (`back`, the one before), the first after the
    /// last.
    pub fn step(self, back: bool) -> Self {
        let at = Self::ALL.iter().position(|each| *each == self).unwrap_or(0);
        let count = Self::ALL.len();
        let next = if back { at + count - 1 } else { at + 1 };
        Self::ALL[next % count]
    }

    /// As frames are filtered by it.
    pub fn filtered(self) -> filters::Deblock {
        match self {
            Self::Off => filters::Deblock::Off,
            Self::Light => filters::Deblock::Light,
            Self::Strong => filters::Deblock::Strong,
        }
    }

    /// The one frames are filtered by as `deblock` says.
    pub fn of(deblock: filters::Deblock) -> Self {
        match deblock {
            filters::Deblock::Off => Self::Off,
            filters::Deblock::Light => Self::Light,
            filters::Deblock::Strong => Self::Strong,
        }
    }
}

/// What shows where video is see-through, as ProRes 4444 can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transparency {
    /// A grey checkerboard, as image editors show it.
    Checkerboard,
    /// `transparency_color`.
    Color,
    /// What's behind the window, the window see-through there.
    SeeThrough,
}

/// The colors the transparency setting offers, with their names.
pub const TRANSPARENCY_COLORS: [(Rgb, &str); 6] = [
    (Rgb(0x000000), "Black"),
    (Rgb(0x808080), "Grey"),
    (Rgb(0xffffff), "White"),
    (Rgb(0x00b140), "Green"),
    (Rgb(0x0047bb), "Blue"),
    (Rgb(0xff00ff), "Magenta"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaxResolution {
    Original,
    P2160,
    P1080,
    P720,
    P480,
}

impl MaxResolution {
    pub fn short_side(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::P2160 => Some(2160),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
        }
    }
}

/// Which of several blocks in a window has the focus, in front: the one
/// shortcuts and the menu bar's commands go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockFocus {
    /// The one the mouse is over, or was last.
    UnderMouse,
    /// The one clicked last, or gone to from the keyboard, as a window is.
    Clicked,
}

/// How much of the name of the file it plays a block's top bar shows,
/// where there's room for it; a label the block was given shows as given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileNames {
    Full,
    /// Without its extension.
    NoExtension,
    Off,
}

/// How the time under a block's seek bar shows: how precisely, what it
/// shows after where the file is, and when the file ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeShown {
    pub precision: TimePrecision,
    pub duration: TimeDuration,
    /// The time of day the file ends, at the speed it plays.
    pub ends: bool,
}

/// How precisely the time under a seek bar shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimePrecision {
    /// Whole seconds: `1:23`.
    #[default]
    Seconds,
    /// `1:23.456`.
    Milliseconds,
    /// A video's frames, as timecode, its hours always: `0:01:23:12`.
    /// Sound, which has none, shows milliseconds.
    Frames,
}

/// What the time under a seek bar shows after where the file is: how long
/// it is, or how long is left of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeDuration {
    #[default]
    Total,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlsVisibility {
    Always,
    OnHover,
}

/// Which panels show over the video, each turned off to keep the picture
/// clear of it. Notes on what's wrong show whatever these say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverVideo {
    /// The seek bar and the buttons at the bottom.
    pub controls: bool,
    /// The file's name and the buttons at the top.
    pub top_bar: bool,
    /// The switcher: the reel a shortcut rolls to the track, speed, aspect
    /// ratio, crop or tone mapping picked.
    pub track_switcher: bool,
    /// What a shortcut changed, like the volume.
    pub notes: bool,
}

impl Default for OverVideo {
    fn default() -> Self {
        Self {
            controls: true,
            top_bar: true,
            track_switcher: true,
            notes: true,
        }
    }
}

/// One of the panels over the video, as `OverVideo` has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Controls,
    TopBar,
    TrackSwitcher,
    Notes,
}

impl Panel {
    /// Every one, in the order settings and events list them.
    pub const ALL: [Self; 4] = [
        Self::Controls,
        Self::TopBar,
        Self::TrackSwitcher,
        Self::Notes,
    ];

    /// Its key, as settings and commands name it.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Controls => "controls",
            Self::TopBar => "top_bar",
            Self::TrackSwitcher => "track_switcher",
            Self::Notes => "notes",
        }
    }

    /// Whether it shows, in `over_video`.
    fn shown_in(self, over_video: &mut OverVideo) -> &mut bool {
        match self {
            Self::Controls => &mut over_video.controls,
            Self::TopBar => &mut over_video.top_bar,
            Self::TrackSwitcher => &mut over_video.track_switcher,
            Self::Notes => &mut over_video.notes,
        }
    }

    /// Whether `over_video` shows it.
    pub fn shows(self, mut over_video: OverVideo) -> bool {
        *self.shown_in(&mut over_video)
    }
}

impl OverVideo {
    /// None shown.
    pub const NONE: Self = Self {
        controls: false,
        top_bar: false,
        track_switcher: false,
        notes: false,
    };

    /// The panels shown, by their keys.
    pub fn visible(self) -> Vec<&'static str> {
        Panel::ALL
            .into_iter()
            .filter(|panel| panel.shows(self))
            .map(Panel::key)
            .collect()
    }

    /// Whether each panel shows, in the order of `Panel::ALL`.
    pub fn shown(self) -> [bool; 4] {
        Panel::ALL.map(|panel| panel.shows(self))
    }

    /// Whether any panel shows: all of them are on, as one.
    pub fn any(self) -> bool {
        self != Self::NONE
    }

    /// The panels `visible` names, by their keys, shown, and the rest
    /// hidden.
    pub fn showing(visible: &[impl AsRef<str>]) -> Self {
        let mut showing = Self::NONE;
        for panel in Panel::ALL {
            *panel.shown_in(&mut showing) = visible.iter().any(|name| name.as_ref() == panel.key());
        }
        showing
    }

    /// With `panel` shown as `turn` has it, given whether it shows; or,
    /// for none, each panel shown, or each hidden, as `turn` has them,
    /// given whether any shows.
    #[must_use]
    pub fn switched(mut self, panel: Option<Panel>, turn: impl FnOnce(bool) -> bool) -> Self {
        match panel {
            Some(panel) => {
                let shown = panel.shown_in(&mut self);
                *shown = turn(*shown);
                self
            }
            None if turn(self.any()) => Self::default(),
            None => Self::NONE,
        }
    }

    /// As it is, but for `panel`, or with none every panel, as `from` has
    /// it.
    #[must_use]
    pub fn with(mut self, panel: Option<Panel>, from: Self) -> Self {
        match panel {
            Some(panel) => {
                *panel.shown_in(&mut self) = panel.shows(from);
                self
            }
            None => from,
        }
    }

    /// As it is, but for the panels `old` and `new` tell apart, which are
    /// as `new` has them: what a window or block shows as those it's in
    /// change.
    #[must_use]
    pub fn follow(self, old: Self, new: Self) -> Self {
        let pick = |own, old, new| if old == new { own } else { new };
        Self {
            controls: pick(self.controls, old.controls, new.controls),
            top_bar: pick(self.top_bar, old.top_bar, new.top_bar),
            track_switcher: pick(self.track_switcher, old.track_switcher, new.track_switcher),
            notes: pick(self.notes, old.notes, new.notes),
        }
    }
}

/// How an audio file's block looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicMode {
    /// What plays behind its cover.
    pub visualizer: Visualizer,
    /// Its codec, bits, sample rate, channels and bit rate, under its tags.
    pub show_quality: bool,
    /// A blur of its cover's colors fills the block behind it, where it
    /// has a cover.
    pub cover_background: bool,
}

impl Default for MusicMode {
    fn default() -> Self {
        Self {
            visualizer: Visualizer::Speaker,
            show_quality: true,
            cover_background: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visualizer {
    None,
    /// A speaker whose cone moves with the level.
    Speaker,
}

/// The languages to play a file's audio and show its subtitles in, first
/// first, each by its code (`tracks::language`): a file opens with the
/// first it has. None leaves it to the file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Languages {
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
}

/// Whether player windows stay above other apps' windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FloatOnTop {
    Off,
    Always,
    /// Only a window with something playing in it.
    WhilePlaying,
}

impl FloatOnTop {
    /// `mode` turned on, or off, as `turn` has it, given whether it's on:
    /// off, only if it's the one on.
    pub fn switched(self, mode: Self, turn: impl FnOnce(bool) -> bool) -> Self {
        match (self == mode, turn(self == mode)) {
            (_, true) => mode,
            (true, false) => Self::Off,
            (false, false) => self,
        }
    }
}

/// What several files opened at once, or a folder's, do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeveralFiles {
    /// Each opens in a block of its own, all playing.
    #[default]
    Together,
    /// They open in one block, which plays them one after another.
    Playlist,
    /// Each opens in a window of its own, all playing.
    Windows,
}

/// How player windows go full screen, on macOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullScreen {
    /// In a Space of their own, as macOS has it.
    #[default]
    OwnSpace,
    /// Over their screen, leaving the other screens as they are.
    OverScreen,
}

impl FullScreen {
    pub fn style(self) -> gpui::FullscreenStyle {
        match self {
            Self::OwnSpace => gpui::FullscreenStyle::OwnSpace,
            Self::OverScreen => gpui::FullscreenStyle::OverDisplay,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotFormat {
    Png,
    Jpeg,
}

impl ScreenshotFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

/// How screenshots of HDR video are saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotHdr {
    /// Tone mapped, as an SDR screen shows it.
    Sdr,
    /// As it is, in a 16-bit PNG tagged BT.2020 PQ or HLG.
    Keep,
}

/// Where screenshots go and what they are like.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenshotSettings {
    /// `None` for the Pictures folder.
    pub folder: Option<PathBuf>,
    pub format: ScreenshotFormat,
    /// JPEG quality, from 1 to 100.
    pub jpeg_quality: u8,
    /// With the subtitles showing drawn in.
    pub subtitles: bool,
    pub hdr: ScreenshotHdr,
}

pub const JPEG_QUALITY_RANGE: RangeInclusive<u8> = 50..=100;

impl Default for ScreenshotSettings {
    fn default() -> Self {
        Self {
            folder: None,
            format: ScreenshotFormat::Png,
            jpeg_quality: 90,
            subtitles: true,
            hdr: ScreenshotHdr::Sdr,
        }
    }
}

impl ScreenshotSettings {
    /// The folder screenshots go to: the one picked, else Pictures (or
    /// home, on a system without one).
    pub fn folder(&self) -> Option<PathBuf> {
        self.folder
            .clone()
            .or_else(dirs::picture_dir)
            .or_else(dirs::home_dir)
    }

    /// The format a screenshot is saved in: PNG for video with `alpha`,
    /// which keeps it, else the one picked.
    pub fn format_for(&self, alpha: bool) -> ScreenshotFormat {
        if alpha {
            ScreenshotFormat::Png
        } else {
            self.format
        }
    }

    /// Whether HDR video is saved as HDR, which only PNG can be.
    pub fn keeps_hdr(&self) -> bool {
        self.hdr == ScreenshotHdr::Keep && self.format == ScreenshotFormat::Png
    }

    pub fn jpeg_quality(&self) -> u8 {
        self.jpeg_quality
            .clamp(*JPEG_QUALITY_RANGE.start(), *JPEG_QUALITY_RANGE.end())
    }
}

/// An audio output picked in Settings → Audio.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    /// What the system knows it by, from run to run.
    pub id: String,
    /// What it is called, to show while it isn't connected.
    pub name: String,
}

/// Which audio output everything plays through.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioOutputSettings {
    /// `None` for the system's default output, whichever it is.
    pub device: Option<AudioDevice>,
    /// While the device picked isn't connected, play through nothing until
    /// it is, rather than the system's default.
    pub wait_for_device: bool,
}

impl Default for AudioOutputSettings {
    fn default() -> Self {
        Self {
            device: None,
            wait_for_device: true,
        }
    }
}

/// Which protocols look for devices to cast to, and how subtitles go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CastingSettings {
    /// Each protocol turned on or off, kept by its name ("Chromecast",
    /// "DLNA"). One left out is on.
    pub look_with: BTreeMap<Protocol, bool>,
    /// Text subtitles are always drawn into the video, looking just as they
    /// do in Plays, even where the video would otherwise go as it is: it's
    /// re-encoded to draw them. They're drawn in anyway where the video is
    /// re-encoded, and where the device can't show them as Plays does: ASS
    /// and SSA subtitles, and any sent to a DLNA TV.
    pub draw_text_subtitles: bool,
    /// Other Plays on the network can cast here: this one advertises itself
    /// and listens for them. Off, as listening has macOS ask whether Plays
    /// may use the network first.
    pub receive: bool,
    /// What other Plays show this one as; empty for this computer's name.
    pub receive_name: String,
}

impl CastingSettings {
    pub fn looks_with(&self, protocol: Protocol) -> bool {
        self.look_with.get(&protocol).copied().unwrap_or(true)
    }
}

/// Whether a window moved to a screen plays through its speakers
/// (`Settings::screen_speakers`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenSpeakers {
    /// As `Settings::sound_follows_screen` says.
    #[default]
    Default,
    /// Never: it plays as the app does there.
    Never,
    /// Always, whatever it played through.
    Always,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeMode,
    /// Plays' icon's color, as `app::icon` shows it.
    pub icon_color: IconColor,
    /// Volume applied on top of every player's own volume.
    pub master_volume: f32,
    pub audio_output: AudioOutputSettings,
    /// A window Output Device puts full screen on another screen plays
    /// through that screen's speakers while it is there, and one dragged
    /// to another screen takes its sound from one screen's speakers to
    /// the other's, unless it plays through an output picked for it.
    pub sound_follows_screen: bool,
    /// What a window moved to each screen, by its name, does with its
    /// sound; one not here as `sound_follows_screen` says. An output named
    /// after a screen can have no speakers behind it, as a monitor's over
    /// HDMI, which macOS can't tell from a TV's.
    pub screen_speakers: BTreeMap<String, ScreenSpeakers>,
    pub music_mode: MusicMode,
    pub casting: CastingSettings,
    /// Volume new players start at.
    pub default_volume: f32,
    pub autoplay: bool,
    /// Several files opened at once play together or one after another.
    pub several_files: SeveralFiles,
    /// A video played to its end, not in a playlist, goes on to its next
    /// episode in its folder (`Neighbors::next_episode`), where there's one.
    pub play_next_episode: bool,
    /// Over a video's last seconds as it goes on to the next file, Next
    /// Episode shows them counting down; else it goes on without showing
    /// anything.
    pub next_episode_countdown: bool,
    /// A sound file runs straight into the sound file that plays on after
    /// it, with no gap between them (`Playback::run_on`).
    pub gapless: bool,
    pub loop_by_default: bool,
    /// Start a file opened again where it was left, as it was set to play,
    /// within a while (`progress::KEEP_DAYS`).
    pub resume_files: bool,
    /// Files in a playlist resume too, as `resume_files` says; else each
    /// opens there as if it had never played.
    pub resume_in_playlists: bool,
    pub seek_step_seconds: u32,
    /// How much of a live stream but HLS is recorded as it plays, to seek
    /// back and pause in, in megabytes: none, it isn't.
    pub live_recording_megabytes: u32,
    /// Mark where a file's chapters start on its seek bar.
    pub chapter_marks: bool,
    /// Hovering a block's seek bar shows a picture of the frame under the
    /// pointer over its time; off, its players decode none (`Preview`).
    pub seek_preview: bool,
    /// How blocks start fitting their pictures; Video → Fill changes one.
    pub video_fit: VideoFit,
    /// How blocks start scaling their pictures up, every open one too as
    /// it changes; Video → Upscaling changes one.
    pub upscaling: Upscaling,
    /// Whether blocks start deinterlacing video marked interlaced, a
    /// frame each field, every open one too as it changes; Video →
    /// Deinterlace changes one.
    pub deinterlace: bool,
    /// How blocks start deblocking video, every open one too as it
    /// changes; Video → Deblocking changes one.
    pub deblocking: Deblocking,
    /// The most a block decodes its video to, Full by default; lower
    /// limits save CPU and memory with many videos.
    pub max_resolution: MaxResolution,
    /// Decode video on the GPU when the hardware supports it.
    pub hardware_decoding: bool,
    pub languages: Languages,
    /// 0 picks a column count automatically.
    pub columns: u32,
    pub block_focus: BlockFocus,
    /// In a window of several blocks, the name of the one in front glows
    /// in the accent color while its top bar shows.
    pub mark_block_in_front: bool,
    pub controls: ControlsVisibility,
    pub file_names: FileNames,
    /// What the file is, beside its name in a block's top bar: its
    /// picture's size, frame rate and codecs.
    pub file_details: bool,
    /// The time under each block's seek bar.
    pub time: TimeShown,
    pub panels: PanelLook,
    pub over_video: OverVideo,
    pub float_on_top: FloatOnTop,
    pub full_screen: FullScreen,
    /// Cover the other screens in black while a window is full screen.
    pub black_out_screens: bool,
    /// Launched with nothing to open, Plays opens an empty window; else
    /// none, till something opens one.
    pub empty_window_at_launch: bool,
    /// Closing the last player window quits Plays; else it keeps running
    /// with no window open, and a window closes with the last file closed
    /// in it.
    pub quit_with_last_window: bool,
    /// An empty window left alone in front for `screensaver_minutes` fades
    /// its buttons out and bounces its logo off its edges.
    pub screensaver: bool,
    pub screensaver_minutes: u32,
    /// Gamma for SDR video, for every open video at once; 1 leaves it be.
    pub sdr_gamma: f32,
    /// Gamma for HDR video (Dolby Vision included).
    pub hdr_gamma: f32,
    /// How blocks tone map HDR at first, every open one too as it changes:
    /// Auto, by the video's own curves, where it has them, else BT.2390's;
    /// or by one of Plays'. B and Shift+B change it in each.
    pub tone_mapping: Tone,
    /// What shows where video is see-through.
    pub transparency: Transparency,
    /// What `Transparency::Color` shows.
    pub transparency_color: Rgb,
    pub subtitles: SubtitleStyle,
    pub screenshots: ScreenshotSettings,
    pub hotkeys: Hotkeys,
    /// Let a command line, `plays` and scripts, run commands and hear what
    /// changes, over the socket. Off until turned on in Settings: a command
    /// line can't turn it on, as it's refused.
    pub command_line_control: bool,
    /// Check for updates a minute after starting and once a day, and
    /// download what's found.
    pub check_for_updates: bool,
}

/// The gamma the settings offer.
pub const GAMMA_RANGE: RangeInclusive<f32> = 0.5..=2.0;

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            icon_color: IconColor::Pink,
            master_volume: 1.0,
            audio_output: AudioOutputSettings::default(),
            sound_follows_screen: true,
            screen_speakers: BTreeMap::new(),
            music_mode: MusicMode::default(),
            casting: CastingSettings::default(),
            default_volume: 0.8,
            autoplay: true,
            several_files: SeveralFiles::Together,
            play_next_episode: true,
            next_episode_countdown: true,
            gapless: true,
            loop_by_default: false,
            resume_files: true,
            resume_in_playlists: true,
            // How far the arrow keys seek.
            seek_step_seconds: 5,
            live_recording_megabytes: 2048,
            chapter_marks: true,
            seek_preview: true,
            video_fit: VideoFit::Fit,
            upscaling: Upscaling::Smooth,
            deinterlace: false,
            deblocking: Deblocking::Off,
            max_resolution: MaxResolution::Original,
            hardware_decoding: true,
            languages: Languages::default(),
            columns: 0,
            block_focus: BlockFocus::UnderMouse,
            mark_block_in_front: false,
            controls: ControlsVisibility::OnHover,
            file_names: FileNames::Full,
            file_details: true,
            time: TimeShown::default(),
            panels: PanelLook::Frosted,
            over_video: OverVideo::default(),
            float_on_top: FloatOnTop::Off,
            full_screen: FullScreen::OwnSpace,
            black_out_screens: false,
            empty_window_at_launch: true,
            quit_with_last_window: true,
            screensaver: true,
            screensaver_minutes: 5,
            sdr_gamma: 1.0,
            hdr_gamma: 1.0,
            tone_mapping: Tone::Auto,
            transparency: Transparency::Checkerboard,
            transparency_color: Rgb(0x000000),
            subtitles: SubtitleStyle::default(),
            screenshots: ScreenshotSettings::default(),
            hotkeys: Hotkeys::default(),
            command_line_control: false,
            check_for_updates: true,
        }
    }
}

impl Global for Settings {}

/// When changed settings are written to disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Save {
    Now,
    /// With the next change saved now, if any: a slider's while it's
    /// dragged, or those just read from disk.
    Later,
}

impl Settings {
    /// Whether a window moved to the screen named `screen` plays through
    /// its speakers.
    pub fn speakers_of_screen(&self, screen: &str) -> ScreenSpeakers {
        let choice = self.screen_speakers.get(screen);
        choice.copied().unwrap_or_default()
    }

    /// Change the settings, re-render every window, and write them to disk
    /// when `save` says. A change that leaves them as they were, as a
    /// slider moved less than a step, tells nothing and re-renders
    /// nothing, though it's still saved if asked.
    pub fn update(cx: &mut App, save: Save, change: impl FnOnce(&mut Settings)) {
        let mut changed = cx.global::<Settings>().clone();
        change(&mut changed);
        if changed == *cx.global::<Settings>() {
            if save == Save::Now {
                changed.save(cx);
            }
            return;
        }
        cx.update_global::<Settings, _>(|settings, cx| {
            *settings = changed;
            if save == Save::Now {
                settings.save(cx);
            }
        });
        cx.refresh_windows();
    }

    /// Where the settings are saved: in the app's folder, so nowhere in
    /// tests and smoke runs, which must never read or write the real ones.
    pub fn path(cx: &App) -> Option<PathBuf> {
        Folder::of(cx).file(FILE)
    }

    /// The settings saved in `folder`, or the defaults.
    pub fn load(folder: &Folder) -> Self {
        folder
            .file(FILE)
            .map_or_else(Self::default, |path| Self::load_from(&path))
    }

    /// The settings in `path`, each value read on its own: one a setting
    /// can't take leaves just that setting as Plays starts it out. A file
    /// not read whole, not all UTF-8, which is read as near as it can be,
    /// or from a later Plays, whose settings this one would lose saving
    /// over it, is kept beside it as `settings.json.bad`; one that can't be
    /// read at all is moved there.
    fn load_from(path: &Path) -> Self {
        let Some(bytes) = files::read_or_set_aside(path) else {
            return Self::default();
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut wrong = Vec::new();
        if let Cow::Owned(_) = text {
            wrong.push("it isn't all UTF-8".to_owned());
        }
        let settings = match serde_json::from_str(&text) {
            Ok(Value::Object(mut fields)) => {
                let version = fields.remove("version").and_then(|v| v.as_u64());
                if let Some(version) = version.filter(|version| *version > VERSION) {
                    wrong.push(format!("it's from a later Plays (version {version})"));
                }
                let (settings, unread) = leniently(fields);
                wrong.extend(unread.iter().map(|at| format!("{at} can't be read")));
                settings
            }
            Ok(_) => {
                wrong.push("it isn't settings".into());
                Self::default()
            }
            Err(err) => {
                wrong.push(err.to_string());
                Self::default()
            }
        };
        if !wrong.is_empty() {
            files::keep_aside(path, &bytes, &wrong.join(", "));
        }
        settings
    }

    /// The settings `keys` name, at the top of the file in `folder`, read
    /// as `load` reads them, and the rest as Plays starts them out: for
    /// the command line, which needs few of them, and leaves the file as
    /// it is, however it reads.
    pub fn load_only(folder: &Folder, keys: &[&str]) -> Self {
        let Some(bytes) = folder.file(FILE).and_then(|path| std::fs::read(path).ok()) else {
            return Self::default();
        };
        let Ok(Value::Object(mut fields)) = serde_json::from_str(&String::from_utf8_lossy(&bytes))
        else {
            return Self::default();
        };
        fields.retain(|key, _| keys.contains(&key.as_str()));
        leniently(fields).0
    }

    /// Save them in the app's folder, soon, off the UI thread, as a full
    /// flush can take a while: several saves in a row are written once.
    pub fn save(&self, cx: &mut App) {
        if let Some(path) = Self::path(cx) {
            files::write_soon(path, self.to_json().into_bytes(), cx);
        }
    }

    /// Save the app's settings in their file now, as it's about to be
    /// shown, after any save under way, and in place of any waiting.
    pub fn save_now(cx: &mut App) {
        if let Some(path) = Self::path(cx) {
            let json = cx.global::<Self>().to_json();
            files::write_now(path, json.into_bytes(), cx);
        }
    }

    /// The settings as their file holds them, this Plays' version first.
    pub fn to_json(&self) -> String {
        #[derive(Serialize)]
        struct File<'a> {
            version: u64,
            #[serde(flatten)]
            settings: &'a Settings,
        }
        let file = File {
            version: VERSION,
            settings: self,
        };
        serde_json::to_string_pretty(&file).unwrap_or_default()
    }

    /// Settings from a file someone picked, such as one exported: a JSON
    /// object with some of the settings in it, and the defaults for the
    /// rest. Read as they're loaded, each value on its own: one this Plays
    /// can't take, as from a later one, leaves just that setting as it
    /// starts out. One with none of them in it is some other file.
    pub fn import(text: &str) -> anyhow::Result<Self> {
        let value: serde_json::Value = serde_json::from_str(text)?;
        let known = serde_json::to_value(Self::default())?;
        let (Value::Object(mut fields), Some(known)) = (value, known.as_object()) else {
            anyhow::bail!("It isn't a Plays settings file.");
        };
        if !fields.keys().any(|key| known.contains_key(key)) {
            anyhow::bail!("It isn't a Plays settings file.");
        }
        fields.remove("version");
        let (settings, unread) = leniently(fields);
        if !unread.is_empty() {
            log::warn!("importing settings: {} can't be read", unread.join(", "));
        }
        Ok(settings)
    }

    /// Volume on top of every player's own, full at most whatever the file
    /// says.
    pub fn master_volume(&self) -> f32 {
        self.master_volume.clamp(0.0, 1.0)
    }

    /// Volume new players start at, full at most whatever the file says.
    pub fn default_volume(&self) -> f32 {
        self.default_volume.clamp(0.0, 1.0)
    }

    /// How blocks start filtering their video's frames as they're
    /// decoded.
    pub fn filters(&self) -> filters::Filters {
        filters::Filters {
            deinterlace: self.deinterlace,
            deblock: self.deblocking.filtered(),
        }
    }

    /// Gamma for SDR and HDR video, within `GAMMA_RANGE` whatever the file
    /// says.
    pub fn gamma(&self) -> [f32; 2] {
        [self.sdr_gamma, self.hdr_gamma].map(|gamma| {
            if gamma.is_finite() {
                gamma.clamp(*GAMMA_RANGE.start(), *GAMMA_RANGE.end())
            } else {
                1.0
            }
        })
    }

    /// How much of a live stream but HLS is recorded, in bytes: none, it
    /// isn't.
    pub fn live_recording(&self) -> u64 {
        u64::from(self.live_recording_megabytes) * 1024 * 1024
    }

    /// How long an empty window rests before its screensaver starts: a
    /// minute at least.
    pub fn screensaver_after(&self) -> Duration {
        Duration::from_secs(u64::from(self.screensaver_minutes.max(1)) * 60)
    }

    pub fn columns_for(&self, count: usize) -> usize {
        match self.columns {
            0 => (count as f64).sqrt().ceil().max(1.0) as usize,
            n => n as usize,
        }
    }
}

/// `fields` laid over `T` as it starts out, each value kept only if `T`
/// still reads with it; and where those it couldn't keep were, in the
/// order they come. All at once first, as a file is mostly read whole:
/// only where that won't read, in halves, down to a value at a time.
fn leniently<T: Default + Serialize + DeserializeOwned>(
    fields: Map<String, Value>,
) -> (T, Vec<String>) {
    let mut read = serde_json::to_value(T::default()).unwrap_or_default();
    let mut values = Vec::new();
    if let Some(known) = read.as_object() {
        laid(known, &[], fields, &mut values);
    }
    let mut unread = Vec::new();
    lay_over::<T>(&mut read, values, &mut unread);
    (T::deserialize(&read).unwrap_or_default(), unread)
}

/// A value of the file, where it goes; once laid over, what was there,
/// to put back.
struct Laid {
    path: Vec<String>,
    key: String,
    value: Option<Value>,
}

impl Laid {
    /// Swap it with what's at its place in `root`: twice, as it was.
    fn swap(&mut self, root: &mut Value) {
        let Some(here) = object_at(root, &self.path) else {
            return;
        };
        self.value = match self.value.take() {
            Some(value) => here.insert(self.key.clone(), value),
            None => here.remove(&self.key),
        };
    }

    /// Where it is, as its keys joined by dots.
    fn at(&self) -> String {
        let mut at = self.path.join(".");
        if !at.is_empty() {
            at.push('.');
        }
        at + &self.key
    }
}

/// Each value of `fields`, at `path`, into `values`: going into those
/// objects `known`, what's at `path` as `T` starts out, has too.
fn laid(
    known: &Map<String, Value>,
    path: &[String],
    fields: Map<String, Value>,
    values: &mut Vec<Laid>,
) {
    for (key, value) in fields {
        match (value, known.get(&key)) {
            (Value::Object(inner), Some(Value::Object(known))) => {
                laid(known, &[path, &[key]].concat(), inner, values);
            }
            (value, _) => values.push(Laid {
                path: path.to_vec(),
                key,
                value: Some(value),
            }),
        }
    }
}

/// Lay `values` over `root`, keeping them if `T` reads the whole with
/// them (`reads_whole`), else each half on its own, down to one alone,
/// which is put back and noted in `unread`.
fn lay_over<T: Serialize + DeserializeOwned>(
    root: &mut Value,
    mut values: Vec<Laid>,
    unread: &mut Vec<String>,
) {
    if values.is_empty() {
        return;
    }
    values.iter_mut().for_each(|value| value.swap(root));
    if reads_whole::<T>(root) {
        return;
    }
    values.iter_mut().rev().for_each(|value| value.swap(root));
    if let [one] = values.as_slice() {
        unread.push(one.at());
        return;
    }
    let second = values.split_off(values.len() / 2);
    lay_over::<T>(root, values, unread);
    lay_over::<T>(root, second, unread);
}

#[cfg(test)]
thread_local! {
    /// How many times `reads_whole` read something, on this thread.
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether `T` reads `value`, and reads again what it writes of it: a
/// number too big for its setting reads as infinity, which JSON can't hold.
fn reads_whole<T: Serialize + DeserializeOwned>(value: &Value) -> bool {
    #[cfg(test)]
    READS.with(|reads| reads.set(reads.get() + 1));
    T::deserialize(value)
        .ok()
        .and_then(|read| serde_json::to_value(read).ok())
        .is_some_and(|written| T::deserialize(&written).is_ok())
}

fn object_at<'a>(root: &'a mut Value, path: &[String]) -> Option<&'a mut Map<String, Value>> {
    path.iter()
        .try_fold(root, |value, key| value.get_mut(key))?
        .as_object_mut()
}

#[cfg(test)]
#[path = "tests/settings.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/settings_properties.rs"]
mod properties;
