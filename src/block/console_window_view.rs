//! The view of the console in a window of its own (`console_window`).
//!
//! The title bar shows the playback buttons of the block in place of a title.
//! Below, the window shows the same details as the console over the block, in
//! groups with headings. The groups also have controls for the tracks, added
//! files, the fit, the aspect ratio, the crop and the delays.
//!
//! The Window menu lists the window by the name of the block.

use gpui::prelude::*;
use gpui::{
    App, Context, ElementId, Entity, Pixels, SharedString, Size, Subscription, Task, WeakEntity,
    Window, div,
};
use serde_json::{Value, json};

use super::block::{self, Block};
use super::console::{DELAY, Row, Topic};
use super::console_view::lines;
use super::controls_view::{self, command_tooltip};
use super::side::{self, Side, SideView};
use super::tracks::{track_choices, track_heading};
use super::tracks_view::{select_command, track_row};
use crate::api::Run;
use crate::api::commands::video;
use crate::folded;
use crate::id::Id;
use crate::settings::VideoFit;
use crate::settings::fields::FITS;
use media::Effects;
use media::decoder::MediaInfo;
use media::fitting::Speed;
use media::framing::{ASPECT_RATIOS, CROPS, Ratio};
use media::tracks::TrackKind;
use ui::components::{Button, FormGroup, FormRow, Segmented, Sizable, Switch};
use ui::frame::{buttons_room, drawn_by_app, framed, moves_window};
use ui::theme::Theme;
use ui::theme::console::{FONT, REFRESH, TOP, WINDOW_MIN_SIZE, WINDOW_SIZE};
use ui::theme::layout::TOOLBAR_HEIGHT;

/// The view of a console window.
pub struct ConsoleWindowView {
    pub(super) block: WeakEntity<Block>,
    /// The block's, which what's picked here is sent to.
    id: Id,
    /// Its window's title, as last set.
    title: SharedString,
    /// Keeps what it shows up to date.
    _refresh: Task<()>,
    /// Closes it as its block closes.
    _closes: Subscription,
}

impl SideView for ConsoleWindowView {
    const NAME: &'static str = "Console";
    const SIZE: Size<Pixels> = WINDOW_SIZE;
    const MIN_SIZE: Size<Pixels> = WINDOW_MIN_SIZE;

    fn side(block: &mut Block) -> &mut Side<Self> {
        block.console_window_side()
    }

    fn new(
        block: &Entity<Block>,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let closes = side::follow(block, window, cx);
        folded::observe(cx);
        // What it shows changes as the block plays, which draws nothing
        // here.
        let refresh = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        Self {
            block: block.downgrade(),
            id: block.read(cx).id(),
            title,
            _refresh: refresh,
            _closes: closes,
        }
    }
}

impl ConsoleWindowView {
    /// Run `command` on its block, given `args` (null for none), and show
    /// what it did.
    pub(super) fn send(&self, command: &str, args: Value, cx: &mut Context<Self>) {
        block::send(self.id, command, args, cx);
        cx.notify();
    }
}

impl Render for ConsoleWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let (transport, groups) = match self.block.upgrade() {
            Some(block) => (
                Some(self.transport(&block, cx)),
                self.groups(&block, &theme, window, cx),
            ),
            None => (None, Vec::new()),
        };
        let content = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .child(top(transport, window))
            .child(
                div()
                    .id("console-window")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    // Its title bar has room enough over the first group.
                    .px_3()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .children(groups),
            );
        framed(content, true, window, &theme)
    }
}

impl ConsoleWindowView {
    /// The block's transport, as its controls have it, in the middle: the
    /// file before, skip back, play or pause, skip forward, and the file
    /// after.
    fn transport(&self, block: &Entity<Block>, cx: &mut Context<Self>) -> gpui::Div {
        let keys = {
            let block = block.read(cx);
            let info = block.player().info();
            controls_view::transport(block, info.as_deref())
        };
        let keys = keys.map(|key| {
            let command = key.command;
            Button::icon(key.id, key.icon)
                .small()
                .tooltip(command_tooltip(command, cx))
                .disabled(key.disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(command, Value::Null, cx);
                }))
        });
        div()
            .debug_selector(|| "transport".into())
            .flex()
            .justify_center()
            .gap_1()
            .children(keys)
    }

    /// A group for each thing the console says, each with what changes
    /// it.
    fn groups(
        &mut self,
        block: &Entity<Block>,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<FormGroup> {
        let (title, state, mut sections, info) = {
            let block = block.read(cx);
            let info = block.player().info();
            (
                side::title::<Self>(block),
                State::of(block),
                block.console_sections(),
                info,
            )
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
        let Some(info) = info else {
            return sections
                .into_iter()
                .map(|(topic, rows)| self.group(topic, rows, &state, None, theme, cx))
                .collect();
        };
        // A video takes sound and subtitles from files added to it, with
        // none of its own.
        if info.has_video {
            let none = [
                (Topic::Audio, "Audio", "None"),
                (Topic::Subtitles, "Subtitles", "Off"),
            ];
            for (topic, label, value) in none {
                if !sections.iter().any(|&(of, _)| of == topic) {
                    sections.push((topic, vec![(label, value.to_owned())]));
                }
            }
        }
        sections.sort_by_key(|&(topic, _)| topic);
        sections
            .into_iter()
            .map(|(topic, rows)| self.group(topic, rows, &state, Some(&info), theme, cx))
            .collect()
    }

    /// The group of what the console says of `topic`, its `rows`, and what
    /// changes it, with what the file holds known (`info`).
    fn group(
        &self,
        topic: Topic,
        rows: Vec<Row>,
        state: &State,
        info: Option<&MediaInfo>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> FormGroup {
        let (delay, rows): (Vec<Row>, Vec<Row>) =
            rows.into_iter().partition(|&(label, _)| label == DELAY);
        let mut group = folded::CONSOLE
            .group(heading(topic, state.stream), cx)
            .small()
            .child(
                lines(rows, theme.text_muted)
                    .px_3()
                    .py_2p5()
                    .font_family(FONT)
                    .text_xs(),
            );
        let kind = match topic {
            Topic::File => return group,
            Topic::Video => TrackKind::Video,
            Topic::Audio => TrackKind::Audio,
            Topic::Subtitles => TrackKind::Subtitle,
        };
        if let Some((_, value)) = delay.into_iter().next() {
            group = group.child(FormRow::new(DELAY, self.delay(kind, value, state, cx)).small());
        }
        let Some(info) = info else {
            return group;
        };
        if let Some(tracks) = self.tracks(kind, info, theme, cx) {
            group = group.child(tracks);
        }
        if kind == TrackKind::Video && info.has_video {
            group = group.children(self.picture(state, cx));
        }
        if kind == TrackKind::Audio && info.has_audio {
            group = group.children(self.effects(state, cx));
        }
        group
    }

    /// The sound's delay, or the subtitles', `value`, with the buttons
    /// that move them earlier or later, or back.
    fn delay(
        &self,
        kind: TrackKind,
        value: String,
        state: &State,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (ids, commands, delayed) = match kind {
            TrackKind::Audio => (
                [
                    "audio-earlier",
                    "audio-delay",
                    "audio-later",
                    "audio-reset-delay",
                ],
                [
                    "block.audio.earlier",
                    "block.audio.later",
                    "block.audio.reset_delay",
                ],
                state.audio_delay != 0.0,
            ),
            _ => (
                [
                    "subtitles-earlier",
                    "subtitles-delay",
                    "subtitles-later",
                    "subtitles-reset-delay",
                ],
                [
                    "block.subtitles.earlier",
                    "block.subtitles.later",
                    "block.subtitles.reset_delay",
                ],
                state.subtitle_delay != 0.0 || state.subtitle_speed != Speed::AsTimed,
            ),
        };
        let [earlier, shown, later, reset] = ids;
        let [to_earlier, to_later, to_reset] = commands;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(
                Button::new(earlier, "Earlier")
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.send(to_earlier, Value::Null, cx);
                    })),
            )
            .child(
                div()
                    .debug_selector(move || shown.into())
                    .font_family(FONT)
                    .text_xs()
                    .child(value),
            )
            .child(Button::new(later, "Later").small().on_click(cx.listener(
                move |this, _, _, cx| {
                    this.send(to_later, Value::Null, cx);
                },
            )))
            .child(
                Button::new(reset, "Reset")
                    .small()
                    .disabled(!delayed)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.send(to_reset, Value::Null, cx);
                    })),
            )
    }

    /// The tracks of `kind` to pick from, as the tracks menu lists them,
    /// where there's a choice: two of video or sound, any subtitles; and
    /// for a video's sound and subtitles a button to add a file's.
    fn tracks(
        &self,
        kind: TrackKind,
        info: &MediaInfo,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let choices = track_choices(info, kind);
        let tracks = choices.iter().filter(|c| c.index.is_some()).count();
        let adds = kind != TrackKind::Video && info.has_video;
        let picks = match kind {
            TrackKind::Subtitle => tracks > 0,
            _ => tracks > 1,
        };
        if !picks && !adds {
            return None;
        }
        let selected = info.selected(kind);
        let name = track_name(kind);
        let rows = choices.iter().filter(|_| picks).map(|choice| {
            let (index, number) = (choice.index, choice.number);
            let id = match number {
                Some(number) => format!("{name}-track-{number}"),
                None => format!("{name}-track-off"),
            };
            track_row(ElementId::Name(id.into()), choice, selected == index)
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(select_command(kind), json!({"number": number}), cx);
                }))
        });
        let add = adds.then(|| {
            let (id, command) = match kind {
                TrackKind::Subtitle => ("add-subtitle-file", "block.subtitles.add_file"),
                _ => ("add-audio-file", "block.audio.add_file"),
            };
            Button::new(id, "Add File…")
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(command, Value::Null, cx);
                }))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .px_3()
                .py_2p5()
                .children(picks.then(|| {
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(format!("{} tracks", track_heading(kind)))
                }))
                .children(rows)
                .children(add.map(|add| div().pt_1().child(add))),
        )
    }

    /// How the picture fits the block, its aspect ratio and its crop.
    fn picture(&self, state: &State, cx: &mut Context<Self>) -> [FormRow; 3] {
        let aspects: Vec<(Option<Ratio>, &'static str)> = [(None, "Original")]
            .into_iter()
            .chain(ASPECT_RATIOS.map(|ratio| (Some(ratio), ratio.name)))
            .collect();
        let crops: Vec<(Option<Ratio>, &'static str)> = [(None, "None")]
            .into_iter()
            .chain(CROPS.map(|ratio| (Some(ratio), ratio.name)))
            .collect();
        let view = cx.entity().downgrade();
        let run = move |Run(invocation): Run, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.send(&invocation.command, invocation.args, cx)
            })
            .ok();
        };
        let (fit, aspect, crop) = (run.clone(), run.clone(), run);
        [
            FormRow::new(
                "Fit",
                Segmented::new("fit", &FITS, state.fit)
                    .small()
                    .on_select(move |&value, _, cx| fit(video::set_fit(value), cx)),
            )
            .small(),
            FormRow::new(
                "Aspect Ratio",
                Segmented::new("aspect-ratio", &aspects, state.aspect)
                    .small()
                    .on_select(move |&value, _, cx| aspect(video::set_aspect_ratio(value), cx)),
            )
            .small(),
            FormRow::new(
                "Crop",
                Segmented::new("crop", &crops, state.crop)
                    .small()
                    .on_select(move |&value, _, cx| crop(video::set_crop(value), cx)),
            )
            .small(),
        ]
    }

    /// The sound's effects, each with the switch that turns it on and off.
    fn effects(&self, state: &State, cx: &mut Context<Self>) -> [FormRow; 5] {
        let mut row = |id, label, on, disabled, commands| {
            let switch = effect_switch(id, on, commands, cx).disabled(disabled);
            FormRow::new(label, switch).small()
        };
        let Effects {
            night_mode,
            dialogue_boost,
            same_loudness,
            equalizer,
            skip_silence,
        } = state.effects;
        [
            row(
                "night-mode",
                "Night Mode",
                night_mode,
                false,
                ["block.audio.night_mode.on", "block.audio.night_mode.off"],
            ),
            row(
                "dialogue-boost",
                "Dialogue Boost",
                dialogue_boost,
                // One on since the file before still turns off.
                !state.center && !dialogue_boost,
                [
                    "block.audio.dialogue_boost.on",
                    "block.audio.dialogue_boost.off",
                ],
            ),
            row(
                "same-loudness",
                "Same Loudness",
                same_loudness,
                false,
                [
                    "block.audio.same_loudness.on",
                    "block.audio.same_loudness.off",
                ],
            ),
            row(
                "skip-silence",
                "Skip Silence",
                skip_silence,
                !state.can_skip_silence && !skip_silence,
                [
                    "block.audio.skip_silence.on",
                    "block.audio.skip_silence.off",
                ],
            ),
            FormRow::new("Equalizer", self.equalizer(equalizer.on, cx)).small(),
        ]
    }

    /// What turns the equalizer on or off, and what opens its window, where
    /// its bands are.
    fn equalizer(&self, on: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let commands = ["block.audio.equalizer.on", "block.audio.equalizer.off"];
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(
                Button::new("equalizer-window", "Bands…")
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send("block.audio.equalizer.window.on", Value::Null, cx);
                    })),
            )
            .child(effect_switch("equalizer", on, commands, cx))
    }
}

/// The switch of an effect that's `on` now, and what starts and stops it.
fn effect_switch(
    id: &'static str,
    on: bool,
    [start, stop]: [&'static str; 2],
    cx: &mut Context<ConsoleWindowView>,
) -> Switch {
    Switch::new(id, on)
        .small()
        .on_toggle(cx.listener(move |this, &on: &bool, _, cx| {
            this.send(if on { start } else { stop }, Value::Null, cx);
        }))
}

/// What the controls show of the block: how it plays now.
struct State {
    /// Whether it plays a stream, from a URL.
    stream: bool,
    audio_delay: f64,
    subtitle_delay: f64,
    subtitle_speed: Speed,
    effects: Effects,
    /// Whether its sound has a center channel.
    center: bool,
    can_skip_silence: bool,
    fit: VideoFit,
    aspect: Option<Ratio>,
    crop: Option<Ratio>,
}

impl State {
    fn of(block: &Block) -> Self {
        let player = block.player();
        let adjustments = block.adjustments();
        Self {
            stream: player.is_network(),
            audio_delay: player.audio_delay(),
            subtitle_delay: player.subtitle_delay(),
            subtitle_speed: player.subtitle_speed(),
            effects: block.effects(),
            center: block.has_center_channel(),
            can_skip_silence: block.can_skip_silence(),
            fit: block.fit(),
            aspect: adjustments.aspect,
            crop: adjustments.crop,
        }
    }
}

/// What runs along its window's top, over what scrolls: the block's
/// `transport`, in the middle. On macOS that's its title bar, with the
/// traffic lights. Where the app draws the window's decorations, it's the
/// strip that moves the window, with as much room on each side as the
/// window's buttons take. Elsewhere it's under the system's title bar.
fn top(transport: Option<gpui::Div>, window: &Window) -> gpui::Div {
    let moves = drawn_by_app(window);
    let height = if cfg!(target_os = "macos") {
        TOP
    } else {
        TOOLBAR_HEIGHT
    };
    let drag = |id: &'static str| {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex_1()
            .h_full()
            .when(moves, moves_window)
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(height)
        .px(buttons_room(true, window))
        .child(drag("drag-start"))
        .children(transport)
        .child(drag("drag-end"))
}

/// The heading of `topic`'s group: a `stream`'s first is its own.
fn heading(topic: Topic, stream: bool) -> &'static str {
    match topic {
        Topic::File if stream => "Stream",
        Topic::File => "File",
        Topic::Video => "Video",
        Topic::Audio => "Audio",
        Topic::Subtitles => "Subtitles",
    }
}

/// What a kind of track is called in the ids of its rows.
fn track_name(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "video",
        TrackKind::Audio => "audio",
        TrackKind::Subtitle => "subtitles",
    }
}

#[cfg(test)]
#[path = "tests/console_window_view.rs"]
pub(super) mod tests;
