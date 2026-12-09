use std::fs;

use gpui::TestAppContext;

use super::*;
use crate::files::test_folder;
use crate::media::Source;
use crate::media::tests::{http, stream_media};
use crate::settings::{JPEG_QUALITY_RANGE, Save, ScreenshotFormat, Settings};
use crate::testing;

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
            .read_with(cx, |player_window, _| player_window.players())
            .unwrap()
    };
    assert!(testing::wait_until(&mut cx, |cx| players(cx).len() == 1));
    let block = players(&cx).remove(0);
    assert!(testing::wait_until(&mut cx, |cx| {
        testing::all_started(window, 1, cx)
            && block.read_with(cx, |view, _| view.player().frame().is_some())
    }));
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
        block.update_in(&mut cx, |view, window, cx| view.take_screenshot(window, cx));
        assert!(
            testing::wait_until(&mut cx, |_| saved() == taken + 1),
            "{format:?} saved"
        );
        let file = fs::read_dir(&folder)
            .unwrap()
            .map(|file| file.unwrap().path())
            .find(|file| file.extension().unwrap() == format.extension())
            .expect("named for its format");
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
            .read_with(cx, |player_window, _| player_window.players())
            .unwrap()
    };
    assert!(
        testing::wait_until(&mut cx, |cx| players(cx).len() == 1),
        "it opens"
    );
    let block = players(&cx).remove(0);
    let showing = testing::wait_until(&mut cx, |cx| {
        testing::all_started(window, 1, cx)
            && block.read_with(cx, |view, _| view.player().frame().is_some())
    });
    assert!(showing, "it plays");
    let size = block.read_with(&cx, |view, _| {
        assert!(view.player().is_live());
        view.player().frame().unwrap().size()
    });

    // Gone from the server, as a live stream's past is: it can't be opened
    // again where it was.
    fs::remove_file(served.join("live.m3u8")).unwrap();
    block.update_in(&mut cx, |view, window, cx| view.take_screenshot(window, cx));
    let saved = || fs::read_dir(&folder).map_or(0, |files| files.count());
    let said = testing::wait_until(&mut cx, |cx| {
        saved() == 1 && block.read_with(cx, |view, _| view.noted().is_some())
    });
    let note = block.read_with(&cx, |view, _| view.noted());
    assert!(said, "saved: {note:?}");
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
