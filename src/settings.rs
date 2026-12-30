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
pub use self::audio::{AudioDevice, AudioOutputSettings, MAX_VOLUME_RANGE, ScreenSpeakers};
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
    Debanding, Deblocking, GAMMA_RANGE, MaxResolution, TRANSPARENCY_COLORS, Transparency,
    Upscaling, VideoFit,
};

/// All settings of the app.
///
/// The settings are a GPUI global. Change them with [`Settings::update`]. The
/// settings file stores them as JSON, with the names of these fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeMode,
    /// The color of the app icon.
    pub icon_color: IconColor,
    /// The highest volume that a block can have. 1.0 is the volume of the
    /// file. [`MAX_VOLUME_RANGE`] contains the values that the user can set.
    pub max_volume: f32,
    pub audio_output: AudioOutputSettings,
    /// Whether the sound of a window follows it to another screen.
    ///
    /// The window then plays through the speakers of that screen. This happens
    /// when the user drags the window there, or shows it full screen there. A
    /// window with its own audio output does not change.
    pub sound_follows_screen: bool,
    /// The choice for each screen, by its name. A screen that is not in the
    /// map uses [`sound_follows_screen`](Self::sound_follows_screen).
    ///
    /// This is useful for a monitor without speakers. macOS lists an audio
    /// output for it, and cannot tell it from a TV.
    pub screen_speakers: BTreeMap<String, ScreenSpeakers>,
    pub music_mode: MusicMode,
    pub casting: CastingSettings,
    /// The volume of a new player, from 0.0 to [`max_volume`](Self::max_volume).
    pub default_volume: f32,
    pub autoplay: bool,
    /// What happens when the user opens several files.
    pub several_files: SeveralFiles,
    /// Whether files open in a new window. If the current window is empty,
    /// they open there. A file that the user drops on a window always plays in
    /// that window.
    pub open_in_new_window: bool,
    /// Whether the next episode in the folder plays after a video ends. This
    /// does not apply to a playlist.
    pub play_next_episode: bool,
    /// Whether a countdown shows during the last seconds of a video, before
    /// the next file starts.
    pub next_episode_countdown: bool,
    /// Whether a sound file starts without a gap after the previous sound
    /// file.
    pub gapless: bool,
    pub loop_by_default: bool,
    /// Whether the app writes the details of the MP4, MOV, M4V, 3GP and MPG
    /// files that it opens into the files, so that Get Info of Finder shows
    /// them. This is only for macOS.
    ///
    /// The default is `false`, because this changes files of the user.
    pub get_info_details: bool,
    /// Whether new blocks play every file at the same loudness.
    pub same_loudness: bool,
    /// The equalizer that new blocks start with.
    pub equalizer: media::Equalizer,
    /// Whether a file continues from its last position, with its last tracks
    /// and adjustments. The app keeps them for
    /// [`KEEP_DAYS`](crate::progress::KEEP_DAYS) days.
    pub resume_files: bool,
    /// Whether files in a playlist also continue from their last position.
    /// This needs [`resume_files`](Self::resume_files).
    pub resume_in_playlists: bool,
    pub seek_step_seconds: u32,
    /// The size of the recording of a live stream in megabytes, or 0 for no
    /// recording.
    ///
    /// The recording makes it possible to pause and to seek back. HLS streams
    /// do not need it.
    pub live_recording_megabytes: u32,
    /// Whether the seek bar shows where chapters start.
    pub chapter_marks: bool,
    /// Whether a small picture of the frame shows when the mouse is over the
    /// seek bar.
    pub seek_preview: bool,
    /// Whether subtitles that are off show for a while after the user goes
    /// back once or twice.
    pub recap_subtitles: bool,
    /// How a picture fits into a new block.
    pub video_fit: VideoFit,
    /// How new blocks enlarge a picture. A change also applies to all open
    /// blocks.
    pub upscaling: Upscaling,
    /// Whether new blocks deinterlace video that is marked as interlaced. Each
    /// field becomes one frame. A change also applies to all open blocks.
    pub deinterlace: bool,
    /// Whether a screen refreshes in step with the frame rate of the video in
    /// full screen on it.
    pub match_refresh_rate: bool,
    /// How new blocks smooth the edges of blocks in old video. A change also
    /// applies to all open blocks.
    pub deblocking: Deblocking,
    /// How new blocks smooth the bands in flat areas. A change also applies to
    /// all open blocks.
    pub debanding: Debanding,
    /// The largest resolution for decoded video. A lower limit saves processor
    /// time and memory when many videos play.
    pub max_resolution: MaxResolution,
    /// Whether the GPU decodes video, if it supports the codec.
    pub hardware_decoding: bool,
    pub languages: Languages,
    /// The number of columns in a window with several blocks, or 0 to select
    /// it automatically.
    pub columns: u32,
    /// Whether a player window keeps the aspect ratio of its video when its
    /// size changes.
    pub lock_to_media: bool,
    pub block_focus: BlockFocus,
    /// Whether the name of the block with the focus has the accent color, in a
    /// window with several blocks.
    pub mark_block_in_front: bool,
    pub controls: ControlsVisibility,
    pub controls_size: ControlsSize,
    pub file_names: FileNames,
    /// Whether the top bar shows the picture size, the frame rate and the
    /// codecs.
    pub file_details: bool,
    /// The content of the time display under the seek bar.
    pub time: TimeShown,
    /// The text of the rows in a playlist window.
    pub playlist_rows: PlaylistRows,
    pub panels: PanelLook,
    pub over_video: OverVideo,
    pub float_on_top: FloatOnTop,
    pub full_screen: FullScreen,
    /// Whether the other screens are black while a window is full screen.
    pub black_out_screens: bool,
    /// Whether the windows that were open when the app ended open again when it
    /// starts, with their blocks and playlists.
    pub bring_back_windows: bool,
    /// Whether the app opens an empty window when it starts without a file, and
    /// brings back no windows.
    pub empty_window_at_launch: bool,
    /// Whether the app quits when the last player window closes.
    ///
    /// If this is `false`, the app continues to run without a window. A window
    /// then also closes when its last file closes.
    pub quit_with_last_window: bool,
    /// Whether the app has an icon in the menu bar of macOS. See
    /// [`in_menu_bar`](Self::in_menu_bar).
    pub menu_bar_icon: bool,
    /// Whether the app is hidden from the Dock of macOS. See
    /// [`leaves_dock`](Self::leaves_dock).
    pub hide_from_dock: bool,
    /// Whether an empty window shows a screensaver after
    /// [`screensaver_minutes`](Self::screensaver_minutes) without use. The
    /// buttons disappear, and the logo moves around in the window.
    pub screensaver: bool,
    pub screensaver_minutes: u32,
    /// The gamma for SDR video. It applies to all open videos, and 1.0 changes
    /// nothing.
    pub sdr_gamma: f32,
    /// The gamma for HDR video, which includes Dolby Vision.
    pub hdr_gamma: f32,
    /// How new blocks tone map HDR video. A change also applies to all open
    /// blocks.
    pub tone_mapping: Tone,
    /// What shows in the transparent areas of a video.
    pub transparency: Transparency,
    /// The color for [`Transparency::Color`].
    pub transparency_color: Rgb,
    pub subtitles: SubtitleStyle,
    pub screenshots: ScreenshotSettings,
    pub hotkeys: ChangedKeys,
    /// Whether the command line and scripts can control the app through its
    /// socket.
    ///
    /// The default is `false`. Only the user can turn this on in Settings,
    /// because the app refuses every command until then.
    pub command_line_control: bool,
    /// Whether the app looks for updates one minute after its start and then
    /// once a day. It also downloads them.
    pub check_for_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            icon_color: IconColor::Pink,
            max_volume: 1.0,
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
            get_info_details: false,
            same_loudness: false,
            equalizer: media::Equalizer::default(),
            resume_files: true,
            resume_in_playlists: true,
            // How far the arrow keys seek.
            seek_step_seconds: 5,
            live_recording_megabytes: 2048,
            chapter_marks: true,
            seek_preview: true,
            recap_subtitles: true,
            video_fit: VideoFit::Fit,
            upscaling: Upscaling::Smooth,
            deinterlace: false,
            match_refresh_rate: false,
            deblocking: Deblocking::Off,
            debanding: Debanding::Off,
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
            bring_back_windows: true,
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

/// When to write changed settings to the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Save {
    Now,
    /// Together with the next change that is saved. Use this while the user
    /// drags a slider, or for settings that just came from the disk.
    Later,
}

impl Settings {
    /// Returns the choice for a window that moves to the screen with the name
    /// `screen`.
    pub fn speakers_of_screen(&self, screen: &str) -> ScreenSpeakers {
        let choice = self.screen_speakers.get(screen);
        choice.copied().unwrap_or_default()
    }

    /// Changes the settings and draws all windows again.
    ///
    /// `save` decides when to write the file. If `change` changes nothing, the
    /// windows are not drawn again, but [`Save::Now`] still writes the file.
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

    /// Returns the highest volume of a block, limited to
    /// [`MAX_VOLUME_RANGE`].
    pub fn max_volume(&self) -> f32 {
        self.max_volume
            .clamp(*MAX_VOLUME_RANGE.start(), *MAX_VOLUME_RANGE.end())
    }

    /// Returns the volume of a new player, limited to the range from 0.0 to
    /// the maximum volume.
    pub fn default_volume(&self) -> f32 {
        self.default_volume.clamp(0.0, self.max_volume())
    }

    /// Returns the filters for the video of new blocks.
    pub fn filters(&self) -> filters::Filters {
        filters::Filters {
            deinterlace: self.deinterlace,
            deblock: self.deblocking.filtered(),
            deband: self.debanding.filtered(),
        }
    }

    /// Returns `true` if the app shows its icon in the menu bar. This happens
    /// only if the app can run without a window.
    pub fn in_menu_bar(&self) -> bool {
        self.menu_bar_icon && !self.quit_with_last_window
    }

    /// Returns `true` if the app is hidden from the Dock. This happens only if
    /// it has an icon in the menu bar, because the user must be able to find
    /// it.
    pub fn leaves_dock(&self) -> bool {
        self.hide_from_dock && self.in_menu_bar()
    }

    /// Returns the gamma for SDR and for HDR video, limited to
    /// [`GAMMA_RANGE`].
    pub fn gamma(&self) -> [f32; 2] {
        [self.sdr_gamma, self.hdr_gamma].map(|gamma| {
            if gamma.is_finite() {
                gamma.clamp(*GAMMA_RANGE.start(), *GAMMA_RANGE.end())
            } else {
                1.0
            }
        })
    }

    /// Returns the size of the recording of a live stream in bytes, or 0 for
    /// no recording.
    pub fn live_recording(&self) -> u64 {
        u64::from(self.live_recording_megabytes) * 1024 * 1024
    }

    /// Returns how long an empty window waits before the screensaver starts.
    /// This is at least one minute.
    pub fn screensaver_after(&self) -> Duration {
        Duration::from_secs(u64::from(self.screensaver_minutes.max(1)) * 60)
    }

    /// Returns the number of columns for `count` blocks.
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
