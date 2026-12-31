use gpui::size;

use super::*;

/// A block of 1000 by 1000 pixels at (100, 50), and a picture twice as
/// wide as it is tall, fitted in it.
fn room() -> Room {
    Room {
        bounds: Bounds::new(point(px(100.), px(50.)), size(px(1000.), px(1000.))),
        fitted: Bounds::new(point(px(100.), px(300.)), size(px(1000.), px(500.))),
    }
}

/// The left, top, width and height of the picture at `zoom`.
fn picture(zoom: Zoom) -> [f32; 4] {
    let picture = zoom.picture(&room());
    [
        picture.origin.x,
        picture.origin.y,
        picture.size.width,
        picture.size.height,
    ]
    .map(f32::from)
}

#[test]
fn without_a_zoom_the_picture_is_as_fitted() {
    let zoom = Zoom::default();
    assert!(!zoom.is_zoomed());
    assert_eq!(picture(zoom), [100., 300., 1000., 500.]);
    assert_eq!(zoom.moved(point(px(50.), px(50.)), &room()), zoom);
}

#[test]
fn a_picture_zoomed_in_grows_from_the_middle_and_leaves_no_gap() {
    // Still not as tall as the block: centered that way.
    let zoom = Zoom::default().at_scale(1.5);
    assert_eq!(picture(zoom), [-150., 175., 1500., 750.]);
    let zoom = zoom.at_scale(4.);
    assert_eq!(picture(zoom), [-1400., -450., 4000., 2000.]);
}

#[test]
fn what_is_under_the_pointer_stays_there() {
    // A quarter across the picture, and half down it.
    let at = point(px(350.), px(550.));
    let zoom = Zoom::default().by(4., at, &room());
    assert_eq!(zoom.scale(), 4.);
    let [left, top, width, height] = picture(zoom);
    assert_eq!(left + width * 0.25, 350.);
    assert_eq!(top + height * 0.5, 550.);
}

#[test]
fn a_picture_moves_as_far_as_it_goes_and_back_from_there_at_once() {
    let zoom = Zoom::default().at_scale(4.);
    let moved = zoom.moved(point(px(30.), px(-40.)), &room());
    assert_eq!(picture(moved), [-1370., -490., 4000., 2000.]);

    let far = zoom.moved(point(px(9000.), px(9000.)), &room());
    assert_eq!(picture(far), [100., 50., 4000., 2000.]);
    let back = far.moved(point(px(-10.), px(-10.)), &room());
    assert_eq!(picture(back), [90., 40., 4000., 2000.]);
}

#[test]
fn it_zooms_no_further_than_the_most_and_out_to_none() {
    let at = point(px(200.), px(400.));
    let most = Zoom::default().by(1000., at, &room());
    assert_eq!(most.scale(), MAX_ZOOM);
    assert_eq!(most.by(2., at, &room()).scale(), MAX_ZOOM);
    assert_eq!(most.by(0.0001, at, &room()), Zoom::default());
}

#[test]
fn a_zoom_that_cannot_be_is_none() {
    for scale in [f32::NAN, f32::NEG_INFINITY, -3., 0., 0.5] {
        let zoom = Zoom::default().at_scale(3.).at_scale(scale);
        assert_eq!(zoom, Zoom::default(), "{scale}");
    }
}

/// A window can be as small as nothing for a moment.
#[test]
fn a_block_with_no_room_keeps_the_zoom_for_later() {
    let nothing = Room {
        bounds: Bounds::default(),
        fitted: Bounds::default(),
    };
    let zoom = Zoom::default().by(2., Point::default(), &nothing);
    let zoom = zoom.moved(point(px(5.), px(5.)), &nothing);
    assert_eq!(picture(zoom), picture(Zoom::default().at_scale(2.)));
}

/// A picture that fills the block is cut off at two sides before any zoom.
#[test]
fn a_picture_that_fills_the_block_zooms_from_there() {
    let room = Room {
        fitted: Bounds::new(point(px(-400.), px(50.)), size(px(2000.), px(1000.))),
        ..room()
    };
    assert_eq!(Zoom::default().picture(&room), room.fitted);
    let zoom = Zoom::default().at_scale(2.);
    let picture = zoom.picture(&room);
    assert_eq!(picture.center(), room.bounds.center());
    assert_eq!(picture.size, size(px(4000.), px(2000.)));
}
