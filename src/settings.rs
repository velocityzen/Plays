use std::collections::BTreeMap;
use std::time::Duration;

use gpui::{App, BorrowAppContext, Global};
use serde::{Deserialize, Serialize};

pub use subtitles::{
    Rgb, SUBTITLE_COLORS, SUBTITLE_POSITION_RANGE, SUBTITLE_SIZE_RANGE, SubtitleArea, SubtitleEdge,
    SubtitleStyle, SubtitleWeight,
};

use media::picture::Tone;
pub use ui::theme::{PanelLook, ThemeMode};

pub mod fields;

mod appearance;
mod audio;
mod casting;
mod keys;
mod languages;
mod music;
mod playback;
mod playlist;
mod saved;
mod screenshots;
mod video;

pub use self::appearance::{
    BlockFocus, ControlsSize, ControlsVisibility, FileNames, FloatOnTop, FullScreen, IconColor,
    OverVideo, Panel,
};
pub use self::audio::{AudioDevice, AudioOutputSettings, ScreenSpeakers};
pub use self::casting::{CastingSettings, Protocol};
pub use self::keys::ChangedKeys;
pub use self::languages::Languages;
pub use self::music::{MusicMode, Visualizer};
pub use self::playback::{SeveralFiles, TimeDuration, TimePrecision, TimeShown};
pub use self::playlist::{PlaylistRows, RowFormat};
pub use self::screenshots::{
    JPEG_QUALITY_RANGE, ScreenshotFormat, ScreenshotHdr, ScreenshotSettings,
};
pub use self::video::{
    Deblocking, GAMMA_RANGE, MaxResolution, TRANSPARENCY_COLORS, Transparency, Upscaling, VideoFit,
};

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
    /// What's opened goes to a new window, unless the window it would go
    /// to is empty; what's dropped on a window plays there.
    pub open_in_new_window: bool,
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
    /// Player windows keep the shape of their media as they're resized,
    /// each block's cell as its video is, and take the new one as that
    /// changes.
    pub lock_to_media: bool,
    pub block_focus: BlockFocus,
    /// In a window of several blocks, the name of the one in front glows
    /// in the accent color while its top bar shows.
    pub mark_block_in_front: bool,
    pub controls: ControlsVisibility,
    pub controls_size: ControlsSize,
    pub file_names: FileNames,
    /// What the file is, beside its name in a block's top bar: its
    /// picture's size, frame rate and codecs.
    pub file_details: bool,
    /// The time under each block's seek bar.
    pub time: TimeShown,
    /// What the rows of a playlist's window say.
    pub playlist_rows: PlaylistRows,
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
    /// Kept running with no window open, Plays has an icon in the menu bar,
    /// whose menu controls it (macOS): see `in_menu_bar`.
    pub menu_bar_icon: bool,
    /// With that icon, Plays isn't in the Dock while no window is open
    /// (macOS): see `leaves_dock`.
    pub hide_from_dock: bool,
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
    pub hotkeys: ChangedKeys,
    /// Let a command line, `plays` and scripts, run commands and hear what
    /// changes, over the socket. Off until turned on in Settings: a command
    /// line can't turn it on, as it's refused.
    pub command_line_control: bool,
    /// Check for updates a minute after starting and once a day, and
    /// download what's found.
    pub check_for_updates: bool,
}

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
            open_in_new_window: false,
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
            lock_to_media: false,
            block_focus: BlockFocus::UnderMouse,
            mark_block_in_front: false,
            controls: ControlsVisibility::OnHover,
            controls_size: ControlsSize::Full,
            file_names: FileNames::Full,
            file_details: true,
            time: TimeShown::default(),
            playlist_rows: PlaylistRows::default(),
            panels: PanelLook::Frosted,
            over_video: OverVideo::default(),
            float_on_top: FloatOnTop::Off,
            full_screen: FullScreen::OwnSpace,
            black_out_screens: false,
            empty_window_at_launch: true,
            quit_with_last_window: true,
            menu_bar_icon: false,
            hide_from_dock: false,
            screensaver: true,
            screensaver_minutes: 5,
            sdr_gamma: 1.0,
            hdr_gamma: 1.0,
            tone_mapping: Tone::Auto,
            transparency: Transparency::Checkerboard,
            transparency_color: Rgb(0x000000),
            subtitles: SubtitleStyle::default(),
            screenshots: ScreenshotSettings::default(),
            hotkeys: ChangedKeys::default(),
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

    /// Whether Plays has its icon in the menu bar: only where it keeps
    /// running with no window open.
    pub fn in_menu_bar(&self) -> bool {
        self.menu_bar_icon && !self.quit_with_last_window
    }

    /// Whether Plays leaves the Dock while no window is open: only with its
    /// icon in the menu bar, as nothing would show it runs.
    pub fn leaves_dock(&self) -> bool {
        self.hide_from_dock && self.in_menu_bar()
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

#[cfg(test)]
#[path = "tests/settings.rs"]
mod tests;
