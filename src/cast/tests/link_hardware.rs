//! Casts that re-encode, which need a hardware encoder.

use super::tests::{cast_bent, changes, gamma_alone, loaded_from, worker};

use super::*;
use stream_server::{Hdr, Profile, VideoCodec, VideoPlan};
use subtitles::typeset::Typesetter;

use crate::cast::fake::FakeTarget;
use crate::cast::target::Shows;
use crate::testing::{fixture, ignored};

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
    // One of each font, as the app makes one.
    let (helvetica, courier) = (typesetter(&cx, "Helvetica"), typesetter(&cx, "Courier"));
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    fake.screen(&device).lock().profile = Profile {
        max_size: Some((80, 60)),
        ..Profile::default()
    };
    let (mut drawing, _) = worker(&fake, &device);
    drawing.apply(subtitles_drawn(&helvetica, false)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0], "drawn in");
    assert!(drawing.item.cast.plan().subtitles.is_some());
    drawing.apply(subtitles_drawn(&helvetica, false)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0], "drawn so already");
    drawing.apply(subtitles_drawn(&courier, false)).unwrap();
    assert_eq!(
        loaded_from(&fake, &device),
        [0.0, 1.0, 1.0],
        "in another font"
    );

    let beside = fake.add("TV2", Shows::Video);
    let (mut copying, _) = worker(&fake, &beside);
    copying.apply(subtitles_drawn(&helvetica, false)).unwrap();
    assert_eq!(loaded_from(&fake, &beside), [0.0], "beside it");
    assert_eq!(copying.item.cast.plan().subtitles, None);
    copying.apply(subtitles_drawn(&courier, false)).unwrap();
    assert_eq!(loaded_from(&fake, &beside), [0.0], "not drawn");
    copying.apply(subtitles_drawn(&helvetica, true)).unwrap();
    assert_eq!(loaded_from(&fake, &beside), [0.0, 1.0], "always drawn in");
    assert!(copying.item.cast.plan().subtitles.is_some());
    cx.quit();
}

/// Dolby Vision cropped too is served again re-encoded to HDR10, the
/// gamma done with the crop, and the cast says it adjusts the picture;
/// with the gamma alone again, it goes as it is once more.
#[test]
fn bends_dolby_vision_cropped_too() {
    if !stream_server::testing::encodes_here(VideoCodec::Hevc, true) {
        return;
    }
    let Some(video) = ignored("DV8_TEST.mp4") else {
        return;
    };
    let fake = FakeTarget::default();
    let device = fake.add("Apple TV", Shows::Video);
    let (mut worker, shared) = cast_bent(&fake, &device, video);
    let alone = gamma_alone();
    let cropped = Changes {
        adjustments: alone.adjustments.map(|gamma| Adjustments {
            crop: Some(1.0),
            ..gamma
        }),
        ..alone
    };
    worker.apply(changes(cropped)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0], "cropped");
    let plan = worker.item.cast.plan();
    assert!(
        matches!(
            plan.video,
            Some(VideoPlan::Encode {
                hdr: Some(Hdr::Hdr10),
                ..
            })
        ),
        "{plan:?}"
    );
    assert_eq!(plan.adjustments, cropped.adjustments);
    assert!(matches!(
        shared.lock().phase,
        Phase::On {
            adjusts_picture: true,
            ..
        }
    ));

    worker.apply(changes(alone)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0, 1.0], "gamma alone");
    assert!(matches!(
        worker.item.cast.plan().video,
        Some(VideoPlan::Copy {
            dolby_vision: true,
            ..
        })
    ));
    assert!(matches!(
        shared.lock().phase,
        Phase::On {
            adjusts_picture: false,
            ..
        }
    ));
}

/// What draws text in `font`, with `cx`'s text system.
fn typesetter(cx: &gpui::TestAppContext, font: &str) -> Arc<dyn Typesetter> {
    let text_system = cx.update(|cx| cx.text_system().clone());
    Arc::new(subtitles::render::Typesetter::new(
        text_system,
        font.to_owned().into(),
    ))
}

/// The clip's subtitle file picked, drawn in by `typesetter`, from 1s.
fn subtitles_drawn(typesetter: &Arc<dyn Typesetter>, always: bool) -> Command {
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
                typesetter: Arc::clone(typesetter),
                style,
                always,
            }),
        })),
        start: 1.0,
        autoplay: true,
    }
}
