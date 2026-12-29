//! Screenshots of files put in `ignore/`.

use std::fs;

use gpui::{ClipboardEntry, TestAppContext};

use crate::files::test_folder;
use crate::settings::{Save, ScreenshotFormat, Settings};
use crate::testing;
use media::Source;

#[gpui::test]
fn video_with_alpha_is_saved_as_a_png_with_it_whatever_format_is_picked(cx: &mut TestAppContext) {
    let Some(path) = testing::ignored("prores/prores4444_with_transparency.mov") else {
        return;
    };
    let (window, mut cx) = testing::start(cx);
    let folder = test_folder("alpha-screenshots");
    let _ = fs::remove_dir_all(&folder);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.screenshots.folder = Some(folder.clone());
            s.screenshots.format = ScreenshotFormat::Jpeg;
        })
    });
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![Source::File(path)], cx)
        })
        .unwrap();
    let players = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks())
            .unwrap()
    };
    testing::wait_until(&mut cx, |cx| players(cx).len() == 1);
    let block = players(&cx).remove(0);
    testing::wait_until(&mut cx, |cx| {
        testing::tick_and_check_started(window, 1, cx)
            && block.read_with(cx, |view, _| view.player().frame().is_some())
    });
    drop(block.update_in(&mut cx, |view, window, cx| view.take_screenshot(window, cx)));
    let saved = || fs::read_dir(&folder).map_or(0, |files| files.count());
    testing::wait_until(&mut cx, |cx| {
        saved() == 1 && block.read_with(cx, |view, _| view.noted().is_some())
    });
    let file = fs::read_dir(&folder)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(file.extension().unwrap(), "png");
    let shot = image::open(&file).unwrap();
    assert!(shot.color().has_alpha(), "{:?}", shot.color());
    let alpha: Vec<u8> = shot.to_rgba8().pixels().map(|pixel| pixel[3]).collect();
    assert!(alpha.contains(&0) && alpha.contains(&255));
    block.update_in(&mut cx, |view, window, cx| view.copy_screenshot(window, cx));
    cx.run_until_parked();
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.into_entries().next());
    let Some(ClipboardEntry::Image(copied)) = copied else {
        panic!("no picture is copied");
    };
    let copied = image::load_from_memory(&copied.bytes).unwrap();
    assert!(copied == shot, "it is copied as it is saved");
    let _ = fs::remove_dir_all(&folder);
}
