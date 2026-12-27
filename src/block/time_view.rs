//! The time under the seek bar, and the time at the pointer over the seek bar.
//!
//! The label under the seek bar shows the position, and then the length or the
//! time that is left. It can also show the time of day when the file ends, and
//! the name of the chapter. A right click opens a menu that changes what the
//! label shows.

use std::time::{Duration, SystemTime};

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Corner, Div, MouseButton, SharedString, div};
use serde_json::{Value, json};

use super::block::Block;
use super::block_view::BlockView;
use super::controls_view::{BlockControlsView, chapter_name};
use crate::api::{self, Invocation};
use crate::settings::fields::{self, setting};
use crate::settings::{Settings, TimeDuration, TimePrecision, TimeShown};
use crate::time::{self, Seconds};
use media::chapters::Chapter;
use ui::components::{Badge, MenuRow, Panel, Popover};
use ui::theme::player::{TIME_MENU_OFFSET, TIME_MENU_WIDTH};
use ui::theme::text::TextStyle;
use ui::theme::{Theme, menu};

/// Where a file is, for the time under its seek bar.
pub(super) struct Place {
    pub position: f64,
    /// How long it is, if that's known.
    pub duration: Option<f64>,
    /// Its video's frames a second; none for sound.
    pub rate: Option<f64>,
    /// How fast it plays.
    pub speed: f64,
    /// When it's there.
    pub now: SystemTime,
}

/// What the time under the seek bar says: where the file is, then how
/// long it is or how long is left, as `shown` says; the time of day it
/// ends, if asked and it's still to; and the chapter it's in, for a file
/// of several.
pub(super) fn time_label(place: &Place, shown: TimeShown, chapters: &[Chapter]) -> String {
    let text = |seconds| time_text(seconds, shown.precision, place.rate);
    let mut label = match place.duration {
        Some(duration) => {
            let after = match shown.duration {
                TimeDuration::Total => text(duration),
                TimeDuration::Left => format!("−{}", text((duration - place.position).max(0.0))),
            };
            format!("{} / {after}", text(place.position))
        }
        None => text(place.position),
    };
    if let Some(ends) = shown.ends.then(|| ends_at(place)).flatten() {
        label = format!("{label} · ends {}", time::of_day(ends));
    }
    match chapter_name(chapters, place.position) {
        Some(name) => format!("{label} · {name}"),
        None => label,
    }
}

/// When the file `place` is in ends, at the speed it plays, if it's
/// still to: not when it's at its end, nor when how long it is isn't
/// known, nor past where a clock counts.
fn ends_at(place: &Place) -> Option<SystemTime> {
    let left = place.duration? - place.position;
    let wall = Duration::try_from_secs_f64(left / place.speed).ok()?;
    place.now.checked_add(wall).filter(|_| !wall.is_zero())
}

/// What the seek bar says at each point along it, from 0 to 1, of a file
/// `duration` long: the time there, as precisely as the time under it
/// shows, and the chapter it's in, while Settings mark them on it.
pub(super) fn seek_tip(
    block: &Block,
    duration: Option<f64>,
    cx: &App,
) -> Option<impl Fn(f32) -> Option<SharedString> + 'static> {
    let duration = duration?;
    let settings = cx.global::<Settings>();
    let (precision, marked) = (settings.time.precision, settings.chapter_marks);
    // The tip keeps what the file holds, so it's had again.
    let info = block.player().info();
    let rate = info
        .as_ref()
        .filter(|i| i.has_video)
        .and_then(|i| i.frame_rate);
    Some(move |at: f32| {
        let time = f64::from(at) * duration;
        let text = time_text(time, precision, rate);
        let chapter = (info.as_ref())
            .filter(|_| marked)
            .and_then(|info| chapter_name(&info.chapters, time));
        Some(match chapter {
            Some(name) => format!("{text} · {name}").into(),
            None => text.into(),
        })
    })
}

/// `seconds` to `precision`: whole seconds, milliseconds, or as timecode
/// of a video `rate` frames a second, its hours always; milliseconds for
/// frames where there's no rate.
pub(super) fn time_text(seconds: f64, precision: TimePrecision, rate: Option<f64>) -> String {
    let rate = rate.filter(|rate| rate.is_finite() && *rate > 0.0);
    match (precision, rate) {
        (TimePrecision::Seconds, _) => Seconds(seconds).to_string(),
        (TimePrecision::Frames, Some(rate)) => timecode(seconds, rate),
        _ => format!("{:.3}", Seconds(seconds)),
    }
}

/// `seconds` as timecode of a video `rate` frames a second: the frame it's
/// on in its second after its hours, minutes and seconds.
fn timecode(seconds: f64, rate: f64) -> String {
    // A frame's time lands a hair either side of where it is.
    let whole = (seconds.max(0.0) + 1e-6).floor();
    let frame = ((seconds - whole) * rate + 1e-3)
        .floor()
        .clamp(0.0, rate.ceil() - 1.0);
    format!("{:#}:{:02}", Seconds(whole), frame as u64)
}

/// How far behind its live edge a live stream plays, as its time says.
pub(super) fn behind_label(behind: f64) -> String {
    format!("−{}", Seconds(behind))
}

impl BlockControlsView {
    /// The time on the left, after a LIVE badge for a live stream: dim
    /// while it plays `behind` its live edge, and clicked, it goes live.
    /// Right-clicked, it opens the menu of how it shows, which a click
    /// anywhere else closes.
    pub(super) fn render_time(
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
        // The menu opens above the time, from its left.
        let menu = Popover::new("time-backdrop", div())
            .anchor(Corner::BottomLeft, TIME_MENU_OFFSET)
            .when(self.time_menu.is_visible(cx), |this| {
                this.menu(render_time_menu(theme, cx), self.time_menu)
            })
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.controls.time_menu.set_open(false, cx);
                cx.notify();
            }));
        render_time(live.then_some(badge), time_label)
            .relative()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.controls.time_menu.set_open(true, cx);
                    cx.notify();
                }),
            )
            .child(div().absolute().top_0().left_0().child(menu))
    }
}

/// The time on the left, after the `badge` of a live stream. Its padding is
/// inside its side of the row, which would be wider than the other by it.
fn render_time(badge: Option<impl IntoElement>, time_label: String) -> Div {
    let label = div()
        .min_w_0()
        .truncate()
        .text_xs()
        .text_figures_even()
        .child(time_label);
    let line = div().flex().items_center().gap_1().pl_1();
    div()
        .debug_selector(|| "time".into())
        .flex_1()
        .min_w_0()
        .child(line.children(badge).child(label))
}

/// The menu of how the time shows: its precision, how long the file is or
/// how long is left after it, and when it ends. A row picked sets it in
/// Settings, for every block.
fn render_time_menu(theme: &Theme, cx: &Context<BlockView>) -> AnyElement {
    let shown = cx.global::<Settings>().time;
    let precisions = fields::TIME_PRECISIONS.map(|(precision, label)| {
        let value = json!(precision);
        let id = format!("time-{}", value.as_str().unwrap_or_default());
        menu_row(id, label, shown.precision == precision, cx, move |cx| {
            set(setting::TIME_PRECISION.key.as_ref(), value.clone(), cx);
        })
    });
    let durations = fields::TIME_DURATIONS.map(|(duration, label)| {
        let value = json!(duration);
        let id = format!("time-{}", value.as_str().unwrap_or_default());
        menu_row(id, label, shown.duration == duration, cx, move |cx| {
            set(setting::TIME_DURATION.key.as_ref(), value.clone(), cx);
        })
    });
    let ends = menu_row(
        "time-ends".to_owned(),
        setting::TIME_ENDS.title.as_ref(),
        shown.ends,
        cx,
        move |cx| set(setting::TIME_ENDS.key.as_ref(), json!(!shown.ends), cx),
    );
    let section = |rows: Vec<MenuRow>, first: bool| {
        div()
            .py(menu::PADDING)
            .when(!first, |this| this.border_t_1().border_color(theme.border))
            .children(rows)
    };
    Panel::menu()
        .w(TIME_MENU_WIDTH)
        .child(section(precisions.into(), true))
        .child(section(durations.into(), false))
        .child(section(vec![ends], false))
        .into_any_element()
}

/// A row of the time's menu, checked if it's how the time shows, that
/// closes it and does `pick`.
fn menu_row(
    id: String,
    label: &'static str,
    checked: bool,
    cx: &Context<BlockView>,
    pick: impl Fn(&mut App) + 'static,
) -> MenuRow {
    MenuRow::new(SharedString::from(id), label)
        .checked(checked)
        .mx_1()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.controls.time_menu.set_open(false, cx);
            cx.notify();
            pick(cx);
        }))
}

/// Set `key` in Settings to `value`, as the Settings window does.
fn set(key: &str, value: Value, cx: &mut App) {
    let args = json!({"key": key, "value": value});
    api::dispatch(Invocation::new("app.settings.set").with_args(args), cx);
}

#[cfg(test)]
#[path = "tests/time_view_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/time_view.rs"]
mod tests;
