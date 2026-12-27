use std::time::Duration;

use gpui::prelude::*;
use gpui::{Bounds, Context, Entity, Pixels, TestAppContext, VisualTestContext, Window, div, px};

use super::{Block, REEL_FADED, Reel, ReelRow, Roll, notes_column, reel_opacity, render_reel};
use crate::app;
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, find, fixture, opacity_at, painted};
use ui::motion;
use ui::theme::motion::{OSD_DURATION, QUICK};

#[test]
fn fades_the_reel_away_from_the_middle() {
    let rounded = |opacity: f32| (opacity * 100.0).round() / 100.0;
    let opacity = |distance, count| rounded(reel_opacity(distance, count, false));
    assert_eq!(opacity(0.0, 5), 1.0);
    assert_eq!(opacity(-1.0, 5), REEL_FADED);
    assert_eq!(opacity(1.0, 5), REEL_FADED);
    assert_eq!(opacity(0.5, 5), 0.7);
    assert_eq!(opacity(1.5, 5), 0.0);
    assert_eq!(opacity(-2.0, 5), 0.0);
    // Two tracks: the other one shows below only.
    assert_eq!(opacity(1.0, 2), REEL_FADED);
    assert_eq!(opacity(-1.0, 2), 0.0);
    assert_eq!(opacity(0.0, 1), 1.0);
    assert_eq!(opacity(1.0, 1), 0.0);
    // Two with ends: the other one shows above too.
    assert_eq!(rounded(reel_opacity(-1.0, 2, true)), REEL_FADED);
}

/// A block `width` wide showing `reel`, rolled to its row.
struct ReelOver {
    width: f32,
    reel: Reel,
}

impl Render for ReelOver {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let shown = Duration::from_secs(1);
        div()
            .relative()
            .w(px(self.width))
            .h(px(300.))
            .child(notes_column().child(render_reel(&self.reel, shown, QUICK)))
    }
}

fn row(label: &str, detail: Option<&str>) -> ReelRow {
    ReelRow {
        label: label.to_owned(),
        detail: detail.map(str::to_owned),
    }
}

/// The reel's bounds, and the lines drawn in it, over a block `width` wide.
fn reel_over(
    cx: &mut TestAppContext,
    width: f32,
    rows: Vec<ReelRow>,
) -> (Bounds<Pixels>, Vec<String>) {
    cx.update(app::set_up_for_tests);
    let reel = Reel::round(rows, 1, Roll::Still);
    let (_, cx) = cx.add_window_view(|_, _| ReelOver { width, reel });
    cx.run_until_parked();
    let bounds = find(cx, "reel");
    let lines = painted(cx)
        .into_iter()
        .filter(|(_, at)| bounds.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect();
    (bounds, lines)
}

const LONG: &str = "English – Commentary by the director and the cast";

#[gpui::test]
fn the_reel_is_as_wide_as_its_widest_row(cx: &mut TestAppContext) {
    let rows = vec![
        row("Off", None),
        row(LONG, Some("AAC · 5.1")),
        row("French", Some("SubRip")),
    ];
    let (reel, lines) = reel_over(cx, 1000., rows);
    assert!(lines.contains(&LONG.to_owned()), "cut short: {lines:?}");
    assert!(lines.contains(&"AAC · 5.1".to_owned()), "{lines:?}");
    assert!(reel.size.width < px(1000.), "{reel:?}");
}

#[gpui::test]
fn a_reel_of_short_rows_is_narrow(cx: &mut TestAppContext) {
    let rows = vec![row("Off", None), row("English", None), row("French", None)];
    let (reel, lines) = reel_over(cx, 1000., rows);
    assert!(lines.contains(&"English".to_owned()), "{lines:?}");
    assert!(reel.size.width < px(160.), "{reel:?}");
}

#[gpui::test]
fn a_reel_is_never_wider_than_its_block(cx: &mut TestAppContext) {
    let rows = vec![
        row("Off", None),
        row(LONG, Some("AAC · 5.1")),
        row("French", None),
    ];
    let (reel, lines) = reel_over(cx, 200., rows);
    assert!(reel.size.width <= px(200.), "{reel:?}");
    let cut = lines.iter().find(|line| line.starts_with("English"));
    assert!(cut.is_some_and(|line| line.ends_with('…')), "{lines:?}");
    assert!(lines.contains(&"AAC · 5.1".to_owned()), "{lines:?}");
}

/// The block `window` opens a file in, once it's open.
fn opened(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Entity<Block> {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx);
        })
        .unwrap();
    testing::wait_until(cx, |cx| testing::tick_and_check_started(window, 1, cx));
    window
        .read_with(cx, |player_window, _| player_window.all_blocks()[0].clone())
        .unwrap()
}

/// Where `text` is drawn, if it is.
fn drawn_at(cx: &mut VisualTestContext, text: &str) -> Option<Bounds<Pixels>> {
    testing::draw(cx);
    let drawn = painted(cx).into_iter().find(|(drawn, _)| drawn == text);
    drawn.map(|(_, at)| at)
}

/// A reel rolls to the row picked over a moment, and stops there; where
/// motion is reduced, it's there at once.
#[gpui::test]
fn a_reel_rolls_to_its_row_or_with_motion_reduced_is_there(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &mut cx);
    let mut rolls = |reduced: bool| {
        cx.update(|_, cx| motion::set_reduced(reduced, cx));
        let rows = ["Off", "English", "French"].map(|label| row(label, None));
        let reel = Reel::round(rows.into(), 1, Roll::Forward);
        block.update(&mut cx, |block, cx| block.roll_reel(reel, cx));
        let mut top = || drawn_at(&mut cx, "English").expect("the row picked").top();
        let from = top();
        cx.executor().advance_clock(QUICK);
        let mut top = || drawn_at(&mut cx, "English").expect("the row picked").top();
        from - top()
    };
    let rolled = rolls(false);
    assert!(rolled > px(10.), "up a row: {rolled:?}");
    assert_eq!(rolls(true), px(0.), "there at once");
}

/// A note fades as it ends; where motion is reduced, it's all there till
/// it goes.
#[gpui::test]
fn a_note_fades_as_it_ends_or_with_motion_reduced_goes_at_once(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let block = opened(window, &mut cx);
    let mut near_its_end = |reduced: bool| {
        cx.update(|_, cx| motion::set_reduced(reduced, cx));
        block.update(&mut cx, |block, cx| block.note("Noted", cx));
        let note = drawn_at(&mut cx, "Noted").expect("the note").center();
        assert_eq!(opacity_at(&mut cx, note), 1., "at first");
        cx.executor().advance_clock(OSD_DURATION - QUICK / 4);
        let shown = opacity_at(&mut cx, note);
        cx.executor().advance_clock(QUICK);
        assert_eq!(drawn_at(&mut cx, "Noted"), None, "gone");
        shown
    };
    let faded = near_its_end(false);
    assert!((faded - 0.25).abs() < 0.01, "{faded}: a quarter left");
    assert_eq!(near_its_end(true), 1.);
}
