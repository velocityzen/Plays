use super::*;

#[test]
fn hevc_of_two_layers_decodes_its_base_layer_on_the_gpu() {
    use crate::media::decoder::base_layer::tests::macos::two_layer_media;
    use crate::media::still;
    use crate::media::tests::{block_differences, first_frame};

    let path = two_layer_media();
    let (stream, packets) = video(&path);
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    let gpu = decoder.hardware.is_some();
    assert_eq!(
        decoder.base.is_some(),
        gpu,
        "packets go as they are to the CPU"
    );
    assert_eq!(
        shown(&mut decoder, &packets),
        (tenths(10), gpu.then_some("VideoToolbox"))
    );
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    assert!(decoder.base.is_none());
    assert_eq!(shown(&mut decoder, &packets), (tenths(10), None));

    // The same picture either way, as `surfaces_match_software_colors`
    // compares them.
    let [gpu, cpu] =
        [true, false].map(|hardware| still::shown(&first_frame(&path, hardware), false).unwrap());
    assert_eq!((gpu.width, gpu.height), (cpu.width, cpu.height));
    let (width, height) = (gpu.width as usize, gpu.height as usize);
    let (gpu, cpu) = (&gpu.pixels, &cpu.pixels);
    let (mean, p90) = block_differences(
        width,
        height,
        |x, y, c| f64::from(gpu[y * width + x][c]) / 257.0,
        |x, y, c| f64::from(cpu[y * width + x][c]) / 257.0,
    );
    assert!(
        mean < 1.5 && p90 < 3.0,
        "{mean:.2} levels apart on average, {p90:.2} at the 90th percentile"
    );
}

/// HDR with alpha in memory is drawn converted on the CPU, which keeps its
/// alpha, where without it is a surface, which wouldn't.
#[test]
fn hdr_with_alpha_in_memory_is_drawn_with_it_not_as_a_surface() {
    use crate::media::tests::grey_hdr10_444;

    let shared = Shared::new(None, 1.0);
    let session = session(&shared);
    let mut show = Show {
        max_short_side: None,
        scaler: None,
        frames: os::Frames::default(),
    };
    let opaque = show.in_memory(&grey_hdr10_444(610, false), &session);
    assert!(matches!(opaque, Some(Picture::Frame(_))), "a surface");
    let clear = show.in_memory(&grey_hdr10_444(610, true), &session);
    assert!(matches!(clear, Some(Picture::Image(_))), "converted");
}
