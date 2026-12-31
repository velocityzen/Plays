use std::fs;

use gpui::{ClipboardEntry, ClipboardItem, Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::block::block::effects::tests::playing;
use crate::files::test_folder;
use crate::settings::{JPEG_QUALITY_RANGE, Save, ScreenshotFormat, Settings};
use crate::testing;
use media::Source;
use media::testing::{http, stream_media};

#[test]
fn names_files_by_media_and_position() {
    assert_eq!(file_name("movie.mkv", 5025.678), "movie 01-23-45.678");
    assert_eq!(file_name("a.b.mp4", 0.0), "a.b 00-00-00.000");
    assert_eq!(file_name("clip", 59.9996), "clip 00-01-00.000");
    assert_eq!(file_name("live?id=3", 1.5), "live-id=3 00-00-01.500");
    assert_eq!(file_name("", 1.0), "Plays 00-00-01.000");
}

/// Screenshots are encoded as their settings say: as a PNG, or a JPEG
/// at the quality they say, as high or low as one can be.
#[test]
fn screenshots_are_encoded_as_their_settings_say() {
    let settings = |format, jpeg_quality| ScreenshotSettings {
        format,
        jpeg_quality,
        ..ScreenshotSettings::default()
    };
    assert_eq!(
        encoding(&settings(ScreenshotFormat::Png, 70)),
        Encoding::Png
    );
    let jpeg = |quality| encoding(&settings(ScreenshotFormat::Jpeg, quality));
    assert_eq!(jpeg(70), Encoding::Jpeg(70));
    let (lowest, highest) = (*JPEG_QUALITY_RANGE.start(), *JPEG_QUALITY_RANGE.end());
    assert_eq!(jpeg(0), Encoding::Jpeg(lowest));
    assert_eq!(jpeg(255), Encoding::Jpeg(highest));
}

#[test]
fn saves_without_replacing() {
    let folder = crate::files::test_folder("shots");
    let first = save(&folder, "clip 00-00-01.000", "png", b"one").unwrap();
    let second = save(&folder, "clip 00-00-01.000", "png", b"two").unwrap();
    assert_eq!(first.file_name().unwrap(), "clip 00-00-01.000.png");
    assert_eq!(second.file_name().unwrap(), "clip 00-00-01.000 2.png");
    assert_eq!(fs::read(&first).unwrap(), b"one");
    assert_eq!(fs::read(&second).unwrap(), b"two");
}

#[test]
fn a_screenshot_with_no_subtitles_draws_none() {
    let cx = gpui::TestAppContext::with_native_text();
    let subtitles = Subtitles {
        cues: Showing::default(),
        style: SubtitleStyle::default(),
        font: "Helvetica".into(),
        text_system: cx.update(|cx| cx.text_system().clone()),
    };
    let framing = Framing::new((64, 36), Orientation::UPRIGHT, &Adjustments::default()).unwrap();
    assert!(subtitles.drawn(&framing, (64, 36)).unwrap().is_none());
    cx.quit();
}

/// A block's screenshot is saved as the format picked: a JPEG once JPEG
/// is, a PNG once PNG is again.
#[gpui::test]
fn a_blocks_screenshot_is_saved_as_the_format_picked(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let folder = test_folder("picked-screenshots");
    let _ = fs::remove_dir_all(&folder);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx)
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
    let saved = || fs::read_dir(&folder).map_or(0, |files| files.count());
    let formats = [
        (ScreenshotFormat::Jpeg, image::ImageFormat::Jpeg),
        (ScreenshotFormat::Png, image::ImageFormat::Png),
    ];
    for (taken, (format, encoded)) in formats.into_iter().enumerate() {
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |s| {
                s.screenshots.folder = Some(folder.clone());
                s.screenshots.format = format;
            })
        });
        let told = block.update_in(&mut cx, |view, window, cx| view.take_screenshot(window, cx));
        let told = when_told(told, &mut cx);
        assert_eq!(saved(), taken + 1);
        let file = fs::read_dir(&folder)
            .unwrap()
            .map(|file| file.unwrap().path())
            .find(|file| file.extension().unwrap() == format.extension())
            .expect("named for its format");
        assert_eq!(told.as_ref(), Ok(&file), "where it is");
        let bytes = fs::read(&file).unwrap();
        assert_eq!(image::guess_format(&bytes).unwrap(), encoded, "{format:?}");
    }
    let _ = fs::remove_dir_all(&folder);
}

#[gpui::test]
fn a_live_stream_is_screenshotted_as_it_shows(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let folder = test_folder("live-screenshots");
    let _ = fs::remove_dir_all(&folder);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.screenshots.folder = Some(folder.clone())
        })
    });
    let served = test_folder("live-screenshotted");
    let _ = fs::remove_dir_all(&served);
    fs::create_dir_all(&served).unwrap();
    for file in fs::read_dir(stream_media().join("hls")).unwrap() {
        let file = file.unwrap().path();
        fs::copy(&file, served.join(file.file_name().unwrap())).unwrap();
    }
    let addr = http::serve(served.clone(), None);
    let source = Source::parse_url(&format!("http://{addr}/live.m3u8")).unwrap();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![source], cx)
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
    let size = block.read_with(&cx, |view, _| {
        assert!(view.player().is_live());
        view.player().frame().unwrap().size()
    });

    // Gone from the server, as a live stream's past is: it can't be opened
    // again where it was.
    fs::remove_file(served.join("live.m3u8")).unwrap();
    drop(block.update_in(&mut cx, |view, window, cx| view.take_screenshot(window, cx)));
    let saved = || fs::read_dir(&folder).map_or(0, |files| files.count());
    testing::wait_until(&mut cx, |cx| {
        saved() == 1 && block.read_with(cx, |view, _| view.noted().is_some())
    });
    let note = block.read_with(&cx, |view, _| view.noted());
    let note = note.unwrap();
    assert!(note.starts_with("Screenshot saved"), "{note}");
    let file = fs::read_dir(&folder)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let shot = image::open(&file).unwrap();
    assert_eq!(
        (shot.width(), shot.height()),
        size,
        "at the size it plays at"
    );
    let _ = fs::remove_dir_all(&folder);
    let _ = fs::remove_dir_all(&served);
}

/// What `take_screenshot` tells, once it does.
fn when_told(
    mut told: oneshot::Receiver<Result<PathBuf, String>>,
    cx: &mut VisualTestContext,
) -> Result<PathBuf, String> {
    let mut result = None;
    testing::wait_until(cx, |_| {
        result = result.take().or_else(|| told.try_recv().unwrap());
        result.is_some()
    });
    result.unwrap()
}

/// The one who asked gets the reason, and so does the note of the block.
#[gpui::test]
fn a_screenshot_that_is_not_taken_tells_why(cx: &mut TestAppContext) {
    let (sound, mut cx) = playing(testing::fixture("tune.flac"), cx);
    let told = sound.update_in(&mut cx, |view, window, cx| view.take_screenshot(window, cx));
    assert_eq!(when_told(told, &mut cx).unwrap_err(), "No video");
    assert_eq!(note(&sound, &cx).as_deref(), Some("No video"));
}

#[gpui::test]
fn a_screenshot_that_cannot_be_saved_tells_why(cx: &mut TestAppContext) {
    let (block, mut cx) = showing(testing::fixture("clip.mp4"), cx);
    // A file where the folder has to be.
    let folder = test_folder("no-folder-for-screenshots");
    fs::create_dir_all(&folder).unwrap();
    let taken = folder.join("taken");
    fs::write(&taken, "").unwrap();
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.screenshots.folder = Some(taken)));
    let told = block.update_in(&mut cx, |view, window, cx| view.take_screenshot(window, cx));
    let why = when_told(told, &mut cx).unwrap_err();
    assert!(!why.is_empty() && note(&block, &cx).is_some(), "{why}");
}

/// A block's screenshot is deblocked as the block is, and no longer once
/// that's off again.
#[gpui::test]
fn a_blocks_screenshot_is_deblocked_as_the_block_is(cx: &mut TestAppContext) {
    use crate::settings::Deblocking;

    if !media::testing::gpu_draws() {
        return;
    }
    let (block, mut cx) = showing(testing::fixture("clip.mp4"), cx);
    let folder = test_folder("deblocked-screenshots");
    let _ = fs::remove_dir_all(&folder);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.screenshots.folder = Some(folder.clone())
        })
    });
    let [off, strong, off_again] =
        [Deblocking::Off, Deblocking::Strong, Deblocking::Off].map(|to| {
            let told = block.update_in(&mut cx, |view, window, cx| {
                view.set_deblocking_quietly(to, cx);
                view.take_screenshot(window, cx)
            });
            image::open(when_told(told, &mut cx).unwrap())
                .unwrap()
                .into_rgb8()
        });
    assert!(off != strong, "deblocked");
    assert!(off == off_again, "as it was");
    let _ = fs::remove_dir_all(&folder);
}

/// A block's screenshot is debanded as the block is, and no longer once
/// that's off again.
#[gpui::test]
fn a_blocks_screenshot_is_debanded_as_the_block_is(cx: &mut TestAppContext) {
    use crate::settings::Debanding;

    if !media::testing::gpu_draws() {
        return;
    }
    let (block, mut cx) = showing(testing::fixture("clip.mp4"), cx);
    let folder = test_folder("debanded-screenshots");
    let _ = fs::remove_dir_all(&folder);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.screenshots.folder = Some(folder.clone())
        })
    });
    let [off, strong, off_again] = [Debanding::Off, Debanding::Strong, Debanding::Off].map(|to| {
        let told = block.update_in(&mut cx, |view, window, cx| {
            view.set_debanding_quietly(to, cx);
            view.take_screenshot(window, cx)
        });
        image::open(when_told(told, &mut cx).unwrap())
            .unwrap()
            .into_rgb8()
    });
    assert!(off != strong, "debanded");
    assert!(off == off_again, "as it was");
    let _ = fs::remove_dir_all(&folder);
}

/// A block that shows a frame of `file`.
fn showing(file: PathBuf, cx: &mut TestAppContext) -> (Entity<Block>, VisualTestContext) {
    let (block, mut cx) = playing(file, cx);
    testing::wait_until(&mut cx, |cx| {
        block.update(cx, |view, cx| {
            view.background_tick(cx);
            view.player().frame().is_some()
        })
    });
    (block, cx)
}

/// The picture on the clipboard, and the format it's in.
fn copied(cx: &TestAppContext) -> Option<(ImageFormat, Vec<u8>)> {
    match cx.read_from_clipboard()?.into_entries().next()? {
        ClipboardEntry::Image(image) => Some((image.format, image.bytes)),
        ClipboardEntry::String(_) => None,
    }
}

/// What the block says.
fn note(block: &Entity<Block>, cx: &TestAppContext) -> Option<String> {
    block.read_with(cx, |view, _| view.noted())
}

/// Ctrl+Z copies the picture at its full size, as a PNG also when screenshots
/// are saved as JPEG, and saves no file.
#[gpui::test]
fn a_screenshot_is_copied_without_a_file(cx: &mut TestAppContext) {
    let (block, mut cx) = showing(testing::fixture("clip.mp4"), cx);
    let folder = test_folder("copied-screenshots");
    let _ = fs::remove_dir_all(&folder);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.screenshots.folder = Some(folder.clone());
            s.screenshots.format = ScreenshotFormat::Jpeg;
        })
    });
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (format, bytes) = copied(&cx).expect("a picture");
    assert_eq!(format, ImageFormat::Png);
    assert_eq!(
        image::guess_format(&bytes).unwrap(),
        image::ImageFormat::Png
    );
    let shot = image::load_from_memory(&bytes).unwrap();
    let size = block.read_with(&cx, |view, _| view.player().frame().unwrap().size());
    assert_eq!((shot.width(), shot.height()), size);
    assert_eq!(note(&block, &cx).as_deref(), Some("Screenshot copied"));
    assert!(!folder.exists(), "no file is saved");
}

/// If a second screenshot is copied before the first one is ready, the
/// clipboard gets the second, whichever is ready first.
#[gpui::test(iterations = 20)]
fn the_last_of_two_screenshots_is_on_the_clipboard(cx: &mut TestAppContext) {
    let (block, mut cx) = showing(testing::fixture("clip.mp4"), cx);
    let copy = |cx: &mut VisualTestContext| {
        block.update_in(cx, |view, window, cx| view.copy_screenshot(window, cx));
    };
    let turned = |cx: &mut VisualTestContext| {
        block.update(cx, |view, cx| view.rotate(1, cx));
    };
    turned(&mut cx);
    copy(&mut cx);
    turned(&mut cx);
    copy(&mut cx);
    cx.run_until_parked();
    let (_, both) = copied(&cx).expect("a picture");
    copy(&mut cx);
    cx.run_until_parked();
    let (_, last) = copied(&cx).expect("a picture");
    assert!(both == last, "the clipboard has the first of the two");
}

/// Without a picture to copy, the clipboard keeps what it has, and the block
/// says why.
#[gpui::test]
fn sound_has_no_screenshot_to_copy(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(testing::fixture("tune.flac"), cx);
    cx.write_to_clipboard(ClipboardItem::new_string("kept".into()));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(text.as_deref(), Some("kept"));
    assert_eq!(note(&block, &cx).as_deref(), Some("No video"));
}

/// If the file can't be read any more, the clipboard keeps what it has, and
/// the block says that the screenshot failed.
#[gpui::test]
fn a_screenshot_that_fails_leaves_the_clipboard(cx: &mut TestAppContext) {
    let folder = test_folder("copied-from-a-lost-file");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("clip.mp4");
    fs::copy(testing::fixture("clip.mp4"), &file).unwrap();
    let (block, mut cx) = showing(file.clone(), cx);
    fs::remove_file(&file).unwrap();
    cx.write_to_clipboard(ClipboardItem::new_string("kept".into()));
    block.update_in(&mut cx, |view, window, cx| view.copy_screenshot(window, cx));
    cx.run_until_parked();
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(text.as_deref(), Some("kept"));
    let said = note(&block, &cx).expect("a note");
    assert!(said.starts_with("Can't take the screenshot: "), "{said}");
    let _ = fs::remove_dir_all(&folder);
}

/// Some systems let only the app with the focus set the clipboard. The user
/// can go to another app before the picture is ready, and gets it there.
#[gpui::test]
fn a_screenshot_is_copied_though_the_focus_goes_meanwhile(cx: &mut TestAppContext) {
    let (block, mut cx) = showing(testing::fixture("clip.mp4"), cx);
    let copy = |cx: &mut VisualTestContext| {
        block.update_in(cx, |view, window, cx| view.copy_screenshot(window, cx));
    };
    copy(&mut cx);
    cx.set_clipboard_unfocused(true);
    cx.run_until_parked();
    assert!(copied(&cx).is_some());
    assert_eq!(note(&block, &cx).as_deref(), Some("Screenshot copied"));

    // Without the focus from the start, the block says that it did not work.
    cx.write_to_clipboard(ClipboardItem::new_string("kept".into()));
    copy(&mut cx);
    cx.run_until_parked();
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(text.as_deref(), Some("kept"));
    let said = note(&block, &cx).expect("a note");
    assert!(said.starts_with("Can't take the screenshot: "), "{said}");
}

/// A screenshot of 360° video is what the block shows of it, in its shape, and
/// another once it looks elsewhere. Flat, it is the whole picture.
#[gpui::test]
fn a_screenshot_of_a_view_into_a_sphere_is_the_view(cx: &mut TestAppContext) {
    use media::sphere::Projection;

    let (block, mut cx) = showing(testing::fixture("clip.mp4"), cx);
    let shot = |cx: &mut VisualTestContext| {
        let request = block.update_in(cx, |view, window, cx| view.screenshot(window, cx));
        let bytes = png(&request.unwrap()).unwrap().bytes;
        image::load_from_memory(&bytes).unwrap().into_rgb8()
    };
    let flat = shot(&mut cx);
    let picture = block.read_with(&cx, |view, _| view.framing().unwrap().size);
    assert_eq!(
        flat.dimensions(),
        (picture.0.round() as u32, picture.1.round() as u32)
    );
    block.update(&mut cx, |view, cx| {
        view.set_projection(Some(Projection::Full), cx);
    });
    let front = shot(&mut cx);
    let area = block.read_with(&cx, |view, _| view.drawn_in().get().size);
    let shape = |(width, height): (u32, u32)| width as f32 / height as f32;
    let expected = area.width / area.height;
    assert!((shape(front.dimensions()) - expected).abs() < 0.02);
    assert!(front.width() as f32 >= f32::from(area.width) - 1.);
    assert_eq!(shot(&mut cx), front);
    block.update(&mut cx, |view, cx| {
        for _ in 0..4 {
            view.look_towards(crate::block::Towards::Right, cx);
        }
    });
    let right = shot(&mut cx);
    assert_eq!(right.dimensions(), front.dimensions());
    assert_ne!(right, front);
}
