//! Subtitles: how they look and where they go, with a preview above that
//! stays in view, and the languages to show them in.

use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Corner, FocusHandle, KeyDownEvent, Pixels,
    ScrollStrategy, SharedString, UniformListScrollHandle, Window, black, canvas, div, fill,
    linear_color_stop, linear_gradient, point, px, rgb, size, uniform_list,
};
use subtitles::ass::parse_ass;
use subtitles::{CueContent, Showing};

use super::form::{group, percent_slider, range_slider, row_for, set, swatches};
use super::languages::List;
use super::languages_view::languages_group;
use super::{Pane, SettingsView};
use crate::block::framing::{self, Adjustments, Framing};
use crate::media::Orientation;
use crate::settings::fields::setting;
use crate::settings::{
    SUBTITLE_COLORS, SUBTITLE_POSITION_RANGE, SUBTITLE_SIZE_RANGE, Settings, SubtitleStyle, fields,
};
use crate::ui::components::{
    Button, Card, ComponentSize, Dismiss, MenuFade, MenuRow, Panel, Popover, Segmented, Switch,
};
use crate::ui::theme::menu;
use crate::ui::theme::settings::{
    FONT_BUTTON_WIDTH, FONT_MENU_WIDTH, MENU_TOP, PREVIEW_PICTURE, PREVIEW_SIZE, PREVIEW_SKY,
    PREVIEW_SUN, PREVIEW_SUN_CENTER, PREVIEW_SUN_SIZE, SUBTITLES_COLOR,
};
use crate::ui::theme::{Theme, radius};

pub(super) struct SubtitlesPane;

/// The subtitle font menu.
#[derive(Default)]
pub(super) struct FontMenu {
    open: MenuFade,
    /// The installed font families, listed the first time the menu opens.
    fonts: Rc<[SharedString]>,
    scroll: UniformListScrollHandle,
    /// The menu's, taking the keys while it's open: it draws only the rows
    /// in view, so it keeps which the keys are at rather than each taking
    /// them.
    focus: Option<FocusHandle>,
    /// The row ↓ and ↑ are at, once pressed.
    at: Option<usize>,
}

impl Pane for SubtitlesPane {
    fn name(&self) -> &'static str {
        "Subtitles"
    }

    fn icon(&self) -> &'static str {
        "subtitles"
    }

    fn color(&self) -> u32 {
        SUBTITLES_COLOR
    }

    fn content(
        &self,
        view: &mut SettingsView,
        s: &Settings,
        theme: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<AnyElement> {
        let style = s.subtitles.clamped();
        vec![
            text_group(view, &style, theme, cx),
            edges_group(view, &style),
            position_group(view, &style),
            languages_group(view, List::Subtitles, s, theme, cx),
        ]
    }

    /// The preview stays in view while the settings under it scroll.
    fn header(&self, _: &SettingsView, s: &Settings, theme: &Theme) -> Option<AnyElement> {
        Some(preview(&s.subtitles.clamped(), theme))
    }

    fn leave(&self, view: &mut SettingsView) {
        view.font_menu.open.close_now();
        view.language_menu = None;
    }
}

/// The subtitles' font, and its weight, size and color.
fn text_group(
    view: &mut SettingsView,
    style: &SubtitleStyle,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    group(
        Some("Text"),
        vec![
            row_for(
                &setting::SUBTITLES_FILE_STYLES,
                Some(
                    "Subtitles in the fonts, sizes, colors and places their files give \
                     them, scaled by the size below"
                        .into(),
                ),
                Switch::new("subtitle-file-styles", style.file_styles)
                    .on_toggle(|&on, _, cx| set(&setting::SUBTITLES_FILE_STYLES, on, cx)),
            ),
            row_for(
                &setting::SUBTITLES_FONT,
                None,
                font_picker(view, &style.font, theme, cx),
            ),
            row_for(
                &setting::SUBTITLES_WEIGHT,
                None,
                Segmented::new("subtitle-weight", &fields::WEIGHTS, style.weight)
                    .on_select(|&v, _, cx| set(&setting::SUBTITLES_WEIGHT, v, cx)),
            ),
            row_for(
                &setting::SUBTITLES_SIZE,
                None,
                range_slider(
                    view,
                    "subtitle-size",
                    &setting::SUBTITLES_SIZE,
                    style.size,
                    SUBTITLE_SIZE_RANGE,
                    20.0,
                ),
            ),
            row_for(
                &setting::SUBTITLES_COLOR,
                None,
                swatches(
                    "subtitle-color",
                    &setting::SUBTITLES_COLOR,
                    &SUBTITLE_COLORS,
                    style.color,
                ),
            ),
        ],
    )
}

/// The edge drawn around the letters, and the box behind each line.
fn edges_group(view: &mut SettingsView, style: &SubtitleStyle) -> AnyElement {
    group(
        Some("Edges and background"),
        vec![
            row_for(
                &setting::SUBTITLES_EDGE,
                None,
                Segmented::new("subtitle-edge", &fields::EDGES, style.edge)
                    .on_select(|&v, _, cx| set(&setting::SUBTITLES_EDGE, v, cx)),
            ),
            row_for(
                &setting::SUBTITLES_EDGE_COLOR,
                None,
                swatches(
                    "subtitle-edge-color",
                    &setting::SUBTITLES_EDGE_COLOR,
                    &SUBTITLE_COLORS,
                    style.edge_color,
                ),
            ),
            row_for(
                &setting::SUBTITLES_BACKGROUND_OPACITY,
                Some("A box behind each line".into()),
                percent_slider(
                    view,
                    "subtitle-background",
                    &setting::SUBTITLES_BACKGROUND_OPACITY,
                    style.background_opacity,
                ),
            ),
            row_for(
                &setting::SUBTITLES_BACKGROUND,
                None,
                swatches(
                    "subtitle-background-color",
                    &setting::SUBTITLES_BACKGROUND,
                    &SUBTITLE_COLORS,
                    style.background,
                ),
            ),
        ],
    )
}

/// Where the subtitles go on the block.
fn position_group(view: &mut SettingsView, style: &SubtitleStyle) -> AnyElement {
    group(
        Some("Position"),
        vec![
            row_for(
                &setting::SUBTITLES_AREA,
                Some(
                    "Block lets subtitles sit in the black bars around a letterboxed \
                     picture"
                        .into(),
                ),
                Segmented::new("subtitle-area", &fields::AREAS, style.area)
                    .on_select(|&v, _, cx| set(&setting::SUBTITLES_AREA, v, cx)),
            ),
            row_for(
                &setting::SUBTITLES_POSITION,
                Some("Above the bottom. Subtitles move up while the controls show.".into()),
                range_slider(
                    view,
                    "subtitle-position",
                    &setting::SUBTITLES_POSITION,
                    style.position,
                    SUBTITLE_POSITION_RANGE,
                    100.0,
                ),
            ),
        ],
    )
}

/// The preview's cue, read once.
static PREVIEW_CUE: LazyLock<Showing> = LazyLock::new(|| {
    parse_ass(r"Subtitles look like this,\N{\i1}and like this in italics.{\i0}")
        .map(|text| {
            Arc::new(CueContent {
                texts: vec![text],
                bitmaps: Vec::new(),
            })
        })
        .into_iter()
        .collect()
});

/// A 16:9 block with a letterboxed picture and a cue on it, drawn the way a
/// player draws its subtitles.
fn preview(style: &SubtitleStyle, theme: &Theme) -> AnyElement {
    let cues = PREVIEW_CUE.clone();
    Card::new()
        .flex()
        .justify_center()
        .py_3()
        .child(
            div()
                .relative()
                .flex_none()
                .w(PREVIEW_SIZE.width)
                .h(PREVIEW_SIZE.height)
                .superellipse(ComponentSize::Medium.pick(radius::CONTROL))
                .overflow_hidden()
                .bg(black())
                .child(
                    canvas(
                        |_, _, _| {},
                        |bounds, (), window, _| paint_picture(bounds, window),
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .child(subtitles::render::overlay(
                    cues,
                    subtitles::render::Layout {
                        framing: Framing::new(
                            PREVIEW_PICTURE,
                            Orientation::UPRIGHT,
                            &Adjustments::default(),
                        )
                        .map(|framing| Box::new(framing) as Box<dyn subtitles::render::Framing>),
                        cover: false,
                        controls_height: px(0.),
                        controls_pinned: false,
                        mouse_in_window: false,
                        font: theme.font.clone(),
                        style: style.clone(),
                    },
                )),
        )
        .into_any_element()
}

/// A dusk sky for the preview, bright near the bottom where the subtitles
/// go, so the edge settings show.
fn paint_picture(bounds: Bounds<Pixels>, window: &mut Window) {
    let (width, height) = PREVIEW_PICTURE;
    let picture = framing::fit(bounds, (width as f32, height as f32), false);
    window.paint_quad(fill(
        picture,
        linear_gradient(
            180.,
            linear_color_stop(rgb(PREVIEW_SKY.0), 0.),
            linear_color_stop(rgb(PREVIEW_SKY.1), 1.),
        ),
    ));
    let sun = picture.size.height * PREVIEW_SUN_SIZE;
    let center = point(
        picture.origin.x + picture.size.width * PREVIEW_SUN_CENTER.x,
        picture.origin.y + picture.size.height * PREVIEW_SUN_CENTER.y,
    );
    window.paint_quad(
        fill(
            Bounds::centered_at(center, size(sun, sun)),
            rgb(PREVIEW_SUN),
        )
        .corner_radii(sun / 2.),
    );
}

/// The button that shows the subtitle font and opens the menu of them.
fn font_picker(
    view: &SettingsView,
    current: &str,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let name = if current.is_empty() {
        SharedString::from("System")
    } else {
        SharedString::from(current.to_owned())
    };
    Popover::new(
        "fonts-backdrop",
        Button::new("subtitle-font", name)
            .icon_right("chevron-up-down")
            .w(FONT_BUTTON_WIDTH)
            .on_click(cx.listener(open_fonts)),
    )
    .anchor(Corner::TopRight, point(FONT_BUTTON_WIDTH, MENU_TOP))
    .when(view.font_menu.open.drawn(), |this| {
        this.menu(font_menu(view, current, theme, cx), view.font_menu.open)
    })
    .on_dismiss(cx.listener(close_fonts))
    .into_any_element()
}

/// "System" and every installed family, each with a sample in its font.
fn font_menu(
    view: &SettingsView,
    current: &str,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> impl IntoElement + use<> {
    let fonts = view.font_menu.fonts.clone();
    let current = current.to_owned();
    let theme = theme.clone();
    let at = view.font_menu.at;
    let list = uniform_list(
        "fonts",
        fonts.len() + 1,
        cx.processor(move |_, range: Range<usize>, _, cx| {
            range
                .map(|ix| {
                    let family = ix.checked_sub(1).map(|i| fonts[i].clone());
                    let checked = family.as_ref().map_or("", |f| f.as_ref()) == current.as_str();
                    let sample = family.clone().unwrap_or_else(|| theme.font.clone());
                    MenuRow::new(ix, family.unwrap_or_else(|| "System".into()))
                        .checked(checked)
                        .detail(div().font_family(sample).child("Aa"))
                        .lit(at == Some(ix))
                        // As wide as the menu, a long name cut short before
                        // its sample, rather than as wide as the name.
                        .w_full()
                        .on_click(cx.listener(move |this, _, _, cx| pick(this, ix, cx)))
                })
                .collect::<Vec<_>>()
        }),
    )
    .track_scroll(view.font_menu.scroll.clone())
    .h(menu::MAX_HEIGHT)
    .py(menu::PADDING)
    .px_1();
    let keys = div()
        .when_some(view.font_menu.focus.as_ref(), |this, focus| {
            this.track_focus(focus)
        })
        .on_key_down(cx.listener(font_keys))
        .child(list);
    Panel::new()
        .id("font-menu")
        .occlude()
        .w(FONT_MENU_WIDTH)
        .child(keys)
}

/// ↓ and ↑ go through the fonts, from the one picked, and Return or Space
/// picks the one they're at.
fn font_keys(
    view: &mut SettingsView,
    event: &KeyDownEvent,
    _: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    let key = &event.keystroke;
    if key.modifiers.modified() {
        return;
    }
    let menu = &mut view.font_menu;
    let last = menu.fonts.len();
    let (forward, strategy) = match key.key.as_str() {
        "down" => (true, ScrollStrategy::Bottom),
        "up" => (false, ScrollStrategy::Top),
        "enter" | "space" => {
            if let Some(at) = menu.at {
                cx.stop_propagation();
                pick(view, at, cx);
            }
            return;
        }
        _ => return,
    };
    cx.stop_propagation();
    let at = match menu.at {
        None => picked_row(menu, cx),
        Some(at) if forward => (at + 1).min(last),
        Some(at) => at.saturating_sub(1),
    };
    menu.at = Some(at);
    menu.scroll.scroll_to_item(at, strategy);
    cx.notify();
}

/// Set the font of the menu's row `ix`, "System" first, and close it.
fn pick(view: &mut SettingsView, ix: usize, cx: &mut Context<SettingsView>) {
    view.font_menu.open.set_open(false, cx);
    let family = ix.checked_sub(1).and_then(|i| view.font_menu.fonts.get(i));
    let font = family.map_or_else(String::new, |f| f.to_string());
    set(&setting::SUBTITLES_FONT, font, cx);
    cx.notify();
}

/// The menu's row of the font picked, "System" first.
fn picked_row(menu: &FontMenu, cx: &App) -> usize {
    let current = &cx.global::<Settings>().subtitles.font;
    if current.is_empty() {
        return 0;
    }
    menu.fonts
        .iter()
        .position(|font| font.as_ref() == current.as_str())
        .map_or(0, |i| i + 1)
}

fn open_fonts(
    view: &mut SettingsView,
    _: &ClickEvent,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    let menu = &mut view.font_menu;
    if menu.fonts.is_empty() {
        menu.fonts = installed_fonts(cx).into();
    }
    let ix = picked_row(menu, cx);
    menu.scroll.scroll_to_item(ix, ScrollStrategy::Center);
    menu.open.set_open(true, cx);
    menu.at = None;
    window.focus(menu.focus.get_or_insert_with(|| cx.focus_handle()));
    cx.notify();
}

fn close_fonts(
    view: &mut SettingsView,
    _: &Dismiss,
    _: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    view.font_menu.open.set_open(false, cx);
    cx.notify();
}

/// The font families installed, for the subtitle font menu, sorted. It
/// leaves out the system's hidden fonts, and the fonts gpui falls back to
/// on other systems, which it lists whether they are installed or not.
pub fn installed_fonts(cx: &App) -> Vec<SharedString> {
    const FALLBACKS: &[&str] = &[
        "Helvetica",
        "Segoe UI",
        "Ubuntu",
        "Adwaita Sans",
        "Cantarell",
        "Noto Sans",
        "DejaVu Sans",
        "Arial",
    ];
    let text_system = cx.text_system();
    let mut names: Vec<String> = text_system
        .all_font_names()
        .into_iter()
        .filter(|name| !name.starts_with('.'))
        .filter(|name| {
            !FALLBACKS.contains(&name.as_str()) || {
                // A missing font resolves to a fallback with another name.
                let id = text_system.resolve_font(&gpui::font(name.clone()));
                text_system
                    .get_font_for_id(id)
                    .is_some_and(|font| font.family.as_ref() == name)
            }
        })
        .collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    names.into_iter().map(SharedString::from).collect()
}

#[cfg(test)]
#[path = "tests/subtitles_view.rs"]
mod tests;
