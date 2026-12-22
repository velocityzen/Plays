//! Files put in `ignore/`.

use super::tests::{cast_bent, changes, loaded_from};
use super::*;
use crate::cast::fake::FakeTarget;
use crate::cast::target::Shows;
use crate::testing::ignored;
use stream_server::VideoPlan;

/// Dolby Vision the device shows goes as it is, with it, for the block's
/// HDR gamma alone, which the cast doesn't say it does; another gamma
/// leaves it so.
#[test]
fn leaves_dolby_vision_the_device_shows_as_it_is_for_a_gamma_alone() {
    let Some(video) = ignored("DV8_TEST.mp4") else {
        return;
    };
    let fake = FakeTarget::default();
    let device = fake.add("Apple TV", Shows::Video);
    let (mut worker, shared) = cast_bent(&fake, &device, video);
    assert!(
        matches!(
            worker.item.cast.plan().video,
            Some(VideoPlan::Copy {
                dolby_vision: true,
                ..
            })
        ),
        "{:?}",
        worker.item.cast.plan()
    );
    assert!(matches!(
        shared.lock().phase,
        Phase::On {
            adjusts_picture: false,
            ..
        }
    ));
    let brighter = Changes {
        adjustments: Some(Adjustments {
            gamma: 1.3,
            ..Adjustments::default()
        }),
        ..Changes::default()
    };
    worker.apply(changes(brighter)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0], "served again");
    assert_eq!(worker.item.request.adjustments, brighter.adjustments);
    assert!(matches!(
        shared.lock().phase,
        Phase::On {
            adjusts_picture: false,
            ..
        }
    ));
}
