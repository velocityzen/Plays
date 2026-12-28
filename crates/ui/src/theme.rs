//! The colors, text styles and measures of the user interface.
//!
//! A view gets its colors from [`Theme::get`]. The theme depends on the
//! [`Look`] that the user chose, on the light or dark mode of the system, and
//! on the system colors.
//!
//! The submodules have the measures, with one module for each area of the user
//! interface. These conventions apply:
//!
//! - Lengths are in logical pixels.
//! - A list of three values is `[small, medium, large]`. Use it with
//!   [`ComponentSize::pick`](crate::components::ComponentSize::pick).
//! - Colors of the type `u32` are `0xRRGGBB`.

use gpui::{
    App, Global, Hsla, SharedString, Window, WindowAppearance, black, rgb, transparent_black, white,
};
use serde::{Deserialize, Serialize};

use super::fonts::installed_fonts;
use super::system_colors;

/// The choice between light and dark mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    /// The mode of the system.
    #[default]
    System,
    /// Always dark mode.
    Dark,
    /// Always light mode.
    Light,
}

/// The style of panels, which shows what is under them.
///
/// Panels are, for example, the controls over a video, notes, menus and
/// sheets. They darken the content under them in dark mode, and lighten it in
/// light mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelLook {
    /// A translucent black, or a translucent white in light mode, without a
    /// blur.
    Plain,
    /// The blurred content.
    #[default]
    Frosted,
    /// Glass: the content with a small blur, under a clear edge that magnifies
    /// it and reflects light.
    Glass,
    /// Glass with an edge that glows in the colors of the content, on both
    /// sides of the edge.
    Glow,
    /// Only the average colors of the content.
    Tint,
}

/// The appearance that the user chose for the app.
///
/// It is a global value of gpui, and [`Theme::get`] reads it. Until you set
/// it, the default applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Whether the app uses light mode, dark mode or the mode of the system.
    pub mode: ThemeMode,
    /// The style of panels.
    pub panels: PanelLook,
}

impl Global for Look {}

impl Look {
    /// Returns the current look, or the default if none is set.
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    /// Sets the look. All windows are drawn again if this changes it.
    pub fn set(self, cx: &mut App) {
        if cx.try_global::<Self>() != Some(&self) {
            cx.set_global(self);
            cx.refresh_windows();
        }
    }
}

/// The font of the user interface, as a global value of gpui.
///
/// Set it when the app starts, before the first window opens, because
/// [`Theme::get`] needs it. [`pick_ui_font`] returns a suitable font.
pub struct UiFont(pub SharedString);

impl Global for UiFont {}

/// Returns the font to use for the user interface.
///
/// On macOS, this is the system font. On Linux, it is the first installed font
/// of a list of common fonts, because the default font of gpui is usually not
/// installed there. If none of them is installed, it is the first installed
/// font.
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

/// The basic colors, from which a [`Theme`] calculates the other colors.
#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    /// The background of a window.
    pub background: Hsla,
    /// The main text.
    pub text: Hsla,
    /// Text that is less important.
    pub text_muted: Hsla,
    /// The lines around and between elements.
    pub border: Hsla,
    /// The accent color.
    pub accent: Hsla,
    /// The color for actions that destroy something, and for errors.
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

/// The system colors of macOS, as constants.
///
/// The standard palette, the badges in Settings, the screensaver and the
/// gallery use them. White content is readable on the colors of `light`. That
/// module does not have the second and the third gray of macOS, because they
/// are almost white in light mode.
pub mod system {
    /// The colors for light mode.
    pub mod light {
        /// Red.
        pub const RED: u32 = 0xff3b30;
        /// Orange.
        pub const ORANGE: u32 = 0xff9500;
        /// Green.
        pub const GREEN: u32 = 0x34c759;
        /// Mint.
        pub const MINT: u32 = 0x00c7be;
        /// Teal.
        pub const TEAL: u32 = 0x30b0c7;
        /// Blue.
        pub const BLUE: u32 = 0x007aff;
        /// Indigo.
        pub const INDIGO: u32 = 0x5856d6;
        /// Purple.
        pub const PURPLE: u32 = 0xaf52de;
        /// Pink.
        pub const PINK: u32 = 0xff2d55;
        /// Brown.
        pub const BROWN: u32 = 0xa2845e;
        /// Gray.
        pub const GRAY: u32 = 0x8e8e93;
    }

    /// The colors for dark mode.
    pub mod dark {
        /// Red.
        pub const RED: u32 = 0xff453a;
        /// Orange.
        pub const ORANGE: u32 = 0xff9f0a;
        /// Yellow.
        pub const YELLOW: u32 = 0xffd60a;
        /// Green.
        pub const GREEN: u32 = 0x30d158;
        /// Blue.
        pub const BLUE: u32 = 0x0a84ff;
        /// Purple.
        pub const PURPLE: u32 = 0xbf5af2;
        /// Pink.
        pub const PINK: u32 = 0xff375f;
        /// The second gray, which is darker than the main gray.
        pub const GRAY2: u32 = 0x636366;
        /// The third gray, which is darker than the second one.
        pub const GRAY3: u32 = 0x48484a;
    }
}

/// macOS's own colors for both appearances, with the user's accent color.
struct SystemPalette {
    light: Option<Palette>,
    dark: Option<Palette>,
}

impl Global for SystemPalette {}

/// Reads the system colors again, and draws all windows again if a color
/// changed.
///
/// Call it when the app starts and each time that a window becomes active. A
/// change in System Settings, such as a new accent color, then shows when the
/// user returns to the app. On Linux, there are no system colors, so the theme
/// uses its own.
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

/// The colors and the font of a window.
#[derive(Clone)]
pub struct Theme {
    /// Whether the theme is for dark mode.
    pub dark: bool,
    /// The font of the user interface.
    pub font: SharedString,
    /// The background of a window.
    pub background: Hsla,
    /// The background of cards and buttons.
    pub surface: Hsla,
    /// The background of a card or a button while the mouse is over it.
    pub surface_hover: Hsla,
    /// The background of a card or a button that is pressed or selected.
    pub surface_active: Hsla,
    /// A translucent layer for an element without its own background, while
    /// the mouse is over the element.
    pub hover: Hsla,
    /// A translucent layer for an element without its own background, while
    /// the element is pressed or selected.
    pub active: Hsla,
    /// The background of the search field in the command palette, and of a
    /// [`Clear`](crate::components::ButtonVariant::Clear) button.
    ///
    /// It is almost transparent, so the panel or the window shows through it.
    pub field: Hsla,
    /// The background of the current row in a menu or in the command palette,
    /// for white text.
    ///
    /// It is the accent color with some transparency. Light mode has less
    /// transparency, because the color becomes paler there and white text must
    /// stay readable.
    pub selection: Hsla,
    /// The lines around and between elements.
    pub border: Hsla,
    /// The main text.
    pub text: Hsla,
    /// Text that is less important.
    pub text_muted: Hsla,
    /// The accent color.
    pub accent: Hsla,
    /// The color for actions that destroy something, and for errors.
    pub danger: Hsla,
    /// The empty part of the track of a slider or a meter, and a switch that
    /// is off.
    pub track: Hsla,
    /// The background of a block, which is the area of a window that shows one
    /// video or sound file.
    pub block: Hsla,
    /// The highlight of the place where a dragged item will go.
    pub drop_highlight: Hsla,
    /// The color of the glow at the edges of a window while the user drags
    /// files over it.
    pub drop_glow: Hsla,
}

/// How much of the background covers what's blurred behind a window, where
/// the system's material has no color of its own.
const OVER_MATERIAL: f32 = 0.8;

impl Theme {
    /// Returns the background for a window on the material of the system
    /// (`WindowBackgroundAppearance::Material`).
    ///
    /// On macOS, this is transparent, because the material has its own color.
    /// On other systems, it is the background color with some transparency,
    /// over the blur.
    pub fn over_material(&self) -> Hsla {
        if cfg!(target_os = "macos") {
            transparent_black()
        } else {
            self.background.opacity(OVER_MATERIAL)
        }
    }

    /// Returns the theme for a window.
    ///
    /// # Panics
    ///
    /// Panics if the global [`UiFont`] is not set.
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

/// Colors for content that is directly on a picture, without a panel.
///
/// They are the same in light and dark mode. An example is the header of a
/// block.
pub mod overlay {
    use gpui::{Hsla, hsla};

    /// The text.
    pub fn text() -> Hsla {
        hsla(0.0, 0.0, 1.0, 0.95)
    }
    /// Text that is less important. Its opacity is
    /// [`SECONDARY`](super::controls::SECONDARY).
    pub fn text_muted() -> Hsla {
        hsla(0.0, 0.0, 1.0, super::controls::SECONDARY)
    }
    /// The background of a button while the mouse is over it.
    pub fn hover() -> Hsla {
        hsla(0.0, 0.0, 1.0, 0.16)
    }
    /// The dark end of the gradient under a header, which keeps the text
    /// readable.
    pub fn scrim() -> Hsla {
        hsla(0.0, 0.0, 0.0, 0.62)
    }
    /// The transparent end of the gradient under a header.
    pub fn scrim_clear() -> Hsla {
        hsla(0.0, 0.0, 0.0, 0.0)
    }
    /// The outline of a floating block, which separates it from a dark block
    /// under it.
    pub fn outline() -> Hsla {
        hsla(0.0, 0.0, 1.0, 0.2)
    }
}

/// The backgrounds of panels for each [`PanelLook`].
///
/// A backdrop changes how the content under a panel looks, with a blur or a
/// tint for example. It is dark or light enough for the text of the theme to
/// be readable over any picture.
pub mod backdrop {
    use gpui::{BackdropStyle, Behind, Hsla, hsla, px};

    use super::PanelLook;

    /// Returns the backdrop for the name of the active block, if a window has
    /// several blocks.
    ///
    /// It is a glow in the color `accent` around the name, without glass. The
    /// glow is small enough to stay inside the block.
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

    /// Returns the background color of a panel with the look
    /// [`PanelLook::Plain`].
    ///
    /// The color is translucent, but the content under the panel is not
    /// readable.
    pub fn plain(dark: bool) -> Hsla {
        hsla(0., 0., if dark { 0. } else { 1. }, 0.86)
    }

    /// Returns the backdrop for a look, or `None` for [`PanelLook::Plain`].
    /// Use [`plain`] in that case.
    ///
    /// In a translucent window, the system applies a similar effect to the
    /// content behind the window. It blurs the content for Frosted and Tint.
    /// For Glass and Glow, it uses the glass of the system, or a blur if the
    /// system has no glass.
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

/// Text styles, by the purpose of the text.
///
/// A style sets the size and the weight, but not the color.
pub mod text {
    use std::sync::Arc;

    use gpui::{FontFeatures, FontWeight, Styled};

    /// Text styles for any element that can have a style.
    pub trait TextStyle: Styled + Sized {
        /// Applies the largest style, for the one main line of a screen.
        fn text_display(self) -> Self {
            self.text_xl().font_weight(FontWeight::BOLD)
        }

        /// Applies the style for the title of a pane or a sheet.
        fn text_title(self) -> Self {
            self.text_base().font_weight(FontWeight::BOLD)
        }

        /// Applies the style for the heading of a group, such as a card with
        /// settings.
        fn text_heading(self) -> Self {
            self.text_sm().font_weight(FontWeight::SEMIBOLD)
        }

        /// Applies a small bold style, for example for the heading of a menu
        /// column or the word in a badge.
        fn text_label(self) -> Self {
            self.text_xs().font_weight(FontWeight::SEMIBOLD)
        }

        /// Gives all digits the same width.
        ///
        /// Use it for a number that changes often, such as a time, so that the
        /// text does not move. Letters keep their own widths.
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

/// Corner radii.
///
/// The corners are superellipses (`.superellipse`), which start their curve
/// earlier than a circle of the same radius.
pub mod radius {
    use gpui::{Pixels, px};

    /// Panels, by size. The controls over a video are small. The console and
    /// the track reel are medium.
    pub const PANEL: [Pixels; 3] = [px(16.), px(24.), px(32.)];
    /// Sheets.
    pub const SHEET: Pixels = px(12.);
    /// Cards, by size.
    pub const CARD: [Pixels; 3] = [px(8.), px(10.), px(12.)];
    /// Buttons, text fields and shortcut chips, by size.
    pub const CONTROL: [Pixels; 3] = [px(6.), px(8.), px(10.)];
    /// Menus, by size. They have the same corners as the controls that open
    /// them. Cover art uses the medium value.
    pub const MENU: [Pixels; 3] = CONTROL;
    /// Rows that have a background when they are selected, for example in the
    /// sidebar of Settings and in the command palette.
    pub const ROW: Pixels = px(8.);
    /// Menu rows, segments of a segmented control and badges with an icon, by
    /// size.
    pub const ITEM: [Pixels; 3] = [px(4.), px(5.), px(6.)];
    /// Badges with a word, by size.
    pub const BADGE: [Pixels; 3] = [px(3.), px(4.), px(5.)];
}

/// The space inside a [`Panel`](crate::components::Panel), and the positions
/// of panels over a picture.
///
/// The rows of a menu have their own padding, so that lists and dividers reach
/// the edges of the menu.
pub mod panel {
    use gpui::{Hsla, Pixels, hsla, px};

    /// The width of the border of a panel. The padding is inside the border.
    pub const BORDER: Pixels = px(1.);

    /// Returns the color of the border of a panel.
    ///
    /// It is fainter than [`Theme::border`](super::Theme::border), because the
    /// edge of a panel can also reflect light.
    pub fn line(dark: bool) -> Hsla {
        hsla(0., 0., if dark { 1. } else { 0. }, 0.04)
    }

    /// The padding of a panel, by size.
    pub const PADDING: [Pixels; 3] = [px(7.), px(11.), px(15.)];
    /// The space above and below the text of a note. The left and right
    /// padding is that of the size.
    pub const NOTE_PADDING_Y: Pixels = px(3.);
    /// The space on the left and right of the text of a tooltip.
    ///
    /// It is larger than the padding of a small note, because the corners of a
    /// pill need more space.
    pub const TOOLTIP_PADDING_X: Pixels = px(13.);
    /// The gap between two notes that show at the same time.
    pub const NOTES_GAP: Pixels = px(8.);
    /// The distance between a panel and the sides and the bottom of its block.
    pub const INSET: Pixels = px(10.);
    /// The distance between a panel at the top and the top of its block.
    ///
    /// It leaves space for the header of the block, and for the traffic lights
    /// on macOS.
    pub const TOP: Pixels = px(44.);
}

/// Durations and speeds of animations.
///
/// They apply if motion is not reduced (see [`ui::motion`](crate::motion)).
pub mod motion {
    use std::time::Duration;

    /// How long a note about the result of a shortcut shows.
    pub const OSD_DURATION: Duration = Duration::from_millis(1200);
    /// How long the reel shows after the user changes a track or a tone
    /// mapping.
    ///
    /// The time is long enough to read the current choice and its neighbors.
    pub const REEL_DURATION: Duration = Duration::from_millis(2500);
    /// The duration of a quick change.
    ///
    /// Examples are a step of the reel, and the glow while files are dragged
    /// over a window. The fade of a note at the end of [`OSD_DURATION`] also
    /// takes this time.
    pub const QUICK: Duration = Duration::from_millis(200);
    /// The time to fade in panels, menus, tooltips, sheets and the traffic
    /// lights. See [`Fades::UI`](crate::fade::Fades::UI).
    pub const FADE_IN: Duration = Duration::from_millis(100);
    /// The time to fade out panels, menus, tooltips, sheets and the traffic
    /// lights.
    pub const FADE_OUT: Duration = Duration::from_millis(200);
    /// How long the mouse can rest over a playing block before its header, its
    /// controls and the mouse cursor disappear.
    pub const MOUSE_IDLE: Duration = Duration::from_millis(2500);
    /// The part of the old level that the speaker animation keeps in each
    /// frame, while the sound gets quieter.
    ///
    /// A louder sound shows immediately. The line of the sound wave falls at
    /// the same speed.
    pub const LEVEL_FALLOFF: f32 = 0.88;
    /// The part of the way up that the line of the sound wave moves in each
    /// frame, while the sound gets louder.
    pub const WAVE_RISE: f32 = 0.45;
    /// The part of the way up that the echo of the sound wave moves in each
    /// frame.
    pub const ECHO_RISE: f32 = 0.12;
    /// The part of its height that the echo of the sound wave keeps in each
    /// frame, while it falls.
    pub const ECHO_FALLOFF: f32 = 0.95;
    /// How long the sparkles on a slider fly.
    pub const SPARKS: Duration = Duration::from_millis(500);
    /// The shortest time between the sparkles of a point that the user drags.
    pub const SPARKS_EVERY: Duration = Duration::from_millis(30);
    /// The time that a wave takes along the track of a slider.
    pub const TRACK_WAVE: Duration = Duration::from_millis(700);
    /// The time to turn the cover of a sound file over to the cover of the
    /// next file, and to fade between their colors.
    pub const COVER_TURN: Duration = Duration::from_millis(700);
}

/// The sizes of windows, and the layout of the player window.
pub mod layout {
    use gpui::{Pixels, Point, Size, point, px, size};

    /// The size of the first window. It is also the largest initial size for
    /// the window of a video that the user moves out of its window.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(1280.), px(800.));
    /// The minimum size of a player window, which has space for the controls
    /// of one block.
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(px(480.), px(320.));
    /// The size of a new window for a sound file.
    pub const AUDIO_WINDOW_SIZE: Size<Pixels> = size(px(420.), px(420.));
    /// The size of a new window for a block before the size of its video is
    /// known.
    pub const VIDEO_WINDOW_SIZE: Size<Pixels> = size(px(960.), px(540.));
    /// The distance between a window and a new window beside it.
    pub const WINDOW_GAP: Pixels = px(12.);
    /// The space that a window leaves free on the screen for panels and docks.
    ///
    /// It applies if the system does not report the size of the usable area.
    /// macOS reports it.
    pub const SCREEN_MARGIN: Size<Pixels> = size(px(48.), px(96.));
    /// The initial size of the Settings window, which is high enough for all
    /// sections in the sidebar.
    pub const SETTINGS_WINDOW_SIZE: Size<Pixels> = size(px(720.), px(560.));
    /// The minimum size of the Settings window.
    ///
    /// It is wide enough to show the name of each row on one line. This is
    /// also true for DejaVu Sans, the widest font that the app uses on Linux.
    pub const SETTINGS_WINDOW_MIN_SIZE: Size<Pixels> = size(px(700.), px(420.));
    /// The position of the traffic lights in all windows without a title bar,
    /// except player windows.
    pub const TRAFFIC_LIGHTS: Point<Pixels> = point(px(14.), px(14.));
    /// The position of the traffic lights in player windows.
    ///
    /// They are vertically centered with the buttons in the header of a block.
    /// The distance from the left is the same as in [`TRAFFIC_LIGHTS`].
    pub const PLAYER_TRAFFIC_LIGHTS: Point<Pixels> = point(TRAFFIC_LIGHTS.x, px(15.));
    /// The space that the header of a block leaves on its left for the traffic
    /// lights.
    pub const TRAFFIC_LIGHTS_WIDTH: Pixels = px(84.);
    /// The height of the area at the top of a player window that moves the
    /// window, like a title bar.
    pub const WINDOW_DRAG_HEIGHT: Pixels = px(44.);
    /// The height of the toolbar, including the border under it. There is no
    /// toolbar on macOS.
    pub const TOOLBAR_HEIGHT: Pixels = px(44.);
    /// The distance from the top edge of the screen at which the mouse shows
    /// the toolbar in full screen.
    pub const TOOLBAR_REVEAL: Pixels = px(4.);
    /// The window width below which the buttons in the toolbar have no labels.
    pub const COMPACT_WIDTH: Pixels = px(760.);
    /// The gap between blocks.
    pub const BLOCK_GAP: Pixels = px(2.);
    /// The width of the glow at the edges of a window while files are dragged
    /// over it.
    pub const DROP_GLOW: Pixels = px(12.);
    /// The distance that the mouse must move with the button pressed before it
    /// drags a block or a window.
    pub const DRAG_START: Pixels = px(2.);
    /// The position of the title of a dragged block, relative to the mouse.
    pub const DRAG_TITLE_OFFSET: Point<Pixels> = point(px(12.), px(12.));
    /// The maximum width of the title of a dragged block.
    pub const DRAG_TITLE_MAX_WIDTH: Pixels = px(240.);
    /// The size of the logo in an empty window, as a part of the shorter side
    /// of the window.
    pub const LOGO_SCALE: f32 = 0.35;
    /// The maximum size of the logo in an empty window.
    pub const LOGO_MAX: Pixels = px(192.);
    /// The opacity of the logo, which has the text color.
    pub const LOGO_OPACITY: f32 = 0.35;
    /// The opacity of the logo while a file is dragged over the window. The
    /// logo then has the accent color.
    pub const LOGO_DROP_OPACITY: f32 = 0.8;
    /// The gap between the logo and the buttons under it.
    pub const EMPTY_GAP: Pixels = px(24.);
    /// The minimum width of both buttons in an empty window together. Each
    /// button has half of it.
    pub const EMPTY_WIDTH: Pixels = px(320.);
}

/// A block that floats over the other blocks of its window.
pub mod float {
    use gpui::{Pixels, Point, Size, point, px, size};

    /// The minimum size.
    pub const MIN_SIZE: Size<Pixels> = size(px(160.), px(90.));
    /// The maximum initial size, in percent of the size of the window.
    pub const SHARE: Size<f64> = size(33., 50.);
    /// The width of the area inside each edge where the mouse resizes the
    /// block.
    pub const EDGE: Pixels = px(6.);
    /// The size of the area inside each corner where the mouse resizes the
    /// block. It does not reach the icons in the header.
    pub const CORNER: Pixels = px(12.);
    /// The opacity of the shadow, which is black.
    pub const SHADOW_OPACITY: f32 = 0.5;
    /// The blur radius of the shadow.
    pub const SHADOW_BLUR: Pixels = px(16.);
    /// The offset of the shadow.
    pub const SHADOW_OFFSET: Point<Pixels> = point(px(0.), px(4.));
}

/// The frame of a window if the app draws the window decorations. See
/// [`ui::frame`](crate::frame).
pub mod frame {
    use gpui::{Pixels, Point, point, px};

    /// The width of the margin around the window. It has the resize handles
    /// and the shadow.
    pub const EDGE: Pixels = px(12.);
    /// The size of the resize handle at each corner, from the outer corner of
    /// the margin.
    pub const CORNER: Pixels = px(20.);
    /// The radius of the corners of the window, which is the same as in GNOME.
    pub const RADIUS: Pixels = px(12.);
    /// The opacity of the shadow, which is black.
    pub const SHADOW_OPACITY: f32 = 0.3;
    /// The blur radius of the shadow.
    pub const SHADOW_BLUR: Pixels = px(8.);
    /// The offset of the shadow.
    pub const SHADOW_OFFSET: Point<Pixels> = point(px(0.), px(2.));
    /// The gap between two window buttons.
    pub const BUTTONS_GAP: Pixels = px(8.);
    /// The space after the last window button.
    pub const BUTTONS_END: Pixels = px(8.);
}

/// The screensaver of an empty window.
///
/// The buttons fade out, and the logo moves and bounces off the edges of the
/// window. It changes its color at each bounce.
pub mod screensaver {
    use std::time::Duration;

    /// The time to fade out the buttons when the screensaver starts.
    pub const FADE: Duration = Duration::from_millis(600);
    /// The time for the logo to return to its place, and for the buttons to
    /// fade in, when the user uses the window again.
    pub const RETURN: Duration = Duration::from_millis(400);
    /// The horizontal and the vertical speed of the logo, each in logical
    /// pixels per second.
    pub const SPEED: f64 = 90.;
    /// The colors of the logo, in the order of the bounces.
    pub const COLORS: [u32; 6] = {
        use super::system::dark::*;
        [PINK, ORANGE, YELLOW, GREEN, BLUE, PURPLE]
    };
    /// The opacity of the colors of the logo.
    pub const COLOR_OPACITY: f32 = 0.9;
}

/// Menus and their rows.
///
/// The lists are by size. Most menus of the app have medium rows.
pub mod menu {
    use gpui::{Pixels, px};

    /// The height of a row, by size.
    pub const ROW_HEIGHT: [Pixels; 3] = [px(22.), px(26.), px(30.)];
    /// The space on the left and right of a row, by size.
    pub const ROW_PADDING: [Pixels; 3] = [px(6.), px(8.), px(10.)];
    /// The width of the space for the check mark, by size.
    pub const CHECK_WIDTH: [Pixels; 3] = [px(12.), px(14.), px(16.)];
    /// The space above the first row and below the last row of a menu.
    pub const PADDING: Pixels = px(4.);
    /// The gap between a menu and the control that opens it.
    pub const GAP: Pixels = px(4.);
    /// The maximum height of a menu. A longer menu scrolls.
    pub const MAX_HEIGHT: Pixels = px(300.);
    /// The minimum distance between a menu and the edges of the window.
    pub const WINDOW_MARGIN: Pixels = px(8.);
}

/// The components in [`components`](crate::components), and the text field.
///
/// The lists are by size.
pub mod controls {
    use gpui::{Pixels, Size, px, size};

    /// The height of buttons, text fields, segmented controls and shortcut
    /// chips. An icon button is a square of this size.
    pub const HEIGHT: [Pixels; 3] = [px(22.), px(28.), px(34.)];
    /// The space on the left and right inside a control.
    pub const PADDING: [Pixels; 3] = [px(8.), px(10.), px(12.)];
    /// The width of the border of a control. The padding is inside the border.
    pub const BORDER: Pixels = px(1.);
    /// The space on the left and right inside a wide button.
    pub const WIDE_PADDING: [Pixels; 3] = [px(12.), px(16.), px(20.)];
    /// The size of an icon next to the label of a button.
    pub const BUTTON_ICON: [Pixels; 3] = [px(12.), px(14.), px(16.)];
    /// The size of an icon that is alone, for example on an icon button.
    pub const ICON: [Pixels; 3] = [px(12.), px(16.), px(20.)];
    /// The opacity of the background of a filled button while the mouse is
    /// over it.
    pub const FILLED_HOVER: f32 = 0.85;
    /// The opacity of the background of a filled button that is pressed or
    /// selected.
    pub const FILLED_ACTIVE: f32 = 0.7;
    /// The opacity of text that is less important than the text beside it.
    ///
    /// Examples are the shortcut on a button, and the detail of a highlighted
    /// menu row.
    pub const SECONDARY: f32 = 0.75;
    /// The opacity of the accent color behind a secondary button.
    pub const TINT: f32 = 0.12;
    /// The opacity of the accent color behind a secondary button while the
    /// mouse is over it.
    pub const TINT_HOVER: f32 = 0.18;
    /// The opacity of the accent color behind a secondary button that is
    /// pressed or selected.
    pub const TINT_ACTIVE: f32 = 0.26;
    /// The opacity of a disabled component.
    pub const DISABLED: f32 = 0.45;
    /// The width of the ring around the control with the keyboard focus. It is
    /// outside the control.
    pub const FOCUS_RING: Pixels = px(3.);
    /// The opacity of the focus ring, which has the accent color.
    pub const FOCUS_RING_OPACITY: f32 = 0.5;
    /// The space that stays visible around a control when a list scrolls it
    /// into view.
    pub const REVEAL_MARGIN: Pixels = px(12.);
    /// The height of a slider, by size.
    pub const SLIDER_HEIGHT: [Pixels; 3] = [px(12.), px(16.), px(20.)];
    /// The height of a fader, by size.
    pub const FADER_HEIGHT: [Pixels; 3] = [px(120.), px(144.), px(180.)];
    /// The minimum width of a slider.
    pub const SLIDER_MIN_WIDTH: Pixels = px(32.);
    /// The diameter of the knob of a slider, by size.
    pub const SLIDER_KNOB: [Pixels; 3] = [px(8.), px(10.), px(14.)];
    /// The diameter of the knob of a slider during a drag, by size.
    pub const SLIDER_KNOB_DRAGGED: [Pixels; 3] = [px(10.), px(12.), px(16.)];
    /// The height of a meter and of the track of a slider, by size.
    pub const METER_HEIGHT: [Pixels; 3] = [px(3.), px(4.), px(6.)];
    /// The width of a notch in the track of a slider.
    pub const SLIDER_NOTCH: Pixels = px(2.);
    /// The diameter of a dot that marks an end of a part of a slider, by size.
    pub const SLIDER_DOT: [Pixels; 3] = [px(6.), px(8.), px(10.)];
    /// The diameter of such a dot during a drag, by size.
    pub const SLIDER_DOT_DRAGGED: [Pixels; 3] = [px(8.), px(10.), px(12.)];
    /// The distance from the center of such a dot at which the mouse takes it.
    pub const SLIDER_DOT_REACH: Pixels = px(8.);
    /// The distance at which the knob of the seek bar snaps to a point of the
    /// A-B loop.
    pub const SEEK_SNAP: Pixels = px(8.);
    /// The largest diameter of a sparkle on a slider.
    pub const SPARK_SIZE: Pixels = px(3.);
    /// The largest distance that a sparkle on a slider flies.
    pub const SPARK_REACH: Pixels = px(20.);
    /// The largest distance that a wave moves the track of a slider up.
    pub const WAVE_HEIGHT: Pixels = px(3.);
    /// The width of a wave along the track of a slider.
    pub const WAVE_WIDTH: Pixels = px(96.);
    /// The gap between a slider and its tip.
    pub const SLIDER_TIP_GAP: Pixels = px(12.);
    /// The gap between the tip of a slider and the element above the tip.
    pub const SLIDER_OVER_TIP_GAP: Pixels = px(6.);
    /// The length of the longer side of the preview picture above the seek
    /// bar.
    pub const SEEK_PICTURE: Pixels = px(192.);
    /// The size of a switch, by size.
    pub const SWITCH: [Size<Pixels>; 3] = [
        size(px(28.), px(16.)),
        size(px(36.), px(20.)),
        size(px(44.), px(24.)),
    ];
    /// The space between the frame of a control and its content.
    ///
    /// Examples are the knob of a switch, the segments of a segmented control,
    /// and the color of a swatch.
    pub const INNER_PADDING: Pixels = px(2.);
    /// The width and height of a badge with an icon, by size.
    pub const BADGE: [Pixels; 3] = [px(16.), px(20.), px(24.)];
    /// The size of the icon in a badge, by size.
    pub const BADGE_ICON: [Pixels; 3] = [px(10.), px(12.), px(14.)];
    /// The space on the left and right of the word in a badge, by size.
    pub const BADGE_PADDING: [Pixels; 3] = [px(4.), px(6.), px(8.)];
    /// The width of the cursor in a text field.
    pub const CARET_WIDTH: Pixels = px(1.5);
    /// The thickness of the underline below text that an input method still
    /// composes.
    pub const COMPOSING_UNDERLINE: Pixels = px(1.);
    /// The minimum distance between the cursor and the right edge of a text
    /// field. The text scrolls to keep it.
    pub const TEXT_SCROLL_MARGIN: Pixels = px(2.);
    /// The width of a selected line break in a text field with several lines,
    /// as a part of the font size.
    pub const LINE_BREAK_WIDTH: f32 = 0.3;
    /// The opacity of the background of selected text, which has the accent
    /// color.
    pub const SELECTION: f32 = TINT_ACTIVE;
}

/// A block of the player window, with its controls and its visualizers.
pub mod player {
    use gpui::{Pixels, Point, point, px};

    /// The gap between the buttons of the controls, and between the seek bar
    /// and the buttons.
    pub const CONTROLS_GAP: Pixels = px(2.);
    /// The gap between the playback buttons and the buttons after them, in
    /// compact controls.
    pub const TRANSPORT_GAP: Pixels = px(16.);
    /// The width of the volume slider.
    pub const VOLUME_WIDTH: Pixels = px(72.);
    /// The distance at which the knob of the volume slider snaps to 100%.
    pub const VOLUME_SNAP: Pixels = px(2.);
    /// The minimum width of the time under the seek bar, which is enough for
    /// "0:00 / 0:00".
    ///
    /// If there is less space, the controls hide the time before they hide the
    /// play button.
    pub const TIME_MIN_WIDTH: Pixels = px(76.);
    /// The position of the bottom right corner of the track menu, relative to
    /// the top left corner of its button.
    ///
    /// The horizontal offset is the width of the button, so the right sides
    /// line up. The cast menu uses the same position.
    pub const TRACK_MENU_OFFSET: Point<Pixels> = point(px(28.), px(-6.));
    /// The width of the track reel, and of each column of the track menu.
    pub const TRACK_MENU_WIDTH: Pixels = px(240.);
    /// The position of the bottom left corner of the menu for the time format,
    /// relative to the top left corner of the time.
    pub const TIME_MENU_OFFSET: Point<Pixels> = point(px(0.), px(-6.));
    /// The width of the menu for the time format.
    pub const TIME_MENU_WIDTH: Pixels = px(180.);
    /// The opacity of the rows before and after the current row on the reel.
    pub const REEL_FADED: f32 = 0.4;
    /// The maximum width of an error message.
    pub const ERROR_MAX_WIDTH: Pixels = px(420.);
    /// The minimum size of cover art, which is square. The cover grows with
    /// the block.
    pub const COVER_MIN_SIZE: Pixels = px(64.);
    /// The distance of the viewer from the cover while it turns over, as a
    /// multiple of its width.
    ///
    /// A smaller distance makes the perspective stronger.
    pub const COVER_TURN_DISTANCE: f32 = 2.5;
    /// The size of the circle that replaces missing cover art, as a part of
    /// the space for the cover.
    pub const NO_COVER_SCALE: f32 = 0.6;
    /// The size of the icon in the circle that replaces missing cover art, as
    /// a part of the circle.
    pub const NO_COVER_ICON_SCALE: f32 = 0.42;
    /// The space on the left and right of the cover and the text of a sound
    /// file.
    pub const SOUND_SIDES: Pixels = px(16.);
    /// How much the glow fills the speaker behind the cover of a sound file,
    /// from 0 to 1.
    pub const SPEAKER_FILL: f32 = 0.12;
    /// The height of the area for the sound wave, as a part of the height of
    /// the block.
    pub const WAVE_HEIGHT: f32 = 0.2;
    /// The maximum height of the area for the sound wave.
    pub const WAVE_MAX_HEIGHT: Pixels = px(140.);
    /// The space above the sound wave for its glow.
    pub const WAVE_HEADROOM: Pixels = px(32.);
    /// How much the glow fills the area under the line of the sound wave, from
    /// 0 to 1.
    pub const WAVE_FILL: f32 = 0.4;
    /// The opacity of the echo of the sound wave.
    pub const WAVE_ECHO_OPACITY: f32 = 0.45;
    /// The minimum and maximum lightness of the glow of the visualizers in
    /// dark mode.
    ///
    /// The glow has the colors of the cover. These limits keep it visible on
    /// the background.
    pub const GLOW_LIGHTNESS: [f32; 2] = [0.55, 0.75];
    /// The minimum and maximum lightness of the glow of the visualizers in
    /// light mode.
    pub const GLOW_LIGHTNESS_LIGHT: [f32; 2] = [0.35, 0.5];
    /// The minimum saturation of the glow of the visualizers.
    pub const GLOW_SATURATION: f32 = 0.45;
    /// The opacity of the text color over the background, for the gray glow of
    /// a file without cover colors.
    pub const GLOW_GRAY: f32 = 0.6;
    /// The length of the longer side of the blurred cover behind a sound file,
    /// in texels (pixels of the picture).
    ///
    /// The picture is scaled up to fill the block. It has enough texels to
    /// look smooth.
    pub const COVER_BACKGROUND_SIDE: u32 = 96;
    /// The strength of the blur, which is the standard deviation of a Gaussian
    /// blur, as a part of the longer side.
    pub const COVER_BACKGROUND_BLUR: f32 = 0.08;
    /// The factor for the saturation of the blurred cover.
    pub const COVER_BACKGROUND_SATURATION: f32 = 1.4;
    /// The opacity of the block color over the blurred cover, which keeps the
    /// text readable.
    pub const COVER_BACKGROUND_SCRIM: f32 = 0.45;
    /// The size of the icon in a block whose video is in Picture in Picture or
    /// plays on another device.
    pub const PIP_ICON: Pixels = px(40.);
    /// The width of a square of the checkerboard under a video with
    /// transparency.
    pub const CHECKER_SQUARE: Pixels = px(8.);
    /// The two grays of the checkerboard. The first one is at the top left.
    pub const CHECKER_GRAYS: [u32; 2] = [0x9a9a9a, 0x666666];
    /// The width of the cast menu.
    pub const CAST_MENU_WIDTH: Pixels = px(280.);
    /// The line width of the ring that counts down to the next file.
    pub const COUNTDOWN_RING_WIDTH: Pixels = px(2.);
    /// The size of the seconds in the countdown ring, and of the cross that
    /// replaces them while the mouse is over the ring.
    pub const COUNTDOWN_SECONDS: Pixels = px(10.);
}

/// The console, which shows technical information about a block.
///
/// It is a panel over the block, or a window of its own.
pub mod console {
    use std::time::Duration;

    use gpui::{Pixels, Size, px, size};

    /// The width of the column with the labels.
    pub const LABEL_WIDTH: Pixels = px(72.);
    /// The maximum width of the panel.
    pub const MAX_WIDTH: Pixels = px(560.);
    /// The monospaced font, which keeps the numbers in place when they change.
    pub const FONT: &str = if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    };
    /// How often the console updates if nothing else redraws the block.
    pub const REFRESH: Duration = Duration::from_millis(250);
    /// The height of the title bar of the window on macOS. The traffic lights
    /// are vertically centered in it.
    pub const TOP: Pixels = super::settings::TITLE_HEIGHT;
    /// The minimum width of the window, which is the width of its widest row.
    ///
    /// On Linux, this is the width in DejaVu Sans. The app uses that font if
    /// none of the fonts before it in the list of preferred fonts is
    /// installed.
    const MIN_WIDTH: Pixels = if cfg!(target_os = "macos") {
        px(456.)
    } else {
        px(488.)
    };
    /// The initial size of the window.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(488.), px(640.));
    /// The minimum size of the window.
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(MIN_WIDTH, px(240.));
}

/// The sizes of the equalizer, in its window and in Settings.
pub mod equalizer {
    use gpui::{Pixels, Size, px, size};

    /// The width of the scale beside the faders.
    pub const SCALE_WIDTH: Pixels = px(28.);
    /// The height of a line of the scale.
    pub const SCALE_LINE: Pixels = px(16.);
    /// How close to the middle the mouse lands the fader of a band on it.
    pub const BAND_SNAP: Pixels = px(4.);
    /// The width of the menu of the presets, and of its button.
    pub const PRESET_MENU_WIDTH: Pixels = px(200.);
    /// The height of the title bar of the window on macOS. The traffic lights
    /// are vertically centered in it.
    pub const TOP: Pixels = super::settings::TITLE_HEIGHT;
    /// The initial size of the window.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(520.), px(340.));
    /// The minimum size of the window.
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(px(480.), px(300.));
}

/// The playlist window of a block.
pub mod playlist {
    use gpui::{Pixels, Rems, Size, px, size};

    /// The initial size of the window.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(360.), px(480.));
    /// The minimum size of the window, which has space for the number of files
    /// and the three buttons.
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(px(340.), px(200.));
    /// The space above the rows on macOS. The traffic lights are vertically
    /// centered in it.
    pub const TOP: Pixels = super::settings::TITLE_HEIGHT;
    /// Where the background above the rows starts to fade out, as a part of
    /// its height.
    ///
    /// The background is solid above this point, behind the upper half of the
    /// traffic lights.
    pub const FADE_FROM: f32 = 0.5;
    /// The space above the first row and below the last row.
    pub const LIST_PADDING: Pixels = px(4.);
    /// The height of a row.
    pub const ROW_HEIGHT: Pixels = px(28.);
    /// The font size of the number of a row, which is three quarters of the
    /// size of the name.
    pub const NUMBER_SIZE: Rems = Rems(0.875 * 0.75);
    /// How much the additional text in a row fades, from 0 to 1. The result is
    /// similar to [`Theme::text_muted`](crate::theme::Theme::text_muted).
    pub const MORE_FADED: f32 = 0.35;
    /// The width of the menu for the selected rows.
    pub const MENU_WIDTH: Pixels = px(200.);
}

/// The window that shows a PIN, with which another Plays pairs with this one.
pub mod pin {
    use gpui::{Pixels, Size, px, size};

    /// The size of the window.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(320.), px(240.));
}

/// The About window.
pub mod about {
    use gpui::{Pixels, Size, px, size};

    /// The size of the window.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(280.), px(360.));
    /// The size of the app icon.
    pub const ICON: Pixels = px(128.);
    /// The corner radius of the app icon, if the app draws it.
    ///
    /// The app draws the icon if it does not run from an app bundle: a glyph
    /// on a gradient, in a rounded square.
    pub const ICON_RADIUS: Pixels = px(29.);
    /// The size of the glyph, as a part of the icon.
    pub const ICON_GLYPH: f32 = 0.86;
    /// Where the gradient of the icon reaches its bottom color, as a part of
    /// the height.
    pub const ICON_GRADIENT: f32 = 0.67;
}

/// The component gallery. It exists only in debug builds.
#[cfg(debug_assertions)]
pub mod gallery {
    use gpui::{Pixels, Size, px, size};

    /// The initial size of the window.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(960.), px(760.));
    /// The minimum size of the window.
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(px(640.), px(400.));
    /// The width of the column that names the variant or the state of each
    /// row.
    pub const LABEL_WIDTH: Pixels = px(150.);
    /// The width of the column for each component size.
    pub const SIZE_WIDTH: Pixels = px(240.);
    /// The width of a slider, a meter, a text field or a menu in the gallery.
    pub const FILL_WIDTH: Pixels = px(200.);
    /// The color of the badges.
    pub const BADGE_COLOR: u32 = super::system::light::RED;
}

/// The telemetry window. It exists only in debug builds.
#[cfg(debug_assertions)]
pub mod telemetry {
    use std::time::Duration;

    use gpui::{Pixels, Size, px, size};

    /// The initial size of the window.
    pub const WINDOW_SIZE: Size<Pixels> = size(px(560.), px(720.));
    /// The minimum size of the window.
    pub const WINDOW_MIN_SIZE: Size<Pixels> = size(px(420.), px(280.));
    /// The size of the graph beside a number, which shows the last minute.
    pub const GRAPH_SIZE: Size<Pixels> = size(px(120.), px(18.));
    /// The line width of a graph.
    pub const GRAPH_LINE: Pixels = px(1.);
    /// How often the window reads the state of the app.
    pub const REFRESH: Duration = Duration::from_millis(500);
}

/// The Settings window.
///
/// Each section has a badge in a system color of macOS (see [`system`]).
pub mod settings {
    use gpui::{Pixels, Size, point, px, size};

    use super::system::{dark, light};

    /// The width of the sidebar.
    pub const SIDEBAR_WIDTH: Pixels = px(200.);
    /// The space above the first row of the sidebar on macOS, for the traffic
    /// lights.
    pub const SIDEBAR_TOP_MAC: Pixels = px(48.);
    /// The space above the first row of the sidebar on other systems.
    pub const SIDEBAR_TOP: Pixels = px(10.);
    /// The height of a row in the sidebar.
    pub const SIDEBAR_ROW_HEIGHT: Pixels = px(30.);
    /// The badge color of the Playback section.
    pub const PLAYBACK_COLOR: u32 = light::GREEN;
    /// The badge color of the Audio section.
    pub const AUDIO_COLOR: u32 = light::PINK;
    /// The badge color of the Music Mode section.
    pub const MUSIC_MODE_COLOR: u32 = light::BROWN;
    /// The badge color of the Video section.
    pub const VIDEO_COLOR: u32 = light::BLUE;
    /// The badge color of the Subtitles section.
    pub const SUBTITLES_COLOR: u32 = light::ORANGE;
    /// The badge color of the Casting section.
    pub const CASTING_COLOR: u32 = light::MINT;
    /// The badge color of the Screenshots section.
    pub const SCREENSHOTS_COLOR: u32 = light::PURPLE;
    /// The badge color of the Shortcuts section.
    pub const SHORTCUTS_COLOR: u32 = light::INDIGO;
    /// The badge color of the Appearance section.
    pub const APPEARANCE_COLOR: u32 = light::GRAY;
    /// The badge color of the Windows section.
    pub const WINDOWS_COLOR: u32 = light::RED;
    /// The badge color of the Default Player section, which is the color of
    /// the Plays icon.
    pub const DEFAULT_PLAYER_COLOR: u32 = 0xfc0a6e;
    /// The badge color of the Plays on Plays section, which is the color of
    /// the PlayCast icon.
    pub const PLAYS_ON_PLAYS_COLOR: u32 = light::BLUE;
    /// The badge color of the Command Line section. It is dark, like a
    /// terminal.
    pub const COMMAND_LINE_COLOR: u32 = dark::GRAY3;
    /// The badge color of the About section.
    pub const ABOUT_COLOR: u32 = light::TEAL;
    /// The color of the icon of the settings file, at the bottom of the
    /// sidebar.
    pub const FILE_COLOR: u32 = dark::GRAY2;
    /// The width of the menu of the settings file.
    pub const FILE_MENU_WIDTH: Pixels = px(200.);
    /// The height of the title bar of a pane. On macOS, the traffic lights are
    /// vertically centered in it.
    pub const TITLE_HEIGHT: Pixels = px(42.);
    /// The gap between the groups of a pane, and below a header that does not
    /// scroll.
    pub const PANE_GAP: Pixels = px(20.);
    /// The width of a slider and its value together.
    pub const SLIDER_WIDTH: Pixels = px(200.);
    /// The width of the value next to a slider.
    pub const SLIDER_VALUE_WIDTH: Pixels = px(40.);
    /// The size of a color swatch, including the ring around the selected one.
    pub const SWATCH: Pixels = px(26.);
    /// The maximum width of the name of the audio output.
    pub const OUTPUT_MAX_WIDTH: Pixels = px(260.);
    /// The width of the button for the audio output.
    pub const DEVICE_BUTTON_WIDTH: Pixels = px(220.);
    /// The width of the menu for the audio output.
    pub const DEVICE_MENU_WIDTH: Pixels = px(300.);
    /// The width of a button that opens a menu with a few choices, and of its
    /// menu.
    pub const SELECT_WIDTH: Pixels = px(200.);
    /// The width of the field for the format of the rows in a playlist.
    pub const ROW_PATTERN_WIDTH: Pixels = px(280.);
    /// The distance between the top of a medium button and the top of its
    /// menu.
    ///
    /// It is the height of the button
    /// ([`controls::HEIGHT`](super::controls::HEIGHT)) and the gap of a menu
    /// ([`menu::GAP`](super::menu::GAP)).
    pub const MENU_TOP: Pixels = px(32.);
    /// The width of the button for the subtitle font.
    pub const FONT_BUTTON_WIDTH: Pixels = px(200.);
    /// The width of the menu for the subtitle font.
    pub const FONT_MENU_WIDTH: Pixels = px(260.);
    /// The width of the button that adds a preferred language.
    pub const LANGUAGE_BUTTON_WIDTH: Pixels = px(160.);
    /// The width of the menu that adds a preferred language.
    pub const LANGUAGE_MENU_WIDTH: Pixels = px(220.);
    /// The maximum width of the shortcut chips of a command. More chips
    /// continue on the next line.
    pub const HOTKEY_KEYS_MAX_WIDTH: Pixels = px(280.);
    /// The maximum width of the license of a component in the credits.
    pub const CREDIT_LICENSE_MAX_WIDTH: Pixels = px(220.);
    /// The size of the block in the subtitle preview, which has the shape
    /// 16:9.
    pub const PREVIEW_SIZE: Size<Pixels> = size(px(284.), px(160.));
    /// The aspect ratio of the picture in the subtitle preview, as width and
    /// height.
    ///
    /// It is wider than the block, so the preview shows the black bars where
    /// subtitles can go.
    pub const PREVIEW_PICTURE: (u32, u32) = (2390, 1000);
    /// The top and the bottom color of the sky in the subtitle preview.
    ///
    /// The sky is bright at the bottom, so that the edge of the subtitles is
    /// visible.
    pub const PREVIEW_SKY: (u32, u32) = (0x1b2a4a, 0xf4a261);
    /// The color of the sun in the subtitle preview.
    pub const PREVIEW_SUN: u32 = 0xffd58a;
    /// The diameter of the sun, as a part of the height of the picture.
    pub const PREVIEW_SUN_SIZE: f32 = 0.32;
    /// The center of the sun, as parts of the width and the height of the
    /// picture.
    pub const PREVIEW_SUN_CENTER: gpui::Point<f32> = point(0.76, 0.36);
}

/// The command palette.
pub mod palette {
    use gpui::{Pixels, px};

    /// The width of the palette.
    pub const WIDTH: Pixels = px(600.);
    /// The corner radius of the palette. It is larger than that of a sheet,
    /// because the field and the rows are also rounded.
    pub const RADIUS: Pixels = px(16.);
    /// The height of the search field.
    pub const FIELD_HEIGHT: Pixels = px(40.);
    /// The corner radius of the search field.
    pub const FIELD_RADIUS: Pixels = px(10.);
    /// The space between the search field and the sides of the palette. The
    /// rows have the same space, so they are as wide as the field.
    pub const INSET: Pixels = px(8.);
    /// The height of a row and of a heading.
    pub const ROW_HEIGHT: Pixels = px(32.);
    /// The maximum number of rows and headings that show at the same time. A
    /// longer list scrolls.
    pub const ROWS: usize = 12;
    /// The minimum distance between the palette and the sides and the bottom
    /// of the window.
    ///
    /// In a low window, the palette ends there and its list scrolls.
    pub const MARGIN: Pixels = px(16.);
    /// The corner radius of a keycap in the footer.
    pub const KEYCAP_RADIUS: Pixels = px(5.);
}

/// The sheet that asks for the addresses to open, and its text field.
pub mod addresses {
    use gpui::{Pixels, px};

    /// The number of lines of the expanded field, if there is enough space.
    pub const ROWS: usize = 6;
    /// The distance of the button that expands the field from the top and the
    /// right of the field.
    ///
    /// It centers the small button in a large field with one line.
    pub const EXPAND_INSET: Pixels = px(6.);
    /// The space at the right end of the field that its text leaves for the
    /// button.
    pub const EXPAND_ROOM: Pixels = px(34.);
    /// The distance between the top of the window and the sheet, as a part of
    /// the height of the window.
    ///
    /// The distance is at least [`MIN_TOP`] and at most
    /// [`sheet::TOP`](super::sheet::TOP).
    pub const TOP: f32 = 0.15;
    /// The minimum distance between the top of the window and the sheet, which
    /// leaves space for the traffic lights.
    pub const MIN_TOP: Pixels = px(44.);
    /// The minimum distance between the sheet and the sides and the bottom of
    /// the window.
    pub const MARGIN: Pixels = px(12.);
}

/// Sheets over a window.
pub mod sheet {
    use gpui::{Pixels, px};

    /// The width of a sheet.
    pub const WIDTH: Pixels = px(520.);
    /// The distance between the top of the window and the sheet.
    pub const TOP: Pixels = px(96.);
    /// The opacity of the black layer over the window behind a sheet.
    pub const BACKDROP: f32 = 0.45;
}

#[cfg(test)]
#[path = "tests/theme.rs"]
mod tests;
