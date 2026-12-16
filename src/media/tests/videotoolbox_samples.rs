//! Files put in `ignore/`.

use super::tests::{assert_alike, drawn, drawn_as, on_the_cpu, on_the_gpu};
use super::*;

#[test]
fn the_gpu_develops_the_prores_raw_sample_as_the_cpu_does() {
    use crate::media::tests::decoded_first_frame;

    let Some(path) = crate::testing::ignored("prores/Filmplusgear-ProRes-RAW-testfiles-6.mov")
    else {
        return;
    };
    let frame = decoded_first_frame(&path);
    let mosaic = on_the_gpu(&frame);
    let gpu = drawn(&mosaic, (4096, 2160));
    assert_alike(&gpu, &on_the_cpu(&frame), 4096, "the sample");
}

/// The credits on black of a Dolby Vision profile 7 sample, whose shots'
/// level 1 says they're no brighter than 0.008 nits, under the 100 nits
/// Dolby's tools give a shot's brightest at least, decoded on the GPU and
/// drawn for an SDR screen: by the video's own curves as by BT.2390's,
/// their text bright.
#[test]
fn credits_on_black_whose_shots_level_1_is_too_dim_draw_as_by_bt2390() {
    use crate::media::picture::Picture;
    use crate::media::tests::first_frame;
    use gpui::{DevicePixels, size};

    let Some(path) = crate::testing::ignored("titles-on-black-dv-p7.mkv") else {
        return;
    };
    let Picture::Frame(surface) = first_frame(&path, true) else {
        panic!("HDR frames go to the GPU");
    };
    let at = (960, 540);
    let mut sdr = gpui::OffscreenSurfaces::new(size(DevicePixels(960), DevicePixels(540)), 1.0);
    let tone = |own| hdr::ToneMapping {
        own,
        curve: hdr::ToneCurve::Bt2390,
    };
    let own = drawn_as(&mut sdr, &[&surface], at, tone(true));
    let bt2390 = drawn_as(&mut sdr, &[&surface], at, tone(false));
    assert!(own == bt2390, "not as by BT.2390");
    let brightest = own.iter().flatten().fold(0.0, |a: f32, &b| a.max(b));
    assert!(brightest > 0.8, "the brightest is {brightest} of SDR white");
}
