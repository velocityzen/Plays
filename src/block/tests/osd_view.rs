use std::time::Duration;

use gpui::prelude::*;
use gpui::{Bounds, Context, Pixels, TestAppContext, Window, div, px};

use super::{REEL_FADED, Reel, ReelRow, Roll, notes_column, reel_opacity, render_reel};
use crate::app;
use crate::testing::{find, painted};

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
            .child(notes_column().child(render_reel(&self.reel, shown)))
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
