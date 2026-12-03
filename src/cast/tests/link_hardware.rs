//! Casts that re-encode, which need a hardware encoder.

use super::tests::{loaded_from, worker};

use super::*;
use stream_server::{Profile, VideoCodec};

use crate::cast::fake::FakeTarget;
use crate::cast::target::Shows;
use crate::testing::fixture;

/// Text subtitles drawn into the video it re-encodes serve it again from
/// where it was as they're picked, and as they're to be drawn otherwise;
/// beside video it copies, they're served as they are, but when they're
/// always to be drawn in.
#[test]
fn serves_the_media_again_to_draw_text_subtitles_into_it() {
    if !stream_server::testing::encodes_here(VideoCodec::H264, false) {
        return;
    }
    let cx = gpui::TestAppContext::with_native_text();
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    fake.screen(&device).lock().profile = Profile {
        max_size: Some((80, 60)),
        ..Profile::default()
    };
    let (mut drawing, _) = worker(&fake, &device);
    drawing
        .apply(subtitles_drawn(&cx, "Helvetica", false))
        .unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0], "drawn in");
    assert!(drawing.cast.plan().subtitles.is_some());
    drawing
        .apply(subtitles_drawn(&cx, "Helvetica", false))
        .unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0], "drawn so already");
    drawing
        .apply(subtitles_drawn(&cx, "Courier", false))
        .unwrap();
    assert_eq!(
        loaded_from(&fake, &device),
        [0.0, 1.0, 1.0],
        "in another font"
    );

    let beside = fake.add("TV2", Shows::Video);
    let (mut copying, _) = worker(&fake, &beside);
    copying
        .apply(subtitles_drawn(&cx, "Helvetica", false))
        .unwrap();
    assert_eq!(loaded_from(&fake, &beside), [0.0], "beside it");
    assert_eq!(copying.cast.plan().subtitles, None);
    copying
        .apply(subtitles_drawn(&cx, "Courier", false))
        .unwrap();
    assert_eq!(loaded_from(&fake, &beside), [0.0], "not drawn");
    copying
        .apply(subtitles_drawn(&cx, "Helvetica", true))
        .unwrap();
    assert_eq!(loaded_from(&fake, &beside), [0.0, 1.0], "always drawn in");
    assert!(copying.cast.plan().subtitles.is_some());
    cx.quit();
}

/// The clip's subtitle file picked, drawn in as `font` says, from 1s.
fn subtitles_drawn(cx: &gpui::TestAppContext, font: &str, always: bool) -> Command {
    let style = crate::settings::SubtitleStyle::default();
    Command::Subtitles {
        subtitles: Some(Box::new(SubtitleChoice {
            source: SubtitleSource::File {
                path: fixture("clip.srt"),
                stream: 0,
                encoding: None,
                class: None,
            },
            language: None,
            name: "clip".into(),
            style: style.clone(),
            text: Some(stream_server::TextDrawing {
                text_system: cx.update(|cx| cx.text_system().clone()),
                style,
                font: font.to_owned().into(),
                always,
            }),
        })),
        start: 1.0,
        autoplay: true,
    }
}
