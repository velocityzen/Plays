use super::*;

/// A moment `millis` after `start`.
fn after(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

#[test]
fn only_the_panel_plays_by_itself() {
    // The modes that macOS gives: the panel, and the panel on the full screen.
    for mode in [5, 3] {
        assert!(plays_by_itself(Some(mode), 640.0), "mode {mode}");
        assert!(plays_by_itself(Some(mode), 100.0), "mode {mode}");
    }
    // A view in an app, a small view, and modes that are not known.
    for mode in [0, 1, 2, 4, -1] {
        assert!(!plays_by_itself(Some(mode), 640.0), "mode {mode}");
    }
}

#[test]
fn the_width_decides_if_the_mode_is_not_known() {
    assert!(plays_by_itself(None, PANEL_WIDTH));
    assert!(!plays_by_itself(None, PANEL_WIDTH - 1.0));
    assert!(!plays_by_itself(None, 0.0));
}

#[test]
fn the_controls_leave_a_video_that_plays() {
    let start = Instant::now();
    let fade = Fade::new(start);
    assert!(fade.is_shown(true, start));
    assert!(fade.is_shown(true, after(start, 1999)));
    assert!(!fade.is_shown(true, after(start, 2000)));
}

#[test]
fn the_controls_stay_on_a_paused_video() {
    let start = Instant::now();
    assert!(Fade::new(start).is_shown(false, after(start, 60_000)));
}

#[test]
fn the_pointer_brings_the_controls_back() {
    let start = Instant::now();
    let mut fade = Fade::new(start);
    fade.pointer_moved(Pointer::Elsewhere, after(start, 5000));
    assert!(fade.is_shown(true, after(start, 6999)));
    assert!(!fade.is_shown(true, after(start, 7000)));

    // Over the controls, it may rest.
    fade.pointer_moved(Pointer::Controls, after(start, 8000));
    assert!(fade.is_shown(true, after(start, 60_000)));
    fade.pointer_left();
    assert!(!fade.is_shown(true, after(start, 60_000)));
}

#[test]
fn a_time_before_the_last_move_shows_the_controls() {
    let start = Instant::now();
    let mut fade = Fade::new(start);
    fade.pointer_moved(Pointer::Elsewhere, after(start, 5000));
    assert!(fade.is_shown(true, start));
}
