use gpui::size;
use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::framing::fit;

/// How far off a place in a picture of `length` pixels may be: a tenth of a
/// pixel, or, in a picture of millions of them, a few steps of an `f32`.
fn close(length: f32) -> f32 {
    (length * f32::EPSILON * 8.).max(0.1)
}

fn number(tc: &TestCase, least: f32, most: f32) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(least).max_value(most))
}

/// A block anywhere in a window, with a picture of any shape in it.
fn a_room(tc: &TestCase) -> Room {
    let bounds = Bounds::new(
        point(px(number(tc, 0., 2000.)), px(number(tc, 0., 2000.))),
        size(px(number(tc, 50., 4000.)), px(number(tc, 50., 4000.))),
    );
    let shape = (number(tc, 16., 8000.), number(tc, 16., 8000.));
    Room {
        bounds,
        fitted: fit(bounds, shape, tc.draw(gs::booleans())),
    }
}

/// A point of the block.
fn a_point(tc: &TestCase, room: &Room) -> Point<Pixels> {
    let part = |start: Pixels, length: Pixels| start + length * number(tc, 0., 1.);
    point(
        part(room.bounds.origin.x, room.bounds.size.width),
        part(room.bounds.origin.y, room.bounds.size.height),
    )
}

/// A few zooms and moves, in any order.
fn a_zoom(tc: &TestCase, room: &Room) -> Zoom {
    let mut zoom = Zoom::default();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(8)) {
        zoom = if tc.draw(gs::booleans()) {
            zoom.by(number(tc, 0.1, 10.), a_point(tc, room), room)
        } else {
            let by = point(number(tc, -5000., 5000.), number(tc, -5000., 5000.));
            zoom.moved(by.map(px), room)
        };
    }
    zoom
}

/// The start and the length of `picture`, and those of the block, each way.
fn ways(picture: &Bounds<Pixels>, room: &Room) -> [[f32; 4]; 2] {
    let block = &room.bounds;
    [
        [
            picture.origin.x,
            picture.size.width,
            block.origin.x,
            block.size.width,
        ],
        [
            picture.origin.y,
            picture.size.height,
            block.origin.y,
            block.size.height,
        ],
    ]
    .map(|way| way.map(f32::from))
}

#[hegel::test]
fn a_zoomed_picture_covers_the_block_or_is_centered_in_it(tc: TestCase) {
    let room = a_room(&tc);
    let zoom = a_zoom(&tc, &room);
    let picture = zoom.picture(&room);
    for [start, length, from, over] in ways(&picture, &room) {
        if length <= over {
            let gaps = (start - from, from + over - (start + length));
            assert!((gaps.0 - gaps.1).abs() < close(over), "{gaps:?}");
        } else {
            assert!(start <= from + close(length), "{start} {from}");
            assert!(start + length >= from + over - close(length));
        }
    }
}

/// What the pointer is over stays under it as the picture grows, unless
/// that leaves a gap: along each way in which the picture covers the block
/// before and after with room to spare.
#[hegel::test]
fn what_is_under_the_pointer_stays_there_as_it_grows(tc: TestCase) {
    let room = a_room(&tc);
    let zoom = a_zoom(&tc, &room);
    let at = a_point(&tc, &room);
    let next = zoom.by(number(&tc, 1., 4.), at, &room);
    let (before, after) = (zoom.picture(&room), next.picture(&room));
    let at = [at.x, at.y].map(f32::from);
    for ((before, after), at) in ways(&before, &room)
        .into_iter()
        .zip(ways(&after, &room))
        .zip(at)
    {
        let [start, length, _, over] = before;
        // It grows from the edges, so one that covers the block still does.
        if length >= over {
            let part = (at - start) / length;
            let now = after[0] + after[1] * part;
            assert!((now - at).abs() < close(after[1]), "{at} is at {now}");
        }
    }
}

#[hegel::test]
fn it_never_zooms_further_than_it_may_nor_keeps_a_place_that_is_not_seen(tc: TestCase) {
    let room = a_room(&tc);
    let zoom = a_zoom(&tc, &room);
    assert!((MIN_ZOOM..=MAX_ZOOM).contains(&zoom.scale()));
    // Moved by nothing, it is where it is shown.
    let still = zoom.moved(Point::default(), &room).picture(&room);
    let picture = zoom.picture(&room);
    assert_eq!(still.size, picture.size);
    for (still, picture) in ways(&still, &room).into_iter().zip(ways(&picture, &room)) {
        assert!((still[0] - picture[0]).abs() < close(picture[1]));
    }
}
