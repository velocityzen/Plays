//! A list of all settings, for the `settings` commands and the command
//! palette.
//!
//! Each [`Field`] has the key of the setting, which is its path in the
//! settings file, such as `subtitles.size`. It also has the title and the pane
//! in the Settings window, and the values that it accepts. The Settings window
//! uses the same lists of choices, so a command can set the same values as a
//! click.

use std::borrow::Cow;
use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::equalizer;
use crate::pattern::{self, MAX_PATTERN_CHARS};
use media::hdr::ToneCurve;
use media::picture::Tone;
use media::tracks;
use media::{BANDS, MAX_BAND_GAIN};

use super::{
    BlockFocus, ControlsSize, ControlsVisibility, Deblocking, FileNames, FloatOnTop, FullScreen,
    GAMMA_RANGE, IconColor, JPEG_QUALITY_RANGE, MaxResolution, PanelLook, Protocol, RowFormat,
    SUBTITLE_COLORS, SUBTITLE_POSITION_RANGE, SUBTITLE_SIZE_RANGE, ScreenSpeakers,
    ScreenshotFormat, ScreenshotHdr, Settings, SeveralFiles, SubtitleArea, SubtitleEdge,
    SubtitleWeight, TRANSPARENCY_COLORS, ThemeMode, TimeDuration, TimePrecision, Transparency,
    Upscaling, VideoFit, Visualizer,
};

/// The themes with their titles.
pub const THEMES: [(ThemeMode, &str); 3] = [
    (ThemeMode::System, "System"),
    (ThemeMode::Dark, "Dark"),
    (ThemeMode::Light, "Light"),
];

/// The icon colors with their titles.
pub const ICON_COLORS: [(IconColor, &str); 10] = [
    (IconColor::Pink, "Pink"),
    (IconColor::Red, "Red"),
    (IconColor::Orange, "Orange"),
    (IconColor::Yellow, "Yellow"),
    (IconColor::Green, "Green"),
    (IconColor::Blue, "Blue"),
    (IconColor::Purple, "Purple"),
    (IconColor::Grey, "Grey"),
    (IconColor::Black, "Black"),
    (IconColor::White, "White"),
];

/// The numbers of columns with their titles. 0 selects the number
/// automatically.
pub const COLUMNS: [(u32, &str); 5] = [(0, "Auto"), (1, "1"), (2, "2"), (3, "3"), (4, "4")];

pub const BLOCK_FOCUSES: [(BlockFocus, &str); 2] = [
    (BlockFocus::UnderMouse, "Follow cursor"),
    (BlockFocus::Clicked, "Select"),
];

pub const CONTROLS: [(ControlsVisibility, &str); 2] = [
    (ControlsVisibility::OnHover, "On hover"),
    (ControlsVisibility::Always, "Always"),
];

pub const CONTROLS_SIZES: [(ControlsSize, &str); 2] = [
    (ControlsSize::Full, "Full width"),
    (ControlsSize::Compact, "Compact"),
];

pub const FILE_NAMES: [(FileNames, &str); 3] = [
    (FileNames::Off, "Off"),
    (FileNames::NoExtension, "File name only"),
    (FileNames::Full, "Full file name"),
];

pub const TIME_PRECISIONS: [(TimePrecision, &str); 3] = [
    (TimePrecision::Seconds, "Seconds"),
    (TimePrecision::Milliseconds, "Milliseconds"),
    (TimePrecision::Frames, "Frames"),
];

pub const TIME_DURATIONS: [(TimeDuration, &str); 2] = [
    (TimeDuration::Total, "Total"),
    (TimeDuration::Left, "Time left"),
];

pub const PANELS: [(PanelLook, &str); 5] = [
    (PanelLook::Plain, "Plain"),
    (PanelLook::Frosted, "Frosted"),
    (PanelLook::Glass, "Glass"),
    (PanelLook::Glow, "Glow"),
    (PanelLook::Tint, "Tint"),
];

pub const FLOATING: [(FloatOnTop, &str); 3] = [
    (FloatOnTop::Off, "Off"),
    (FloatOnTop::Always, "Always"),
    (FloatOnTop::WhilePlaying, "While playing"),
];

pub const FULL_SCREENS: [(FullScreen, &str); 2] = [
    (FullScreen::OwnSpace, "Own Space"),
    (FullScreen::OverScreen, "Over the screen"),
];

pub const SEVERAL_FILES: [(SeveralFiles, &str); 3] = [
    (SeveralFiles::Playlist, "Playlist"),
    (SeveralFiles::Together, "Blocks"),
    (SeveralFiles::Windows, "Windows"),
];

pub const ROW_FORMATS: [(RowFormat, &str); 5] = [
    (RowFormat::FileName, "File name"),
    (RowFormat::Title, "Title"),
    (RowFormat::TitleArtist, "Title and artist"),
    (RowFormat::TitleArtistAlbum, "Title, artist and album"),
    (RowFormat::Custom, "Custom"),
];

pub const SCREENSAVER_MINUTES: [(u32, &str); 6] = [
    (1, "1 min"),
    (2, "2 min"),
    (5, "5 min"),
    (10, "10 min"),
    (15, "15 min"),
    (30, "30 min"),
];

pub const SEEK_STEPS: [(u32, &str); 4] = [(5, "5 s"), (10, "10 s"), (30, "30 s"), (60, "60 s")];

pub const LIVE_RECORDINGS: [(u32, &str); 6] = [
    (0, "Off"),
    (512, "512 MB"),
    (1024, "1 GB"),
    (2048, "2 GB"),
    (4096, "4 GB"),
    (8192, "8 GB"),
];

pub const FITS: [(VideoFit, &str); 2] = [(VideoFit::Fit, "Fit"), (VideoFit::Fill, "Fill")];

pub const UPSCALINGS: [(Upscaling, &str); 3] = [
    (Upscaling::Smooth, "Smooth"),
    (Upscaling::Sharp, "Sharp"),
    (Upscaling::Nearest, "Nearest"),
];

pub const DEBLOCKINGS: [(Deblocking, &str); 3] = [
    (Deblocking::Off, "Off"),
    (Deblocking::Light, "Light"),
    (Deblocking::Strong, "Strong"),
];

pub const TRANSPARENCIES: [(Transparency, &str); 3] = [
    (Transparency::Checkerboard, "Checkerboard"),
    (Transparency::Color, "Color"),
    (Transparency::SeeThrough, "See-through"),
];

pub const VISUALIZERS: [(Visualizer, &str); 3] = [
    (Visualizer::None, "None"),
    (Visualizer::Speaker, "Speaker"),
    (Visualizer::Wave, "Wave"),
];

/// The ways to tone map HDR video, with the titles that the menus also use.
pub const TONE_MAPPINGS: [(Tone, &str); 5] = [
    (Tone::Auto, "Auto"),
    (Tone::Curve(ToneCurve::Bt2390), "BT.2390"),
    (Tone::Curve(ToneCurve::DolbyStatic), "Dolby Static"),
    (Tone::Curve(ToneCurve::DolbyStatic203), "Dolby Static 203"),
    (Tone::Curve(ToneCurve::Reinhard), "Reinhard"),
];

pub const RESOLUTIONS: [(MaxResolution, &str); 5] = [
    (MaxResolution::Original, "Full"),
    (MaxResolution::P2160, "2160p"),
    (MaxResolution::P1080, "1080p"),
    (MaxResolution::P720, "720p"),
    (MaxResolution::P480, "480p"),
];

pub const WEIGHTS: [(SubtitleWeight, &str); 3] = [
    (SubtitleWeight::Regular, "Regular"),
    (SubtitleWeight::Medium, "Medium"),
    (SubtitleWeight::Bold, "Bold"),
];

pub const EDGES: [(SubtitleEdge, &str); 3] = [
    (SubtitleEdge::None, "None"),
    (SubtitleEdge::Outline, "Outline"),
    (SubtitleEdge::Shadow, "Shadow"),
];

pub const AREAS: [(SubtitleArea, &str); 2] = [
    (SubtitleArea::Picture, "Picture"),
    (SubtitleArea::Block, "Block"),
];

pub const FORMATS: [(ScreenshotFormat, &str); 2] = [
    (ScreenshotFormat::Png, "PNG"),
    (ScreenshotFormat::Jpeg, "JPEG"),
];

pub const HDRS: [(ScreenshotHdr, &str); 2] =
    [(ScreenshotHdr::Sdr, "SDR"), (ScreenshotHdr::Keep, "HDR")];

/// The choices for the sound of a window that moves to a screen.
pub const SCREEN_SPEAKERS: [(ScreenSpeakers, &str); 3] = [
    (ScreenSpeakers::Default, "Default"),
    (ScreenSpeakers::Never, "Never"),
    (ScreenSpeakers::Always, "Always"),
];

/// Those choices, as the file keeps them.
const SPEAKERS: [&str; 3] = ["default", "never", "always"];

/// The kind of value that a setting accepts.
#[derive(Clone, Copy)]
pub enum Kind {
    /// `true` or `false`.
    Toggle,
    /// One of several values. The function returns each value as the settings
    /// file contains it, with its title.
    Choice(fn() -> Vec<(Value, &'static str)>),
    /// A number from `min` to `max`.
    Number { min: f64, max: f64 },
    /// A font family of the system. An empty text selects the default font.
    Font,
    /// The full path of a folder, or `null`.
    Folder,
    /// An audio output with the fields `id` and `name`, or `null` for the
    /// default output of the system.
    Output,
    /// A choice for each screen, by the name of the screen: `default`, `never`
    /// or `always`.
    Screens,
    /// The name of a preset of the equalizer, or `null` for none.
    Preset,
    /// The equalizer presets of the user: the gain of each band, by name.
    Presets,
    /// The shortcuts that the user changed, by command.
    Keys,
    /// A list of languages in the order of preference. Each one is a name or a
    /// code. The settings file contains the code.
    Languages,
    /// A name with at most [`MAX_NAME_BYTES`] bytes and without control
    /// characters. It can be empty.
    Name,
    /// A pattern for a line of text about a file. See
    /// [`Pattern`](crate::pattern::Pattern).
    ///
    /// It has at most [`MAX_PATTERN_CHARS`] characters, and no control
    /// characters. If it is empty, the line is the name of the file.
    Pattern,
}

/// The largest number of bytes in a name ([`Kind::Name`]). This is also the
/// limit for one label of a network name.
pub const MAX_NAME_BYTES: usize = 63;

/// Converts `text` into a valid name.
///
/// This removes control characters, characters that change the direction of
/// the text, and spaces at both ends. It also removes the end of the text
/// after [`MAX_NAME_BYTES`] bytes, but never cuts a character into two parts.
pub fn fitted_name(text: &str) -> String {
    let mut name = String::new();
    for c in network::shown_name(text).chars() {
        if name.len() + c.len_utf8() > MAX_NAME_BYTES {
            break;
        }
        name.push(c);
    }
    name.trim_end().to_owned()
}

impl Kind {
    /// Returns the name of the kind in the commands.
    pub fn name(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Choice(_) => "choice",
            Self::Number { .. } => "number",
            Self::Font => "font",
            Self::Folder => "folder",
            Self::Output => "output",
            Self::Screens => "screens",
            Self::Preset => "equalizer preset",
            Self::Presets => "equalizer presets",
            Self::Keys => "keys",
            Self::Languages => "languages",
            Self::Name => "name",
            Self::Pattern => "pattern",
        }
    }
}

/// The description of one setting.
#[derive(Clone)]
pub struct Field {
    /// The path of the setting in the settings file, with dots between its
    /// parts.
    pub key: Cow<'static, str>,
    /// The title in the Settings window.
    pub title: Cow<'static, str>,
    /// The pane in the Settings window.
    pub pane: &'static str,
    pub kind: Kind,
}

impl Field {
    const fn new(key: &'static str, title: &'static str, pane: &'static str, kind: Kind) -> Self {
        Self {
            key: Cow::Borrowed(key),
            title: Cow::Borrowed(title),
            pane,
            kind,
        }
    }
}

/// The choices `options` offer, as the file keeps each.
fn choices<T: Serialize>(options: &[(T, &'static str)]) -> Vec<(Value, &'static str)> {
    options
        .iter()
        .map(|(value, label)| (serde_json::to_value(value).unwrap_or_default(), *label))
        .collect()
}

const fn range(range: &std::ops::RangeInclusive<f32>) -> Kind {
    Kind::Number {
        min: *range.start() as f64,
        max: *range.end() as f64,
    }
}

const PERCENT: Kind = Kind::Number { min: 0.0, max: 1.0 };

/// The highest maximum volume.
const LOUDEST: f64 = media::MAX_VOLUME as f64;

/// Each setting but whether a protocol looks for devices, as a `Field`
/// named for its key in `setting`, and `FIELDS`, every one in the order
/// given.
macro_rules! settings {
    ($($name:ident = ($key:literal, $title:literal, $pane:literal, $kind:expr $(,)?),)*) => {
        /// A constant for each setting, with a name that comes from its key.
        ///
        /// The settings for the search of the casting protocols are not here.
        /// See [`looking_with`].
        pub mod setting {
            use super::*;

            $(pub static $name: Field = Field::new($key, $title, $pane, $kind);)*
        }

        /// Every setting but whether each protocol looks for devices, which
        /// `all` puts among them for the protocols there are, in the order
        /// the Settings window has them.
        static FIELDS: &[&Field] = &[$(&setting::$name),*];
    };
}

// `super::` where a setting's choices have its name.
settings! {
    THEME = ("theme", "Theme", "Appearance", Kind::Choice(|| choices(&THEMES))),
    ICON_COLOR = ("icon_color", "Icon color", "Appearance", Kind::Choice(|| choices(&ICON_COLORS))),
    PANELS = ("panels", "Panel style", "Appearance", Kind::Choice(|| choices(&super::PANELS))),
    OVER_VIDEO_CONTROLS = ("over_video.controls", "Show controls", "Appearance", Kind::Toggle),
    CONTROLS = (
        "controls",
        "Controls appear",
        "Appearance",
        Kind::Choice(|| choices(&super::CONTROLS)),
    ),
    CONTROLS_SIZE = (
        "controls_size",
        "Controls size",
        "Appearance",
        Kind::Choice(|| choices(&CONTROLS_SIZES)),
    ),
    OVER_VIDEO_TOP_BAR = ("over_video.top_bar", "Show top bar", "Appearance", Kind::Toggle),
    FILE_NAMES = (
        "file_names",
        "File names",
        "Appearance",
        Kind::Choice(|| choices(&super::FILE_NAMES)),
    ),
    FILE_DETAILS = ("file_details", "File details", "Appearance", Kind::Toggle),
    OVER_VIDEO_TRACK_SWITCHER = (
        "over_video.track_switcher",
        "Show switcher",
        "Appearance",
        Kind::Toggle,
    ),
    OVER_VIDEO_NOTES = ("over_video.notes", "Show notes", "Appearance", Kind::Toggle),
    COLUMNS = ("columns", "Columns", "Windows", Kind::Choice(|| choices(&super::COLUMNS))),
    LOCK_TO_MEDIA = ("lock_to_media", "Lock window to media size", "Windows", Kind::Toggle),
    FLOAT_ON_TOP = ("float_on_top", "Float on top", "Windows", Kind::Choice(|| choices(&FLOATING))),
    BLOCK_FOCUS = (
        "block_focus",
        "Block focus",
        "Windows",
        Kind::Choice(|| choices(&BLOCK_FOCUSES)),
    ),
    MARK_BLOCK_IN_FRONT = ("mark_block_in_front", "Mark focused block", "Windows", Kind::Toggle),
    FULL_SCREEN = (
        "full_screen",
        "Full screen mode",
        "Windows",
        Kind::Choice(|| choices(&FULL_SCREENS)),
    ),
    BLACK_OUT_SCREENS = ("black_out_screens", "Black out other screens", "Windows", Kind::Toggle),
    BRING_BACK_WINDOWS = (
        "bring_back_windows",
        "Bring back windows at launch",
        "Windows",
        Kind::Toggle,
    ),
    EMPTY_WINDOW_AT_LAUNCH = (
        "empty_window_at_launch",
        "Open an empty window at launch",
        "Windows",
        Kind::Toggle,
    ),
    QUIT_WITH_LAST_WINDOW = (
        "quit_with_last_window",
        "Quit when the last window closes",
        "Windows",
        Kind::Toggle,
    ),
    MENU_BAR_ICON = ("menu_bar_icon", "Show menu bar icon", "Windows", Kind::Toggle),
    HIDE_FROM_DOCK = ("hide_from_dock", "Hide from the Dock", "Windows", Kind::Toggle),
    SCREENSAVER = ("screensaver", "Screensaver", "Windows", Kind::Toggle),
    SCREENSAVER_MINUTES = (
        "screensaver_minutes",
        "Screensaver starts after",
        "Windows",
        Kind::Choice(|| choices(&super::SCREENSAVER_MINUTES)),
    ),
    AUTOPLAY = ("autoplay", "Play files when opened", "Playback", Kind::Toggle),
    SEVERAL_FILES = (
        "several_files",
        "Play several files as",
        "Playback",
        Kind::Choice(|| choices(&super::SEVERAL_FILES)),
    ),
    OPEN_IN_NEW_WINDOW = ("open_in_new_window", "Open in a new window", "Playback", Kind::Toggle),
    RESUME_FILES = ("resume_files", "Resume files where they were left", "Playback", Kind::Toggle),
    LOOP_BY_DEFAULT = ("loop_by_default", "Loop new files", "Playback", Kind::Toggle),
    PLAY_NEXT_EPISODE = ("play_next_episode", "Play the next episode", "Playback", Kind::Toggle),
    NEXT_EPISODE_COUNTDOWN = (
        "next_episode_countdown",
        "Show next episode countdown",
        "Playback",
        Kind::Toggle,
    ),
    SEEK_STEP_SECONDS = (
        "seek_step_seconds",
        "Seek step",
        "Playback",
        Kind::Choice(|| choices(&SEEK_STEPS)),
    ),
    LIVE_RECORDING_MEGABYTES = (
        "live_recording_megabytes",
        "Record live streams",
        "Playback",
        Kind::Choice(|| choices(&LIVE_RECORDINGS)),
    ),
    SEEK_PREVIEW = ("seek_preview", "Preview frames on hover", "Playback", Kind::Toggle),
    CHAPTER_MARKS = ("chapter_marks", "Show chapters", "Playback", Kind::Toggle),
    TIME_PRECISION = (
        "time.precision",
        "Time precision",
        "Playback",
        Kind::Choice(|| choices(&TIME_PRECISIONS)),
    ),
    TIME_DURATION = (
        "time.duration",
        "Show duration as",
        "Playback",
        Kind::Choice(|| choices(&TIME_DURATIONS)),
    ),
    TIME_ENDS = ("time.ends", "Show end time", "Playback", Kind::Toggle),
    PLAYLIST_ROWS_FORMAT = (
        "playlist_rows.format",
        "Show playlist files by",
        "Playback",
        Kind::Choice(|| choices(&ROW_FORMATS)),
    ),
    PLAYLIST_ROWS_PATTERN = (
        "playlist_rows.pattern",
        "Playlist pattern",
        "Playback",
        Kind::Pattern,
    ),
    GAPLESS = ("gapless", "Play audio files without gaps", "Playback", Kind::Toggle),
    RESUME_IN_PLAYLISTS = (
        "resume_in_playlists",
        "Resume files in a playlist",
        "Playback",
        Kind::Toggle,
    ),
    SUBTITLES_FILE_STYLES = (
        "subtitles.file_styles",
        "Use the file's styles",
        "Subtitles",
        Kind::Toggle,
    ),
    SUBTITLES_FONT = ("subtitles.font", "Font", "Subtitles", Kind::Font),
    SUBTITLES_WEIGHT = (
        "subtitles.weight",
        "Weight",
        "Subtitles",
        Kind::Choice(|| choices(&WEIGHTS)),
    ),
    SUBTITLES_SIZE = ("subtitles.size", "Size", "Subtitles", range(&SUBTITLE_SIZE_RANGE)),
    SUBTITLES_COLOR = (
        "subtitles.color",
        "Color",
        "Subtitles",
        Kind::Choice(|| choices(&SUBTITLE_COLORS)),
    ),
    SUBTITLES_EDGE = ("subtitles.edge", "Edge", "Subtitles", Kind::Choice(|| choices(&EDGES))),
    SUBTITLES_EDGE_COLOR = (
        "subtitles.edge_color",
        "Edge color",
        "Subtitles",
        Kind::Choice(|| choices(&SUBTITLE_COLORS)),
    ),
    SUBTITLES_BACKGROUND_OPACITY = (
        "subtitles.background_opacity",
        "Background opacity",
        "Subtitles",
        PERCENT,
    ),
    SUBTITLES_BACKGROUND = (
        "subtitles.background",
        "Background color",
        "Subtitles",
        Kind::Choice(|| choices(&SUBTITLE_COLORS)),
    ),
    SUBTITLES_AREA = ("subtitles.area", "Place on", "Subtitles", Kind::Choice(|| choices(&AREAS))),
    SUBTITLES_POSITION = (
        "subtitles.position",
        "Height above bottom",
        "Subtitles",
        range(&SUBTITLE_POSITION_RANGE),
    ),
    RECAP_SUBTITLES = ("recap_subtitles", "Show after going back", "Subtitles", Kind::Toggle),
    LANGUAGES_SUBTITLES = (
        "languages.subtitles",
        "Subtitle languages",
        "Subtitles",
        Kind::Languages,
    ),
    VIDEO_FIT = ("video_fit", "Fit or fill", "Video", Kind::Choice(|| choices(&FITS))),
    UPSCALING = ("upscaling", "Upscaling", "Video", Kind::Choice(|| choices(&UPSCALINGS))),
    DEINTERLACE = ("deinterlace", "Deinterlace", "Video", Kind::Toggle),
    DEBLOCKING = ("deblocking", "Deblocking", "Video", Kind::Choice(|| choices(&DEBLOCKINGS))),
    TRANSPARENCY = (
        "transparency",
        "Transparency",
        "Video",
        Kind::Choice(|| choices(&TRANSPARENCIES)),
    ),
    TRANSPARENCY_COLOR = (
        "transparency_color",
        "Transparency color",
        "Video",
        Kind::Choice(|| choices(&TRANSPARENCY_COLORS)),
    ),
    MATCH_REFRESH_RATE = ("match_refresh_rate", "Match refresh rate", "Video", Kind::Toggle),
    TONE_MAPPING = (
        "tone_mapping",
        "Tone mapping",
        "Video",
        Kind::Choice(|| choices(&TONE_MAPPINGS)),
    ),
    SDR_GAMMA = ("sdr_gamma", "SDR gamma", "Video", range(&GAMMA_RANGE)),
    HDR_GAMMA = ("hdr_gamma", "HDR gamma", "Video", range(&GAMMA_RANGE)),
    MAX_RESOLUTION = (
        "max_resolution",
        "Resolution limit",
        "Video",
        Kind::Choice(|| choices(&RESOLUTIONS)),
    ),
    HARDWARE_DECODING = ("hardware_decoding", "Hardware decoding", "Video", Kind::Toggle),
    MAX_VOLUME = (
        "max_volume",
        "Maximum volume",
        "Audio",
        // As `MAX_VOLUME_RANGE`, but its start as an `f64` is over 0.1.
        Kind::Number { min: 0.1, max: LOUDEST },
    ),
    DEFAULT_VOLUME = (
        "default_volume",
        "Volume for new files",
        "Audio",
        Kind::Number { min: 0.0, max: LOUDEST },
    ),
    SAME_LOUDNESS = ("same_loudness", "Same loudness for new files", "Audio", Kind::Toggle),
    EQUALIZER = ("equalizer", "Equalizer for new files", "Audio", Kind::Preset),
    EQUALIZER_PRESETS = ("equalizer_presets", "Equalizer presets", "Audio", Kind::Presets),
    AUDIO_OUTPUT_DEVICE = ("audio_output.device", "Output device", "Audio", Kind::Output),
    AUDIO_OUTPUT_WAIT_FOR_DEVICE = (
        "audio_output.wait_for_device",
        "Wait for output device",
        "Audio",
        Kind::Toggle,
    ),
    SOUND_FOLLOWS_SCREEN = (
        "sound_follows_screen",
        "Play on the screen's speakers",
        "Audio",
        Kind::Toggle,
    ),
    SCREEN_SPEAKERS = ("screen_speakers", "Each screen's speakers", "Audio", Kind::Screens),
    LANGUAGES_AUDIO = ("languages.audio", "Audio languages", "Audio", Kind::Languages),
    MUSIC_MODE_VISUALIZER = (
        "music_mode.visualizer",
        "Visualizer",
        "Music",
        Kind::Choice(|| choices(&VISUALIZERS)),
    ),
    MUSIC_MODE_SHOW_QUALITY = (
        "music_mode.show_quality",
        "Show audio quality",
        "Music",
        Kind::Toggle,
    ),
    MUSIC_MODE_COVER_BACKGROUND = (
        "music_mode.cover_background",
        "Cover background",
        "Music",
        Kind::Toggle,
    ),
    CASTING_DRAW_TEXT_SUBTITLES = (
        "casting.draw_text_subtitles",
        "Always draw text subtitles into the video",
        "Casting",
        Kind::Toggle,
    ),
    CASTING_RECEIVE = (
        "casting.receive",
        "Let other Plays cast here",
        "Plays on Plays",
        Kind::Toggle,
    ),
    CASTING_RECEIVE_NAME = ("casting.receive_name", "Name", "Plays on Plays", Kind::Name),
    SCREENSHOTS_FOLDER = ("screenshots.folder", "Folder", "Screenshots", Kind::Folder),
    SCREENSHOTS_FORMAT = (
        "screenshots.format",
        "Format",
        "Screenshots",
        Kind::Choice(|| choices(&FORMATS)),
    ),
    SCREENSHOTS_JPEG_QUALITY = (
        "screenshots.jpeg_quality",
        "JPEG quality",
        "Screenshots",
        Kind::Number {
            min: *JPEG_QUALITY_RANGE.start() as f64,
            max: *JPEG_QUALITY_RANGE.end() as f64,
        },
    ),
    SCREENSHOTS_SUBTITLES = (
        "screenshots.subtitles",
        "Include subtitles",
        "Screenshots",
        Kind::Toggle,
    ),
    SCREENSHOTS_HDR = (
        "screenshots.hdr",
        "HDR video",
        "Screenshots",
        Kind::Choice(|| choices(&HDRS)),
    ),
    HOTKEYS = ("hotkeys", "Shortcuts", "Shortcuts", Kind::Keys),
    COMMAND_LINE_CONTROL = (
        "command_line_control",
        "Allow control from the command line",
        "Command Line",
        Kind::Toggle,
    ),
    CHECK_FOR_UPDATES = (
        "check_for_updates",
        "Check for updates automatically",
        "About",
        Kind::Toggle,
    ),
}

/// Where the settings of which protocols look for devices are.
const LOOK_WITH: &str = "casting.look_with";

/// Returns the key of the setting that lets `protocol` look for devices.
pub fn look_with(protocol: Protocol) -> String {
    format!("{LOOK_WITH}.{protocol}")
}

/// Returns the setting that lets `protocol` look for devices.
pub fn looking_with(protocol: Protocol) -> Field {
    Field {
        key: look_with(protocol).into(),
        title: match protocol {
            Protocol::Plays => "Look for other Plays",
            _ => protocol.name(),
        }
        .into(),
        pane: match protocol {
            Protocol::Plays => "Plays on Plays",
            _ => "Casting",
        },
        kind: Kind::Toggle,
    }
}

/// Returns all settings, in the order of the Settings window.
///
/// For each of the `protocols`, the list contains the setting that lets it
/// look for devices.
pub fn all(protocols: &[Protocol]) -> Vec<Field> {
    let looking = |plays: bool| {
        (protocols.iter())
            .filter(move |&&protocol| (protocol == Protocol::Plays) == plays)
            .map(|&protocol| looking_with(protocol))
    };
    let mut all = Vec::with_capacity(FIELDS.len() + protocols.len());
    for &field in FIELDS {
        if field.key == setting::CASTING_DRAW_TEXT_SUBTITLES.key {
            all.extend(looking(false));
        }
        all.push(field.clone());
        if field.key == setting::CASTING_RECEIVE_NAME.key {
            all.extend(looking(true));
        }
    }
    all
}

/// Returns the setting with this `key`. The list is the same as in [`all`].
pub fn find(key: &str, protocols: &[Protocol]) -> Option<Field> {
    all(protocols).into_iter().find(|field| field.key == key)
}

/// The path to `key` in the file, as a JSON pointer.
fn pointer(key: &str) -> String {
    format!("/{}", key.replace('.', "/"))
}

/// Returns the value of the setting `key`.
///
/// To read several values, use [`Values`], because it converts the settings
/// only once.
pub fn get(settings: &Settings, key: &str) -> Value {
    Values::of(settings).get(key)
}

/// The settings as JSON, to read many values.
///
/// The conversion includes all settings, so do it only once.
pub struct Values(Value);

#[cfg(test)]
thread_local! {
    /// How many times Settings were converted, on this thread.
    pub(crate) static CONVERTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Values {
    /// Converts `settings` to JSON.
    pub fn of(settings: &Settings) -> Self {
        #[cfg(test)]
        CONVERTED.with(|converted| converted.set(converted.get() + 1));
        Self(serde_json::to_value(settings).unwrap_or_default())
    }

    /// Returns the value of the setting `key`, or `null` if there is no such
    /// setting.
    ///
    /// If the settings do not mention a protocol, its search is on and the
    /// value is `true`.
    pub fn get(&self, key: &str) -> Value {
        match self.0.pointer(&pointer(key)) {
            Some(value) => value.clone(),
            None if key.starts_with(LOOK_WITH) => Value::Bool(true),
            None => Value::Null,
        }
    }
}

/// Returns the keys of the settings that are different in `old` and `new`, in
/// the order of the Settings window.
pub fn changed(old: &Settings, new: &Settings, protocols: &[Protocol]) -> Vec<String> {
    let (old, new) = (Values::of(old), Values::of(new));
    all(protocols)
        .into_iter()
        .filter(|field| old.get(&field.key) != new.get(&field.key))
        .map(|field| field.key.into_owned())
        .collect()
}

/// Returns a copy of `settings` with the new `value` for `field`.
///
/// The function accepts only values that the Settings window can also set.
/// `fonts` contains the fonts of the system. If the value is not valid, the
/// error says which values are.
pub fn with(
    settings: &Settings,
    field: &Field,
    mut value: Value,
    fonts: &[String],
) -> Result<Settings, String> {
    let key = &field.key;
    let takes = |what: &str| Err(format!("{key} is {what}"));
    match field.kind {
        Kind::Toggle if !value.is_boolean() => return takes("true or false"),
        Kind::Choice(choices) => {
            let choices = choices();
            if !choices.iter().any(|(choice, _)| *choice == value) {
                let named: Vec<String> = choices
                    .iter()
                    .map(|(choice, _)| choice.to_string())
                    .collect();
                return takes(&format!("one of {}", named.join(", ")));
            }
        }
        Kind::Number { min, max } => match value.as_f64() {
            Some(number) if (min..=max).contains(&number) => {}
            _ => return takes(&format!("a number from {min} to {max}")),
        },
        Kind::Font => match value.as_str() {
            Some("") => {}
            Some(font) if fonts.iter().any(|known| known == font) => {}
            _ => return takes("a font this system has, or \"\" for the system's own"),
        },
        Kind::Folder => match &value {
            Value::Null => {}
            Value::String(address) if is_folder(&media::source::addressed(address)) => {}
            _ => return takes("a folder's full path, or null for Pictures"),
        },
        Kind::Output if !(value.is_null() || value.is_object()) => {
            return takes("an output, {id, name}, or null for the system's default");
        }
        Kind::Screens
            if !value.as_object().is_some_and(|screens| {
                let choice =
                    |choice: &Value| choice.as_str().is_some_and(|c| SPEAKERS.contains(&c));
                screens.values().all(choice)
            }) =>
        {
            return takes("a choice for each screen, by its name: default, never or always");
        }
        Kind::Preset if value.is_null() => {}
        Kind::Preset => {
            let named = value.as_str();
            match named.and_then(|name| equalizer::preset(name, &settings.equalizer_presets)) {
                Some(preset) => value = Value::from(preset.name),
                None => {
                    return takes("a preset of the equalizer, like \"Rock\", or null for none");
                }
            }
        }
        Kind::Presets if !is_presets(&value) => {
            return takes(&format!(
                "the gains of {BANDS} bands for each preset by its name, each from \
                 -{MAX_BAND_GAIN} to {MAX_BAND_GAIN}"
            ));
        }
        Kind::Keys if !value.is_object() => return takes("the shortcuts changed, by command"),
        Kind::Languages => match languages(&value) {
            Some(codes) => value = Value::from(codes),
            None => {
                return takes("a list of languages by name or code, like [\"English\", \"fr\"]");
            }
        },
        Kind::Name => match value.as_str() {
            Some(name)
                if name.len() <= MAX_NAME_BYTES && network::shown_name(name) == name.trim() =>
            {
                value = Value::from(name.trim());
            }
            _ => {
                return takes(&format!(
                    "a name of {MAX_NAME_BYTES} bytes at most, with no control characters or \
                     ones that turn text around, or \"\""
                ));
            }
        },
        Kind::Pattern
            if (value.as_str()).is_none_or(|pattern| pattern::fitted(pattern) != pattern) =>
        {
            return takes(&format!(
                "a line of {MAX_PATTERN_CHARS} characters at most, in which {} stand for what a \
                 file's tags say, or \"\" for its name",
                pattern::tags()
            ));
        }
        Kind::Toggle
        | Kind::Output
        | Kind::Screens
        | Kind::Presets
        | Kind::Keys
        | Kind::Pattern => {}
    }
    let mut json = serde_json::to_value(settings).map_err(|err| err.to_string())?;
    put(&mut json, key, value);
    serde_json::from_value(json).map_err(|err| format!("{key} can't be that: {err}"))
}

/// Whether `value` is presets of the user, each with a name that it can have
/// and a gain for each band.
fn is_presets(value: &Value) -> bool {
    let gains = -f64::from(MAX_BAND_GAIN)..=f64::from(MAX_BAND_GAIN);
    let is_gain = |gain: &Value| gain.as_f64().is_some_and(|gain| gains.contains(&gain));
    let is_bands = |bands: &Value| {
        (bands.as_array()).is_some_and(|bands| bands.len() == BANDS && bands.iter().all(is_gain))
    };
    value.as_object().is_some_and(|presets| {
        (presets.iter())
            .all(|(name, bands)| equalizer::own_name(name).as_ref() == Ok(name) && is_bands(bands))
    })
}

/// Converts a list of languages, by name or by code, into a list of codes
/// without duplicates.
///
/// Returns `None` if `value` is not a list of known languages.
pub fn languages(value: &Value) -> Option<Vec<&'static str>> {
    let mut codes = Vec::new();
    for word in value.as_array()? {
        let code = tracks::canonical_language_code(word.as_str()?.trim())?;
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    Some(codes)
}

/// Put `value` at `key` in `json`, making the objects on the way.
fn put(json: &mut Value, key: &str, value: Value) {
    let mut here = json;
    let mut parts = key.split('.').peekable();
    while let Some(part) = parts.next() {
        if !here.is_object() {
            *here = Value::Object(Map::new());
        }
        let Value::Object(fields) = here else {
            unreachable!("an object")
        };
        if parts.peek().is_none() {
            fields.insert(part.to_owned(), value);
            return;
        }
        here = fields.entry(part.to_owned()).or_insert(Value::Null);
    }
}

/// Whether `path` names a folder, there already or to be made.
fn is_folder(path: &Path) -> bool {
    path.is_absolute() && !path.is_file()
}

#[cfg(test)]
#[path = "tests/fields.rs"]
mod tests;
