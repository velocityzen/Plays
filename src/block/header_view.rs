//! The header at the top of a block.
//!
//! It shows the file name, the place in the playlist, and details of the file.
//! Its buttons control Picture in Picture, move the block to a new window,
//! maximize it and close it.
//!
//! If the block is too narrow, the header first hides the details of the file,
//! and then the extension of the name. Then it cuts the name short, and at
//! last it hides the name (`fitting`).

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Context, Div, Hsla, MouseButton, Pixels, Rems, TextRun, Window, div, font, linear_color_stop,
    linear_gradient, px,
};
use serde_json::Value;

use super::block::Block;
use super::block_view::{BlockView, Reveal};
use super::controls_view::{command_tooltip, measure};
use crate::pip;
use crate::settings::{FileNames, Settings};
use media::decoder::MediaInfo;
use ui::components::Button;
use ui::theme::layout::TRAFFIC_LIGHTS_WIDTH;
use ui::theme::{Theme, backdrop, overlay};

/// Between the name, where it is in its playlist and what the file is.
const NAMES_GAP: Rems = Rems(0.5);
/// Each side of a name, where the block in front is marked: its glow a
/// pill round the name rather than the name's own box.
const MARK_ROOM: Pixels = px(10.);

/// The state that the header keeps between frames.
#[derive(Default)]
pub struct BlockHeaderView {
    /// The mouse is over it, which keeps it showing while the mouse rests
    /// there.
    pub(super) hovered: bool,
    /// How wide the room for its names was as it was last drawn, for as
    /// much of them as fits there.
    room: Rc<Cell<Option<Pixels>>>,
}

impl BlockHeaderView {
    /// The header of `block`, laid out in its window as `view` is, its
    /// Picture in Picture button lit while the view's in Picture in
    /// Picture; its names shown as Settings say.
    pub(super) fn render(
        view: &BlockView,
        block: &Block,
        reveal: &Reveal,
        info: Option<&MediaInfo>,
        window: &Window,
        cx: &Context<BlockView>,
    ) -> Div {
        let layout = view.layout;
        let settings = cx.global::<Settings>();
        let shown = (settings.file_names, settings.file_details);
        // The block in front, among others seen, as Settings may mark it.
        let mark = if !settings.mark_block_in_front || layout.alone || layout.maximized {
            Mark::None
        } else if layout.active {
            Mark::Glow
        } else {
            Mark::Room
        };
        // Full screen hides the traffic lights.
        let under_traffic_lights =
            cfg!(target_os = "macos") && layout.top_left && !window.is_fullscreen();

        reveal
            .apply(
                div()
                    .debug_selector(|| "block-header".into())
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pl_3()
                    // As far from the right edge as from the top.
                    .pr_2()
                    .pt_2()
                    .pb_4()
                    .when(under_traffic_lights, |this| this.pl(TRAFFIC_LIGHTS_WIDTH))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(overlay::scrim(), 0.),
                        linear_color_stop(overlay::scrim_clear(), 1.),
                    )),
            )
            .child(render_names(
                block,
                info,
                shown,
                mark,
                &view.header.room,
                window,
                cx,
            ))
            .child(render_buttons(view, block, window, cx))
    }
}

/// The header's buttons, laid out in its window as `view` is: Picture in
/// Picture where `block` can go into it, lit while the view's in it; Move
/// to New Window among others; Maximize, or Restore once expanded; and
/// Close. A press on one that's dragged moves the window, as one on the
/// rest of the header does (`drag_by_header`), and is no click; but one of
/// a block that floats moves nothing.
fn render_buttons(
    view: &BlockView,
    block: &Block,
    window: &Window,
    cx: &Context<BlockView>,
) -> Div {
    let (layout, pip) = (view.layout, view.pip.is_some());
    let expanded = if layout.alone {
        window.is_fullscreen()
    } else {
        layout.maximized
    };
    // Maximized or full screen, it says it puts the block back, which the
    // same keys do.
    let zoom = command_tooltip("block.zoom", cx);
    let zoom = if expanded {
        zoom.text("Restore Block")
    } else {
        zoom
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .when(layout.floating, |this| {
            this.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
        .when(
            pip::supported() && block.player().frame().is_some() && !block.casts_picture(),
            |this| {
                this.child(
                    Button::icon("pip", "pip")
                        .overlay()
                        .selected(pip)
                        .tooltip(command_tooltip("block.picture_in_picture.toggle", cx))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.send("block.picture_in_picture.toggle", Value::Null, cx);
                        })),
                )
            },
        )
        .when(!layout.alone, |this| {
            this.child(
                Button::icon("pop-out", "pop-out")
                    .overlay()
                    .tooltip(command_tooltip("block.move_to_new_window", cx))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send("block.move_to_new_window", Value::Null, cx);
                    })),
            )
        })
        .child(
            Button::icon("maximize", if expanded { "minimize" } else { "maximize" })
                .overlay()
                .tooltip(zoom)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.send("block.zoom", Value::Null, cx);
                })),
        )
        .child(
            Button::icon("close", "close")
                .overlay()
                .tooltip(command_tooltip("block.close", cx))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.send("block.close", Value::Null, cx);
                })),
        )
}

/// What the header says `block` plays: its title (or label, which shows
/// though titles don't, as it was given), where that is in its playlist,
/// and what it is, as `names` and whether `with_details` say, as much of
/// them as `room` had space for as it was last drawn (`fitting`), and all
/// of them until it's drawn; its title marked as `mark` says.
fn render_names(
    block: &Block,
    info: Option<&MediaInfo>,
    (names, with_details): (FileNames, bool),
    mark: Mark,
    room: &Rc<Cell<Option<Pixels>>>,
    window: &Window,
    cx: &Context<BlockView>,
) -> Div {
    let title = match names {
        FileNames::Full => Some(block.header_title()),
        FileNames::NoExtension => Some(block.header_stem().unwrap_or_else(|| block.header_title())),
        FileNames::Off => block.label().map(|_| block.header_title()),
    };
    let counter = block.playlist_counter();
    let details = (info.filter(|_| with_details))
        .map(details)
        .filter(|details| !details.is_empty());
    // Round the title, cut short or not.
    let mark_room = match mark {
        Mark::None => Pixels::ZERO,
        Mark::Room | Mark::Glow => MARK_ROOM * 2.,
    };
    let shown = room.get().map_or(Shown::All, |room| {
        let theme = Theme::get(window, cx);
        let width = |text: &str, style| text_width(text, style, &theme, window);
        let widths = Widths {
            title: (title.as_deref()).map(|title| width(title, Styled::text_sm) + mark_room),
            ellipsis: width("…", Styled::text_sm) + mark_room,
            counter: counter
                .as_deref()
                .map(|counter| width(counter, Styled::text_xs)),
            details: details
                .as_deref()
                .map(|details| width(details, Styled::text_xs)),
            gap: NAMES_GAP.to_pixels(window.rem_size()),
        };
        fitting(room, &widths)
    });
    let title = match shown {
        Shown::All | Shown::Title => title,
        Shown::Stem => title.map(|title| block.header_stem().unwrap_or(title)),
        Shown::Untitled => None,
    };
    let aside = |text: String| {
        div()
            .flex_none()
            .text_xs()
            .text_color(overlay::text_muted())
            .child(text)
    };
    div()
        .debug_selector(|| "block-names".into())
        .relative()
        .flex_1()
        .min_w_0()
        .flex()
        .items_baseline()
        .gap(NAMES_GAP)
        .child(measure(room.clone()))
        .when_some(title, |this, title| {
            this.child(
                div()
                    .debug_selector(|| "block-title".into())
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(overlay::text())
                    .when(mark != Mark::None, |this| this.px(MARK_ROOM))
                    .when(mark == Mark::Glow, |this| {
                        let accent = Theme::get(window, cx).accent;
                        this.rounded_full().backdrop(backdrop::front_name(accent))
                    })
                    .child(title),
            )
        })
        .when_some(counter, |this, counter| {
            this.child(aside(counter).debug_selector(|| "block-playlist".into()))
        })
        .when_some(details.filter(|_| shown == Shown::All), |this, details| {
            this.child(aside(details).debug_selector(|| "block-details".into()))
        })
}

/// How a block's name is marked as the block in front, as Settings say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    /// Not at all: Settings don't, or it's alone or maximized.
    None,
    /// Room round it as the block in front's has, so names stay where
    /// they are as another comes to the front.
    Room,
    /// Glowing in the accent color, a pill round it.
    Glow,
}

/// How much of its names a header shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    /// Its title, where that is in its playlist and what the file is.
    All,
    /// Its title and where that is in its playlist.
    Title,
    /// Its title without its extension, cut short if that's still too
    /// long, and where that is in its playlist.
    Stem,
    /// Where it is in its playlist, with no room for as much as an
    /// ellipsis of its title, which would be drawn past its room.
    Untitled,
}

/// How wide a header's names are: none for one it hasn't.
#[derive(Clone, Copy)]
pub(super) struct Widths {
    pub title: Option<Pixels>,
    /// The title cut short to nothing.
    pub ellipsis: Pixels,
    pub counter: Option<Pixels>,
    pub details: Option<Pixels>,
    /// Between each and the next.
    pub gap: Pixels,
}

/// How much of names `widths` wide fits `room`: what the file is goes
/// first, then the title's extension, then the title's cut short, and
/// then it goes; where it is in its playlist stays.
pub(super) fn fitting(room: Pixels, widths: &Widths) -> Shown {
    let across = |names: &[Option<Pixels>]| {
        let (width, count) = names
            .iter()
            .flatten()
            .fold((Pixels::ZERO, 0.), |(width, count), name| {
                (width + *name, count + 1.)
            });
        width + widths.gap * (count - 1_f32).max(0.)
    };
    if across(&[widths.title, widths.counter, widths.details]) <= room {
        Shown::All
    } else if across(&[widths.title, widths.counter]) <= room {
        Shown::Title
    } else if across(&[widths.title.map(|_| widths.ellipsis), widths.counter]) <= room {
        Shown::Stem
    } else {
        Shown::Untitled
    }
}

/// How wide `text` is in `style` (as `Styled::text_sm` sets it), in the
/// theme's font, on one line.
fn text_width(text: &str, style: fn(Div) -> Div, theme: &Theme, window: &Window) -> Pixels {
    let styled = style(div()).text_style().clone().unwrap_or_default();
    let rem = window.rem_size();
    let size = styled.font_size.map_or(rem, |size| size.to_pixels(rem));
    let run = TextRun {
        len: text.len(),
        font: font(theme.font.clone()),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .layout_line(text, size, &[run], None)
        .width
}

/// What the file is: the picture's size, its frame rate, and the codecs.
fn details(info: &MediaInfo) -> String {
    let mut parts = Vec::new();
    if let Some((w, h)) = info.upright_size() {
        parts.push(format!("{w}×{h}"));
    }
    if let Some(fps) = info.frame_rate {
        parts.push(format!("{} fps", (fps * 100.0).round() / 100.0));
    }
    parts.extend(info.video_codec.as_ref().map(|codec| match info.hardware {
        Some(api) => format!("{codec} ({api})"),
        None => codec.clone(),
    }));
    parts.extend(info.audio_codec.clone());
    parts.join(" · ")
}

#[cfg(test)]
#[path = "tests/header_view.rs"]
mod tests;
