use super::*;

/// The window's size asked for.
const ASKED: (f64, f64) = (1600.0, 900.0);

/// The window's frame, `width` × `height`, where it's put.
fn frame(width: f64, height: f64) -> Option<Rect> {
    Some(Rect {
        x: AT.0,
        y: AT.1,
        width,
        height,
    })
}

#[test]
fn a_placement_that_fails_says_why_not_the_size_it_left() {
    // As with the screen locked: the window stays as the player opened it.
    let failed = Err("AXSize couldn't be set (-25205)".to_owned());
    let why = unplaced(failed, frame(1556.0, 876.0), ASKED, || true);
    assert_eq!(
        why.map(|why| why.said(ASKED)).as_deref(),
        Some(
            "the player's window couldn't be put in front at 1600×900: it couldn't be placed: \
             AXSize couldn't be set (-25205)"
        )
    );
}

#[test]
fn a_window_placed_but_sized_by_the_player_says_its_size() {
    let why = unplaced(Ok(()), frame(1556.0, 876.0), ASKED, || true);
    assert_eq!(
        why.map(|why| why.said(ASKED)).as_deref(),
        Some(
            "the player's window couldn't be put in front at 1600×900 (it's 1556×876): is the \
             screen big enough?"
        )
    );
}

#[test]
fn a_window_as_big_as_asked_and_in_front_is_placed_whatever_placing_it_said() {
    assert_eq!(unplaced(Ok(()), frame(1600.0, 900.0), ASKED, || true), None);
    assert_eq!(
        unplaced(Ok(()), frame(1600.6, 899.4), ASKED, || true),
        None,
        "within a point"
    );
    let failed = Err("AXPosition couldn't be set (-25200)".to_owned());
    assert_eq!(unplaced(failed, frame(1600.0, 900.0), ASKED, || true), None);
}

#[test]
fn a_window_gone_or_behind_says_so() {
    assert_eq!(unplaced(Ok(()), None, ASKED, || true), Some(Unplaced::Gone));
    let failed = Err("it has no window".to_owned());
    assert_eq!(unplaced(failed, None, ASKED, || true), Some(Unplaced::Gone));
    let behind = unplaced(Ok(()), frame(1600.0, 900.0), ASKED, || false);
    assert_eq!(
        behind.map(|why| why.said(ASKED)).as_deref(),
        Some("the player's window couldn't be put in front at 1600×900: it isn't in front")
    );
    assert_eq!(
        Unplaced::Gone.said(ASKED),
        "the player's window couldn't be put in front at 1600×900: it went"
    );
}
