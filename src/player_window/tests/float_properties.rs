use gpui::{Bounds, Pixels, ResizeEdge, Size, point, px, size};
use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// How far off a side may be, in points, for what `f32` keeps of it.
const OFF: Pixels = px(0.1);

fn draw(tc: &TestCase, least: f64, most: f64) -> f64 {
    tc.draw(gs::floats::<f64>().min_value(least).max_value(most))
}

fn points(tc: &TestCase, least: f64, most: f64) -> Pixels {
    px(draw(tc, least, most) as f32)
}

/// A window as big as they get, no smaller than its least.
fn room(tc: &TestCase) -> Size<Pixels> {
    size(points(tc, 480., 8000.), points(tc, 320., 5000.))
}

fn frame(tc: &TestCase) -> Frame {
    let percent = || draw(tc, 0., 100.);
    Frame {
        x: percent(),
        y: percent(),
        width: percent(),
        height: tc.draw(gs::booleans()).then(percent),
    }
}

/// Pictures from a strip up to a strip across.
fn shape(tc: &TestCase) -> f32 {
    draw(tc, 0.05, 20.) as f32
}

fn near(a: Pixels, b: Pixels) -> bool {
    (a - b).abs() <= OFF
}

/// It's in the window, big enough for its buttons, and in its picture's
/// shape unless it's told how high to be.
#[track_caller]
fn holds(frame: Frame, shape: f32, room: Size<Pixels>) -> Bounds<Pixels> {
    let at = frame.bounds(shape, room);
    assert!(
        at.left() >= -OFF && at.top() >= -OFF,
        "{frame:?} at {at:?} in {room:?}"
    );
    assert!(
        at.right() <= room.width + OFF && at.bottom() <= room.height + OFF,
        "{frame:?} at {at:?} in {room:?}"
    );
    assert!(
        at.size.width >= MIN_SIZE.width - OFF && at.size.height >= MIN_SIZE.height - OFF,
        "{frame:?} at {at:?} in {room:?}"
    );
    if frame.height.is_none() {
        let wide = at.size.height * shape.clamp(0.5, 5.);
        assert!((at.size.width - wide).abs() <= px(1.), "{at:?} for {shape}");
    }
    at
}

/// Wherever one floats, and however its window's resized, all of it shows,
/// as big as its buttons need at least, and one at an edge stays there.
#[hegel::test(test_cases = 300)]
fn all_of_it_shows_in_a_window_of_any_size(tc: TestCase) {
    let (frame, shape) = (frame(&tc), shape(&tc));
    for room in [room(&tc), room(&tc)] {
        holds(frame, shape, room);
        let corner = Frame {
            x: 100.,
            y: 100.,
            ..frame
        };
        let at = holds(corner, shape, room);
        assert!(near(at.right(), room.width) && near(at.bottom(), room.height));
    }
}

/// Dragged anywhere, in the window or out, it's there as far as the window
/// goes, as big as it was.
#[hegel::test(test_cases = 300)]
fn dragged_it_goes_where_the_mouse_does_as_far_as_the_window_goes(tc: TestCase) {
    let (frame, shape, room) = (frame(&tc), shape(&tc), room(&tc));
    let was = frame.bounds(shape, room);
    let to = point(points(&tc, -9000., 9000.), points(&tc, -9000., 9000.));
    let at = holds(frame.moved_to(to, shape, room), shape, room);
    assert_eq!(at.size, was.size);
    let free = size(room.width - was.size.width, room.height - was.size.height);
    let want = |to: Pixels, free: Pixels| to.min(free).max(Pixels::ZERO);
    // With under half a point beside it, it stays.
    if free.width >= px(1.) {
        assert!(near(at.left(), want(to.x, free.width)), "{at:?}");
    }
    if free.height >= px(1.) {
        assert!(near(at.top(), want(to.y, free.height)), "{at:?}");
    }
}

/// Any edge or corner pulled anywhere: what's across from it stays, and it
/// holds. Pulled nowhere, nothing moves.
#[hegel::test(test_cases = 500)]
fn an_edge_pulled_anywhere_moves_nothing_across_from_it(tc: TestCase) {
    let (frame, shape, room) = (frame(&tc), shape(&tc), room(&tc));
    let edges = [
        ResizeEdge::Top,
        ResizeEdge::TopRight,
        ResizeEdge::Right,
        ResizeEdge::BottomRight,
        ResizeEdge::Bottom,
        ResizeEdge::BottomLeft,
        ResizeEdge::Left,
        ResizeEdge::TopLeft,
    ];
    let edge = tc.draw(gs::sampled_from(edges.to_vec()));
    let was = holds(frame, shape, room);
    let nowhere = holds(
        frame.resized(edge, point(px(0.), px(0.)), shape, room),
        shape,
        room,
    );
    for (is, was) in [
        (nowhere.left(), was.left()),
        (nowhere.top(), was.top()),
        (nowhere.right(), was.right()),
        (nowhere.bottom(), was.bottom()),
    ] {
        assert!(near(is, was), "{nowhere:?}, pulled nowhere from {was:?}");
    }

    let by = point(points(&tc, -9000., 9000.), points(&tc, -9000., 9000.));
    let now = frame.resized(edge, by, shape, room);
    assert_eq!(now.height.is_some(), frame.height.is_some());
    let at = holds(now, shape, room);
    let (across, down) = pull(edge);
    // To a point: with no more room than that beside it, it stays as far
    // across what there is.
    let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(1.);
    if across > 0. {
        assert!(near(at.left(), was.left()), "{was:?}, {at:?}");
    } else if across < 0. {
        assert!(near(at.right(), was.right()), "{was:?}, {at:?}");
    }
    if down > 0. {
        assert!(near(at.top(), was.top()), "{was:?}, {at:?}");
    } else if down < 0. {
        assert!(near(at.bottom(), was.bottom()), "{was:?}, {at:?}");
    }
}

/// From anywhere, the keyboard has it at any edge in two presses at most,
/// and there it stays.
#[hegel::test(test_cases = 200)]
fn two_presses_take_it_to_an_edge(tc: TestCase) {
    let start = frame(&tc);
    for (toward, edge) in [
        (Toward::Left, 0.),
        (Toward::Right, 100.),
        (Toward::Up, 0.),
        (Toward::Down, 100.),
    ] {
        let mut now = start;
        let mut presses = 0;
        while let Some(next) = now.stepped(toward) {
            now = next;
            presses += 1;
            assert!(presses <= 2, "{start:?} {toward:?}");
        }
        let (along, across) = match toward {
            Toward::Left | Toward::Right => (now.x, now.y == start.y),
            _ => (now.y, now.x == start.x),
        };
        assert!((along - edge).abs() <= NEAR, "{now:?} {toward:?}");
        assert!(across, "only that way");
    }
}
