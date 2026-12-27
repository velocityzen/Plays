use gpui::{Bounds, Pixels, Point, ResizeEdge, Size, point, px, size};
use serde_json::json;

use super::*;

const ROOM: Size<Pixels> = size(px(1200.), px(800.));

/// A picture twice as wide as it's high, for whole numbers.
const WIDE: f32 = 2.;

fn frame(x: f64, y: f64, width: f64, height: Option<f64>) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn by(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

/// Whether two are within a hundredth of a point of each other.
fn about(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
    near(a.left(), b.left())
        && near(a.top(), b.top())
        && near(a.right(), b.right())
        && near(a.bottom(), b.bottom())
}

#[track_caller]
fn assert_at(frame: Frame, shape: f32, want: Bounds<Pixels>) {
    let at = frame.bounds(shape, ROOM);
    assert!(about(at, want), "{frame:?} at {at:?}, not {want:?}");
}

#[test]
fn one_is_as_far_across_the_room_beside_it_as_its_place_says() {
    let quarter = |x, y| frame(x, y, 25., None);
    assert_at(quarter(0., 0.), WIDE, rect(0., 0., 300., 150.));
    assert_at(quarter(100., 100.), WIDE, rect(900., 650., 300., 150.));
    assert_at(quarter(50., 50.), WIDE, rect(450., 325., 300., 150.));
    assert_at(quarter(10., 80.), WIDE, rect(90., 520., 300., 150.));
    // As high as told, whatever its picture.
    let told = frame(100., 0., 25., Some(50.));
    assert_at(told, WIDE, rect(900., 0., 300., 400.));
}

#[test]
fn one_in_a_corner_stays_there_as_the_window_changes_size() {
    let corner = frame(100., 100., 25., None);
    for room in [size(px(480.), px(320.)), size(px(3000.), px(1000.))] {
        let at = corner.bounds(WIDE, room);
        assert_eq!((at.right(), at.bottom()), (room.width, room.height));
    }
}

#[test]
fn one_is_never_too_small_for_its_buttons_nor_bigger_than_the_window() {
    // As small as both its width and its height let it, in its shape.
    assert_at(frame(0., 0., 1., None), WIDE, rect(0., 0., 180., 90.));
    assert_at(frame(0., 0., 1., None), 0.5, rect(0., 0., 160., 320.));
    assert_at(frame(0., 0., 0., Some(0.)), WIDE, rect(0., 0., 160., 90.));
    // As big as the window's height lets it.
    assert_at(frame(0., 0., 100., None), 1., rect(0., 0., 800., 800.));
    assert_at(
        frame(0., 0., 100., Some(100.)),
        WIDE,
        rect(0., 0., 1200., 800.),
    );
    // A window smaller than the least: all of it.
    let tiny = size(px(100.), px(50.));
    let at = frame(50., 50., 10., Some(10.)).bounds(WIDE, tiny);
    assert_eq!(at, rect(0., 0., 100., 50.));
}

#[test]
fn one_of_a_picture_like_a_strip_shows_with_bars() {
    let tall = frame(0., 0., 25., None).bounds(0.01, ROOM);
    assert_eq!(tall.size.width / tall.size.height, 0.5);
    let flat = frame(0., 0., 50., None).bounds(100., ROOM);
    assert_eq!(flat.size.width / flat.size.height, 5.);
}

#[test]
fn a_picture_with_no_shape_known_floats_as_a_video_would() {
    let video = frame(100., 100., 25., None).bounds(16. / 9., ROOM);
    for shape in [0., -1., f32::NAN, f32::INFINITY] {
        assert_eq!(frame(100., 100., 25., None).bounds(shape, ROOM), video);
    }
}

#[test]
fn they_start_in_a_corner_each_the_bottom_right_first() {
    let mut others = Vec::new();
    for corner in [(100., 100.), (0., 100.), (100., 0.), (0., 0.), (100., 100.)] {
        let new = Frame::new(WIDE, ROOM, &others);
        assert_eq!((new.x, new.y), corner);
        assert_eq!((new.width, new.height), (33., None), "as its picture is");
        others.push(new);
    }
    // One moved out of its corner leaves it free, but not one near it.
    let near = [frame(90., 80., 33., None)];
    assert_eq!(Frame::new(WIDE, ROOM, &near).x, 0.);
    let moved = [frame(50., 50., 33., None)];
    let new = Frame::new(WIDE, ROOM, &moved);
    assert_eq!((new.x, new.y), (100., 100.));
}

#[test]
fn a_tall_one_starts_no_higher_than_half_the_window() {
    let phone = 9. / 16.;
    let at = Frame::new(phone, ROOM, &[]).bounds(phone, ROOM);
    assert!((at.size.height - px(400.)).abs() < px(0.01), "{at:?}");
}

#[test]
fn one_moves_as_far_as_the_window_goes() {
    let start = frame(0., 0., 25., None);
    let moved = |x, y| start.moved_to(by(x, y), WIDE, ROOM);
    assert_at(moved(90., 520.), WIDE, rect(90., 520., 300., 150.));
    let there = moved(90., 520.);
    assert!((there.x - 10.).abs() < 1e-5 && (there.y - 80.).abs() < 1e-5);
    assert_eq!((there.width, there.height), (25., None), "as big");
    let past = moved(5000., -20.);
    assert_eq!((past.x, past.y), (100., 0.), "at the edge, not past it");
    // As wide as the window, there's nowhere across to go.
    let wide = frame(30., 0., 100., Some(50.)).moved_to(by(40., 200.), WIDE, ROOM);
    assert_eq!((wide.x, wide.y), (30., 50.));
}

#[test]
fn an_edge_pulled_leaves_the_one_across_from_it() {
    // 300 by 200, at 300, 200.
    let start = frame(100. / 3., 100. / 3., 25., Some(25.));
    assert_at(start, WIDE, rect(300., 200., 300., 200.));
    let pulled = |edge, x, y| start.resized(edge, by(x, y), WIDE, ROOM);
    for (edge, want) in [
        (ResizeEdge::Right, rect(300., 200., 340., 200.)),
        (ResizeEdge::Left, rect(340., 200., 260., 200.)),
        (ResizeEdge::Bottom, rect(300., 200., 300., 230.)),
        (ResizeEdge::Top, rect(300., 230., 300., 170.)),
        (ResizeEdge::BottomRight, rect(300., 200., 340., 230.)),
        (ResizeEdge::TopLeft, rect(340., 230., 260., 170.)),
        (ResizeEdge::TopRight, rect(300., 230., 340., 170.)),
        (ResizeEdge::BottomLeft, rect(340., 200., 260., 230.)),
    ] {
        assert_at(pulled(edge, 40., 30.), WIDE, want);
    }
    // As far as the window goes, and as small as it gets.
    let far = pulled(ResizeEdge::BottomRight, 9000., 9000.);
    assert_at(far, WIDE, rect(300., 200., 900., 600.));
    let shut = pulled(ResizeEdge::TopLeft, 9000., 9000.);
    assert_at(shut, WIDE, rect(440., 310., 160., 90.));
}

#[test]
fn one_as_high_as_its_picture_stays_so_whichever_edge_is_pulled() {
    // 300 by 150, its bottom right in the corner.
    let start = frame(100., 100., 25., None);
    let pulled = |edge, x, y| start.resized(edge, by(x, y), WIDE, ROOM);
    // A side alone: it grows up from the bottom it's at.
    let wider = pulled(ResizeEdge::Left, -100., 55.);
    assert_at(wider, WIDE, rect(800., 600., 400., 200.));
    let higher = pulled(ResizeEdge::Top, 55., -50.);
    assert_at(higher, WIDE, rect(800., 600., 400., 200.));
    // A corner, along its diagonal; and across it, not at all.
    let both = pulled(ResizeEdge::TopLeft, -100., -50.);
    assert_at(both, WIDE, rect(800., 600., 400., 200.));
    let across = pulled(ResizeEdge::TopLeft, -50., 100.);
    assert_at(across, WIDE, rect(900., 650., 300., 150.));
    assert_eq!(both.height, None, "still as its picture is");
    let smaller = pulled(ResizeEdge::TopLeft, 50., 25.);
    assert_at(smaller, WIDE, rect(950., 675., 250., 125.));
    // In the middle of the window, it stays there across from the pull.
    let middle = frame(50., 50., 25., None);
    let wider = middle.resized(ResizeEdge::Right, by(100., 0.), WIDE, ROOM);
    assert_at(wider, WIDE, rect(450., 300., 400., 200.));
    let higher = middle.resized(ResizeEdge::Bottom, by(0., 50.), WIDE, ROOM);
    assert_at(higher, WIDE, rect(400., 325., 400., 200.));
    // From the corner it's in, its far edges have nowhere to go.
    let out = pulled(ResizeEdge::BottomRight, 100., 50.);
    assert_at(out, WIDE, rect(900., 650., 300., 150.));
}

#[test]
fn from_the_keyboard_one_goes_to_the_next_of_nine_places() {
    let at = |frame: Frame| (frame.x, frame.y);
    let start = frame(100., 100., 25., None);
    let once = start.stepped(Toward::Left).unwrap();
    assert_eq!(at(once), (50., 100.));
    let twice = once.stepped(Toward::Left).unwrap();
    assert_eq!(at(twice), (0., 100.));
    assert_eq!(twice.stepped(Toward::Left), None, "at the edge");
    let up = twice.stepped(Toward::Up).unwrap();
    assert_eq!(at(up), (0., 50.));
    assert_eq!(at(up.stepped(Toward::Down).unwrap()), (0., 100.));
    assert_eq!(at(up.stepped(Toward::Right).unwrap()), (50., 50.));
    // From between two, to the nearer one that way; a hair from one is
    // there.
    let between = frame(20., 70., 25., None);
    assert_eq!(at(between.stepped(Toward::Right).unwrap()), (50., 70.));
    assert_eq!(at(between.stepped(Toward::Left).unwrap()), (0., 70.));
    assert_eq!(at(between.stepped(Toward::Up).unwrap()), (20., 50.));
    let hair = frame(99.6, 100., 25., None);
    assert_eq!(hair.stepped(Toward::Right), None);
    assert_eq!(at(hair.stepped(Toward::Left).unwrap()), (50., 100.));
    for toward in [Toward::Previous, Toward::Next] {
        assert_eq!(between.stepped(toward), None);
    }
}

#[test]
fn its_place_and_size_are_told_to_a_hundredth_of_a_percent() {
    let told = frame(100. / 3., 100., 33.3, None).to_json();
    assert_eq!(
        told,
        json!({"x": 33.33, "y": 100.0, "width": 33.3, "height": null})
    );
    assert_eq!(
        frame(0., 0., 25., Some(12.345_67)).to_json()["height"],
        json!(12.35)
    );
}
