use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};

use super::*;
use crate::block::BlockView;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture};
use media::testing::made::damaged;
use ui::theme::controls::SLIDER_KNOB;

/// `path` opened in a window, paused, the mouse over it: its window, its
/// block, and what draws it.
fn opened(
    cx: &mut TestAppContext,
    path: PathBuf,
) -> (VisualTestContext, Entity<Block>, Entity<BlockView>) {
    opened_with(cx, path, true)
}

/// As `opened`, with Settings previewing frames over the seek bar or not.
fn opened_with(
    cx: &mut TestAppContext,
    path: PathBuf,
    previews: bool,
) -> (VisualTestContext, Entity<Block>, Entity<BlockView>) {
    let (window, mut cx) = testing::start(cx);
    set_previews(&mut cx, previews);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![path], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = block_of(window, &cx);
    block.update(&mut cx, |block, _| block.pause());
    testing::hover(&mut cx, "block-0");
    let view = testing::view_of(window, &block, &cx);
    (cx, block, view)
}

/// Settings previewing frames over the seek bar, or not.
fn set_previews(cx: &mut VisualTestContext, on: bool) {
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.seek_preview = on));
    cx.run_until_parked();
}

fn block_of(window: PlayerWindowHandle, cx: &VisualTestContext) -> Entity<Block> {
    window
        .read_with(cx, |player_window, _| player_window.all_blocks()[0].clone())
        .unwrap()
}

/// Where along the seek bar `time` of `block`'s file is.
fn spot(cx: &mut VisualTestContext, block: &Entity<Block>, time: f64) -> Point<Pixels> {
    let duration = block.read_with(cx, |block, _| block.duration().unwrap());
    let bar = testing::find(cx, "seek");
    // The knob's inset by half its size.
    let inset = ComponentSize::Medium.pick(SLIDER_KNOB) / 2.;
    let travel = bar.size.width - inset * 2.;
    point(
        bar.left() + inset + travel * (time / duration) as f32,
        bar.center().y,
    )
}

/// Move the mouse over the seek bar where `time` is.
fn hover_at(cx: &mut VisualTestContext, block: &Entity<Block>, time: f64) {
    let at = spot(cx, block, time);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

/// The picture drawn over the seek bar's tip.
fn shown(cx: &mut VisualTestContext, view: &Entity<BlockView>) -> Option<Thumbnail> {
    view.read_with(cx, |view, _| view.controls.seek_picture.shown())
}

/// Draw till the picture of frame `frame` of 25 a second shows over the
/// tip, or `None` none does, drawing as the window does: the frame it's
/// drawn last.
fn drawn_till(cx: &mut VisualTestContext, view: &Entity<BlockView>, frame: Option<i64>) {
    let number = |thumbnail: Thumbnail| (thumbnail.time * 25.0).round() as i64;
    testing::wait_in_window(cx, |cx| {
        let drawn = testing::shows(cx, "seek-picture");
        shown(cx, view).map(number) == frame && drawn == frame.is_some()
    });
}

#[gpui::test]
fn hovering_the_seek_bar_shows_the_frame_there_over_its_time(cx: &mut TestAppContext) {
    let (mut cx, block, view) = opened(cx, fixture("clip.mp4"));
    hover_at(&mut cx, &block, 0.5);
    drawn_till(&mut cx, &view, Some(12));
    // Over the time, centered, its longer side as wide as a picture's.
    let (picture, tip) = (
        testing::find(&mut cx, "seek-picture"),
        testing::find(&mut cx, "seek-tip"),
    );
    assert!(picture.bottom() <= tip.top(), "{picture:?} over {tip:?}");
    assert!((picture.center().x - tip.center().x).abs() < px(1.));
    assert_eq!(picture.size.width, SEEK_PICTURE);
    assert_eq!(picture.size.height, SEEK_PICTURE * 0.75);
    hover_at(&mut cx, &block, 1.5);
    drawn_till(&mut cx, &view, Some(37));
}

#[gpui::test]
fn dragging_the_seek_bar_shows_its_time_alone(cx: &mut TestAppContext) {
    let (mut cx, block, view) = opened(cx, fixture("clip.mp4"));
    hover_at(&mut cx, &block, 0.5);
    drawn_till(&mut cx, &view, Some(12));
    let (from, to) = (spot(&mut cx, &block, 0.5), spot(&mut cx, &block, 1.5));
    let at = testing::hold_from(&mut cx, from, to - from);
    drawn_till(&mut cx, &view, None);
    assert!(testing::shows(&mut cx, "seek-tip"));
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn with_previews_off_hovering_the_seek_bar_shows_its_time_alone(cx: &mut TestAppContext) {
    let (mut cx, block, view) = opened_with(cx, fixture("clip.mp4"), false);
    let previews = |cx: &VisualTestContext| {
        block.read_with(cx, |block, _| block.player().previews().is_some())
    };
    assert!(!previews(&cx), "none to decode");
    hover_at(&mut cx, &block, 0.5);
    // With nothing to make one, none comes later.
    assert!(testing::shows(&mut cx, "seek-tip"));
    assert!(!testing::shows(&mut cx, "seek-picture"));
    assert!(shown(&mut cx, &view).is_none());
    assert!(!previews(&cx));
}

#[gpui::test]
fn previews_turned_off_while_it_plays_go_and_turned_on_come_back(cx: &mut TestAppContext) {
    let (mut cx, block, view) = opened(cx, fixture("clip.mp4"));
    block.update(&mut cx, |block, _| {
        block.set_looping(true);
        block.play();
    });
    hover_at(&mut cx, &block, 0.5);
    drawn_till(&mut cx, &view, Some(12));
    let previews = block.read_with(&cx, |block, _| block.player().previews().unwrap());

    set_previews(&mut cx, false);
    drawn_till(&mut cx, &view, None);
    assert!(testing::shows(&mut cx, "seek-tip"), "the time still");
    let (none, playing) = block.read_with(&cx, |block, _| {
        (block.player().previews().is_none(), block.is_playing())
    });
    assert!(none && playing);
    testing::wait_until(&mut cx, |_| !previews.is_running());
    hover_at(&mut cx, &block, 1.5);
    drawn_till(&mut cx, &view, None);

    set_previews(&mut cx, true);
    hover_at(&mut cx, &block, 0.5);
    drawn_till(&mut cx, &view, Some(12));
    assert!(block.read_with(&cx, |block, _| block.is_playing()));
}

#[gpui::test]
fn a_file_without_video_shows_the_time_alone(cx: &mut TestAppContext) {
    let (mut cx, block, view) = opened(cx, fixture("tone.m4a"));
    assert!(block.read_with(&cx, |block, _| block.player().previews().is_none()));
    hover_at(&mut cx, &block, 0.5);
    assert!(testing::shows(&mut cx, "seek-tip"));
    assert!(!testing::shows(&mut cx, "seek-picture"));
    assert!(shown(&mut cx, &view).is_none());
}

#[gpui::test]
fn a_spot_that_wont_decode_shows_no_picture_not_the_one_before(cx: &mut TestAppContext) {
    // Its second keyframe on written over.
    let path = damaged("clip.mp4", 1.0);
    let (mut cx, block, view) = opened(cx, path.clone());
    hover_at(&mut cx, &block, 0.5);
    drawn_till(&mut cx, &view, Some(12));
    hover_at(&mut cx, &block, 1.5);
    drawn_till(&mut cx, &view, None);
    assert!(testing::shows(&mut cx, "seek-tip"));
    std::fs::remove_file(path).unwrap();
}

/// A display's frame, on the app's clock.
const FRAME: Duration = Duration::from_millis(8);

/// Draw a display frame at a time, the app's clock moving on, till the
/// picture `thumbnail` is dropped from gpui's atlas, within a second.
#[track_caller]
fn dropped(cx: &mut VisualTestContext, view: &Entity<BlockView>, thumbnail: &Thumbnail) {
    let id = thumbnail.image.id;
    for _ in 0..125 {
        testing::shows(cx, "block-0");
        if view.read_with(cx, |view, _| view.graveyard.dropped().contains(&id)) {
            return;
        }
        cx.executor().advance_clock(FRAME);
    }
    panic!("still in the atlas");
}

#[gpui::test]
fn a_picture_shown_again_before_it_goes_from_the_atlas_stays_in_it(cx: &mut TestAppContext) {
    let (mut cx, block, view) = opened(cx, fixture("clip.mp4"));
    hover_at(&mut cx, &block, 0.5);
    drawn_till(&mut cx, &view, Some(12));
    let first = shown(&mut cx, &view).unwrap();
    hover_at(&mut cx, &block, 1.5);
    drawn_till(&mut cx, &view, Some(37));
    // Back at once, kept, as the pointer turns back onto it.
    hover_at(&mut cx, &block, 0.5);
    drawn_till(&mut cx, &view, Some(12));
    let second = shown(&mut cx, &view).unwrap();
    assert_eq!(second.image.id, first.image.id);
    // Drawn on past when it would have gone, a display frame at a time
    // of the app's clock, it's still in the atlas, and the one turned
    // back from goes.
    for _ in 0..25 {
        testing::shows(&mut cx, "seek-picture");
        cx.executor().advance_clock(FRAME);
    }
    let (dropped, buried) = view.read_with(&cx, |view, _| {
        (view.graveyard.dropped(), view.graveyard.buried())
    });
    assert!(!dropped.contains(&first.image.id) && !buried.contains(&first.image.id));
    assert!(testing::shows(&mut cx, "seek-picture"));
}

#[gpui::test]
fn a_picture_from_far_away_is_drawn_only_in_place_of_another(cx: &mut TestAppContext) {
    let graveyard = Graveyard::new(&cx.executor());
    let picture = |time: f64| Thumbnail {
        image: Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(2, 2),
        )])),
        time,
    };
    let mut drawn = Drawn::default();
    let mut follow = |previewed| {
        let more = drawn.follow(previewed, &graveyard);
        (more, drawn.shown.as_ref().map(|shown| shown.time))
    };
    // As the pointer comes to the bar, none.
    assert_eq!(follow(Previewed::Coming), (true, None));
    assert_eq!(follow(Previewed::Far(picture(1.0))), (true, None));
    assert_eq!(follow(Previewed::Near(picture(8.0))), (true, Some(8.0)));
    // On its way along it, each nearer one.
    assert_eq!(follow(Previewed::Coming), (true, Some(8.0)));
    assert_eq!(follow(Previewed::Far(picture(12.0))), (true, Some(12.0)));
    assert_eq!(follow(Previewed::Exact(picture(20.0))), (false, Some(20.0)));
    // Where nothing decodes, none, nor one from elsewhere after it.
    assert_eq!(follow(Previewed::Nothing), (false, None));
    assert_eq!(follow(Previewed::Far(picture(20.0))), (true, None));
}

#[gpui::test]
fn pictures_no_longer_drawn_go_from_the_atlas(cx: &mut TestAppContext) {
    let (mut cx, block, view) = opened(cx, fixture("clip.mp4"));
    hover_at(&mut cx, &block, 0.5);
    drawn_till(&mut cx, &view, Some(12));
    let first = shown(&mut cx, &view).unwrap();
    hover_at(&mut cx, &block, 1.5);
    drawn_till(&mut cx, &view, Some(37));
    let second = shown(&mut cx, &view).unwrap();
    dropped(&mut cx, &view, &first);
    // Off the bar.
    testing::hover(&mut cx, "block-0");
    drawn_till(&mut cx, &view, None);
    dropped(&mut cx, &view, &second);
    // Back, kept, it shows at once, drawn again.
    hover_at(&mut cx, &block, 0.5);
    drawn_till(&mut cx, &view, Some(12));
}
