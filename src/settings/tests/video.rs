use super::*;

#[test]
fn upscaling_steps_round_each_way_from_smooth_through_sharp_to_nearest() {
    use Upscaling::{Nearest, Sharp, Smooth};

    assert_eq!(
        [Smooth, Sharp, Nearest].map(|u| u.step(false)),
        [Sharp, Nearest, Smooth]
    );
    assert_eq!(
        [Smooth, Sharp, Nearest].map(|u| u.step(true)),
        [Nearest, Smooth, Sharp]
    );
    assert_eq!(
        [Smooth, Sharp, Nearest].map(Upscaling::drawn),
        [
            gpui::Upscaling::Smooth,
            gpui::Upscaling::Sharp,
            gpui::Upscaling::Nearest
        ]
    );
}

#[test]
fn deblocking_steps_round_each_way_from_off_through_light_to_strong() {
    use Deblocking::{Light, Off, Strong};

    assert_eq!(
        [Off, Light, Strong].map(|d| d.step(false)),
        [Light, Strong, Off]
    );
    assert_eq!(
        [Off, Light, Strong].map(|d| d.step(true)),
        [Strong, Off, Light]
    );
    assert_eq!(
        [Off, Light, Strong].map(Deblocking::filtered),
        [
            filters::Deblock::Off,
            filters::Deblock::Light,
            filters::Deblock::Strong
        ]
    );
}

#[test]
fn debanding_steps_round_each_way_from_off_through_light_to_strong() {
    use Debanding::{Light, Off, Strong};

    assert_eq!(
        [Off, Light, Strong].map(|d| d.step(false)),
        [Light, Strong, Off]
    );
    assert_eq!(
        [Off, Light, Strong].map(|d| d.step(true)),
        [Strong, Off, Light]
    );
    assert_eq!(
        [Off, Light, Strong].map(Debanding::filtered),
        [
            filters::Deband::Off,
            filters::Deband::Light,
            filters::Deband::Strong
        ]
    );
}
