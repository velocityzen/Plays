use std::time::{Duration, Instant};

use gpui::RenderImage;

use super::*;
use crate::decoder::VideoFrame as Queued;
use crate::player::Moves;
use crate::tests::decoded_first_frame;
use crate::videotoolbox::Converter;

/// A frame at `pts` on the GPU, as a decoder hands it over, each one a
/// surface of its own: clip.mp4's first.
fn surface_at(converter: &mut Converter, pts: f64) -> Queued {
    let clip = crate::testing::fixture("clip.mp4");
    let frame = decoded_first_frame(&clip);
    let surface = converter.upload(&frame, 16, 16).unwrap();
    Queued {
        pts,
        timestamp: None,
        serial: 1,
        picture: Picture::Frame(surface),
        second_field: false,
        lead: false,
    }
}

/// A feed of a player's queue of `frames`, its clock at the first, playing,
/// on a time that stands still.
fn feed_of(frames: Vec<Queued>) -> (Arc<Shared>, PlayerFeed) {
    let time = crate::clock::Time::stepped(Instant::now());
    let shared = Arc::new(Shared::on(None, 1.0, time));
    shared.clock().set(frames[0].pts);
    shared.queue(frames);
    let on_screen = Arc::new(Mutex::new(OnScreen {
        moves: Moves::On,
        ..OnScreen::default()
    }));
    let feed = PlayerFeed::new(shared.clone(), on_screen);
    (shared, feed)
}

#[test]
fn a_feed_hands_over_each_frame_as_it_comes_due_ready_to_draw() {
    let mut converter = Converter::new().unwrap();
    let frames: Vec<Queued> = [0.0, 0.04, 0.08]
        .into_iter()
        .map(|pts| surface_at(&mut converter, pts))
        .collect();
    let ids: Vec<u64> = (frames.iter())
        .map(|frame| match &frame.picture {
            Picture::Frame(frame) => frame.id(),
            Picture::Image(_) => unreachable!(),
        })
        .collect();
    let (shared, feed) = feed_of(frames);
    let first = feed.frame(None);
    assert!(
        first.is_none(),
        "not painted yet, how to tone map it isn't known"
    );
    let Some(Picture::Frame(painted)) = feed.on_screen.lock().current().map(|f| f.picture.clone())
    else {
        panic!("the first frame on screen");
    };
    feed.for_drawing(&painted, ToneMapping::default());

    let handed = feed.frame(None).expect("the first");
    assert_eq!(handed.id, ids[0]);
    assert_eq!(handed.image_buffer.get_width(), 16);
    assert_eq!(
        feed.frame(None).map(|frame| frame.id),
        Some(ids[0]),
        "the same till the next's due"
    );
    shared.clock().set(0.05);
    assert_eq!(feed.frame(None).map(|frame| frame.id), Some(ids[1]));
    shared.clock().set(0.2);
    assert_eq!(feed.frame(None).map(|frame| frame.id), Some(ids[2]));
    assert_eq!(
        feed.moved_on(),
        2,
        "the first was put on screen, not moved on to"
    );
    let on_screen = feed.on_screen.lock();
    assert!(on_screen.retired.is_some() && on_screen.gone.len() == 1);
    assert_eq!(
        on_screen.shown.len(),
        2,
        "each shown as it came due, for the console"
    );
}

#[test]
fn a_feed_hands_over_nothing_for_a_picture_in_memory_or_none_on_screen() {
    let image = RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(1, 1))]);
    let in_memory = Queued {
        pts: 0.0,
        timestamp: None,
        serial: 1,
        picture: Picture::Image(Arc::new(image)),
        second_field: false,
        lead: false,
    };
    let (shared, feed) = feed_of(vec![in_memory]);
    let mut converter = Converter::new().unwrap();
    let Picture::Frame(surface) = surface_at(&mut converter, 0.0).picture else {
        unreachable!()
    };
    feed.for_drawing(&surface, ToneMapping::default());
    assert!(
        feed.frame(None).is_none(),
        "nothing on screen yet, an image put there"
    );
    assert!(
        feed.on_screen.lock().current().is_some(),
        "on screen all the same"
    );
    shared.queue([surface_at(&mut converter, 0.04)]);
    shared.clock().set(0.05);
    assert!(
        feed.frame(None).is_none(),
        "an image is drawn as the window draws"
    );
    assert_eq!(
        feed.moved_on(),
        0,
        "nor moved on from: the window lets it go"
    );

    // A seek that hasn't queued anything yet, from nothing on screen.
    let (shared_too, feed) = feed_of(vec![surface_at(&mut converter, 0.0)]);
    feed.for_drawing(&surface, ToneMapping::default());
    shared_too.new_serial();
    assert!(feed.frame(None).is_none(), "nothing on screen to hand over");
    assert_eq!(feed.moved_on(), 0);
    drop(shared);
}

#[test]
fn a_feed_hands_over_the_frame_due_when_the_refresh_its_drawn_for_shows() {
    let mut converter = Converter::new().unwrap();
    let frames: Vec<Queued> = [0.0, 0.04, 0.08]
        .into_iter()
        .map(|pts| surface_at(&mut converter, pts))
        .collect();
    let id_of = |frame: &Queued| match &frame.picture {
        Picture::Frame(frame) => frame.id(),
        Picture::Image(_) => unreachable!(),
    };
    let ids: Vec<u64> = frames.iter().map(id_of).collect();
    let (shared, feed) = feed_of(frames);
    assert!(feed.frame(None).is_none(), "not painted yet");
    let Some(Picture::Frame(painted)) = feed.on_screen.lock().current().map(|f| f.picture.clone())
    else {
        panic!("the first frame on screen");
    };
    feed.for_drawing(&painted, ToneMapping::default());
    shared.clock().start();
    let now = shared.time().now();
    assert_eq!(feed.frame(Some(now)).map(|frame| frame.id), Some(ids[0]));
    let later = now + Duration::from_millis(50);
    assert_eq!(
        feed.frame(Some(later)).map(|frame| frame.id),
        Some(ids[1]),
        "due by the refresh 50 ms on, not yet"
    );
}

#[test]
fn a_feed_notes_when_each_refresh_its_drawn_for_shows_for_how_long_they_last() {
    let mut converter = Converter::new().unwrap();
    let (shared, feed) = feed_of(vec![surface_at(&mut converter, 0.0)]);
    let start = shared.time().now();
    for refresh in 0..4 {
        feed.frame(Some(start + Duration::from_micros(8_333 * refresh)));
    }
    // Drawn as the window draws, for no refresh.
    feed.frame(None);
    let refresh = shared.refresh_length().unwrap();
    assert!((refresh - 0.008_333).abs() < 1e-6, "{refresh}");
}
