use gpui::{
    Bounds, Entity, Pixels, ScrollDelta, ScrollWheelEvent, SharedString, TestAppContext,
    VisualTestContext, point, px, size,
};

use super::*;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::TOOLBAR_SPACE;
use crate::settings::{PanelLook, Save, Settings};
use crate::testing::{self, find, fixture};
use crate::ui::theme::panel;

/// A block playing a clip, its console showing.
fn console_on(cx: &mut TestAppContext) -> (VisualTestContext, PlayerWindowHandle, Entity<Block>) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-languages.mkv")], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    block.update(&mut cx, |view, cx| view.turn_console(|_| true, cx));
    (cx, window, block)
}

/// What the console's lines are about, top to bottom, for a file with
/// video and sound.
const LABELS: [&str; 11] = [
    "File", "Format", "Time", "Read", "Video", "Decoder", "Shown", "Queued", "Audio", "Output",
    "Delay",
];

/// A line of the console as drawn: its label, where, what's beside it and
/// where.
struct Drawn {
    label: &'static str,
    at: Bounds<Pixels>,
    value: SharedString,
    value_at: Bounds<Pixels>,
}

/// The console's lines as drawn, its labels' order, whether showing or
/// scrolled out of sight.
fn drawn(cx: &mut VisualTestContext, console: Bounds<Pixels>) -> Vec<Drawn> {
    let painted = testing::painted(cx);
    let within = |bounds: &Bounds<Pixels>| {
        console.left() <= bounds.left() && bounds.left() < console.right()
    };
    LABELS
        .iter()
        .map(|&label| {
            let (_, at) = painted
                .iter()
                .find(|(text, at)| text == label && within(at))
                .unwrap_or_else(|| panic!("{label:?} isn't drawn"));
            let (value, value_at) = painted
                .iter()
                .find(|(_, beside)| {
                    within(beside) && beside.top() == at.top() && beside.left() > at.right()
                })
                .unwrap_or_else(|| panic!("nothing is drawn beside {label:?}"));
            Drawn {
                label,
                at: *at,
                value: value.clone(),
                value_at: *value_at,
            }
        })
        .collect()
}

#[gpui::test]
fn the_console_draws_each_value_beside_its_label_wrapped_only_where_narrow(
    cx: &mut TestAppContext,
) {
    let (mut cx, _, _) = console_on(cx);
    for (width, height) in [(900., 700.), (300., 220.), (200., 160.)] {
        cx.simulate_resize(size(px(width), px(height)));
        let console = find(&mut cx, "console");
        let lines = drawn(&mut cx, console);
        assert!(
            lines.is_sorted_by(|a, b| a.at.top() < b.at.top()),
            "{width}×{height}: in order"
        );
        for Drawn {
            label,
            at,
            value,
            value_at,
        } in &lines
        {
            let padding = at.left() - console.left();
            let room = console.right() - padding - value_at.left();
            assert!(
                value_at.left() >= at.left() + LABEL_WIDTH,
                "{width}×{height}: {label:?}'s value is past its labels' column"
            );
            assert!(
                value_at.size.width > px(0.) && value_at.right() <= console.right() - padding,
                "{width}×{height}: {label:?}'s value {value:?} is drawn within, at {value_at:?} in {console:?}"
            );
            // Monospaced: each letter as wide as the label's.
            let letter = at.size.width / label.chars().count() as f32;
            let whole = letter * value.chars().count() as f32;
            let rows = (value_at.size.height / at.size.height).round();
            if whole <= room {
                assert_eq!(rows, 1., "{width}×{height}: {value:?} fits on a line");
            } else {
                // Wrapped at spaces, so no more than twice the rows it
                // would take filled.
                let filled = (whole / room).ceil();
                assert!(
                    rows > 1. && rows <= filled * 2.,
                    "{width}×{height}: {value:?} wraps in {rows} rows of {room:?}"
                );
            }
        }
        if width == 900. {
            let last = lines.last().unwrap();
            assert!(
                last.value_at.bottom() <= console.bottom(),
                "every line shows where it's tall enough"
            );
        }
    }
}

#[gpui::test]
fn a_console_too_short_for_its_lines_scrolls_to_them(cx: &mut TestAppContext) {
    let (mut cx, _, _) = console_on(cx);
    cx.simulate_resize(size(px(300.), px(220.)));
    let console = find(&mut cx, "console");
    let delay = |cx: &mut VisualTestContext| drawn(cx, console).last().unwrap().at;
    assert!(
        delay(&mut cx).bottom() > console.bottom(),
        "the last is out of sight"
    );
    cx.simulate_event(ScrollWheelEvent {
        position: console.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-1000.))),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
    let last = delay(&mut cx);
    assert!(
        console.top() <= last.top() && last.bottom() <= console.bottom(),
        "and scrolled to: {last:?} in {console:?}"
    );
}

#[gpui::test]
fn the_console_stays_within_its_block_above_the_controls(cx: &mut TestAppContext) {
    let (mut cx, window, block) = console_on(cx);
    let view = testing::view_of(window, &block, &cx);
    let clearance = view.read_with(&cx, |view, cx| view.subtitle_clearance(cx));
    // Blocks so big, under the toolbar where there's one.
    for (width, height) in [(900., 700.), (300., 220.), (200., 160.)] {
        cx.simulate_resize(size(px(width), px(height) + TOOLBAR_SPACE));
        let room = find(&mut cx, "block-0");
        let console = find(&mut cx, "console");
        assert!(
            console.origin.x >= room.origin.x + panel::INSET
                && console.right() <= room.right() - panel::INSET,
            "{width}×{height}: across, {console:?} in {room:?}"
        );
        assert!(
            console.origin.y >= room.origin.y + panel::TOP
                && console.bottom() <= room.bottom() - clearance - panel::INSET,
            "{width}×{height}: down, {console:?} in {room:?}"
        );
    }
}

#[gpui::test]
fn nothing_in_its_block_cuts_the_consoles_panel_short(cx: &mut TestAppContext) {
    let (mut cx, _, _) = console_on(cx);
    for look in [
        PanelLook::Frosted,
        PanelLook::Glass,
        PanelLook::Glow,
        PanelLook::Tint,
    ] {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.panels = look));
        for (width, height) in [(900., 700.), (300., 220.), (200., 160.)] {
            cx.simulate_resize(size(px(width), px(height)));
            let block = find(&mut cx, "block-0");
            let console = find(&mut cx, "console");
            let clips = cx.update(|window, _| window.painted_backdrop_clips());
            let [_, draws, clip] = clips
                .into_iter()
                .find(|[shape, ..]| shape.contains(&console.center()))
                .unwrap_or_else(|| panic!("{look:?}: the console shows the video through it"));
            // All of it the block has room for: its halo, round its corners,
            // and its lines scrolled within it.
            let shown = draws.intersect(&block);
            assert!(
                clip.contains(&shown.origin) && clip.contains(&shown.bottom_right()),
                "{look:?}, {width}×{height}: drawn to {draws:?}, cut to {clip:?}"
            );
        }
    }
}
