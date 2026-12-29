use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::preview::Track;

const SCREEN: CGSize = CGSize::new(1728.0, 1080.0);

fn sound() -> Content {
    Content::Sound(Track {
        title: "Tone".into(),
        artist: None,
        cover: None,
    })
}

/// Returns `true` if `part` is inside a preview of the size `size`.
fn is_inside(part: CGRect, size: CGSize) -> bool {
    // Places are whole points, sizes can be anything.
    let (right, bottom) = (
        part.origin.x + part.size.width,
        part.origin.y + part.size.height,
    );
    part.origin.x >= 0.0
        && part.origin.y >= 0.0
        && right <= size.width + 1.0
        && bottom <= size.height + 1.0
}

#[test]
fn a_video_has_its_own_size() {
    let size = wanted_size(&Content::Video(640.0, 360.0), SCREEN);
    assert_eq!(size, CGSize::new(640.0, 360.0));
}

#[test]
fn a_video_bigger_than_the_screen_is_made_smaller() {
    let size = wanted_size(&Content::Video(3840.0, 2160.0), SCREEN);
    assert_eq!(size, CGSize::new(1382.0, 778.0));
    // A turned one has less room.
    let size = wanted_size(&Content::Video(2160.0, 3840.0), SCREEN);
    assert_eq!(size, CGSize::new(486.0, 864.0));
}

#[test]
fn a_tiny_video_has_room_for_its_controls() {
    let size = wanted_size(&Content::Video(160.0, 120.0), SCREEN);
    assert_eq!(size, CGSize::new(320.0, 240.0));
}

#[test]
fn a_video_without_a_size_does_not_divide_by_zero() {
    let size = wanted_size(&Content::Video(0.0, 0.0), SCREEN);
    assert!(size.width.is_finite() && size.height.is_finite());
    assert!(size.width >= 1.0 && size.height >= 1.0);
}

#[hegel::test]
fn a_video_keeps_its_shape_and_fits_the_screen(tc: TestCase) {
    let side = || gs::integers::<u16>().min_value(16).max_value(16384);
    let (width, height) = (f64::from(tc.draw(side())), f64::from(tc.draw(side())));
    let size = wanted_size(&Content::Video(width as f32, height as f32), SCREEN);
    assert!(size.width <= SCREEN.width * SCREEN_PART + 1.0);
    assert!(size.height <= SCREEN.height * SCREEN_PART + 1.0);
    // To a point, as sizes are whole.
    let scale = (size.width / width).max(size.height / height);
    assert!((size.width - width * scale).abs() <= 1.0 + width / height);
    assert!((size.height - height * scale).abs() <= 1.0 + height / width);
}

#[hegel::test]
fn no_part_leaves_the_preview(tc: TestCase) {
    let side = || gs::floats::<f64>().min_value(120.0).max_value(4000.0);
    let size = CGSize::new(tc.draw(side()), tc.draw(side()));
    for content in [
        sound(),
        Content::Video(16.0, 9.0),
        Content::Failed("no".into()),
    ] {
        let places = Places::new(&content, size);
        for part in [places.cover, places.title, places.line, places.controls] {
            assert!(is_inside(part, size), "{content:?}: {part:?} in {size:?}");
        }
        let panel = places.controls.size;
        let bar = Bar::new(panel);
        for part in [bar.play, bar.slider, bar.times] {
            assert!(is_inside(part, panel), "{part:?} in {panel:?}");
        }
    }
}

#[test]
fn the_parts_of_a_sound_are_under_one_another() {
    let size = wanted_size(&sound(), SCREEN);
    let places = Places::new(&sound(), size);
    let bottom = |part: CGRect| part.origin.y + part.size.height;
    assert_eq!(places.cover.size.width, places.cover.size.height);
    assert!(bottom(places.cover) <= places.title.origin.y);
    assert!(bottom(places.title) <= places.line.origin.y);
    assert!(bottom(places.line) <= places.controls.origin.y);
}

#[test]
fn a_preview_without_room_has_no_cover() {
    let places = Places::new(&sound(), CGSize::new(200.0, 80.0));
    assert_eq!(places.cover.size, CGSize::ZERO);
}

#[test]
fn narrow_controls_have_no_times() {
    let bar = Bar::new(CGSize::new(520.0, 40.0));
    assert_eq!(bar.times.size, TIMES_SIZE);
    assert!(bar.slider.origin.x + bar.slider.size.width < bar.times.origin.x);

    let narrow = Bar::new(CGSize::new(200.0, 40.0));
    assert_eq!(narrow.times.size.width, 0.0);
    assert!(narrow.slider.size.width > 0.0);
    // Without any room, nothing has a size under zero.
    assert_eq!(Bar::new(CGSize::ZERO).slider.size.width, 0.0);
}
