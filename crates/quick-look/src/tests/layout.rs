use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::preview::Track;

const SCREEN: CGSize = CGSize::new(1728.0, 1080.0);

fn sound() -> Content {
    Content::Sound(Track {
        title: "Tone".into(),
        artist: None,
        album: None,
        cover: None,
    })
}

/// A sound with an artist and an album.
fn song() -> Content {
    Content::Sound(Track {
        title: "Tone".into(),
        artist: Some("Plays".into()),
        album: Some("Fixtures".into()),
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
        song(),
        Content::Video(16.0, 9.0),
        Content::Failed("no".into()),
    ] {
        let places = Places::new(&content, size);
        let [first, second] = places.lines;
        for part in [places.cover, places.title, first, second, places.controls] {
            assert!(is_inside(part, size), "{content:?}: {part:?} in {size:?}");
        }
        let time = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(80.0));
        let buttons = tc.draw(gs::integers::<usize>().max_value(4));
        let bar = Bar::new(places.controls.size, time, buttons);
        let mut end = 0.0;
        for part in parts(&bar) {
            // Under 200 points, the last buttons are cut off.
            assert!(size.width < 200.0 || is_inside(part, places.controls.size));
            assert!(part.origin.x >= end, "{part:?} in {bar:?}");
            end = part.origin.x + part.size.width;
        }
    }
}

#[hegel::test]
fn the_volume_opens_over_its_button_inside_the_preview(tc: TestCase) {
    let side = || gs::floats::<f64>().min_value(200.0).max_value(4000.0);
    let size = CGSize::new(tc.draw(side()), tc.draw(side()));
    let bar = Places::new(&Content::Video(16.0, 9.0), size).controls;
    let buttons = tc.draw(gs::integers::<usize>().min_value(1).max_value(4));
    let mut button = Bar::new(bar.size, 38.0, buttons).buttons[0];
    button.origin.x += bar.origin.x;
    let panel = volume(bar, button);
    assert!(is_inside(panel, size), "{panel:?} in {size:?}");
    assert!(panel.origin.y + panel.size.height < bar.origin.y);
    let middle = |part: CGRect| part.origin.x + part.size.width / 2.0;
    assert_eq!(middle(panel), middle(button));
    assert!(is_inside(volume_slider(panel.size), panel.size));
}

#[test]
fn a_very_low_preview_has_no_room_for_the_volume() {
    let bar = CGRect::new(CGPoint::new(6.0, 8.0), CGSize::new(308.0, 36.0));
    let button = Bar::new(bar.size, 38.0, 1).buttons[0];
    let panel = volume(bar, button);
    assert_eq!(panel.size.height, 0.0);
    assert_eq!(volume_slider(panel.size).size.height, 0.0);
}

/// The parts of `bar`, from the left to the right.
fn parts(bar: &Bar) -> Vec<CGRect> {
    let [back, forward] = split(bar.skips);
    let [position, length] = split(bar.times);
    let left = [back, Some(bar.play), forward, position, Some(bar.slider)];
    let all = left.into_iter().chain([length]).flatten();
    all.chain(bar.buttons.iter().copied()).collect()
}

fn split(pair: Option<[CGRect; 2]>) -> [Option<CGRect>; 2] {
    pair.map_or([None; 2], |pair| pair.map(Some))
}

#[test]
fn the_parts_of_a_sound_are_under_one_another() {
    let bottom = |part: CGRect| part.origin.y + part.size.height;
    for content in [sound(), song()] {
        let places = Places::new(&content, wanted_size(&content, SCREEN));
        let [first, second] = places.lines;
        assert_eq!(places.cover.size.width, places.cover.size.height);
        assert!(bottom(places.cover) <= places.title.origin.y);
        assert!(bottom(places.title) <= first.origin.y);
        assert!(bottom(first) <= second.origin.y);
        assert!(bottom(second) <= places.controls.origin.y);
    }
}

#[test]
fn only_a_sound_with_an_artist_and_an_album_has_a_second_line() {
    let size = wanted_size(&song(), SCREEN);
    let heights = |content: &Content| {
        Places::new(content, size)
            .lines
            .map(|line| line.size.height)
    };
    assert_eq!(heights(&song()), [LINE_HEIGHT, LINE_HEIGHT]);
    assert_eq!(heights(&sound()), [LINE_HEIGHT, 0.0]);
    let artist_alone = Content::Sound(Track {
        title: "Tone".into(),
        artist: Some("Plays".into()),
        album: None,
        cover: None,
    });
    assert_eq!(heights(&artist_alone), [LINE_HEIGHT, 0.0]);
    let failed = Content::Failed("no".into());
    assert_eq!(heights(&failed), [REASON_HEIGHT, 0.0]);
    // The cover makes room for it.
    let cover = |content: &Content| Places::new(content, size).cover.size.height;
    assert_eq!(cover(&sound()) - cover(&song()), LINE_HEIGHT);
}

#[test]
fn a_preview_without_room_has_no_cover() {
    let places = Places::new(&sound(), CGSize::new(200.0, 80.0));
    assert_eq!(places.cover.size, CGSize::ZERO);
}

/// The bar of the preview of a video as wide as `width`, which has a sound and
/// some subtitles.
fn bar(width: f64) -> Bar {
    let size = CGSize::new(width, 720.0);
    let controls = Places::new(&Content::Video(16.0, 9.0), size).controls;
    Bar::new(controls.size, 38.0, 3)
}

#[test]
fn the_bar_has_the_places_of_the_bar_of_macos() {
    let size = CGSize::new(1280.0, 720.0);
    let place = Places::new(&Content::Video(16.0, 9.0), size).controls;
    assert_eq!(place.origin, CGPoint::new(265.0, 678.0));
    assert_eq!(place.size, CGSize::new(750.0, 36.0));

    let bar = bar(1280.0);
    let middles = |parts: &[CGRect]| -> Vec<f64> {
        let middle = |part: &CGRect| part.origin.x + part.size.width / 2.0;
        parts.iter().map(middle).collect()
    };
    let [back, forward] = bar.skips.unwrap();
    assert_eq!(middles(&[back, bar.play, forward]), [26.0, 61.5, 97.0]);
    assert_eq!(middles(&bar.buttons), [660.0, 692.0, 724.0]);
    let [position, length] = bar.times.unwrap();
    assert_eq!(position.origin.x, 125.0);
    assert_eq!(bar.slider.origin.x, 175.0);
    assert_eq!(length.origin.x, 602.0);
}

#[test]
fn a_narrow_bar_has_no_times_and_a_narrower_one_no_skips() {
    let wide = bar(500.0);
    assert!(wide.times.is_some() && wide.skips.is_some());
    let narrow = bar(400.0);
    assert!(narrow.times.is_none() && narrow.skips.is_some());
    let narrowest = bar(320.0);
    assert!(narrowest.times.is_none() && narrowest.skips.is_none());
    for bar in [wide, narrow, narrowest] {
        assert!(bar.slider.size.width >= MIN_SLIDER, "{bar:?}");
    }
    // Without any room, nothing has a size under zero.
    let none = Bar::new(CGSize::ZERO, 38.0, 4);
    assert_eq!(none.slider.size.width, 0.0);
}

#[test]
fn a_button_that_goes_leaves_its_room_to_the_slider() {
    let size = CGSize::new(750.0, 36.0);
    let (three, one) = (Bar::new(size, 38.0, 3), Bar::new(size, 38.0, 1));
    assert_eq!(one.buttons[0], three.buttons[2]);
    assert_eq!(one.slider.size.width, three.slider.size.width + 64.0);
}

#[test]
fn the_badge_is_in_the_top_left_corner_around_its_text() {
    let text = CGSize::new(58.4, 14.0);
    let place = badge(text);
    assert_eq!(place.origin, CGPoint::new(MARGIN, MARGIN));
    assert_eq!(place.size, CGSize::new(75.0, 22.0));
    let inside = badge_text(place.size, text);
    assert!(is_inside(inside, place.size) && inside.size.width >= text.width);
}
