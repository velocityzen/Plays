//! The controls floating over the bottom of a block: the seek bar, and under
//! it the time, in the middle the previous file, skip back, play, skip
//! forward and the next file, and tracks, loop and volume. Where the block
//! is too narrow for them all, those wanted least go (`PRIORITY`), a group
//! of them at once.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Corner, Div, Pixels, SharedString, Window, canvas, div, px};
use serde_json::{Value, json};

use super::block::Block;
use super::block_view::{BlockView, Reveal};
use super::tracks::has_track_choice;
use crate::media::chapters::{self, Chapter};
use crate::media::decoder::MediaInfo;
use crate::media::player::LIVE_NEAR;
use crate::settings::Settings;
use crate::time::Seconds;
use crate::ui::components::{
    Badge, Button, ComponentSize, MenuFade, Panel, Popover, Sizable, Slide, Slider, SliderEvent,
    Tooltip,
};
use crate::ui::theme::player::{CONTROLS_GAP, TIME_MIN_WIDTH, TRACK_MENU_OFFSET, VOLUME_WIDTH};
use crate::ui::theme::{Theme, controls, overlay, panel};
use crate::{api, hotkeys};

/// The controls' panel is small: it is short, and has buttons close to its
/// corners.
const PANEL_SIZE: ComponentSize = ComponentSize::Small;

/// How far up the block the controls reach: the seek bar and the buttons in
/// the panel's padding, and the gap below it. Subtitles stay above them
/// while they show.
pub(super) fn height(live: bool) -> Pixels {
    panel::INSET
        + PANEL_SIZE.pick(panel::OVERLAY_PADDING) * 2.
        + ComponentSize::Medium.pick(controls::HEIGHT)
        + if live {
            px(0.)
        } else {
            ComponentSize::Medium.pick(controls::SLIDER_HEIGHT) + CONTROLS_GAP
        }
}

/// How far up the block subtitles keep clear of, for the controls: none
/// when they're hidden, as they're never drawn.
pub(super) fn clearance(shown: bool, live: bool) -> Pixels {
    if shown { height(live) } else { px(0.) }
}

/// What's under the seek bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Play,
    Time,
    Mute,
    Next,
    Tracks,
    Cast,
    Previous,
    Volume,
    SkipForward,
    SkipBack,
    Loop,
}

/// The controls under the seek bar, the most wanted first, in groups that
/// go together: where a block is too narrow for all it has, they go from
/// the last, a group at once, volume first and play never.
pub const PRIORITY: [&[Control]; 8] = [
    &[Control::Play],
    &[Control::Previous, Control::Next],
    &[Control::SkipBack, Control::SkipForward],
    &[Control::Mute],
    &[Control::Cast],
    &[Control::Time],
    &[Control::Tracks, Control::Loop],
    &[Control::Volume],
];

/// Every control in `PRIORITY`, in its order.
pub fn by_priority() -> impl Iterator<Item = Control> {
    PRIORITY.into_iter().flatten().copied()
}

/// Where a control is in its row: the time on the left, the transport in
/// the middle, and the rest on the right.
#[derive(Clone, Copy)]
enum Side {
    Left,
    Middle,
    Right,
}

impl Control {
    fn side(self) -> Side {
        match self {
            Self::Time => Side::Left,
            Self::Previous | Self::SkipBack | Self::Play | Self::SkipForward | Self::Next => {
                Side::Middle
            }
            Self::Mute | Self::Tracks | Self::Cast | Self::Volume | Self::Loop => Side::Right,
        }
    }

    /// The least it takes across.
    fn width(self) -> Pixels {
        match self {
            Self::Time => TIME_MIN_WIDTH,
            Self::Volume => VOLUME_WIDTH,
            // Icon buttons, square.
            _ => ComponentSize::Medium.pick(controls::HEIGHT),
        }
    }
}

/// How wide a row of `controls` is: the transport in the middle, as much
/// room either side as the wider side takes, and the gaps between.
fn row_width(controls: &[Control]) -> Pixels {
    let mut sides = [(px(0.), 0_u16); 3];
    for &control in controls {
        let (width, count) = &mut sides[control.side() as usize];
        *width += control.width();
        *count += 1;
    }
    let [left, middle, right] =
        sides.map(|(width, count)| width + CONTROLS_GAP * f32::from(count.saturating_sub(1)));
    let side = if left > right { left } else { right };
    middle + side * 2. + CONTROLS_GAP * 2.
}

/// Those of `present` that a row `width` across has room for: as many of
/// the most wanted as fit, in `PRIORITY`'s order and a group all or none,
/// and the first however narrow.
pub fn fitting(present: &[Control], width: Pixels) -> Vec<Control> {
    let groups: Vec<Vec<Control>> = PRIORITY
        .into_iter()
        .map(|group| {
            group
                .iter()
                .copied()
                .filter(|control| present.contains(control))
                .collect::<Vec<_>>()
        })
        .filter(|group| !group.is_empty())
        .collect();
    let fit = (1..=groups.len())
        .rev()
        .find(|&count| row_width(&groups[..count].concat()) <= width)
        .unwrap_or(1)
        .min(groups.len());
    groups[..fit].concat()
}

/// Fills the row it's in, noting how wide that is as it's drawn, and draws
/// the block again if that changed.
pub(super) fn measure(width: Rc<Cell<Option<Pixels>>>) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let measured = Some(bounds.size.width);
            if width.replace(measured) != measured {
                window.request_animation_frame();
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The controls' own part of drawing a block: what's in use on them, and
/// how much room they had.
#[derive(Default)]
pub struct BlockControlsView {
    /// The seek bar is being dragged.
    seek_drag: Rc<Cell<bool>>,
    /// The volume slider is being dragged.
    volume_drag: Rc<Cell<bool>>,
    /// How wide the row under the seek bar was as it was last drawn, for
    /// the controls it has room for.
    width: Rc<Cell<Option<Pixels>>>,
    /// The audio and subtitle track menu, open or not.
    pub(super) tracks_menu: MenuFade,
    /// The menu of devices to cast to, open or not.
    pub(super) cast_menu: MenuFade,
    /// The mouse is over them, which keeps them showing while it rests
    /// there.
    pub(super) hovered: bool,
}

impl BlockControlsView {
    /// Whether something on them is in use: a slider dragged, or a menu
    /// open, or still fading out; they show wherever the mouse is
    /// meanwhile.
    pub(super) fn in_use(&self) -> bool {
        self.seek_drag.get()
            || self.volume_drag.get()
            || self.tracks_menu.drawn()
            || self.cast_menu.drawn()
    }

    /// They're hidden: the mouse isn't over them, and no menu is open from
    /// them.
    pub(super) fn close(&mut self, cx: &App) {
        self.hovered = false;
        self.tracks_menu.set_open(false, cx);
        self.cast_menu.set_open(false, cx);
    }

    /// The controls of `block`.
    pub(super) fn render(
        &self,
        block: &Block,
        reveal: &Reveal,
        info: Option<&MediaInfo>,
        theme: &Theme,
        window: &Window,
        cx: &Context<BlockView>,
    ) -> Div {
        let live = info.is_some_and(|i| i.live);
        // A live stream skips only within what its server keeps.
        let fixed = live && !info.is_some_and(|i| i.seeks_back);
        let behind = block.behind_live().filter(|&behind| behind > LIVE_NEAR);
        let duration = block.duration();
        let position = block.bar_position();
        let progress = duration
            .filter(|d| *d > 0.0)
            .map_or(0.0, |d| (position / d) as f32);
        let chapters = info.map_or(&[][..], |info| info.chapters.as_slice());
        let time_label = match behind {
            Some(behind) => behind_label(behind),
            None => time_label(position, duration, chapters),
        };
        let notches = match duration {
            Some(d) if cx.global::<Settings>().chapter_marks => chapters::marks(chapters, d),
            _ => Vec::new(),
        };
        let tip = chapter_tip(block, duration, cx);
        let play_icon = if block.is_playing() {
            "pause"
        } else if block.has_ended() {
            "replay"
        } else {
            "play"
        };
        let cast = self.render_cast_button(block, info, theme, window, cx);
        let shown = self.fitting_controls(live, info, cast.is_some());
        let shows = |control| shown.contains(&control);

        // The controls float on a panel over the bottom of the block. Its
        // corners are less round than other panels', as it is short and
        // buttons sit close to them.
        reveal
            .apply(
                div()
                    .absolute()
                    .bottom(panel::INSET)
                    .left(panel::INSET)
                    .right(panel::INSET),
            )
            .child(
                Panel::new()
                    .overlay()
                    .with_size(PANEL_SIZE)
                    .flex()
                    .flex_col()
                    .gap(CONTROLS_GAP)
                    .when(!live, |this| {
                        this.child(self.render_seek_bar(progress, notches, tip, theme, cx))
                    })
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .gap(CONTROLS_GAP)
                            .child(measure(self.width.clone()))
                            // The time and the buttons on the right take equal
                            // room, so the transport is in the middle.
                            .child(if shows(Control::Time) {
                                self.render_time(live, behind.is_some(), time_label, theme, cx)
                            } else {
                                div().flex_1().min_w_0()
                            })
                            .child(render_transport(block, fixed, play_icon, &shown, cx))
                            .child(self.render_buttons(block, info, cast, &shown, theme, cx)),
                    ),
            )
    }

    /// The seek bar, with a notch where each chapter starts, and the name
    /// of the one under the mouse.
    fn render_seek_bar(
        &self,
        progress: f32,
        notches: Vec<f32>,
        tip: Option<impl Fn(f32) -> Option<SharedString> + 'static>,
        theme: &Theme,
        cx: &Context<BlockView>,
    ) -> Div {
        div().px_1().debug_selector(|| "seek".into()).child(
            Slider::new("seek", progress, self.seek_drag.clone())
                .overlay()
                .fill(theme.accent)
                .notches(notches)
                .when_some(tip, Slider::tip)
                .on_change(cx.listener(BlockView::on_seek)),
        )
    }

    /// The controls it has, as many as its row had room for as it was last
    /// drawn: all of them until it's drawn.
    fn fitting_controls(&self, live: bool, info: Option<&MediaInfo>, cast: bool) -> Vec<Control> {
        let has_audio = info.is_some_and(|i| i.has_audio);
        let present: Vec<Control> = by_priority()
            .filter(|control| match control {
                Control::Cast => cast,
                Control::Tracks => info.is_some_and(has_track_choice),
                Control::Loop => !live,
                Control::Mute | Control::Volume => has_audio,
                _ => true,
            })
            .collect();
        match self.width.get() {
            Some(width) => fitting(&present, width),
            None => present,
        }
    }

    /// The buttons on the right of those `shown`: casting, tracks, loop,
    /// and the volume.
    fn render_buttons(
        &self,
        block: &Block,
        info: Option<&MediaInfo>,
        cast: Option<AnyElement>,
        shown: &[Control],
        theme: &Theme,
        cx: &Context<BlockView>,
    ) -> Div {
        let shows = |control| shown.contains(&control);
        let player = block.player();
        let volume_icon = if player.is_muted() || player.volume() == 0.0 {
            "mute"
        } else {
            "volume"
        };
        let tracks = info.filter(|_| shows(Control::Tracks));
        let looping = player.is_looping();
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(CONTROLS_GAP)
            .children(cast.filter(|_| shows(Control::Cast)))
            .when_some(tracks, |this, info| {
                this.child(self.render_tracks_button(info, theme, cx))
            })
            .when(shows(Control::Loop), |this| {
                this.child(
                    Button::icon("loop", "loop")
                        .overlay()
                        .tooltip(command_tooltip("block.playback.loop.toggle", cx))
                        .icon_color(overlay::text_muted())
                        .selected(looping)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.send("block.playback.loop.toggle", Value::Null, cx);
                        })),
                )
            })
            .when(shows(Control::Mute), |this| {
                this.child(
                    Button::icon("mute", volume_icon)
                        .overlay()
                        .tooltip(command_tooltip("block.audio.mute.toggle", cx))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.send("block.audio.mute.toggle", Value::Null, cx);
                        })),
                )
            })
            .when(shows(Control::Volume), |this| {
                this.child(
                    div()
                        .id("volume-area")
                        .w(VOLUME_WIDTH)
                        .pr_1()
                        .debug_selector(|| "volume".into())
                        .tooltip(|_, cx| Tooltip::new("Volume").view(cx))
                        .child(
                            Slider::new(
                                "volume",
                                if player.is_muted() {
                                    0.0
                                } else {
                                    player.volume()
                                },
                                self.volume_drag.clone(),
                            )
                            .overlay()
                            .on_change(cx.listener(BlockView::on_volume)),
                        ),
                )
            })
    }

    /// The tracks button, lit while subtitles show, and the menu of tracks
    /// it opens.
    fn render_tracks_button(
        &self,
        info: &MediaInfo,
        theme: &Theme,
        cx: &Context<BlockView>,
    ) -> Popover {
        let subtitles_on = info.subtitle_track.is_some();
        let button = Button::icon("tracks", "subtitles")
            .overlay()
            // Not over its menu.
            .when(!self.tracks_menu.is_open(), |button| {
                button.tooltip("Tracks")
            })
            .selected(subtitles_on)
            .on_click(cx.listener(|this, _, _, cx| {
                let open = !this.controls.tracks_menu.is_open();
                this.controls.tracks_menu.set_open(open, cx);
                cx.notify();
            }));
        Popover::new("tracks-backdrop", button)
            .anchor(Corner::BottomRight, TRACK_MENU_OFFSET)
            .when(self.tracks_menu.drawn(), |this| {
                this.menu(self.render_tracks_menu(info, theme, cx), self.tracks_menu)
            })
            .on_dismiss(cx.listener(|this, _, _, cx| {
                // Clicks outside the menu close it, and do nothing else.
                this.controls.tracks_menu.set_open(false, cx);
                cx.notify();
            }))
    }
}

/// What a control that runs `command` says while the mouse rests on it:
/// the command's title, and its first key as Settings have it.
pub(super) fn command_tooltip(command: &'static str, cx: &App) -> Tooltip {
    let title = api::find(command).map_or(command, |spec| spec.title);
    let keys = cx.global::<Settings>().hotkeys.keys(command);
    Tooltip::new(title).keys(keys.first().map(|key| hotkeys::display(key)))
}

/// The name of the chapter at each point along the seek bar, from 0 to
/// 1, while Settings mark them on it.
fn chapter_tip(
    block: &Block,
    duration: Option<f64>,
    cx: &App,
) -> Option<impl Fn(f32) -> Option<SharedString> + 'static> {
    let marked = cx.global::<Settings>().chapter_marks;
    let duration = duration.filter(|_| marked)?;
    // The tip keeps what the file holds, so it's had again.
    let info = block.player().info()?;
    Some(move |at: f32| chapter_name(&info.chapters, f64::from(at) * duration).map(Into::into))
}

/// Of those `shown`, the file before `block`'s in its playlist or
/// folder, skip back, play, skip forward, and the file after. Skips go
/// by the seek step in Settings, as the arrow keys do; a live stream
/// that's `fixed` can't skip.
fn render_transport(
    block: &Block,
    fixed: bool,
    play_icon: &'static str,
    shown: &[Control],
    cx: &Context<BlockView>,
) -> Div {
    let shows = |control| shown.contains(&control);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(CONTROLS_GAP)
        .when(shows(Control::Previous), |this| {
            this.child(
                Button::icon("previous", "previous")
                    .overlay()
                    .tooltip(command_tooltip("block.playback.previous_file", cx))
                    .disabled(!block.has_beside(-1))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send("block.playback.previous_file", Value::Null, cx);
                    })),
            )
        })
        .when(shows(Control::SkipBack), |this| {
            this.child(
                Button::icon("skip-back", "skip-back")
                    .overlay()
                    .tooltip(command_tooltip("block.playback.seek_backward", cx))
                    .disabled(fixed)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send("block.playback.seek_backward", Value::Null, cx);
                    })),
            )
        })
        .child(
            Button::icon("play", play_icon)
                .overlay()
                .tooltip(command_tooltip("block.playback.play_pause", cx))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.send("block.playback.play_pause", Value::Null, cx);
                })),
        )
        .when(shows(Control::SkipForward), |this| {
            this.child(
                Button::icon("skip-forward", "skip-forward")
                    .overlay()
                    .tooltip(command_tooltip("block.playback.seek_forward", cx))
                    .disabled(fixed)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send("block.playback.seek_forward", Value::Null, cx);
                    })),
            )
        })
        .when(shows(Control::Next), |this| {
            this.child(
                Button::icon("next", "next")
                    .overlay()
                    .tooltip(command_tooltip("block.playback.next_file", cx))
                    .disabled(!block.has_beside(1))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send("block.playback.next_file", Value::Null, cx);
                    })),
            )
        })
}

impl BlockView {
    fn on_seek(&mut self, event: &SliderEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(duration) = self.block.read(cx).duration() else {
            return;
        };
        let time = f64::from(event.value) * duration;
        // The bar shows where the slider is until it plays from there,
        // wherever it plays: dragged, it follows here; let go, it seeks.
        let slide = event.slide;
        self.block.update(cx, |block, cx| match slide {
            Slide::Start => block.scrub(time, true, cx),
            Slide::Move => block.scrub(time, false, cx),
            Slide::End => block.let_go_of_bar(time, cx),
        });
        if slide == Slide::End {
            self.send("block.playback.seek", json!({"time": time}), cx);
        }
    }

    /// Dragged, the volume follows; let go, it's set.
    fn on_volume(&mut self, event: &SliderEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.slide {
            Slide::End => {
                let volume = f64::from(event.value) * 100.0;
                self.send("block.audio.set_volume", json!({"volume": volume}), cx);
            }
            _ => self
                .block
                .update(cx, |block, cx| block.set_volume_to(event.value, cx)),
        }
    }
}

impl BlockControlsView {
    /// The time on the left, after a LIVE badge for a live stream: dim
    /// while it plays `behind` its live edge, and clicked, it goes live.
    fn render_time(
        &self,
        live: bool,
        behind: bool,
        time_label: String,
        theme: &Theme,
        cx: &Context<BlockView>,
    ) -> Div {
        let color = if behind {
            theme.text_muted
        } else {
            theme.danger
        };
        let badge = div()
            .id("live")
            .when(behind, |this| {
                this.cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send("block.playback.go_live", Value::Null, cx);
                    }))
            })
            .child(Badge::label("LIVE", color));
        render_time(live.then_some(badge), time_label)
    }
}

/// The time on the left, after the `badge` of a live stream.
fn render_time(badge: Option<impl IntoElement>, time_label: String) -> Div {
    div()
        .debug_selector(|| "time".into())
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
        .pl_1()
        .children(badge)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(overlay::text())
                .child(time_label),
        )
}

/// Where it is, of how long it is, and the chapter it's in for a file of
/// several.
fn time_label(position: f64, duration: Option<f64>, chapters: &[Chapter]) -> String {
    let time = match duration {
        Some(d) => format!("{} / {}", Seconds(position), Seconds(d)),
        None => Seconds(position).to_string(),
    };
    match chapter_name(chapters, position) {
        Some(name) => format!("{time} · {name}"),
        None => time,
    }
}

/// How far behind its live edge a live stream plays, as its time says.
fn behind_label(behind: f64) -> String {
    format!("−{}", Seconds(behind))
}

/// The name of the chapter `time` is in, for a file of several.
fn chapter_name(chapters: &[Chapter], time: f64) -> Option<String> {
    let index = chapters::at(chapters, time).filter(|_| chapters.len() > 1)?;
    Some(chapters[index].name(index))
}

#[cfg(test)]
#[path = "tests/controls_view.rs"]
mod tests;
