use std::path::PathBuf;
use std::sync::Arc;

use gpui::{TestAppContext, VisualTestContext};
use media::frame_cache::{self, CACHE_BYTES, FrameCache};
use ui::theme::layout::WINDOW_SIZE;

use super::*;
use crate::files;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::testing::{self, fixture, wait_until};

/// Open the files at `paths` in `window`.
fn open(window: PlayerWindowHandle, paths: Vec<PathBuf>, cx: &mut VisualTestContext) {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
}

/// The cache of each player in `window`.
fn caches(window: PlayerWindowHandle, cx: &TestAppContext) -> Vec<Arc<FrameCache>> {
    window
        .read_with(cx, |player_window, cx| {
            (player_window.all_blocks().iter())
                .map(|block| block.read(cx).player().frame_cache().clone())
                .collect()
        })
        .unwrap()
}

/// How many bytes the cache of each player in `window` may keep.
fn bounds(window: PlayerWindowHandle, cx: &TestAppContext) -> Vec<usize> {
    let caches = caches(window, cx);
    caches.iter().map(|cache| cache.usage().1).collect()
}

/// Close the first block in `window`.
fn close_first(window: PlayerWindowHandle, cx: &mut VisualTestContext) {
    window
        .update(cx, |player_window, _, cx| {
            let first = player_window.all_blocks()[0].entity_id();
            player_window.close(first, cx);
        })
        .unwrap();
}

/// Two blocks of one file share its frames, and keep as many as two do. Once
/// one closes, the cache keeps as many as one does, with nothing done to the
/// block that's left.
#[gpui::test]
fn blocks_of_one_file_share_its_frames_till_one_closes(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, vec![fixture("clip.mp4"); 2], &mut cx);
    wait_until(&mut cx, |cx| bounds(window, cx) == [2 * CACHE_BYTES; 2]);
    let [one, other] = &caches(window, &cx)[..] else {
        panic!("two blocks");
    };
    assert!(Arc::ptr_eq(one, other));

    close_first(window, &mut cx);
    wait_until(&mut cx, |cx| bounds(window, cx) == [CACHE_BYTES]);
    assert!(Arc::ptr_eq(one, &caches(window, &cx)[0]), "the same yet");
}

/// A window at rest takes back the room that a block leaves in another window.
#[gpui::test]
fn a_block_that_closes_in_another_window_leaves_its_room(cx: &mut TestAppContext) {
    let (left, mut cx) = testing::start(cx);
    open(left, vec![fixture("clip.mp4")], &mut cx);
    let other = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    open(other, vec![fixture("clip.mp4")], &mut cx);
    wait_until(&mut cx, |cx| bounds(left, cx) == [2 * CACHE_BYTES]);
    cx.run_until_parked();

    close_first(other, &mut cx);
    cx.run_until_parked();
    assert_eq!(bounds(left, &cx), [CACHE_BYTES]);
}

/// While the disk doesn't say which file it is, each block keeps its frames by
/// itself. They share them once it does.
#[gpui::test]
fn blocks_share_the_frames_of_a_file_whose_disk_answers_late(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let folder = files::test_folder("frames-told-late");
    std::fs::create_dir_all(&folder).unwrap();
    let late = folder.join("clip.mp4");
    std::fs::copy(fixture("clip.mp4"), &late).unwrap();
    let held = frame_cache::hooks::hold(&late);
    open(window, vec![late; 2], &mut cx);
    wait_until(&mut cx, |_| held.gate.reached() == 2);
    cx.run_until_parked();
    let [one, other] = &caches(window, &cx)[..] else {
        panic!("two blocks");
    };
    assert!(!Arc::ptr_eq(one, other), "not told yet");

    drop(held);
    wait_until(&mut cx, |cx| bounds(window, cx) == [2 * CACHE_BYTES; 2]);
    let now = caches(window, &cx);
    assert!(Arc::ptr_eq(&now[0], &now[1]));
}

/// As the system says that it's short of memory, the caches keep less at once,
/// and as much as before once it's over.
#[gpui::test]
fn the_caches_keep_less_while_the_system_is_short_of_memory(cx: &mut TestAppContext) {
    let files = Files::with_budget(Sharing::SHARED, 2 * CACHE_BYTES);
    cx.update(|cx| cx.set_global(FrameCaches(files)));
    let (window, mut cx) = testing::start(cx);
    let (told, pressures) = mpsc::unbounded();
    TestAppContext::update(&cx, |cx| FrameCaches::follow(pressures, cx));
    // Short of it already as they join.
    told.unbounded_send(Pressure::Warning).unwrap();
    let paths = vec![fixture("clip.mp4"), fixture("clip-ip.mkv")];
    open(window, paths, &mut cx);
    let all = |cx: &TestAppContext| bounds(window, cx).iter().sum::<usize>();
    wait_until(&mut cx, |cx| all(cx) == CACHE_BYTES);

    for (pressure, most) in [
        (Pressure::Critical, CACHE_BYTES / 2),
        (Pressure::Normal, 2 * CACHE_BYTES),
        (Pressure::Warning, CACHE_BYTES),
    ] {
        told.unbounded_send(pressure).unwrap();
        cx.run_until_parked();
        assert_eq!(all(&cx), most, "{pressure:?}");
    }
}
