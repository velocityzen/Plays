use super::*;

/// A hardware encoder at 32 × 16, 10-bit HEVC or 8-bit H.264, tagged with
/// `colors`, else BT.709, reshaping Dolby Vision's IPT if it `reshapes`.
fn video_encoder(ten_bit: bool, colors: Option<Colors>, reshapes: bool) -> VideoEncoder {
    crate::init();
    let codec = if ten_bit {
        VideoCodec::Hevc
    } else {
        VideoCodec::H264
    };
    let encoder = crate::encode::video_encoder(codec, 32, 16, ten_bit).expect("a hardware encoder");
    VideoEncoder::open(&VideoSettings {
        encoder,
        codec,
        width: 32,
        height: 16,
        ten_bit,
        bit_rate: 1_000_000,
        time_base: Rational::new(1, 25),
        frame_rate: Some(Rational::new(25, 1)),
        colors,
        reshapes,
        global_header: false,
    })
    .expect("the encoder opens")
}

/// HDR going into an encoding tagged BT.709 is fitted to SDR, at either
/// depth, so its reference white shows nearly as SDR's white, not as the
/// dim grey PQ's code for it is taken for BT.709's. An encoding keeping
/// HDR's colors gets its codes as they are, and IPT (Dolby Vision's
/// profile 20) is only scaled.
#[test]
fn fits_hdr_to_sdr_for_an_encoding_tagged_bt709() {
    use crate::hdr::tests::{grey, luma, pq};
    use ffmpeg::color::{Space, TransferCharacteristic};
    let white = pq(203.0);
    let pq_white = grey(TransferCharacteristic::SMPTE2084, Space::BT2020NCL, white);
    let mut ipt = pq_white.clone();
    // SAFETY: the frame is ours, and IPT-C2 a value FFmpeg names.
    unsafe { (*ipt.as_mut_ptr()).colorspace = ffi::AVColorSpace::AVCOL_SPC_IPT_C2 };

    for ten_bit in [false, true] {
        let mut sdr = video_encoder(ten_bit, None, false);
        let fitted = sdr.scale(&pq_white).unwrap();
        assert!(luma(&fitted) > 0.9, "{ten_bit}: {}", luma(&fitted));
        let scaled = sdr.scale(&ipt).unwrap();
        assert!((luma(&scaled) - white).abs() < 0.01, "{ten_bit}");
    }
    let mut kept = video_encoder(true, Some(Colors::HDR10), false);
    let scaled = kept.scale(&pq_white).unwrap();
    assert!((luma(&scaled) - white).abs() < 0.01, "{}", luma(&scaled));
}

/// Dolby Vision's IPT is reshaped by its RPU: into HDR10 for an encoding
/// keeping HDR10's colors, so its reference white has PQ's code for 203
/// nits, and fitted to SDR otherwise, as HDR10 is, so it shows nearly as
/// SDR's white. Grey stays grey either way.
#[test]
fn reshapes_dolby_visions_ipt_into_hdr10_or_sdr() {
    use ::hdr::testing::NEUTRAL;

    use crate::hdr::TV_GAMMA;
    use crate::hdr::tests::{luma, pq, rpu_frame, sdr_tags};
    use ffmpeg_safe::Tags;
    let neutral = (NEUTRAL * 1024.0).round() as u16;
    // The luma code this frame's curve, x² / 2 + 1/4 there, reshapes to
    // PQ's code for 203 nits.
    let white = rpu_frame([833, neutral, neutral]);
    let chroma = |frame: &ffmpeg::frame::Video| {
        let (data, stride) = ffmpeg_safe::plane(frame, 1).unwrap();
        let at = stride * 4 + 16;
        [0, 2].map(|i| u16::from_le_bytes([data[at + i], data[at + i + 1]]) >> 6)
    };

    let mut hdr10 = video_encoder(true, Some(Colors::HDR10), true);
    let reshaped = hdr10.scale(&white).unwrap();
    assert!(
        (luma(&reshaped) - pq(203.0)).abs() < 0.005,
        "{}",
        luma(&reshaped)
    );
    assert!(chroma(&reshaped).iter().all(|c| c.abs_diff(512) <= 1));
    assert_eq!(
        Tags::of_frame(&reshaped),
        Tags {
            primaries: ffi::AVColorPrimaries::AVCOL_PRI_BT2020 as u32,
            transfer: ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084 as u32,
            space: ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL as u32,
            range: ffi::AVColorRange::AVCOL_RANGE_MPEG as u32,
        }
    );

    for ten_bit in [false, true] {
        let mut sdr = video_encoder(ten_bit, None, true);
        let fitted = sdr.scale(&white).unwrap();
        let light = luma(&fitted).powf(f64::from(TV_GAMMA));
        assert!((0.75..0.95).contains(&light), "{ten_bit}: {light}");
        assert_eq!(Tags::of_frame(&fitted), sdr_tags());
    }
    // Not reshaped, its chroma stays IPT's, which YCbCr shows green.
    let mut scaled = video_encoder(true, Some(Colors::HDR10), false);
    let scaled = scaled.scale(&white).unwrap();
    assert!(chroma(&scaled).iter().all(|c| c.abs_diff(neutral) <= 1));
}

/// Dolby Vision's IPT reshaped into HDR10 has HDR10's values as its RPU
/// says (`::hdr::hdr10_values`), for the encoders that write them, turned
/// or fitted too. Fitted to SDR, it has none.
#[test]
fn reshaped_into_hdr10_a_frame_has_hdr10s_values() {
    use ::hdr::testing::{Block, NEUTRAL};
    use ffmpeg_safe::sys::{ContentLightLevel, DmLevel6, MasteringDisplay};

    use crate::adjust::Adjustments;
    use crate::hdr::tests::rpu_frame_with;
    let neutral = (NEUTRAL * 1024.0).round() as u16;
    let level6 = Block::L6(DmLevel6 {
        max_luminance: 4000,
        min_luminance: 50,
        max_cll: 1500,
        max_fall: 400,
    });
    let white = rpu_frame_with([833, neutral, neutral], &[level6]);
    let (display, light) = ::hdr::hdr10_values(&ffmpeg_safe::rpu(&white).unwrap());
    assert_eq!(light.map(|light| light.max_cll), Some(1500));
    let turned = Adjustments {
        turns: 1,
        ..Adjustments::default()
    };

    let mut hdr10 = video_encoder(true, Some(Colors::HDR10), true);
    for (adjustments, fitted) in [
        (None, None),
        (Some(&turned), None),
        (None, Some([8, 0, 16, 16])),
    ] {
        let made = hdr10.on_cpu(white.clone(), adjustments, fitted).unwrap();
        let said = ffmpeg_safe::frame::<MasteringDisplay>(&made);
        assert_eq!(said, Some(&display), "{adjustments:?} {fitted:?}");
        let said = ffmpeg_safe::frame::<ContentLightLevel>(&made);
        assert_eq!(said, light.as_ref(), "{adjustments:?} {fitted:?}");
    }
    // Without a level 6: its mastering display only.
    let bare = rpu_frame_with([833, neutral, neutral], &[]);
    let made = hdr10.on_cpu(bare, None, None).unwrap();
    assert!(ffmpeg_safe::frame::<MasteringDisplay>(&made).is_some());
    assert!(ffmpeg_safe::frame::<ContentLightLevel>(&made).is_none());

    let mut sdr = video_encoder(true, None, true);
    let made = sdr.on_cpu(white, None, None).unwrap();
    assert!(ffmpeg_safe::frame::<MasteringDisplay>(&made).is_none());
    assert!(ffmpeg_safe::frame::<ContentLightLevel>(&made).is_none());
}

/// An HDR10 frame keeps its own HDR10 values on its way to an encoder in
/// PQ, turned or fitted too. One without has none, and SDR has none.
#[test]
fn an_hdr10_frame_keeps_its_own_hdr10_values() {
    use ::hdr::testing::attach_hdr10;
    use ffmpeg::color::{Space, TransferCharacteristic};

    use crate::adjust::Adjustments;
    use crate::hdr::tests::{grey, pq};
    let bare = grey(
        TransferCharacteristic::SMPTE2084,
        Space::BT2020NCL,
        pq(203.0),
    );
    let mut said = bare.clone();
    attach_hdr10(&mut said, Some(1000), Some((4000, 1, true)));
    let own = Hdr10::of(&said, false);
    assert!(own.display.is_some() && own.light.is_some());
    let turned = Adjustments {
        turns: 1,
        ..Adjustments::default()
    };

    let mut hdr10 = video_encoder(true, Some(Colors::HDR10), false);
    for (adjustments, fitted) in [
        (None, None),
        (Some(&turned), None),
        (None, Some([8, 0, 16, 16])),
    ] {
        let made = hdr10.on_cpu(said.clone(), adjustments, fitted).unwrap();
        assert_eq!(Hdr10::of(&made, false), own, "{adjustments:?} {fitted:?}");
    }
    let made = hdr10.on_cpu(bare, None, None).unwrap();
    assert_eq!(Hdr10::of(&made, false), Hdr10::default());

    let mut sdr = video_encoder(true, None, false);
    let made = sdr.on_cpu(said, None, None).unwrap();
    assert_eq!(Hdr10::of(&made, false), Hdr10::default());
}

/// Every frame reaches the encoder, in order, while subtitles show and
/// after: a frame held while they're blended into it is sent with the
/// next, and the last before the end.
#[test]
fn encodes_every_frame_while_subtitles_are_blended_in() {
    use crate::layer::Drawn;
    use crate::overlay::{Coding, Image};
    let mut encoder = video_encoder(false, None, false);
    let line = Image {
        x: 4,
        y: 4,
        width: 8,
        height: 4,
        indices: vec![1; 32],
        palette: vec![0, 0xFFFF_FFFF],
    };
    let coding = Coding::of(None, 16);
    let mut packet = Packet::empty();
    let mut sent = Vec::new();
    // As a cast's loop does, each frame's packets taken before the next.
    let mut drain = |encoder: &mut VideoEncoder| {
        while encoder.receive(&mut packet) {
            sent.push(packet.pts().unwrap());
        }
    };
    for pts in 0..12 {
        match pts {
            2 | 8 => encoder.layer().draw_images(
                Drawn::Set(pts as u64),
                std::slice::from_ref(&line),
                ((32, 16), [0.0, 1.0]),
                &coding,
            ),
            5 => encoder.layer().clear(),
            _ => {}
        }
        let mut frame = frame::Video::new(Pixel::NV12, 32, 16);
        for (plane, value) in [(0, 60), (1, 128)] {
            ffmpeg_safe::plane_mut(&mut frame, plane)
                .unwrap()
                .0
                .fill(value);
        }
        encoder
            .encode(Prepared::Frame(frame), pts, pts == 0)
            .unwrap();
        drain(&mut encoder);
    }
    encoder.send_eof().unwrap();
    drain(&mut encoder);
    sent.sort_unstable();
    assert_eq!(sent, (0..12).collect::<Vec<_>>());
}

/// HLG is coded in 10 bits as HDR10 and SDR are, its colors on the
/// pixel buffers that VideoToolbox takes, which refuses to code HLG from
/// a buffer that says no colors. An encoding of colors partly unknown
/// takes its frames too.
#[test]
fn encodes_hlg_as_it_does_hdr10_and_sdr() {
    use ffi::AVColorPrimaries::AVCOL_PRI_BT2020;
    use ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL;
    use ffi::AVColorTransferCharacteristic::AVCOL_TRC_ARIB_STD_B67;
    let hlg = Colors {
        primaries: Some(AVCOL_PRI_BT2020),
        transfer: Some(AVCOL_TRC_ARIB_STD_B67),
        space: Some(AVCOL_SPC_BT2020_NCL),
    };
    let hlg_alone = Colors {
        transfer: Some(AVCOL_TRC_ARIB_STD_B67),
        ..Colors::default()
    };
    for (name, colors) in [
        ("HLG", Some(hlg)),
        ("HDR10", Some(Colors::HDR10)),
        ("SDR", None),
        ("HLG alone", Some(hlg_alone)),
    ] {
        let mut encoder = video_encoder(true, colors, false);
        let mut packet = Packet::empty();
        let mut sent = Vec::new();
        for pts in 0..3 {
            let mut frame = frame::Video::new(Pixel::P010LE, 32, 16);
            for (plane, value) in [(0, 400u16 << 6), (1, 512 << 6)] {
                let (data, _) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
                for sample in data.as_chunks_mut::<2>().0 {
                    sample.copy_from_slice(&value.to_le_bytes());
                }
            }
            let encoded = encoder.encode(Prepared::Frame(frame), pts, pts == 0);
            assert!(encoded.is_ok(), "{name}: {encoded:?}");
            while encoder.receive(&mut packet) {
                sent.push(packet.pts().unwrap());
            }
        }
        encoder.send_eof().unwrap();
        while encoder.receive(&mut packet) {
            sent.push(packet.pts().unwrap());
        }
        sent.sort_unstable();
        assert_eq!(sent, [0, 1, 2], "{name}");
    }
}
