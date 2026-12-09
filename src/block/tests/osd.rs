use super::*;
use crate::ui;

fn reel(count: usize, at: usize, ends: bool) -> Reel {
    let rows = (0..count)
        .map(|row| ReelRow::named(row.to_string()))
        .collect();
    if ends {
        Reel::ended(rows, at, Roll::Still)
    } else {
        Reel::round(rows, at, Roll::Still)
    }
}

fn label(reel: &Reel, offset: isize) -> Option<&str> {
    reel.row(offset).map(|row| row.label.as_str())
}

/// A reel goes round from its last row to its first, and back.
#[test]
fn a_reel_goes_round() {
    let round = reel(4, 0, false);
    assert_eq!(label(&round, 0), Some("0"));
    assert_eq!(label(&round, -1), Some("3"));
    assert_eq!(label(&round, -2), Some("2"));
    assert_eq!(label(&round, 5), Some("1"));
    assert_eq!(label(&reel(0, 0, false), 1), None);
}

/// One with ends has nothing past them.
#[test]
fn a_reel_with_ends_stops_at_them() {
    let first = reel(4, 0, true);
    assert_eq!(label(&first, 0), Some("0"));
    assert_eq!(label(&first, -1), None);
    assert_eq!(label(&first, 1), Some("1"));
    let last = reel(4, 3, true);
    assert_eq!(label(&last, 1), None);
    assert_eq!(label(&last, -2), Some("1"));
}

#[test]
fn rolls_back_or_on() {
    assert_eq!(Roll::going(true), Roll::Back);
    assert_eq!(Roll::going(false), Roll::Forward);
}

/// The block `window` opens `name` in, once it's open.
fn opened(
    window: crate::player_window::PlayerWindowHandle,
    name: &str,
    cx: &mut gpui::VisualTestContext,
) -> gpui::Entity<Block> {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(vec![crate::testing::fixture(name)], cx)
        })
        .unwrap();
    let started = crate::testing::wait_until(cx, |cx| crate::testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    window
        .read_with(cx, |player_window, _| player_window.players()[0].clone())
        .unwrap()
}

/// A line of text goes once it's shown a moment, as the block ticks; a
/// reel, shown longer to roll, is kept past that, fading as its view
/// shows it, then goes too.
#[gpui::test]
fn a_note_goes_once_shown_as_long_as_it_lasts(cx: &mut gpui::TestAppContext) {
    use crate::ui::theme::motion::{OSD_DURATION, REEL_DURATION};

    let (window, mut cx) = crate::testing::start(cx);
    let block = opened(window, "clip.mp4", &mut cx);
    let text = || Osd::Text("Volume: 50%".into());
    let rolled = || Osd::Reel(reel(3, 1, false));
    let mut kept = |osd: Osd, after: Duration| {
        block.update(&mut cx, |block, cx| block.osd = Some((osd, ui::now(cx))));
        cx.executor().advance_clock(after);
        block.update(&mut cx, |block, cx| {
            block.let_go_of_shown_note(ui::now(cx));
            block.osd.is_some()
        })
    };
    let (moment, longer) = (Duration::from_millis(100), Duration::from_millis(300));
    assert!(kept(text(), OSD_DURATION - moment), "text shown a moment");
    assert!(!kept(text(), OSD_DURATION + moment), "then gone");
    assert!(kept(rolled(), OSD_DURATION + longer), "a reel kept longer");
    assert!(
        kept(rolled(), REEL_DURATION - moment),
        "as long as it lasts"
    );
    assert!(!kept(rolled(), REEL_DURATION + moment), "then gone");
    assert_eq!(text().lasts(), OSD_DURATION);
    assert_eq!(rolled().lasts(), REEL_DURATION);
}

/// As the block draws on, a reel a shortcut rolled stays past a line of
/// text's time, till it's shown its own, then goes; a line of text goes at
/// its own. The block goes by the window's clock, which only the test moves.
#[gpui::test]
fn the_block_lets_a_note_go_as_it_draws_once_its_time_is_up(cx: &mut gpui::TestAppContext) {
    use crate::ui::theme::motion::{OSD_DURATION, REEL_DURATION};

    let (window, mut cx) = crate::testing::start(cx);
    let block = opened(window, "clip.mp4", &mut cx);
    let moment = Duration::from_millis(100);
    let drawn_after = |after: Duration, cx: &mut gpui::VisualTestContext| {
        cx.executor().advance_clock(after);
        assert!(crate::testing::shows(cx, "block-0"));
        block.read_with(cx, |block, _| (block.noted(), block.reels()))
    };

    block.update(&mut cx, |block, cx| block.roll_reel(reel(3, 1, false), cx));
    assert!(drawn_after(Duration::ZERO, &mut cx).1, "rolled");
    assert!(
        drawn_after(OSD_DURATION + moment, &mut cx).1,
        "past a line's time"
    );
    let to_its_own = REEL_DURATION - OSD_DURATION - moment * 2;
    assert!(
        drawn_after(to_its_own, &mut cx).1,
        "a moment short of its own"
    );
    assert!(!drawn_after(moment * 2, &mut cx).1, "then gone");

    let said = || Some("Volume: 50%".to_owned());
    block.update(&mut cx, |block, cx| block.note("Volume: 50%", cx));
    assert_eq!(drawn_after(OSD_DURATION - moment, &mut cx).0, said());
    assert_eq!(drawn_after(moment * 2, &mut cx).0, None, "gone at its time");
}
