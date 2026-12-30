//! The controls at the bottom of a block.
//!
//! The seek bar is at the top. The row under it has the time on the left, and
//! the playback buttons in the middle. Casting, tracks, loop and volume are on
//! the right. If the block is too narrow, the least important controls
//! disappear first, one group at a time ([`PRIORITY`]).

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::SystemTime;

use gpui::prelude::*;
use gpui::{
    AnyElement, AnyView, App, Context, Corner, Div, Entity, Pixels, SharedString, WeakEntity,
    Window, canvas, div, px,
};
use serde_json::{Value, json};

use super::block::Block;
use super::block::ab_loop::LoopPoint;
use super::block_view::{BlockView, Reveal};
use super::graveyard::Graveyard;
use super::seek_picture::SeekPicture;
use super::time_view::{Place, behind_label, seek_tip, time_label};
use super::tracks::has_track_choice;
use crate::settings::{ControlsSize, Settings};
use crate::time::Seconds;
use crate::{api, hotkeys};
use media::chapters::{self, Chapter};
use media::decoder::MediaInfo;
use media::player::LIVE_NEAR;
use ui::components::{
    Button, ComponentSize, MenuFade, Panel, PartDrag, PartEnd, PartEvent, Popover, Sizable, Slide,
    Slider, SliderEffects, SliderEvent, Tooltip,
};
use ui::theme::player::{
    CONTROLS_GAP, TIME_MIN_WIDTH, TRACK_MENU_OFFSET, TRANSPORT_GAP, VOLUME_SNAP, VOLUME_WIDTH,
};
use ui::theme::{Theme, controls, panel};

/// The controls' panel is small: it is short, and has buttons close to its
/// corners.
const PANEL_SIZE: ComponentSize = ComponentSize::Small;

/// How far up the block the controls reach: the seek bar and the buttons in
/// the panel's padding, and the gap below it. Subtitles stay above them
/// while they show.
pub(super) fn height(live: bool) -> Pixels {
    panel::INSET
        + PANEL_SIZE.pick(panel::PADDING) * 2.
        + panel::BORDER * 2.
        + ComponentSize::Medium.pick(controls::HEIGHT)
        + if live {
            px(0.)
        } else {
            ComponentSize::Medium.pick(controls::SLIDER_HEIGHT) + CONTROLS_GAP
        }
}

/// How wide the panel is, compact: room for every control, the transport
/// apart from the rest, and no more.
fn compact_width() -> Pixels {
    let all: Vec<Control> = by_priority().collect();
    let apart = (TRANSPORT_GAP - CONTROLS_GAP) * 2.;
    row_width(&all) + apart + PANEL_SIZE.pick(panel::PADDING) * 2. + panel::BORDER * 2.
}

/// `controls` at the bottom of their block, in the middle where they are
/// narrower. What is beside them is the block's: it takes no mouse.
pub(super) fn at_the_bottom(controls: impl IntoElement) -> Div {
    div()
        .absolute()
        .bottom(panel::INSET)
        .left(panel::INSET)
        .right(panel::INSET)
        .flex()
        .justify_center()
        .child(controls)
}

/// How far up the block subtitles keep clear of, for the controls: none
/// when they're hidden, as they're never drawn.
pub(super) fn clearance(shown: bool, live: bool) -> Pixels {
    if shown { height(live) } else { px(0.) }
}

/// A control in the row under the seek bar.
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

/// The controls under the seek bar in groups, with the most important group
/// first.
///
/// If a block is too narrow, the groups disappear from the last one, which is
/// the volume. The play button always stays.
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

/// Returns all controls of [`PRIORITY`], in the same order.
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

/// Returns the controls of `present` that fit into a row of this width.
///
/// The groups of [`PRIORITY`] are added in order, each as a whole. The first
/// group is always in the result, even if the row is too narrow for it.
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

/// The state that the controls keep between frames: which of them are in use,
/// and how much room they had.
#[derive(Default)]
pub struct BlockControlsView {
    /// The seek bar is being dragged.
    seek_drag: Rc<Cell<bool>>,
    /// The drag of a point of the A-B loop on the seek bar.
    point_drag: PartDrag,
    /// The sparkles and the waves on the seek bar.
    effects: SliderEffects,
    /// How often a part went back to A, as last looked at.
    repeats: Option<u64>,
    /// The volume slider is being dragged.
    volume_drag: Rc<Cell<bool>>,
    /// How wide the row under the seek bar was as it was last drawn, for
    /// the controls it has room for.
    width: Rc<Cell<Option<Pixels>>>,
    /// The audio and subtitle track menu, open or not.
    pub(super) tracks_menu: MenuFade,
    /// The menu of devices to cast to, open or not.
    pub(super) cast_menu: MenuFade,
    /// The menu of how the time shows, open or not.
    pub(super) time_menu: MenuFade,
    /// The mouse is over them, which keeps them showing while it rests
    /// there.
    pub(super) hovered: bool,
    /// The picture of the frame where the mouse is along the seek bar.
    pub(super) seek_picture: SeekPicture,
}

impl BlockControlsView {
    /// Whether something on them is in use: a slider dragged, or a menu
    /// open, or still fading out; they show wherever the mouse is
    /// meanwhile.
    pub(super) fn in_use(&self, cx: &App) -> bool {
        self.seek_drag.get()
            || self.point_drag.is_dragging()
            || self.volume_drag.get()
            || self.tracks_menu.is_visible(cx)
            || self.cast_menu.is_visible(cx)
            || self.time_menu.is_visible(cx)
    }

    /// Have B throw sparkles as the part that repeats is held there, and a
    /// wave run from A to B as it starts again, each time `block` went back
    /// to A since the last look.
    pub(super) fn follow_loop(&mut self, block: &Block, cx: &App) {
        let repeats = block.loop_repeats();
        let went_back = (self.repeats.replace(repeats)).is_some_and(|before| before != repeats);
        if !went_back {
            return;
        }
        if let (Some(a), Some(b)) = points_along(block) {
            self.effects.hit(b, 1.0, cx);
            self.effects.wave(a, b, cx);
        }
    }

    /// They're hidden: the mouse isn't over them, and no menu is open from
    /// them.
    pub(super) fn close(&mut self, cx: &App) {
        self.hovered = false;
        self.tracks_menu.set_open(false, cx);
        self.cast_menu.set_open(false, cx);
        self.time_menu.set_open(false, cx);
    }

    /// The controls of `block`, which `asked` is asked for its previews as
    /// they're drawn; pictures they no longer draw are buried in
    /// `graveyard`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render(
        &self,
        block: &Block,
        asked: &Entity<Block>,
        reveal: &Reveal,
        info: Option<&MediaInfo>,
        theme: &Theme,
        graveyard: &Graveyard,
        window: &Window,
        cx: &Context<BlockView>,
    ) -> Div {
        let live = info.is_some_and(|i| i.live);
        let behind = block.behind_live().filter(|&behind| behind > LIVE_NEAR);
        let duration = block.duration();
        let position = block.bar_position();
        let along = |time: f64| {
            duration
                .filter(|d| *d > 0.0)
                .map_or(0.0, |d| (time / d) as f32)
        };
        // From where it plays, wherever the bar is dragged.
        let loaded = (block.loaded()).map(|loaded| along(block.position())..along(loaded));
        let chapters = info.map_or(&[][..], |info| &info.chapters[..]);
        let place = Place {
            position,
            duration,
            rate: info.filter(|i| i.has_video).and_then(|i| i.frame_rate),
            speed: block.speed(),
            now: SystemTime::now(),
        };
        let time_label = match behind {
            Some(behind) => behind_label(behind),
            None => time_label(&place, cx.global::<Settings>().time, chapters),
        };
        let notches = match duration {
            Some(d) if cx.global::<Settings>().chapter_marks => chapters::marks(chapters, d),
            _ => Vec::new(),
        };
        let part = (points_along(block), block.ab_loop().is_on());
        let tip = seek_tip(block, duration, cx);
        let over_tip = (!live)
            .then(|| {
                let dragging = self.seek_drag.clone();
                let asked = asked.clone();
                (self.seek_picture).over_tip(block, asked, duration, dragging, graveyard.clone())
            })
            .flatten();
        let cast = self.render_cast_button(block, info, theme, window, cx);
        let shown = self.fitting_controls(live, info, cast.is_some());
        let shows = |control| shown.contains(&control);

        // The controls float on a panel over the bottom of the block. Its
        // corners are less round than other panels', as it is short and
        // buttons sit close to them. Compact, it is no wider than it needs.
        let compact = cx.global::<Settings>().controls_size == ControlsSize::Compact;
        reveal
            .apply(div())
            .w_full()
            .when(compact, |this| this.max_w(compact_width()))
            .child(
                Panel::new()
                    .with_size(PANEL_SIZE)
                    .flex()
                    .flex_col()
                    .gap(CONTROLS_GAP)
                    .when(!live, |this| {
                        this.child(self.render_seek_bar(
                            along(position),
                            loaded,
                            notches,
                            part,
                            (tip, over_tip),
                            cx,
                        ))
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
                            .child(render_transport(transport(block, info), &shown, cx))
                            .child(self.render_buttons(block, info, cast, &shown, theme, cx)),
                    ),
            )
    }

    /// The seek bar, brighter where the device it casts to has loaded
    /// ahead, with a notch where each chapter starts, the part between A and
    /// B marked with a dot at each to drag and to snap to, dimmed unless it
    /// repeats, and the time under the mouse, with the name of its chapter,
    /// under a picture of the frame there.
    fn render_seek_bar(
        &self,
        progress: f32,
        loaded: Option<Range<f32>>,
        notches: Vec<f32>,
        ((start, end), repeats): ((Option<f32>, Option<f32>), bool),
        (tip, over_tip): (
            Option<impl Fn(f32) -> Option<SharedString> + 'static>,
            Option<impl Fn(f32, &mut Window, &mut App) -> Option<AnyElement> + 'static>,
        ),
        cx: &Context<BlockView>,
    ) -> Div {
        let points = [start, end].into_iter().flatten().collect();
        div().px_1().debug_selector(|| "seek".into()).child(
            Slider::new("seek", progress, self.seek_drag.clone())
                .when_some(loaded, Slider::loaded)
                .notches(notches)
                .part(start, end)
                .part_dimmed(!repeats)
                .snap(points, controls::SEEK_SNAP)
                .on_part_change(
                    self.point_drag.clone(),
                    cx.listener(BlockView::on_loop_point),
                )
                .effects(self.effects.clone())
                .when_some(tip, Slider::tip)
                .when_some(over_tip, Slider::over_tip)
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
        let volume = match player.is_muted() {
            true => 0.0,
            false => player.volume(),
        };
        let most = block.max_volume();
        // As loud as the file is, on a slider that goes on from there.
        let full = (most > 1.0).then_some(vec![1.0 / most]);
        let view = cx.weak_entity();
        let tracks = info.filter(|_| shows(Control::Tracks));
        let looping = block.is_looping();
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
                        .tooltip(command_tooltip("block.playback.loop.toggle", cx))
                        .icon_color(theme.text_muted)
                        .selected(looping)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.send("block.playback.loop.toggle", Value::Null, cx);
                        })),
                )
            })
            .when(shows(Control::Mute), |this| {
                this.child(
                    Button::icon("mute", volume_icon)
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
                        .tooltip(move |_, cx| volume_tooltip(&view, cx))
                        .child(
                            Slider::new("volume", volume / most, self.volume_drag.clone())
                                .fill(theme.text)
                                .when_some(full, |slider, full| {
                                    slider.notches(full.clone()).snap(full, VOLUME_SNAP)
                                })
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
            .when(self.tracks_menu.is_visible(cx), |this| {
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
    let keys = hotkeys::keys(command, cx);
    Tooltip::new(title).keys(keys.first().map(|key| hotkeys::display(key)))
}

/// A button of a block's transport: the control it is, what it's tagged
/// and drawn with, the command it runs, and whether it's disabled.
pub(super) struct Key {
    pub control: Control,
    pub id: &'static str,
    pub icon: &'static str,
    pub command: &'static str,
    pub disabled: bool,
}

/// The transport of `block`, which plays what `info` says: the file before
/// its in its playlist or folder, skip back, play, skip forward, and the
/// file after. Skips go by the seek step in Settings, as the arrow keys
/// do; a live stream skips only within what its server keeps.
pub(super) fn transport(block: &Block, info: Option<&MediaInfo>) -> [Key; 5] {
    let fixed = info.is_some_and(|i| i.live && !i.seeks_back);
    let play = if block.is_playing() {
        "pause"
    } else if block.has_ended() {
        "replay"
    } else {
        "play"
    };
    let key = |control, id, icon, command, disabled| Key {
        control,
        id,
        icon,
        command,
        disabled,
    };
    [
        key(
            Control::Previous,
            "previous",
            "previous",
            "block.playback.previous_file",
            !block.has_beside(-1),
        ),
        key(
            Control::SkipBack,
            "skip-back",
            "skip-back",
            "block.playback.seek_backward",
            fixed,
        ),
        key(
            Control::Play,
            "play",
            play,
            "block.playback.play_pause",
            false,
        ),
        key(
            Control::SkipForward,
            "skip-forward",
            "skip-forward",
            "block.playback.seek_forward",
            fixed,
        ),
        key(
            Control::Next,
            "next",
            "next",
            "block.playback.next_file",
            !block.has_beside(1),
        ),
    ]
}

/// The transport's `keys`, of those `shown`, and play always.
fn render_transport(keys: [Key; 5], shown: &[Control], cx: &Context<BlockView>) -> Div {
    let keys = keys
        .into_iter()
        .filter(|key| key.control == Control::Play || shown.contains(&key.control))
        .map(|key| {
            let command = key.command;
            Button::icon(key.id, key.icon)
                .tooltip(command_tooltip(command, cx))
                .disabled(key.disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(command, Value::Null, cx);
                }))
        });
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(CONTROLS_GAP)
        .children(keys)
}

impl BlockView {
    fn on_seek(&mut self, event: &SliderEvent, _: &mut Window, cx: &mut Context<Self>) {
        let block = self.block.read(cx);
        let Some(duration) = block.duration() else {
            return;
        };
        // On a point of the A-B loop, it's there to the last digit.
        let (start, end) = points_along(block);
        let time = Seconds(match block.ab_loop().points() {
            (Some(a), _) if start == Some(event.value) => a,
            (_, Some(b)) if end == Some(event.value) => b,
            _ => f64::from(event.value) * duration,
        });
        if let Some(end) = end.filter(|end| *end == event.value) {
            let moved = time.0 - block.bar_position();
            self.controls.effects.hit(end, moved as f32, cx);
        }
        // Dragged, it follows here; let go, it seeks.
        let starts = match event.slide {
            Slide::Start => true,
            Slide::Move => false,
            Slide::End => return self.let_go_of_bar(time, cx),
        };
        self.block
            .update(cx, |block, cx| block.scrub(time, starts, cx));
    }

    /// A point of the A-B loop follows the mouse, throwing sparkles behind
    /// it; let go, a note says where the points are. Dragged past the other,
    /// it's the other from there on.
    fn on_loop_point(&mut self, event: &PartEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(duration) = self.block.read(cx).duration() else {
            return;
        };
        let point = match event.end {
            PartEnd::Start => LoopPoint::A,
            PartEnd::End => LoopPoint::B,
        };
        let along = |view: &Self, point: LoopPoint, cx: &App| {
            let (a, b) = points_along(view.block.read(cx));
            match point {
                LoopPoint::A => a,
                LoopPoint::B => b,
            }
        };
        let before = along(self, point, cx);
        let time = Seconds(f64::from(event.value) * duration);
        let held = self.block.update(cx, |block, cx| {
            let held = block.drag_point(point, time, cx);
            if event.slide == Slide::End {
                block.let_go_of_point(cx);
            }
            held
        });
        if held != point {
            self.controls.point_drag.switch_ends();
        }
        if let (Some(before), Some(now)) = (before, along(self, held, cx)) {
            self.controls.effects.rub(now, now - before, cx);
        }
    }

    /// The seek bar is let go at `time`, and the block seeks there: the
    /// bar shows there until it plays from there, wherever it plays.
    pub(super) fn let_go_of_bar(&self, time: Seconds, cx: &mut Context<Self>) {
        self.block
            .update(cx, |block, cx| block.let_go_of_bar(time, cx));
        self.send("block.playback.seek", json!({"time": time.0}), cx);
    }

    /// Dragged, the volume follows; let go, it's set.
    fn on_volume(&mut self, event: &SliderEvent, _: &mut Window, cx: &mut Context<Self>) {
        let volume = (event.value * self.block.read(cx).max_volume() * 100.0).round();
        match event.slide {
            Slide::End => self.send("block.audio.set_volume", json!({"volume": volume}), cx),
            _ => (self.block).update(cx, |block, cx| block.set_volume_to(volume / 100.0, cx)),
        }
    }
}

/// The tooltip of `view`'s volume slider, which goes on saying how loud its
/// block is as the keys change that under it.
fn volume_tooltip(view: &WeakEntity<BlockView>, cx: &mut App) -> AnyView {
    let says = |block: &Entity<Block>, cx: &App| volume_says(block.read(cx).player().volume());
    let Some(block) = view.upgrade().map(|view| view.read(cx).block.clone()) else {
        return Tooltip::new(volume_says(1.0)).view(cx);
    };
    let tooltip = Tooltip::new(says(&block, cx));
    cx.new(|cx| {
        cx.observe(&block, move |tooltip: &mut Tooltip, block, cx| {
            *tooltip = Tooltip::new(says(&block, cx));
            cx.notify();
        })
        .detach();
        tooltip
    })
    .into()
}

/// What the volume slider says over it.
fn volume_says(volume: f32) -> SharedString {
    format!("Volume {}%", (volume * 100.0).round()).into()
}

/// Where A and B of the A-B loop of `block` are along its seek bar, from 0
/// to 1: neither on a bar of no known length.
fn points_along(block: &Block) -> (Option<f32>, Option<f32>) {
    let Some(duration) = block.duration().filter(|duration| *duration > 0.0) else {
        return (None, None);
    };
    let (a, b) = block.ab_loop().points();
    let along = |time: f64| (time / duration) as f32;
    (a.map(along), b.map(along))
}

/// The name of the chapter `time` is in, for a file of several.
pub(super) fn chapter_name(chapters: &[Chapter], time: f64) -> Option<String> {
    let index = chapters::at(chapters, time).filter(|_| chapters.len() > 1)?;
    Some(chapters[index].name(index))
}

#[cfg(test)]
#[path = "tests/controls_view.rs"]
mod tests;
