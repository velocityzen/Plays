use gpui::{
    App, Global, Hsla, SharedString, Window, WindowAppearance, black, rgb, transparent_black, white,
};
use serde::{Deserialize, Serialize};

use super::fonts::installed_fonts;
use super::system_colors;

/// Light, dark, or as the system is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Dark,
    Light,
}

/// How panels (the controls over a video, its notes and console, menus and
/// sheets) show what's under them, darkened in dark mode, lightened in
/// light mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelLook {
    /// See-through black, or white in light mode.
    Plain,
    /// The picture blurred.
    #[default]
    Frosted,
    /// Glass: the picture a little frosted, under a clear, polished edge
    /// that magnifies it and catches the light.
    Glass,
    /// Glass whose edge glows with the picture's colors, inside and out.
    Glow,
    /// The colors around, without the picture.
    Tint,
}

/// How the app looks, as it's set (Settings → Appearance): light, dark or
/// as the system is, and how panels over the video show it. The theme
/// reads it; until it's set, it's the defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub mode: ThemeMode,
    pub panels: PanelLook,
}

impl Global for Look {}

impl Look {
    /// The look as it's set.
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    /// Look so from now on, the windows drawn again if that's a change.
    pub fn set(self, cx: &mut App) {
        if cx.try_global::<Self>() != Some(&self) {
            cx.set_global(self);
            cx.refresh_windows();
        }
    }
}

/// The UI font picked at startup (see [`pick_ui_font`]).
pub struct UiFont(pub SharedString);

impl Global for UiFont {}

/// gpui's default font is IBM Plex Sans on Linux, which most systems don't ship,
/// so pick something that is actually installed.
pub fn pick_ui_font(cx: &App) -> SharedString {
    if cfg!(target_os = "macos") {
        return ".SystemUIFont".into();
    }
    pick_installed(&installed_fonts(cx))
}

/// The fonts the UI's is picked from on Linux, the one wanted most first.
const PREFERRED: &[&str] = &[
    "Inter",
    "Cantarell",
    "Noto Sans",
    "Ubuntu",
    "Roboto",
    "Open Sans",
    "DejaVu Sans",
    "Liberation Sans",
    "IBM Plex Sans",
    "FreeSans",
];

/// Of the fonts `installed`, the first of [`PREFERRED`]; with none of them,
/// the first installed; and with none at all, the system's.
fn pick_installed(installed: &[SharedString]) -> SharedString {
    PREFERRED
        .iter()
        .find(|name| installed.iter().any(|font| font == *name))
        .map(|name| SharedString::from(*name))
        .or_else(|| installed.first().cloned())
        .unwrap_or_else(|| ".SystemUIFont".into())
}

/// The colors the rest of a theme is worked out from.
#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub background: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub border: Hsla,
    pub accent: Hsla,
    pub danger: Hsla,
}

impl Palette {
    /// macOS's standard colors, for when the system's own can't be read.
    fn standard(dark: bool) -> Self {
        if dark {
            Self {
                background: rgb(0x1e1e1e).into(),
                text: white().opacity(0.85),
                text_muted: white().opacity(0.55),
                border: white().opacity(0.025),
                accent: rgb(system::dark::BLUE).into(),
                danger: rgb(system::dark::RED).into(),
            }
        } else {
            Self {
                background: rgb(0xececec).into(),
                text: black().opacity(0.85),
                text_muted: black().opacity(0.5),
                border: black().opacity(0.025),
                accent: rgb(system::light::BLUE).into(),
                danger: rgb(system::light::RED).into(),
            }
        }
    }
}

/// macOS' system colors, in its light appearance and its dark, which the
/// standard palette, Settings' badges, the screensaver and the gallery take
/// theirs from. A badge's white glyph shows on the light appearance's, but
/// for the grays, whose light ones are nearly white; the screensaver's
/// logo, on black, takes the dark appearance's.
pub mod system {
    pub mod light {
        pub const RED: u32 = 0xff3b30;
        pub const ORANGE: u32 = 0xff9500;
        pub const GREEN: u32 = 0x34c759;
        pub const MINT: u32 = 0x00c7be;
        pub const TEAL: u32 = 0x30b0c7;
        pub const BLUE: u32 = 0x007aff;
        pub const INDIGO: u32 = 0x5856d6;
        pub const PURPLE: u32 = 0xaf52de;
        pub const PINK: u32 = 0xff2d55;
        pub const BROWN: u32 = 0xa2845e;
        pub const GRAY: u32 = 0x8e8e93;
    }

    pub mod dark {
        pub const RED: u32 = 0xff453a;
        pub const ORANGE: u32 = 0xff9f0a;
        pub const YELLOW: u32 = 0xffd60a;
        pub const GREEN: u32 = 0x30d158;
        pub const BLUE: u32 = 0x0a84ff;
        pub const PURPLE: u32 = 0xbf5af2;
        pub const PINK: u32 = 0xff375f;
        pub const GRAY2: u32 = 0x636366;
        pub const GRAY3: u32 = 0x48484a;
    }
}

/// macOS's own colors for both appearances, with the user's accent color.
struct SystemPalette {
    light: Option<Palette>,
    dark: Option<Palette>,
}

impl Global for SystemPalette {}

/// Read the system's colors again; windows redraw if they changed. Called at
/// startup and whenever a window becomes active, which is when a change made
/// in System Settings (such as the accent color) shows up.
pub fn refresh_system_colors(cx: &mut App) {
    let palette = SystemPalette {
        light: system_colors::palette(false),
        dark: system_colors::palette(true),
    };
    let changed = cx
        .try_global::<SystemPalette>()
        .is_none_or(|old| old.light != palette.light || old.dark != palette.dark);
    if changed {
        cx.set_global(palette);
        cx.refresh_windows();
    }
}

#[derive(Clone)]
pub struct Theme {
    /// Whether it's dark mode's.
    pub dark: bool,
    pub font: SharedString,
    pub background: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub surface_active: Hsla,
    /// Laid over what's under something with no fill of its own, on a panel
    /// or not, while it's hovered.
    pub hover: Hsla,
    /// As `hover`, while it's pressed or on.
    pub active: Hsla,
    /// The palette's search field, faint, as the panel shows through it.
    pub field: Hsla,
    /// The row picked in the palette, or lit in a menu, its text white: the
    /// accent, the panel showing through it. Less so in light mode, where
    /// it gets paler, not darker, and white must still read on it.
    pub selection: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub danger: Hsla,
    pub track: Hsla,
    pub block: Hsla,
    pub drop_highlight: Hsla,
    /// What glows in from a window's edges while files are dragged over
    /// it, at the edge.
    pub drop_glow: Hsla,
}

/// How much of the background covers what's blurred behind a window, where
/// the system's material has no color of its own.
const OVER_MATERIAL: f32 = 0.8;

impl Theme {
    /// What a window on the system's material
    /// (`WindowBackgroundAppearance::Material`) is filled with: nothing on
    /// macOS, whose material has a color, and elsewhere the background,
    /// see-through, over the blur.
    pub fn over_material(&self) -> Hsla {
        if cfg!(target_os = "macos") {
            transparent_black()
        } else {
            self.background.opacity(OVER_MATERIAL)
        }
    }

    pub fn get(window: &Window, cx: &App) -> Self {
        let dark = match Look::get(cx).mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let font = cx.global::<UiFont>().0.clone();
        let system = cx
            .try_global::<SystemPalette>()
            .and_then(|system| if dark { system.dark } else { system.light });
        Self::new(
            font,
            system.unwrap_or_else(|| Palette::standard(dark)),
            dark,
        )
    }

    fn new(font: SharedString, palette: Palette, dark: bool) -> Self {
        let Palette {
            background,
            text,
            text_muted,
            border,
            accent,
            danger,
        } = palette;
        // Cards and buttons: a lighter shade in dark mode. In light mode,
        // white on a grey window, and a faint grey on a white one (macOS 26).
        let surface = if dark {
            background.blend(white().opacity(0.07))
        } else if background.l < 0.97 {
            white()
        } else {
            background.blend(text.opacity(0.04))
        };
        Self {
            dark,
            font,
            background,
            surface,
            surface_hover: surface.blend(text.opacity(0.07)),
            surface_active: surface.blend(text.opacity(0.12)),
            hover: text.opacity(0.12),
            active: text.opacity(0.18),
            field: text.opacity(0.06),
            selection: accent.opacity(if dark { 0.7 } else { 0.85 }),
            border,
            text,
            text_muted,
            accent,
            danger,
            track: text.opacity(0.2),
            block: background.blend(text.opacity(0.04)),
            drop_highlight: accent.opacity(0.15),
            drop_glow: accent.opacity(0.5),
        }
    }
}

/// Colors for what's drawn right on the picture, on no panel, which is dark
/// in both themes: a block's header, and the outline of one that floats.
pub mod overlay {
    use gpui::{Hsla, hsla};

    pub fn text() -> Hsla {
        hsla(0.0, 0.0, 1.0, 0.95)
    }
    /// Text that says less (`controls::SECONDARY`).
    pub fn text_muted() -> Hsla {
        hsla(0.0, 0.0, 1.0, super::controls::SECONDARY)
    }
    pub fn hover() -> Hsla {
        hsla(0.0, 0.0, 1.0, 0.16)
    }
    pub fn scrim() -> Hsla {
        hsla(0.0, 0.0, 0.0, 0.62)
    }
    pub fn scrim_clear() -> Hsla {
        hsla(0.0, 0.0, 0.0, 0.0)
    }
    /// Round a block that floats over another, which may be as dark.
    pub fn outline() -> Hsla {
        hsla(0.0, 0.0, 1.0, 0.2)
    }
}

/// How panels show what's under them, by the look Settings pick (see
/// `gpui::BackdropStyle`), in dark mode and light: the same glass, dark or
/// light enough for the theme's text to read over any picture.
pub mod backdrop {
    use gpui::{BackdropStyle, Behind, Hsla, hsla, px};

    use super::PanelLook;

    /// Round the name of the block in front, among several: the Glow
    /// look's glow in `accent`, with no glass, the picture under the name
    /// as it is; its halo no farther than the name is from the top of its
    /// block, so it's drawn whole.
    pub fn front_name(accent: Hsla) -> BackdropStyle {
        let glow = for_look(PanelLook::Glow, true).unwrap_or_default();
        BackdropStyle {
            edge: glow.edge,
            glow: glow.glow,
            glow_color: accent,
            halo: px(10.),
            ..Default::default()
        }
    }

    /// What a plain panel is filled with: see-through, but too little to
    /// read what's under it, which nothing blurs.
    pub fn plain(dark: bool) -> Hsla {
        hsla(0., 0., if dark { 0. } else { 1. }, 0.86)
    }

    /// The backdrop for a look; none for plain, whose panels are
    /// `plain`. Over a see-through window each has the system do
    /// to what's behind it what it does to the picture, as near as the
    /// system can: Frosted and Tint blur it, and Glass and Glow lay the
    /// system's glass over it, which bends it along its edge, or blur it
    /// where the system has no glass.
    pub fn for_look(look: PanelLook, dark: bool) -> Option<BackdropStyle> {
        // Dimmed and tinted black in dark mode; in light mode as bright as
        // it is, and tinted white.
        let shaded = |brightness: f32, black: f32, white: f32| {
            let (brightness, tint) = if dark {
                (brightness, hsla(0., 0., 0., black))
            } else {
                (1., hsla(0., 0., 1., white))
            };
            BackdropStyle {
                brightness,
                tint,
                ..Default::default()
            }
        };
        let glass = BackdropStyle {
            blur: px(3.),
            saturation: 1.25,
            refraction: px(5.),
            edge: px(6.),
            rim: 0.55,
            behind: Behind::Glass,
            ..shaded(0.6, 0.28, 0.7)
        };
        let style = match look {
            PanelLook::Plain => return None,
            PanelLook::Frosted => BackdropStyle {
                blur: px(24.),
                saturation: 1.4,
                edge: px(10.),
                rim: 0.12,
                behind: Behind::Blurred,
                ..shaded(0.55, 0.25, 0.78)
            },
            PanelLook::Glass => glass,
            // Glass, its edge brighter, glowing.
            PanelLook::Glow => BackdropStyle {
                rim: 0.7,
                glow: 0.8,
                halo: px(18.),
                ..glass
            },
            // What's behind a see-through window blurred, as near as the
            // system comes to its colors around.
            PanelLook::Tint => BackdropStyle {
                average: 1.,
                saturation: 1.5,
                behind: Behind::Blurred,
                ..shaded(0.45, 0.1, 0.75)
            },
        };
        Some(BackdropStyle {
            // The light along the edge stands out on black: half is enough.
            rim: if dark { style.rim / 2. } else { style.rim },
            ..style
        })
    }
}

/// Text styles, by what the text is: its size and weight. Its color is up
/// to where it is.
pub mod text {
    use std::sync::Arc;

    use gpui::{FontFeatures, FontWeight, Styled};

    pub trait TextStyle: Styled + Sized {
        /// The one big line of a screen, such as the empty window's.
        fn text_display(self) -> Self {
            self.text_xl().font_weight(FontWeight::BOLD)
        }

        /// A pane's or a sheet's title.
        fn text_title(self) -> Self {
            self.text_base().font_weight(FontWeight::BOLD)
        }

        /// A group's heading, such as a card of settings'.
        fn text_heading(self) -> Self {
            self.text_sm().font_weight(FontWeight::SEMIBOLD)
        }

        /// Small and heavy: a menu column's heading, a badge's word.
        fn text_label(self) -> Self {
            self.text_xs().font_weight(FontWeight::SEMIBOLD)
        }

        /// Its digits all as wide as each other, for numbers that change
        /// in place, such as a time counting frames: the text doesn't
        /// shift from one to the next. Letters keep their own widths.
        fn text_figures_even(mut self) -> Self {
            self.text_style()
                .get_or_insert_with(Default::default)
                .font_features = Some(FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
            self
        }
    }

    impl<T: Styled> TextStyle for T {}
}

// How big things are, how round, how far apart and how long they take, by
// where they are used. Tailwind-like spacing (`p_2`, `gap_1`, `text_sm`) is
// gpui's own scale and stays in place.

/// Corner radii. They are drawn as superellipses (`.superellipse`), which
/// curve over more of the sides than a circle of the same radius would.
/// Components' come in their sizes, `[small, medium, large]`.
pub mod radius {
    use gpui::{Pixels, px};

    /// Panels: the controls' are small; notes, the console and the track
    /// reel are medium.
    pub const PANEL: [Pixels; 3] = [px(16.), px(24.), px(32.)];
    /// Sheets, such as Open URL's.
    pub const SHEET: Pixels = px(12.);
    /// Cards: a group of settings, the subtitle preview.
    pub const CARD: [Pixels; 3] = [px(8.), px(10.), px(12.)];
    /// Buttons, text fields and hotkey chips; the subtitle preview's
    /// picture has a medium one's corners.
    pub const CONTROL: [Pixels; 3] = [px(6.), px(8.), px(10.)];
    /// Menus, as the controls that open them; cover art has a medium
    /// one's corners.
    pub const MENU: [Pixels; 3] = CONTROL;
    /// Rows of a list that fill as they're picked: the Settings sidebar's,
    /// the palette's and its chip, the settings file's button.
    pub const ROW: Pixels = px(8.);
    /// Rows in menus, segments (their frame adds its padding to theirs),
    /// and badges with an icon.
    pub const ITEM: [Pixels; 3] = [px(4.), px(5.), px(6.)];
    /// Badges with a word, such as LIVE.
    pub const BADGE: [Pixels; 3] = [px(3.), px(4.), px(5.)];
}

/// The room inside panels (`Panel`), and where those over the picture go.
/// A menu's rows keep their own room, so that its lists scroll and its
/// columns divide from edge to edge.
pub mod panel {
    use gpui::{Hsla, Pixels, hsla, px};

    /// The hairline round a panel; its padding is inside it.
    pub const BORDER: Pixels = px(1.);

    /// The hairline's color: fainter than the lines between things
    /// (`Theme::border`), as the look's own light along the edge adds to it.
    pub fn line(dark: bool) -> Hsla {
        hsla(0., 0., if dark { 1. } else { 0. }, 0.04)
    }

    /// Panels, by size: the controls' is small, the console medium.
    pub const PADDING: [Pixels; 3] = [px(7.), px(11.), px(15.)];
    /// Above and below a note's line; across, it has its size's padding.
    pub const NOTE_PADDING_Y: Pixels = px(3.);
    /// Either side of a tooltip's line: a small note's padding is less than
    /// its pill's rounding, which would crowd the text into the curve.
    pub const TOOLTIP_PADDING_X: Pixels = px(13.);
    /// Between notes shown at once: the one that an update is ready, and
    /// one on what a shortcut did.
    pub const NOTES_GAP: Pixels = px(8.);
    /// How far panels over the picture keep from the block's sides and
    /// bottom: the controls, the console.
    pub const INSET: Pixels = px(10.);
    /// Where panels at the block's top go: under the header, and under the
    /// traffic lights on macOS: notes, the console, cover art.
    pub const TOP: Pixels = px(44.);
}

/// How long things take, where the system isn't set to reduce motion
/// (`ui::motion`).
pub mod motion {
    use std::time::Duration;

    /// How long a note on what a shortcut did shows.
    pub const OSD_DURATION: Duration = Duration::from_millis(1200);
    /// How long a reel of tracks or tone mappings shows, long enough to
    /// read the one picked and those either side of it.
    pub const REEL_DURATION: Duration = Duration::from_millis(2500);
    /// How long a quick change takes: a note fading out at the end of
    /// `OSD_DURATION`, a reel rolling to the one picked, the glow
    /// in from a window's edges fading all the way in as files are dragged
    /// over it, or out as they leave.
    pub const QUICK: Duration = Duration::from_millis(200);
    /// How long panels, menus, tooltips, sheets and the traffic lights take
    /// to fade in as they show (`ui::fade::Fades::UI`).
    pub const FADE_IN: Duration = Duration::from_millis(100);
    /// How long they take to fade out as they hide: longer, so they go
    /// gently.
    pub const FADE_OUT: Duration = Duration::from_millis(200);
    /// How long the mouse can rest before a playing block's header and
    /// controls fade (and the pointer hides), as if it had left the window.
    pub const MOUSE_IDLE: Duration = Duration::from_millis(2500);
    /// How much of the sound's level the speaker shows is kept each frame
    /// as the sound gets quieter; it rises at once.
    pub const LEVEL_FALLOFF: f32 = 0.88;
    /// How much of the way up a sound's wave goes each frame, falling as the
    /// speaker does; and its echo, and how much of it is kept as it falls.
    pub const WAVE_RISE: f32 = 0.45;
    pub const ECHO_RISE: f32 = 0.12;
    pub const ECHO_FALLOFF: f32 = 0.95;
    /// How long a sound file's cover takes to turn over into the next
    /// file's, and its colors to fade into that one's.
    pub const COVER_TURN: Duration = Duration::from_millis(700);
}

/// Windows and how blocks fill them.
pub mod layout {
    use gpui::{Pixels, Point, Size, point, px, size};

    /// The first window, and the most a popped-out video's window opens at.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(1280.), px(800.));
    /// The smallest a window gets, which fits the controls of one block.
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(px(480.), px(320.));
    /// A popped-out audio file's window.
    pub const AUDIO_WINDOW_SIZE: Size<Pixels> = size(px(420.), px(420.));
    /// A popped-out block's window before the size of its video is known.
    pub const VIDEO_WINDOW_SIZE: Size<Pixels> = size(px(960.), px(540.));
    /// How far a popped-out block's window keeps from the window it left.
    pub const WINDOW_GAP: Pixels = px(12.);
    /// Room a window sized for its videos leaves on its screen, for the
    /// panels and docks of desktops gpui can't ask (macOS tells).
    pub const SCREEN_MARGIN: Size<Pixels> = size(px(48.), px(96.));
    /// Tall enough for every pane in the sidebar.
    pub const SETTINGS_WINDOW_SIZE: Size<Pixels> = size(px(720.), px(560.));
    /// Wide enough for every row's name to stay on one line in DejaVu Sans,
    /// the widest font the UI takes on Linux.
    pub const SETTINGS_WINDOW_MIN_SIZE: Size<Pixels> = size(px(700.), px(420.));
    /// Where the macOS traffic lights go in the other windows without a
    /// title bar: Settings, About and the gallery.
    pub const TRAFFIC_LIGHTS: Point<Pixels> = point(px(14.), px(14.));
    /// Where they go in player windows: as far in from the left as in the
    /// other windows, and level with the buttons of the block's header
    /// beside them. AppKit draws each light 14 across, at its button's top
    /// left, so their middles are 22 down, as the middles of the header's
    /// buttons are, which are 8 from the top and 28 high.
    pub const PLAYER_TRAFFIC_LIGHTS: Point<Pixels> = point(TRAFFIC_LIGHTS.x, px(15.));
    /// The room a block's header leaves on its left under a player window's
    /// traffic lights: the 60 AppKit draws the three across, from where
    /// they go, and a little after them.
    pub const TRAFFIC_LIGHTS_WIDTH: Pixels = px(84.);
    /// How far down from a player window's top the headers of the blocks
    /// there move the window, as a title bar does, where the macOS one
    /// stops above their names: past their buttons, which are 8 px from
    /// the top and 28 px high, by as much again as they are from the top.
    pub const WINDOW_DRAG_HEIGHT: Pixels = px(44.);
    /// The toolbar's height on Linux and Windows (macOS has none), without
    /// the 1px border under it.
    pub const TOOLBAR_HEIGHT: Pixels = px(44.);
    /// How near the screen's top edge the pointer goes, in full screen, to
    /// bring the toolbar over the video.
    pub const TOOLBAR_REVEAL: Pixels = px(4.);
    /// Below this window width the toolbar's buttons lose their labels.
    pub const COMPACT_WIDTH: Pixels = px(760.);
    /// The gap between blocks.
    pub const BLOCK_GAP: Pixels = px(2.);
    /// How far in from a window's edges the glow goes while files are
    /// dragged over it.
    pub const DROP_GLOW: Pixels = px(12.);
    /// How far the mouse goes with its button down on a picture before it
    /// drags the block or the window, as gpui's own drags start.
    pub const DRAG_START: Pixels = px(2.);
    /// Where a dragged block's title goes from the mouse, and the most it
    /// is wide.
    pub const DRAG_TITLE_OFFSET: Point<Pixels> = point(px(12.), px(12.));
    pub const DRAG_TITLE_MAX_WIDTH: Pixels = px(240.);
    /// The empty window's logo: its share of the window's shorter side,
    /// and its largest size.
    pub const LOGO_SCALE: f32 = 0.35;
    pub const LOGO_MAX: Pixels = px(192.);
    /// The logo's color, as an opacity of the text color, and of the
    /// accent while a file is dragged over the window.
    pub const LOGO_OPACITY: f32 = 0.35;
    pub const LOGO_DROP_OPACITY: f32 = 0.8;
    /// Between the logo and the open buttons under it.
    pub const EMPTY_GAP: Pixels = px(24.);
    /// How wide the open buttons are together at least, each half.
    pub const EMPTY_WIDTH: Pixels = px(320.);
}

/// A block floating over the others in its window: see `player_window`.
pub mod float {
    use gpui::{Pixels, Point, Size, point, px, size};

    /// The smallest it gets.
    pub const MIN_SIZE: Size<Pixels> = size(px(160.), px(90.));
    /// The most of its window it takes across and down as it starts to
    /// float, in percent.
    pub const SHARE: Size<f64> = size(33., 50.);
    /// How far in from its edges, and from its corners, the mouse resizes
    /// it: short of its header's icons.
    pub const EDGE: Pixels = px(6.);
    pub const CORNER: Pixels = px(12.);
    /// Its shadow: black at this opacity, blurred so far, and this far down.
    pub const SHADOW_OPACITY: f32 = 0.5;
    pub const SHADOW_BLUR: Pixels = px(16.);
    pub const SHADOW_OFFSET: Point<Pixels> = point(px(0.), px(4.));
}

/// The frame of a window whose decorations the app draws, as GNOME has it
/// on Wayland: see `ui::frame`.
pub mod frame {
    use gpui::{Pixels, Point, point, px};

    /// The margin around the window, which resizes it and has its shadow.
    pub const EDGE: Pixels = px(12.);
    /// How far a corner's handle reaches along each side from the margin's
    /// corner, over the window's rounded corner.
    pub const CORNER: Pixels = px(20.);
    /// The window's corners, as GNOME rounds its own.
    pub const RADIUS: Pixels = px(12.);
    /// Its shadow: black at this opacity, blurred so far, and this far down.
    pub const SHADOW_OPACITY: f32 = 0.3;
    pub const SHADOW_BLUR: Pixels = px(8.);
    pub const SHADOW_OFFSET: Point<Pixels> = point(px(0.), px(2.));
    /// The window's buttons, at its top right, centred in a toolbar-high
    /// strip: the room between them, and after the last.
    pub const BUTTONS_GAP: Pixels = px(8.);
    pub const BUTTONS_END: Pixels = px(8.);
}

/// An empty window's screensaver: its buttons fade out and its logo
/// bounces off its edges, taking the next color at each.
pub mod screensaver {
    use std::time::Duration;

    /// How long the buttons take to fade out as it starts.
    pub const FADE: Duration = Duration::from_millis(600);
    /// How long the logo takes to fly back to its place, the window used
    /// again, as the buttons fade back in.
    pub const RETURN: Duration = Duration::from_millis(400);
    /// How fast the logo goes, across and down at once, in points a second.
    pub const SPEED: f64 = 90.;
    /// The colors it takes in turn, one per edge it bounces off.
    pub const COLORS: [u32; 6] = {
        use super::system::dark::*;
        [PINK, ORANGE, YELLOW, GREEN, BLUE, PURPLE]
    };
    pub const COLOR_OPACITY: f32 = 0.9;
}

/// Menu rows, by size (the track menu's, the track reel's and the font
/// menu's are medium), and where menus go.
pub mod menu {
    use gpui::{Pixels, px};

    /// A row's height, the room on its sides, and the space for its check.
    pub const ROW_HEIGHT: [Pixels; 3] = [px(22.), px(26.), px(30.)];
    pub const ROW_PADDING: [Pixels; 3] = [px(6.), px(8.), px(10.)];
    pub const CHECK_WIDTH: [Pixels; 3] = [px(12.), px(14.), px(16.)];
    /// Above a menu's first row and below its last; the track reel's and
    /// the palette's lists have as much.
    pub const PADDING: Pixels = px(4.);
    /// How far a menu opens from what opens it.
    pub const GAP: Pixels = px(4.);
    /// The most a menu is tall before it scrolls.
    pub const MAX_HEIGHT: Pixels = px(300.);
    /// How far a menu keeps from the window's edges.
    pub const WINDOW_MARGIN: Pixels = px(8.);
}

/// The components in `components` and the text field, by size: each list
/// is `[small, medium, large]`, and medium is the default.
pub mod controls {
    use gpui::{Pixels, Size, px, size};

    /// Buttons, text fields, segmented controls and hotkey chips. An icon
    /// button is a square this high.
    pub const HEIGHT: [Pixels; 3] = [px(22.), px(28.), px(34.)];
    /// The room on their sides, and on a wide button's.
    pub const PADDING: [Pixels; 3] = [px(8.), px(10.), px(12.)];
    /// Their frame's line, as `border_1` draws it, inside the room on
    /// their sides.
    pub const BORDER: Pixels = px(1.);
    pub const WIDE_PADDING: [Pixels; 3] = [px(12.), px(16.), px(20.)];
    /// An icon next to a button's label.
    pub const BUTTON_ICON: [Pixels; 3] = [px(12.), px(14.), px(16.)];
    /// An icon on its own, as on an icon button, unless it is given a size.
    pub const ICON: [Pixels; 3] = [px(12.), px(16.), px(20.)];
    /// A filled button's (primary, danger) background when hovered and
    /// pressed, as an opacity of its color.
    pub const FILLED_HOVER: f32 = 0.85;
    pub const FILLED_ACTIVE: f32 = 0.7;
    /// Text that says less than what it's beside, as an opacity of that
    /// text's color: a button's shortcut, the detail of a menu row hovered
    /// or a palette row picked, muted text over the picture.
    pub const SECONDARY: f32 = 0.75;
    /// A secondary button's tint of the accent, as its opacity: at rest,
    /// hovered, and pressed or selected.
    pub const TINT: f32 = 0.12;
    pub const TINT_HOVER: f32 = 0.18;
    pub const TINT_ACTIVE: f32 = 0.26;
    /// A disabled component's opacity.
    pub const DISABLED: f32 = 0.45;
    /// The ring round the control keys moved to, outside it, and its
    /// color, as an opacity of the accent.
    pub const FOCUS_RING: Pixels = px(3.);
    pub const FOCUS_RING_OPACITY: f32 = 0.5;
    /// How much past a control keys moved to scrolls into view with it.
    pub const REVEAL_MARGIN: Pixels = px(12.);
    pub const SLIDER_HEIGHT: [Pixels; 3] = [px(12.), px(16.), px(20.)];
    pub const SLIDER_MIN_WIDTH: Pixels = px(32.);
    pub const SLIDER_KNOB: [Pixels; 3] = [px(8.), px(10.), px(14.)];
    pub const SLIDER_KNOB_DRAGGED: [Pixels; 3] = [px(10.), px(12.), px(16.)];
    /// A meter's bar, which is also a slider's track.
    pub const METER_HEIGHT: [Pixels; 3] = [px(3.), px(4.), px(6.)];
    /// A notch cut across a slider's track, as where a chapter starts.
    pub const SLIDER_NOTCH: Pixels = px(2.);
    /// How far above a slider its tip is: over the seek bar, a little above
    /// the controls' panel.
    pub const SLIDER_TIP_GAP: Pixels = px(12.);
    /// Between what shows over a slider's tip and the tip.
    pub const SLIDER_OVER_TIP_GAP: Pixels = px(6.);
    /// How far across the longer side of the picture of a frame over the
    /// seek bar's tip is: half its pixels on a Retina screen.
    pub const SEEK_PICTURE: Pixels = px(192.);
    /// A switch.
    pub const SWITCH: [Size<Pixels>; 3] = [
        size(px(28.), px(16.)),
        size(px(36.), px(20.)),
        size(px(44.), px(24.)),
    ];
    /// The room between a control's frame and what fills it: a switch's
    /// knob, a segmented control's segments (and between them), which fill
    /// the rest of its height, and a color swatch's color, in its ring.
    pub const INNER_PADDING: Pixels = px(2.);
    /// A badge with an icon, which is square, and its icon; the room on a
    /// badge with a word's sides.
    pub const BADGE: [Pixels; 3] = [px(16.), px(20.), px(24.)];
    pub const BADGE_ICON: [Pixels; 3] = [px(10.), px(12.), px(14.)];
    pub const BADGE_PADDING: [Pixels; 3] = [px(4.), px(6.), px(8.)];
    pub const CARET_WIDTH: Pixels = px(1.5);
    /// The underline under text an input method is still composing.
    pub const COMPOSING_UNDERLINE: Pixels = px(1.);
    /// How close to a text field's right edge the caret may get before the
    /// text scrolls.
    pub const TEXT_SCROLL_MARGIN: Pixels = px(2.);
    /// A line break selected in a field of several lines, as a part of its
    /// text's size: about as wide as a space.
    pub const LINE_BREAK_WIDTH: f32 = 0.3;
    /// Selected text's background, as an opacity of the accent: as a
    /// button pressed or selected is tinted.
    pub const SELECTION: f32 = TINT_ACTIVE;
}

/// A player's block.
pub mod player {
    use gpui::{Pixels, Point, point, px};

    /// Between the seek bar and the buttons under it, between those
    /// buttons, and between them and the time.
    pub const CONTROLS_GAP: Pixels = px(2.);
    /// Between the transport and the buttons after it in compact controls,
    /// which tells them apart.
    pub const TRANSPORT_GAP: Pixels = px(16.);
    /// The volume slider's width.
    pub const VOLUME_WIDTH: Pixels = px(72.);
    /// The least room the time under the seek bar takes, enough for
    /// "0:00 / 0:00": where there's less, it goes before play.
    pub const TIME_MIN_WIDTH: Pixels = px(76.);
    /// Where the track menu goes from the top right of its button.
    pub const TRACK_MENU_OFFSET: Point<Pixels> = point(px(28.), px(-6.));
    /// A column of the track menu, and the track reel.
    pub const TRACK_MENU_WIDTH: Pixels = px(240.);
    /// Where the menu of how the time shows goes from the time's top left.
    pub const TIME_MENU_OFFSET: Point<Pixels> = point(px(0.), px(-6.));
    pub const TIME_MENU_WIDTH: Pixels = px(180.);
    /// How bright the tracks before and after the one picked are on the reel.
    pub const REEL_FADED: f32 = 0.4;
    /// The most an error message is wide.
    pub const ERROR_MAX_WIDTH: Pixels = px(420.);
    /// The least cover art is wide, square, as its block shrinks; it grows
    /// with the block as far as there's room.
    pub const COVER_MIN_SIZE: Pixels = px(64.);
    /// How far off the cover is seen from as it turns over, in times the
    /// width of its room: the nearer, the more its far edge shrinks.
    pub const COVER_TURN_DISTANCE: f32 = 2.5;
    /// The circle standing in for missing cover art, as a part of the room
    /// the cover would have, and its icon, as a part of the circle.
    pub const NO_COVER_SCALE: f32 = 0.6;
    pub const NO_COVER_ICON_SCALE: f32 = 0.42;
    /// Beside a sound file's cover and lines.
    pub const SOUND_SIDES: Pixels = px(16.);
    /// How much the glow of the speaker behind a sound file's cover fills
    /// its cone, under the lines there.
    pub const SPEAKER_FILL: f32 = 0.12;
    /// The wave across a sound file's block, under its lines: the room it
    /// moves in, as a part of the block's and at most, what its glow has
    /// above that, how much the glow fills what's under its line, and how
    /// much of its echo shows.
    pub const WAVE_HEIGHT: f32 = 0.2;
    pub const WAVE_MAX_HEIGHT: Pixels = px(140.);
    pub const WAVE_HEADROOM: Pixels = px(32.);
    pub const WAVE_FILL: f32 = 0.4;
    pub const WAVE_ECHO_OPACITY: f32 = 0.45;
    /// The least and the most lightness of the cover's colors that the
    /// visualizers glow in, to stand out in dark mode and in light mode, and
    /// their least saturation.
    pub const GLOW_LIGHTNESS: [f32; 2] = [0.55, 0.75];
    pub const GLOW_LIGHTNESS_LIGHT: [f32; 2] = [0.35, 0.5];
    pub const GLOW_SATURATION: f32 = 0.45;
    /// How much of the text's color, over the background's, they glow in
    /// with none of the cover's.
    pub const GLOW_GRAY: f32 = 0.6;
    /// The blur of a sound file's cover that fills its block: its texels
    /// on its long side, drawn scaled up to fill the block, enough that no
    /// line shows where they meet; how far it is blurred, the Gaussian's
    /// deviation as a part of that side; how much more colorful than the
    /// cover it is; and the opacity of the block's color over it, so that
    /// the text on it stays readable.
    pub const COVER_BACKGROUND_SIDE: u32 = 96;
    pub const COVER_BACKGROUND_BLUR: f32 = 0.08;
    pub const COVER_BACKGROUND_SATURATION: f32 = 1.4;
    pub const COVER_BACKGROUND_SCRIM: f32 = 0.45;
    /// The icon in a block whose video is in Picture in Picture, or that
    /// plays on another device.
    pub const PIP_ICON: Pixels = px(40.);
    /// The checkerboard under see-through video: its squares' width, and
    /// their two greys, the top left one's first.
    pub const CHECKER_SQUARE: Pixels = px(8.);
    pub const CHECKER_GREYS: [u32; 2] = [0x9a9a9a, 0x666666];
    /// The cast menu: room for "Same as the App" and the app's output
    /// beside it.
    pub const CAST_MENU_WIDTH: Pixels = px(280.);
    /// The ring counting down to the next file: its line's width, and how
    /// big the seconds in it are, and the cross they turn into.
    pub const COUNTDOWN_RING_WIDTH: Pixels = px(2.);
    pub const COUNTDOWN_SECONDS: Pixels = px(10.);
}

/// The console over a block (`~`).
pub mod console {
    use std::time::Duration;

    use gpui::{Pixels, Size, px, size};

    /// The labels' column, and the most it is wide.
    pub const LABEL_WIDTH: Pixels = px(72.);
    pub const MAX_WIDTH: Pixels = px(560.);
    /// Monospaced, so the numbers stay put as they change.
    pub const FONT: &str = if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    };
    /// How often it updates while nothing else redraws the block.
    pub const REFRESH: Duration = Duration::from_millis(250);
    /// Its title bar on macOS, which its transport is in, as high as the
    /// traffic lights (at `layout::TRAFFIC_LIGHTS`) are centered in.
    pub const TOP: Pixels = super::settings::TITLE_HEIGHT;
    /// The least its window is wide: as wide as its widest row, the aspect
    /// ratio's, takes in the UI's font. On Linux, as it takes in DejaVu
    /// Sans, the UI's font on a system with none of the fonts preferred to
    /// it.
    const MIN_WIDTH: Pixels = if cfg!(target_os = "macos") {
        px(456.)
    } else {
        px(488.)
    };
    /// Its window, as it opens, and the smallest it goes.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(488.), px(640.));
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(MIN_WIDTH, px(240.));
}

/// A block's playlist window.
pub mod playlist {
    use gpui::{Pixels, Rems, Size, px, size};

    /// Its window, as it opens, and the smallest it goes: wide enough for
    /// its count and its three buttons.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(360.), px(480.));
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(px(340.), px(200.));
    /// The room above the rows on macOS, where the traffic lights (at
    /// `layout::TRAFFIC_LIGHTS`) sit centered, as in Settings.
    pub const TOP: Pixels = super::settings::TITLE_HEIGHT;
    /// How far down the room above the rows its fade starts, as a part of
    /// it: solid behind the traffic lights' upper half, then fading out to
    /// the rows under it.
    pub const FADE_FROM: f32 = 0.5;
    /// The room above the first row and below the last.
    pub const LIST_PADDING: Pixels = px(4.);
    /// Each file's row.
    pub const ROW_HEIGHT: Pixels = px(28.);
    /// A row's number: three quarters of the size of its name, which is
    /// `text_sm`.
    pub const NUMBER_SIZE: Rems = Rems(0.875 * 0.75);
    /// How much a row fades what it says beside its file's name: over the
    /// window, to about `text_muted`.
    pub const MORE_FADED: f32 = 0.35;
    /// The menu of the rows picked.
    pub const MENU_WIDTH: Pixels = px(200.);
}

/// The window showing a PIN for another Plays to pair with this one.
pub mod pin {
    use gpui::{Pixels, Size, px, size};

    pub const WINDOW_SIZE: Size<Pixels> = size(px(320.), px(240.));
}

/// The About window.
pub mod about {
    use gpui::{Pixels, Size, px, size};

    pub const WINDOW_SIZE: Size<Pixels> = size(px(280.), px(360.));
    /// The app icon, as the system's own About windows show it.
    pub const ICON: Pixels = px(128.);
    /// Without the bundle's icon, it is drawn as Icon Composer has it: the
    /// glyph on a gradient, in a rounded square.
    pub const ICON_RADIUS: Pixels = px(29.);
    pub const ICON_GLYPH: f32 = 0.86;
    /// How far down the gradient goes from its top color to its bottom
    /// one, which is the same below.
    pub const ICON_GRADIENT: f32 = 0.67;
}

/// The component gallery, in debug builds only.
#[cfg(debug_assertions)]
pub mod gallery {
    use gpui::{Pixels, Size, px, size};

    pub const WINDOW_SIZE: Size<Pixels> = size(px(960.), px(760.));
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(px(640.), px(400.));
    /// The column naming each row's variant or state.
    pub const LABEL_WIDTH: Pixels = px(150.);
    /// The column each size is shown in.
    pub const SIZE_WIDTH: Pixels = px(240.);
    /// The width a slider, a meter, a text field or a menu row is given.
    pub const FILL_WIDTH: Pixels = px(200.);
    /// The badges' color.
    pub const BADGE_COLOR: u32 = super::system::light::RED;
}

/// The telemetry window, in debug builds only.
#[cfg(debug_assertions)]
pub mod telemetry {
    use std::time::Duration;

    use gpui::{Pixels, Size, px, size};

    pub const WINDOW_SIZE: Size<Pixels> = size(px(560.), px(720.));
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(px(420.), px(280.));
    /// A number's last minute, beside it.
    pub const GRAPH_SIZE: Size<Pixels> = size(px(120.), px(18.));
    pub const GRAPH_LINE: Pixels = px(1.);
    /// How often it reads the app's state again.
    pub const REFRESH: Duration = Duration::from_millis(500);
}

/// The Settings window.
pub mod settings {
    use gpui::{Pixels, Size, point, px, size};

    use super::system::{dark, light};

    pub const SIDEBAR_WIDTH: Pixels = px(200.);
    /// Room above the sidebar's first row: under the traffic lights on
    /// macOS, which sit over the sidebar.
    pub const SIDEBAR_TOP_MAC: Pixels = px(48.);
    pub const SIDEBAR_TOP: Pixels = px(10.);
    pub const SIDEBAR_ROW_HEIGHT: Pixels = px(30.);
    /// The sections' badges' colors, macOS' system colors as System
    /// Settings has them (`system`).
    pub const PLAYBACK_COLOR: u32 = light::GREEN;
    pub const AUDIO_COLOR: u32 = light::PINK;
    pub const MUSIC_MODE_COLOR: u32 = light::BROWN;
    pub const VIDEO_COLOR: u32 = light::BLUE;
    pub const SUBTITLES_COLOR: u32 = light::ORANGE;
    pub const CASTING_COLOR: u32 = light::MINT;
    pub const SCREENSHOTS_COLOR: u32 = light::PURPLE;
    pub const SHORTCUTS_COLOR: u32 = light::INDIGO;
    pub const APPEARANCE_COLOR: u32 = light::GRAY;
    pub const WINDOWS_COLOR: u32 = light::RED;
    /// As Plays' own icon is.
    pub const DEFAULT_PLAYER_COLOR: u32 = 0xfc0a6e;
    /// As PlayCast's own icon is.
    pub const PLAYS_ON_PLAYS_COLOR: u32 = light::BLUE;
    /// Dark, as a terminal is.
    pub const COMMAND_LINE_COLOR: u32 = dark::GRAY3;
    pub const ABOUT_COLOR: u32 = light::TEAL;
    /// The settings file's badge, at the foot of the sidebar.
    pub const FILE_COLOR: u32 = dark::GRAY2;
    /// The settings file's menu.
    pub const FILE_MENU_WIDTH: Pixels = px(200.);
    /// The pane's title bar, as high as the traffic lights (at
    /// `layout::TRAFFIC_LIGHTS`) are centered in on macOS.
    pub const TITLE_HEIGHT: Pixels = px(42.);
    /// The room between a pane's groups, and under what stays over them
    /// as they scroll (Subtitles' preview).
    pub const PANE_GAP: Pixels = px(20.);
    /// A slider with its value next to it, and the value's width.
    pub const SLIDER_WIDTH: Pixels = px(200.);
    pub const SLIDER_VALUE_WIDTH: Pixels = px(40.);
    /// A color swatch, the one picked in a ring (`controls::INNER_PADDING`
    /// out).
    pub const SWATCH: Pixels = px(26.);
    /// The most the audio output's name is wide.
    pub const OUTPUT_MAX_WIDTH: Pixels = px(260.);
    /// The audio output button, which its menu lines up with.
    pub const DEVICE_BUTTON_WIDTH: Pixels = px(220.);
    pub const DEVICE_MENU_WIDTH: Pixels = px(300.);
    /// The button that shows which of a few choices is picked, as wide as
    /// the menu of them it opens.
    pub const SELECT_WIDTH: Pixels = px(200.);
    /// The field of the pattern of a playlist's rows.
    pub const ROW_PATTERN_WIDTH: Pixels = px(280.);
    /// How far below a medium button's top the menu it opens goes: its
    /// height (`controls::HEIGHT`), and a menu's gap (`menu::GAP`). The
    /// audio output's, the font's and the languages' menus go there.
    pub const MENU_TOP: Pixels = px(32.);
    /// The subtitle font button, which its menu lines up with.
    pub const FONT_BUTTON_WIDTH: Pixels = px(200.);
    pub const FONT_MENU_WIDTH: Pixels = px(260.);
    /// The button that adds a preferred language, which its menu lines up
    /// with.
    pub const LANGUAGE_BUTTON_WIDTH: Pixels = px(160.);
    pub const LANGUAGE_MENU_WIDTH: Pixels = px(220.);
    /// The most a command's hotkey chips take before wrapping.
    pub const HOTKEY_KEYS_MAX_WIDTH: Pixels = px(280.);
    /// The most a credit's license takes in About, such as "MIT OR
    /// Apache-2.0".
    pub const CREDIT_LICENSE_MAX_WIDTH: Pixels = px(220.);
    /// The subtitle preview's block, 16:9.
    pub const PREVIEW_SIZE: Size<Pixels> = size(px(284.), px(160.));
    /// The shape of the picture in the subtitle preview: a wide film, so it
    /// shows the bars that "Place on: Block" lets subtitles go in.
    pub const PREVIEW_PICTURE: (u32, u32) = (2390, 1000);
    /// The preview's dusk sky, from the top down, bright near the bottom
    /// where the subtitles go, so the edge settings show.
    pub const PREVIEW_SKY: (u32, u32) = (0x1b2a4a, 0xf4a261);
    /// The sun in it: its color, its size as a share of the picture's
    /// height, and where its center is as shares of the picture's size.
    pub const PREVIEW_SUN: u32 = 0xffd58a;
    pub const PREVIEW_SUN_SIZE: f32 = 0.32;
    pub const PREVIEW_SUN_CENTER: gpui::Point<f32> = point(0.76, 0.36);
}

/// The command palette.
pub mod palette {
    use gpui::{Pixels, px};

    pub const WIDTH: Pixels = px(600.);
    /// Its corners, rounder than a sheet's, around a field and rows
    /// rounded too.
    pub const RADIUS: Pixels = px(16.);
    /// The search field: filled, with the magnifier before what's typed.
    pub const FIELD_HEIGHT: Pixels = px(40.);
    pub const FIELD_RADIUS: Pixels = px(10.);
    /// How far the field keeps from the card's sides, and the rows from
    /// the list's: the row picked is as wide as the field.
    pub const INSET: Pixels = px(8.);
    /// A row's height, and a heading's.
    pub const ROW_HEIGHT: Pixels = px(32.);
    /// How many rows and headings show before the list scrolls.
    pub const ROWS: usize = 12;
    /// How far it keeps from the window's sides and bottom: in a window too
    /// short for all its rows, it ends there, and the list scrolls.
    pub const MARGIN: Pixels = px(16.);
    /// A keycap's corners, in the footer.
    pub const KEYCAP_RADIUS: Pixels = px(5.);
}

/// The field that takes the addresses of what to open, and its sheet.
pub mod addresses {
    use gpui::{Pixels, px};

    /// The lines it shows once expanded, where there's room for them.
    pub const ROWS: usize = 6;
    /// The button that expands it, a small one: how far in from the
    /// field's top and right it is, which centers it in a large field of
    /// one line, and the room the field's text leaves it.
    pub const EXPAND_INSET: Pixels = px(6.);
    pub const EXPAND_ROOM: Pixels = px(34.);
    /// How far below its window's top the sheet sits, as a part of the
    /// window's height: no further than other sheets (`sheet::TOP`), and
    /// under the traffic lights.
    pub const TOP: f32 = 0.15;
    pub const TOP_LEAST: Pixels = px(44.);
    /// The room left below the sheet in a short window, and at its sides
    /// in a narrow one.
    pub const MARGIN: Pixels = px(12.);
}

/// Sheets over a window.
pub mod sheet {
    use gpui::{Pixels, px};

    pub const WIDTH: Pixels = px(520.);
    /// How far below the window's top it sits.
    pub const TOP: Pixels = px(96.);
    /// How dark the window behind it gets.
    pub const BACKDROP: f32 = 0.45;
}

#[cfg(test)]
#[path = "tests/theme.rs"]
mod tests;
