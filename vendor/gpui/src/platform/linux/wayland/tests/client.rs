use wayland_client::protocol::wl_output::Transform;

use super::*;

/// An output at `(10, 20)` of a mode of 1920×1080 pixels, at a scale of 2,
/// turned by `transform`, or told none.
fn output(transform: Option<Transform>) -> Output {
    let mut output = InProgressOutput {
        scale: Some(2),
        position: Some(point(DevicePixels(10), DevicePixels(20))),
        size: Some(size(DevicePixels(1920), DevicePixels(1080))),
        ..InProgressOutput::default()
    };
    if let Some(transform) = transform {
        output.turned = turned(WEnum::Value(transform));
    }
    output.complete().expect("its place and mode")
}

/// The size of `output`, in pixels across and down.
fn across_down(output: &Output) -> (i32, i32) {
    (output.bounds.size.width.0, output.bounds.size.height.0)
}

#[test]
fn an_output_turned_a_quarter_is_as_high_as_its_mode_is_wide() {
    for transform in [
        Transform::_90,
        Transform::_270,
        Transform::Flipped90,
        Transform::Flipped270,
    ] {
        let output = output(Some(transform));
        assert_eq!(across_down(&output), (1080, 1920), "{transform:?}");
        assert_eq!(
            output.bounds.origin,
            point(DevicePixels(10), DevicePixels(20))
        );
        let display = output.bounds.to_pixels(output.scale as f32).size;
        assert_eq!(display, size(px(540.), px(960.)), "{transform:?}");
    }
}

#[test]
fn an_output_upright_upside_down_or_flipped_is_its_mode() {
    for transform in [
        Transform::Normal,
        Transform::_180,
        Transform::Flipped,
        Transform::Flipped180,
    ] {
        assert_eq!(
            across_down(&output(Some(transform))),
            (1920, 1080),
            "{transform:?}"
        );
    }
}

#[test]
fn an_output_that_says_no_transform_is_its_mode() {
    assert_eq!(across_down(&output(None)), (1920, 1080));
}

#[test]
fn a_transform_the_protocol_doesnt_know_yet_isnt_turned() {
    assert!(!turned(WEnum::Unknown(8)));
    assert!(turned(WEnum::Value(Transform::_90)));
}
