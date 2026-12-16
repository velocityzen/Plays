use super::*;
use crate::{point, px, size};

/// An output of a mode of `across`×`down` pixels at `scale`.
fn output(across: i32, down: i32, scale: i32) -> Output {
    Output {
        name: Some("DP-1".to_owned()),
        description: None,
        scale,
        bounds: Bounds::new(
            point(DevicePixels(0), DevicePixels(0)),
            size(DevicePixels(across), DevicePixels(down)),
        ),
    }
}

#[test]
fn an_output_at_a_scale_is_its_mode_in_pixels_and_its_bounds_scaled() {
    let display = WaylandDisplay::of(ObjectId::null(), &output(3840, 2160, 2), 2.0);
    assert_eq!(display.bounds().size, size(px(1920.), px(1080.)));
    let pixels = size(DevicePixels(3840), DevicePixels(2160));
    assert_eq!(display.pixel_size(), Some(pixels));
    // A window at a fractional scale has its display's bounds at that.
    let fractional = WaylandDisplay::of(ObjectId::null(), &output(3840, 2160, 2), 1.5);
    assert_eq!(fractional.bounds().size, size(px(2560.), px(1440.)));
    assert_eq!(fractional.pixel_size(), Some(pixels));
}

#[test]
fn an_output_at_no_scale_is_its_mode_both_ways() {
    let display = WaylandDisplay::of(ObjectId::null(), &output(1920, 1080, 1), 1.0);
    assert_eq!(display.bounds().size, size(px(1920.), px(1080.)));
    assert_eq!(
        display.pixel_size(),
        Some(size(DevicePixels(1920), DevicePixels(1080)))
    );
}
