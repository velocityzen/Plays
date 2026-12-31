use super::*;

/// Each channel of `still`'s pixel at `x`, `y`, 0 to 255.
fn levels(still: &Still) -> impl Fn(usize, usize, usize) -> f64 + '_ {
    let width = still.width as usize;
    move |x, y, c| f64::from(still.pixels[y * width + x][c]) / 257.0
}

/// Hardware-decoded frames stay on the GPU: read back, they're seen in the
/// colors they show in, as the same frame decoded in software, and HDR is
/// kept as the file has it.
#[test]
fn a_surface_is_seen_in_the_colors_it_shows() {
    use crate::testing::made::media;
    use crate::tests::{
        MASTERED_AT_1000_NITS, block_differences, converted_first_frame, first_frame, hdr_media,
        hdr_media_in, lean,
    };

    let sdr = |name: &str, source: &str| {
        let args = [
            "-f", "lavfi", "-i", source, "-c:v", "libx264", "-crf", "8", "-pix_fmt", "yuv420p",
        ];
        media(name, &args)
    };
    let cases = [
        // Its bars are colors at their fullest, which a wrong range clips
        // as a right one does: the gradients' are in between.
        (
            "sd",
            sdr("colors-sd.mp4", "testsrc2=size=640x360:rate=30:duration=1"),
            None,
        ),
        (
            "gradients",
            sdr("gradients.mp4", "gradients=size=640x360:rate=30:duration=1"),
            None,
        ),
        (
            "hdr10",
            hdr_media("hdr10.mp4", "smpte2084"),
            Some(Transfer::Pq),
        ),
        (
            "hlg",
            hdr_media("hlg.mp4", "arib-std-b67"),
            Some(Transfer::Hlg),
        ),
        // Tone mapped to the peak it was mastered for.
        (
            "hdr10, mastered",
            hdr_media_in(
                "hdr10-mastered.mp4",
                "smpte2084",
                false,
                MASTERED_AT_1000_NITS,
            ),
            Some(Transfer::Pq),
        ),
    ];
    let mut failed = Vec::new();
    for (name, path, transfer) in cases {
        let surface = first_frame(&path, true);
        assert!(matches!(surface, Picture::Frame(_)), "{name}: on the GPU");
        let (width, height, bgra) = converted_first_frame(&path);
        let shows = shown(&surface, Look::default(), false).unwrap();
        assert_eq!(
            (shows.width as usize, shows.height as usize),
            (width, height),
            "{name}: sizes differ"
        );
        let software = |x: usize, y: usize, c: usize| f64::from(bgra[(y * width + x) * 4 + 2 - c]);
        let kept = shown(&surface, Look::default(), true).unwrap();
        assert_eq!(kept.hdr, transfer, "{name}: HDR kept as it is");
        let file = grab(
            &Shot::new(Source::File(path.clone()), 0, 0),
            crate::picture::Look::default(),
            true,
        )
        .unwrap();
        // As `surfaces_match_software_colors` compares them. Tone mapping
        // takes the brightest to white however they're read, as HDR kept
        // doesn't.
        type Levels<'a> = &'a dyn Fn(usize, usize, usize) -> f64;
        let mut compare = |what: &str, a: Levels, b: Levels| {
            let (mean, p90) = block_differences(width, height, a, b);
            if !(mean < 1.5 && p90 < 3.0) {
                let lean = lean(width, height, a, b);
                failed.push(format!(
                    "{name}, {what}: colors differ by {mean:.2} levels on average, {p90:.2} at the 90th percentile, leaning {lean:.2?}"
                ));
            }
        };
        compare("shown", &levels(&shows), &software);
        compare("kept", &levels(&kept), &levels(&file));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Dolby Vision read back from a surface comes without its RPU, so its
/// reshaping comes apart: kept as PQ, or tone mapped as a player shows it.
#[test]
fn dolby_vision_read_back_is_reshaped_and_kept_or_tone_mapped() {
    use crate::hdr::{REFERENCE_WHITE_NITS, nits_to_pq, pq_to_nits};

    let reshaping = ::hdr::testing::reshaping();
    // 2 × 2 of one IPT color, ten bits high in sixteen: past the knee,
    // where the peak it was mastered for tells.
    let (i, pt) = (0.9, 0.45);
    let code = |value: f32| (((value * 1024.0).round() as u16) << 6).to_le_bytes();
    let luma = [code(i); 4].concat();
    let chroma = [code(pt); 2].concat();
    let colors = Colors {
        range: color::Range::MPEG,
        space: color::Space::BT2020NCL,
        primaries: color::Primaries::BT2020,
        transfer: color::TransferCharacteristic::Unspecified,
    };
    let frame = frame_of(Pixel::P010LE, (2, 2), &[(&luma, 4), (&chroma, 4)], colors).unwrap();
    let signal = |value: f32| f32::from(u16::from_le_bytes(code(value))) / 65536.0;
    let light = reshaping.lms_to_rgb(
        reshaping
            .lms_signal([signal(i), signal(pt), signal(pt)])
            .map(pq_to_nits),
    );

    let kept = os::reshaped(&frame, &reshaping, Look::default(), true).unwrap();
    assert_eq!(kept.hdr, Some(Transfer::Pq));
    for (c, nits) in light.iter().enumerate() {
        let got = f32::from(kept.pixels[0][c]) / 65535.0;
        assert!((got - nits_to_pq(*nits)).abs() < 1e-3, "{c}: {got}");
    }

    let look = Look {
        gamma: [2.0, 1.25],
        tone: hdr::ToneMapping {
            own: false,
            curve: hdr::ToneCurve::Reinhard,
        },
        colors: None,
    };
    let shows = os::reshaped(&frame, &reshaping, look, false).unwrap();
    assert_eq!(shows.hdr, None);
    let mut mapper = ToneMapper::new(Transfer::Pq);
    mapper.set_gamma(1.25);
    mapper.set_tone_curve(hdr::ToneCurve::Reinhard);
    // To the peak of the display it was mastered on.
    mapper.set_peak(reshaping.peak_nits());
    let [b, g, r, _] = mapper.output(light.map(|nits| nits / REFERENCE_WHITE_NITS));
    for (c, want) in [r, g, b].into_iter().enumerate() {
        let got = shows.pixels[0][c] / 257;
        assert!(got.abs_diff(u16::from(want)) <= 1, "{c}: {got} for {want}");
    }
}
