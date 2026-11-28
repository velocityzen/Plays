use super::*;

fn close(a: [f32; 2], b: [f32; 2]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
}

#[test]
fn a_canvas_fitted_to_a_pictures_height_is_centred_across_it() {
    // 1920×1080 on a 1920×800 encode: 26% narrower, in the middle.
    let [left, width] = across(16.0 / 9.0, 2.4);
    assert!(close([left, width], [0.12963, 0.74074]), "{left} {width}");
    // 16:9 on 4:3: past its sides.
    assert!(close(
        across(16.0 / 9.0, 4.0 / 3.0),
        [-1.0 / 6.0, 4.0 / 3.0]
    ));
    // Of its own shape: all of it.
    assert_eq!(across(1.5, 1.5), [0.0, 1.0]);
}

#[test]
fn a_canvas_or_picture_of_no_shape_takes_all_of_it() {
    for (canvas, picture) in [
        (0.0, 1.5),
        (-1.0, 1.5),
        (1.5, 0.0),
        (f32::NAN, 1.5),
        (1.5, f32::INFINITY),
        (f32::INFINITY, 1.5),
    ] {
        assert_eq!(across(canvas, picture), [0.0, 1.0], "{canvas} on {picture}");
    }
}

#[test]
fn sd_video_fixes_the_shape_a_canvas_fits_to() {
    assert_eq!(sd_shape((720, 480)), Some(1.5));
    assert_eq!(sd_shape((720, 576)), Some(1.25));
    for video in [
        (1920, 1080),
        (1280, 720),
        (720, 404),
        (704, 576),
        (480, 720),
    ] {
        assert_eq!(sd_shape(video), None, "{video:?}");
    }
}
