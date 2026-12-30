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

/// The moves of a preview that is `place`, with a window of these levels.
fn moves(mut place: Place, levels: &[isize]) -> Vec<Move> {
    let mut moves = Vec::new();
    for &level in levels {
        let (next, moved) = place.at_level(level);
        place = next;
        moves.extend(moved);
    }
    moves
}

#[test]
fn a_preview_leaves_the_panel_with_its_level() {
    assert_eq!(moves(Place::Shown, &[0, 9, 9, 0, 0]), [Move::In, Move::Out]);
    // The panel on the full screen.
    assert_eq!(moves(Place::Shown, &[19, 19, 0]), [Move::In, Move::Out]);
}

#[test]
fn a_preview_comes_back_into_the_panel() {
    let there_and_back = [Move::In, Move::Out, Move::In];
    assert_eq!(moves(Place::Shown, &[9, 0, 0, 9]), there_and_back);
}

#[test]
fn a_preview_that_the_panel_never_had_does_not_move() {
    // The user moved on before it was there, or it is in a window of an app.
    assert_eq!(moves(Place::Shown, &[0, 0, 0]), []);
    // Prepared in advance.
    assert_eq!(moves(Place::Away, &[0, 9, 0]), []);
}

#[test]
fn a_preview_that_the_panel_left_is_not_shown() {
    let shown = [Place::Away, Place::Shown, Place::Panel, Place::Left].map(Place::is_shown);
    assert_eq!(shown, [false, true, true, false]);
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
fn the_controls_stay_while_a_menu_is_open() {
    let start = Instant::now();
    let mut fade = Fade::new(start);
    fade.pointer_moved(Pointer::Controls, start);
    fade.menu_opened();
    // The menu is over the picture, or outside the preview.
    fade.pointer_moved(Pointer::Elsewhere, after(start, 100));
    fade.pointer_left();
    assert!(fade.is_shown(true, after(start, 60_000)));

    fade.menu_closed(after(start, 60_000));
    assert!(fade.is_shown(true, after(start, 61_999)));
    assert!(!fade.is_shown(true, after(start, 62_000)));
}

#[test]
fn a_time_before_the_last_move_shows_the_controls() {
    let start = Instant::now();
    let mut fade = Fade::new(start);
    fade.pointer_moved(Pointer::Elsewhere, after(start, 5000));
    assert!(fade.is_shown(true, start));
}

#[test]
fn the_volume_opens_and_closes_with_its_button() {
    let start = Instant::now();
    let mut fade = Fade::new(start);
    fade.pointer_moved(Pointer::Controls, start);
    assert!(!fade.is_volume_shown(start));
    fade.toggle_volume(after(start, 100));
    // The pointer is on the slider, and does not move.
    assert!(fade.is_volume_shown(after(start, 60_000)));
    fade.toggle_volume(after(start, 60_000));
    assert!(!fade.is_volume_shown(after(start, 60_000)));
}

#[test]
fn the_volume_closes_a_short_time_after_the_pointer_left() {
    let start = Instant::now();
    let mut fade = Fade::new(start);
    fade.pointer_moved(Pointer::Controls, start);
    fade.toggle_volume(start);
    fade.pointer_moved(Pointer::Elsewhere, after(start, 1000));
    assert!(fade.is_volume_shown(after(start, 2999)));
    assert!(!fade.is_volume_shown(after(start, 3000)));
    // A paused video keeps its controls, but not the volume.
    assert!(fade.is_shown(false, after(start, 3000)));

    // It does not come back with the pointer, only with its button.
    fade.pointer_moved(Pointer::Controls, after(start, 4000));
    assert!(!fade.is_volume_shown(after(start, 4000)));
    fade.toggle_volume(after(start, 4000));
    assert!(fade.is_volume_shown(after(start, 4000)));
}

#[test]
fn the_volume_opens_without_a_pointer() {
    let start = Instant::now();
    let mut fade = Fade::new(start);
    fade.toggle_volume(after(start, 60_000));
    assert!(fade.is_volume_shown(after(start, 61_999)));
    fade.volume_changed(after(start, 61_000));
    assert!(fade.is_volume_shown(after(start, 62_999)));
    assert!(!fade.is_volume_shown(after(start, 63_000)));
}

#[test]
fn a_menu_and_a_click_on_the_picture_close_the_volume() {
    let start = Instant::now();
    let mut fade = Fade::new(start);
    fade.toggle_volume(start);
    fade.menu_opened();
    assert!(!fade.is_volume_shown(start));
    fade.menu_closed(start);
    assert!(!fade.is_volume_shown(start));

    fade.toggle_volume(start);
    fade.close_volume();
    assert!(!fade.is_volume_shown(start));
}
