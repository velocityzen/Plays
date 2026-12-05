use super::*;

const ROOM: Size<Pixels> = size(px(1920.), px(1080.));

#[test]
fn one_video_at_its_own_size() {
    let cells = [size(px(1280.), px(720.))];
    assert_eq!(grid_size(&cells, 1, 1, ROOM), Some(cells[0]));
}

#[test]
fn too_big_for_the_screen_shrinks_to_fit() {
    let cells = [size(px(3840.), px(2160.))];
    assert_eq!(
        grid_size(&cells, 1, 1, ROOM),
        Some(size(px(1920.), px(1080.)))
    );
}

#[test]
fn several_share_the_biggest_cell() {
    let cells = [size(px(640.), px(360.)), size(px(480.), px(360.))];
    // Two side by side, with the gap between them.
    assert_eq!(
        grid_size(&cells, 2, 2, ROOM),
        Some(size(px(640. * 2.) + BLOCK_GAP, px(360.)))
    );
    // Four in two rows, one size unknown yet.
    let four = grid_size(&cells, 4, 2, ROOM).unwrap();
    assert_eq!(four.height, px(720.) + BLOCK_GAP);
}

#[test]
fn asked_a_zoomed_window_is_sized_too_but_never_one_in_full_screen() {
    use Sizing::{Asked, Opening};
    assert!(may_size(Opening, false, false));
    assert!(!may_size(Opening, false, true), "a zoomed window is let be");
    assert!(may_size(Asked, false, false));
    assert!(may_size(Asked, false, true), "asked, a zoomed one is sized");
    assert!(!may_size(Asked, true, false));
    assert!(!may_size(Opening, true, false));
}

#[test]
fn nothing_known_leaves_the_window_be() {
    assert_eq!(grid_size(&[], 2, 2, ROOM), None);
}

#[gpui::test]
fn a_framed_window_is_sized_with_its_margins(cx: &mut gpui::TestAppContext) {
    use gpui::{Decorations, Tiling};

    use crate::testing;
    use crate::ui::theme::frame::EDGE;

    let (_, mut cx) = testing::start(cx);
    let content = size(px(640.), px(360.));
    let sized = |cx: &mut gpui::VisualTestContext, tiling: Tiling| {
        cx.simulate_decorations(Decorations::Client { tiling });
        cx.update(|window, cx| screen::set_content_size(window, content, cx));
        cx.run_until_parked();
        cx.update(|window, _| window.bounds().size)
    };
    assert_eq!(
        sized(&mut cx, Tiling::default()),
        size(content.width + EDGE * 2., content.height + EDGE * 2.)
    );
    let left_half = Tiling {
        top: true,
        bottom: true,
        left: true,
        right: false,
    };
    assert_eq!(
        sized(&mut cx, left_half),
        size(content.width + EDGE, content.height)
    );
}

#[gpui::test]
fn showing_video_only_a_window_is_sized_without_the_toolbar_which_it_takes_back_after(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::VisualTestContext;

    use crate::player_window::tests::open;
    use crate::testing;

    let (window, mut cx) = testing::start(cx);
    let video_only = |on: bool, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    let size_now = |cx: &mut VisualTestContext| cx.update(|window, _| window.bounds().size);
    // Near its least height, it sheds less than the toolbar's as it's
    // turned on; sized for its videos, all of it, which it takes back.
    cx.simulate_resize(size(px(900.), WINDOW_MIN_SIZE.height + px(10.)));
    video_only(true, &mut cx);
    open(window, &mut cx, &["tone.m4a"], false);
    cx.executor().advance_clock(FIT_POLL);
    cx.run_until_parked();
    let width = AUDIO_WINDOW_SIZE.width.max(WINDOW_MIN_SIZE.width);
    assert_eq!(size_now(&mut cx), size(width, AUDIO_WINDOW_SIZE.height));
    video_only(false, &mut cx);
    let with_toolbar = AUDIO_WINDOW_SIZE.height + TOOLBAR_SPACE;
    assert_eq!(size_now(&mut cx), size(width, with_toolbar));
}
