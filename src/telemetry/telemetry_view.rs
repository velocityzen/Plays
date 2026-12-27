//! The telemetry window.
//!
//! It reads the state of the app again after each `REFRESH`, and shows it
//! under headings, with the graphs beside the numbers. Only one can be open.

use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Global, SharedString, Task, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions, div,
};

use super::graph_view::graph;
use super::history::History;
use super::process;
use super::telemetry::{Facts, Kept, Line, Section, read, sections};
use crate::folded;
use crate::player_window::float_with_players;
use crate::screens;
use ui::APP_ID;
use ui::components::{FormGroup, FormRow, Sizable};
use ui::frame::{framed, title_bar};
use ui::theme::Theme;
use ui::theme::telemetry::{REFRESH, WINDOW_MIN_SIZE, WINDOW_SIZE};
use ui::theme::text::TextStyle;

const TITLE: &str = "Telemetry";

/// The content of the telemetry window.
pub struct TelemetryView {
    /// The facts read last, and the graphs of those kept.
    facts: Option<Facts>,
    kept: [History; Kept::ALL.len()],
    /// When it read the facts last, which the graphs end at.
    read: Instant,
    /// Reads the facts again every `REFRESH`.
    _refresh: Task<()>,
}

/// The telemetry window, while it's open.
struct TelemetryWindow(WindowHandle<TelemetryView>);
impl Global for TelemetryWindow {}

/// The telemetry window, if it's open.
fn open(cx: &App) -> Option<WindowHandle<TelemetryView>> {
    let handle = cx.try_global::<TelemetryWindow>()?.0;
    cx.windows()
        .iter()
        .any(|window| window.window_id() == handle.window_id())
        .then_some(handle)
}

/// Returns `true` if the telemetry window is open.
pub fn is_open(cx: &App) -> bool {
    open(cx).is_some()
}

/// Opens or closes the telemetry window.
///
/// `turn` gets whether the window is open, and returns whether it must be
/// open. If it is open and must stay open, it comes to the front.
pub fn turn_window(turn: impl FnOnce(bool) -> bool, cx: &mut App) {
    let open = open(cx);
    match (open, turn(open.is_some())) {
        (Some(handle), true) => {
            handle
                .update(cx, |_, window, _| window.activate_window())
                .ok();
        }
        (Some(handle), false) => {
            handle
                .update(cx, |_, window, _| window.remove_window())
                .ok();
            cx.remove_global::<TelemetryWindow>();
        }
        (None, true) => match TelemetryView::open_window(cx) {
            Ok(handle) => cx.set_global(TelemetryWindow(handle)),
            Err(err) => log::error!("could not open the telemetry window: {err:#}"),
        },
        (None, false) => {}
    }
}

impl TelemetryView {
    /// Open it on the screen in use, floating as the player windows do.
    fn open_window(cx: &mut App) -> anyhow::Result<WindowHandle<Self>> {
        let screen = screens::in_use(cx);
        let handle = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    screen,
                    WINDOW_SIZE,
                    cx,
                ))),
                display_id: screen,
                // The system's own title bar, as the console window has,
                // which nothing scrolls under.
                titlebar: Some(TitlebarOptions {
                    title: Some(TITLE.into()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                window_min_size: Some(WINDOW_MIN_SIZE),
                app_id: Some(APP_ID.into()),
                // Keys stay with the video; Ctrl-` there closes it again.
                focus: false,
                ..Default::default()
            },
            |_, cx| cx.new(Self::new),
        )?;
        float_with_players(cx);
        Ok(handle)
    }

    fn new(cx: &mut Context<Self>) -> Self {
        let refresh = cx.spawn(async move |this, cx| {
            let mut before: Option<process::Usage> = None;
            loop {
                // Listing the processes takes a while: off the UI thread.
                let usage = cx
                    .background_executor()
                    .spawn(async { process::now() })
                    .await;
                let read = this.update(cx, |view, cx| {
                    view.take(usage, before.as_ref(), cx);
                    cx.notify();
                });
                if read.is_err() {
                    break;
                }
                before = Some(usage);
                cx.background_executor().timer(REFRESH).await;
            }
        });
        Self {
            facts: None,
            kept: Default::default(),
            read: Instant::now(),
            _refresh: refresh,
        }
    }

    /// Read the app's facts, with the process's `usage` and the usage
    /// read before it, and keep the numbers graphed.
    fn take(&mut self, usage: process::Usage, before: Option<&process::Usage>, cx: &App) {
        let facts = read(usage, before, cx);
        for kept in Kept::ALL {
            if let Some(value) = facts.kept(kept) {
                self.kept[kept as usize].note(usage.at, value);
            }
        }
        self.read = usage.at;
        self.facts = Some(facts);
    }
}

impl Render for TelemetryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let groups: Vec<FormGroup> = self
            .facts
            .as_ref()
            .map(sections)
            .unwrap_or_default()
            .into_iter()
            .map(|section| self.group(section, &theme, cx))
            .collect();
        let body = div()
            .id("telemetry")
            .debug_selector(|| "telemetry".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .p_3()
            .children(groups);
        let bar = title_bar(Some(TITLE.into()), true, window);
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .children(bar)
            .child(body);
        framed(root, true, window, &theme)
    }
}

impl TelemetryView {
    /// A section's lines on a card under its heading, each number kept
    /// with its peak and its graph; folded to its heading as it was left.
    fn group(&self, section: Section, theme: &Theme, cx: &mut App) -> FormGroup {
        let rows = section.lines.into_iter().map(|line| self.row(line, theme));
        folded::TELEMETRY
            .group(section.title, cx)
            .small()
            .children(rows)
    }

    fn row(&self, line: Line, theme: &Theme) -> FormRow {
        let kept = line.kept.map(|kept| &self.kept[kept as usize]);
        let peak = kept
            .and_then(History::peak)
            .zip(line.kept)
            .map(|(peak, kept)| format!("peak {}", kept.shown(peak)));
        let value = div()
            .flex()
            .items_center()
            .gap_3()
            .text_xs()
            .text_figures_even()
            .child(SharedString::from(line.value))
            .children(kept.map(|kept| graph(kept, self.read, theme)));
        FormRow::new(line.label, value).small().hint(peak)
    }
}

#[cfg(test)]
#[path = "tests/telemetry_view.rs"]
mod tests;
