use gpui::{Bounds, point, px, size};

use super::*;

pub(super) fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

pub(super) fn screen(screen: u32, bounds: Bounds<Pixels>) -> Area {
    Area { screen, bounds }
}

#[test]
fn an_output_is_where_gpui_has_it_once_its_place_and_size_are_said() {
    assert_eq!(bounds(None, Some((1920, 1080)), 1), None, "no place yet");
    assert_eq!(bounds(Some((0, 0)), None, 1), None, "no size yet");
    assert_eq!(
        bounds(Some((1920, 0)), Some((1920, 1080)), 1),
        Some(at(1920., 0., 1920., 1080.))
    );
    assert_eq!(
        bounds(Some((3840, 0)), Some((3840, 2160)), 2),
        Some(at(1920., 0., 1920., 1080.)),
        "its scale divides both, as gpui's do"
    );
}

#[test]
fn a_connection_that_cant_be_made_is_tried_again_less_often_each_time() {
    let waits: Vec<u64> = (1..=8).map(|failed| wait_after(failed).as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60], "a minute at most");
    assert_eq!(wait_after(u32::MAX), MOST_WAIT);
}

#[test]
fn each_screen_is_covered_on_the_output_at_its_bounds() {
    let (left, right, far) = (
        at(0., 0., 1920., 1080.),
        at(1920., 0., 1920., 1080.),
        at(3840., 0., 1280., 1024.),
    );
    let outputs = [(31, left), (32, right), (33, far)];
    assert!(outputs_of(&[], &outputs).is_empty(), "nothing to cover");
    assert_eq!(
        outputs_of(&[screen(2, right), screen(3, far)], &outputs),
        [(32, screen(2, right)), (33, screen(3, far))]
    );
    assert!(
        outputs_of(&[screen(9, at(0., 0., 800., 600.))], &outputs).is_empty(),
        "a screen at no output's bounds"
    );

    // Two outputs mirroring one place: each a screen of its own.
    let mirrored = [(31, left), (32, left), (33, right)];
    assert_eq!(
        outputs_of(&[screen(2, left), screen(3, right)], &mirrored),
        [(33, screen(3, right))],
        "the other mirror shows the window full screen"
    );
    assert_eq!(
        outputs_of(&[screen(1, left), screen(2, left)], &mirrored),
        [(31, screen(1, left)), (32, screen(2, left))],
        "both mirrors are covered"
    );
}

#[test]
fn the_mouse_is_on_the_screen_whose_cover_it_was_last_over() {
    let right = screen(2, at(1920., 0., 1920., 1080.));
    let far = screen(3, at(3840., 0., 1280., 1024.));
    let covered = |screen: u32| screen != 2;
    let mut sight = Sight::default();
    assert_eq!(sight.mouse(covered), None, "not seen yet");

    sight.entered(right.clone(), (10., 20.));
    let mouse = sight.mouse(covered).unwrap();
    assert_eq!(
        mouse.spot,
        Spot {
            screen: 2,
            at: None
        }
    );
    assert_eq!(mouse.at, (1930., 20.), "on the whole desktop");
    assert!(!mouse.busy);

    sight.moved((15., 20.));
    assert_eq!(sight.mouse(covered).unwrap().at, (1935., 20.), "moved");

    sight.entered(far.clone(), (100., 100.));
    let mouse = sight.mouse(covered).unwrap();
    assert_eq!(mouse.spot.screen, 3);
    assert_eq!(
        mouse.at,
        (1935., 20.),
        "a cover put up under it isn't the mouse moving"
    );

    sight.pressed(true);
    assert!(sight.mouse(covered).unwrap().busy, "a button down");
    sight.left();
    assert!(!sight.mouse(covered).unwrap().busy, "let go elsewhere");

    sight.rested(false);
    assert!(
        !sight.mouse(covered).unwrap().busy,
        "input on its screen's cover is the cover's to see"
    );
    sight.entered(right, (0., 0.));
    assert!(
        sight.mouse(covered).unwrap().busy,
        "its screen's cover gone, input that hasn't rested"
    );
    sight.rested(true);
    assert!(!sight.mouse(covered).unwrap().busy, "rested");
}
