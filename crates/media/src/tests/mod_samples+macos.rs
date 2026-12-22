//! Dolby Vision files put in `ignore/`, decoded on the GPU and in
//! software on macOS.

use std::path::PathBuf;

use crate::player::{Player, PlayerOptions};
use crate::source::Source;
use crate::testing::made::kept;
use crate::testing::until;
use crate::tests::macos::{SurfaceRgb, block_differences, decoded_first_frame_of, first_frame};
use crate::tests::options;
use crate::time::Seconds;

/// Those of `names` put in `ignore/`: Dolby Vision files the ffmpeg tool
/// can't make. Each one missing is skipped, said so.
fn dolby_vision_samples(names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .filter_map(|name| crate::testing::ignored(name))
        .collect()
}

/// Profile 7, its enhancement layer in the same track or one of its own.
const PROFILE_7: [&str; 5] = [
    "DV FEL All Layers Test (Woman at 80s).mkv",
    "DV FEL Power Rangers Credits Test.mkv",
    "DV FEL Test DT DL P7 CMV4.0 4000nits v3.mp4",
    "awaken-girl.4K.HDR.DV.mkv",
    "titles-on-black-dv-p7.mkv",
];

/// Profiles 8 and 10, HEVC and AV1, whose first frames have flat parts
/// enough to be compared: `4K60p.mov`'s hasn't.
const OVER_HDR10_OR_HLG: [&str; 3] = [
    "DV8_TEST.mp4",
    "Awaken AV1 DV Sample.mkv",
    "DVprofile10.mkv",
];

/// Profile 5, reshaped: `DVprofile20.mp4` has too little flat to be
/// compared.
const RESHAPED: [&str; 1] = ["Mystery Box Dolby Vision Profile 5.mp4"];

/// The first frame of `path`, decoded on the GPU or in software and as its
/// screenshot, of its video in the stream `index` at `timestamp`: HDR on
/// the GPU at `peak`, all three alike, and each saved as a PNG next to the
/// generated test media, named from `name`. The software one.
fn shown_alike(
    path: &std::path::Path,
    (index, timestamp): (usize, i64),
    peak: Option<f32>,
    name: &str,
) -> crate::still::Still {
    use crate::hdr::peak_nits;
    use crate::picture::Picture;
    use crate::still;

    let out_dir = kept();
    std::fs::create_dir_all(&out_dir).unwrap();
    let shown = |hardware| {
        let picture = first_frame(path, hardware);
        let Picture::Frame(surface) = &picture else {
            panic!("{name}: HDR frames go to the GPU");
        };
        // Kept as MaxCLL, a whole number of nits.
        let kept = peak_nits(&surface.read().unwrap());
        assert!(
            match (kept, peak) {
                (Some(kept), Some(peak)) => (kept - peak).abs() <= 0.5,
                (kept, peak) => kept == peak,
            },
            "{name}: {kept:?} isn't the video's peak, {peak:?}"
        );
        still::shown(&picture, false).unwrap()
    };
    let (gpu, software) = (shown(true), shown(false));
    let screenshot = still::grab(
        &Source::File(path.to_path_buf()),
        None,
        index,
        timestamp,
        false,
    )
    .unwrap();
    let (width, height) = (software.width as usize, software.height as usize);
    for (what, still) in [
        ("gpu", &gpu),
        ("software", &software),
        ("screenshot", &screenshot),
    ] {
        assert_eq!(
            (still.width as usize, still.height as usize),
            (width, height),
            "{name}: the {what} picture's size"
        );
        save_still(still, &out_dir.join(format!("{name}-{what}.png")));
    }
    for (what, still, most) in [("the GPU", &gpu, 2.0), ("a screenshot", &screenshot, 1.0)] {
        let (mean, p90) = block_differences(width, height, channel(still), channel(&software));
        assert!(
            mean < most && p90 < 2.0 * most,
            "{name}: {what} and software are {mean:.2} apart, {p90:.2} at the 90th percentile"
        );
    }
    software
}

/// A still's channel `c` at `x`, `y`, 0-255.
fn channel(still: &crate::still::Still) -> impl Fn(usize, usize, usize) -> f64 + '_ {
    let width = still.width as usize;
    move |x, y, c| f64::from(still.pixels[y * width + x][c]) / 257.0
}

/// Each Dolby Vision profile 7 file's first frame, decoded on the GPU or
/// in software, and its screenshot, show both layers composed: HDR10 with
/// the peak its RPU says, all three alike. The pictures are saved as PNGs,
/// with the base layer's own beside them and how far apart they are said.
/// Some first frames are black, and some layers add nothing to them: of
/// all, the one composed furthest from its base layer is apart from it.
#[test]
fn dolby_vision_profile_7_shows_both_layers() {
    use ::hdr::{peak_nits, rpu_peak};
    use ffmpeg_safe::DolbyVision;

    let mut apart = Vec::new();
    for path in &dolby_vision_samples(&PROFILE_7) {
        let name = path.file_name().unwrap().to_string_lossy();
        // The base layer's stream and first frame, and the RPU's peak, from
        // whichever layer carries it.
        let input = ffmpeg_safe::input_file(path).unwrap();
        let videos: Vec<(usize, bool)> = input
            .streams()
            .filter(|s| s.parameters().medium() == ffmpeg_next::media::Type::Video)
            .map(|s| {
                let layer =
                    DolbyVision::of(&s.parameters()).is_some_and(DolbyVision::is_layer_only);
                (s.index(), layer)
            })
            .collect();
        drop(input);
        let base_index = videos.iter().find(|(_, layer)| !layer).unwrap().0;
        let base = decoded_first_frame_of(path, base_index);
        let rpu_peak = videos
            .iter()
            .map(|&(index, _)| decoded_first_frame_of(path, index))
            .find_map(|frame| rpu_peak(&ffmpeg_safe::rpu(&frame)?));
        let software = shown_alike(
            path,
            (base_index, base.timestamp().unwrap()),
            rpu_peak.or(peak_nits(&base)),
            &format!("profile-7-{name}"),
        );
        let base_layer = sdr_still(&base);
        let (width, height) = (software.width as usize, software.height as usize);
        assert_eq!(
            (base_layer.width as usize, base_layer.height as usize),
            (width, height),
            "{name}: the base layer's size"
        );
        save_still(
            &base_layer,
            &kept().join(format!("profile-7-{name}-base-layer.png")),
        );
        let (mean, p90) =
            block_differences(width, height, channel(&base_layer), channel(&software));
        eprintln!(
            "{name}: composed and the base layer alone are {mean:.2} apart, {p90:.2} at the 90th percentile"
        );
        apart.push((name.into_owned(), mean));
    }
    let furthest = apart.iter().map(|&(_, mean)| mean).fold(0.0, f64::max);
    assert!(
        apart.is_empty() || furthest > COMPOSED_APART,
        "no file composed apart from its base layer: {apart:?}"
    );
}

/// How far apart, on average, a profile 7 file's picture composed is from
/// its base layer alone, at least: the one most apart, the 4000 nit test,
/// is 16.8.
const COMPOSED_APART: f64 = 4.0;

/// Dolby Vision profiles 8 and 10 are HDR10 or HLG with an RPU beside
/// them, which shows as it is: each such file's first frame, decoded on the
/// GPU or in software, and its screenshot, alike, at the peak its own HDR
/// metadata says, reshaped by nothing.
#[test]
fn dolby_vision_over_hdr10_or_hlg_shows_its_base_layer() {
    use crate::hdr::{Transfer, peak_nits};

    for path in &dolby_vision_samples(&OVER_HDR10_OR_HLG) {
        let name = path.file_name().unwrap().to_string_lossy();
        let input = ffmpeg_safe::input_file(path).unwrap();
        let (index, profile) = input
            .streams()
            .find_map(|s| {
                Some((
                    s.index(),
                    ffmpeg_safe::DolbyVision::of(&s.parameters())?.profile,
                ))
            })
            .unwrap();
        drop(input);
        let base = decoded_first_frame_of(path, index);
        assert!(
            Transfer::of(&base).is_some(),
            "{name}: its base layer is HDR"
        );
        assert!(
            ffmpeg_safe::rpu(&base).is_some(),
            "{name}: the RPU comes with each frame"
        );
        assert!(
            crate::dovi::reshaping(&base).is_none(),
            "{name}: shown as it is"
        );
        let peak = peak_nits(&base);
        shown_alike(
            path,
            (index, base.timestamp().unwrap()),
            peak,
            &format!("profile-{profile}-{name}"),
        );
        eprintln!("{name}: profile {profile}, {peak:?} nits at the peak");
    }
}

/// `frame` as a player shows it on an SDR screen, converted on the CPU.
fn sdr_still(frame: &ffmpeg_next::frame::Video) -> crate::still::Still {
    let (width, height, bgra) = crate::decoder::convert_pixels(&mut None, None, frame).unwrap();
    crate::still::Still {
        width,
        height,
        pixels: bgra
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[b, g, r, _]| [r, g, b].map(|c| u16::from(c) * 257))
            .collect(),
        alpha: None,
        hdr: None,
    }
}

/// Save an SDR still as a PNG at `png`, and say where.
fn save_still(still: &crate::still::Still, png: &std::path::Path) {
    let pixels = still
        .pixels
        .iter()
        .flat_map(|rgb| rgb.map(|c| (c / 257) as u8));
    image::RgbImage::from_raw(still.width, still.height, pixels.collect())
        .unwrap()
        .save(png)
        .unwrap();
    eprintln!("{}", png.display());
}

/// Each Dolby Vision profile 5 file, decoded on the GPU or in
/// software, gives surfaces that carry the frame's reshaping and, through
/// the Dolby Vision shader's math, show what the CPU's reshaping and tone
/// mapping of the software one shows. The pictures are saved as PNGs next
/// to the generated test media.
#[test]
fn dolby_vision_surfaces_match_software() {
    for path in dolby_vision_samples(&RESHAPED) {
        dolby_vision_surfaces_of(&path);
    }
}

/// `dolby_vision_surfaces_match_software` for the file at `path`.
fn dolby_vision_surfaces_of(path: &std::path::Path) {
    use crate::picture::Picture;

    let file = path.file_name().unwrap().to_string_lossy();
    let out_dir = kept();
    std::fs::create_dir_all(&out_dir).unwrap();
    for share in [0.2, 0.5] {
        let frame_at = |hardware| {
            let mut player = Player::open(
                Source::File(path.to_path_buf()),
                None,
                PlayerOptions {
                    hardware_decoding: hardware,
                    max_short_side: Some(720),
                    ..options(false, false)
                },
            );
            until(|| {
                player.tick();
                player.duration().is_some()
            });
            let time = (player.duration().unwrap() * share).round();
            player.seek(Seconds(time));
            until(|| {
                player.tick();
                player.frame_pts().is_some_and(|pts| pts >= time - 1.0)
            });
            if test_skipped::gpu_refused(player.refused()) {
                return None;
            }
            // Software frames are surfaces too: these are the GPU's.
            let decoded_on = player.info().unwrap().hardware;
            assert_eq!(
                decoded_on,
                hardware.then_some("VideoToolbox"),
                "{file}: decoded on {decoded_on:?}"
            );
            Some((player.frame().unwrap(), time))
        };
        let Some((on_gpu, time)) = frame_at(true) else {
            return;
        };
        let Picture::Frame(surface) = on_gpu else {
            panic!("hardware frames should stay on the GPU");
        };
        let (software, _) = frame_at(false).unwrap();
        let Picture::Frame(uploaded) = &software else {
            panic!("software frames should go to the GPU too");
        };
        let cpu = crate::still::shown(&software, false).unwrap();

        let gpu = dovi_surface_to_sdr(&surface);
        let from_software = dovi_surface_to_sdr(uploaded);
        let (width, height) = (gpu.width, gpu.height);
        assert_eq!(
            (cpu.width as usize, cpu.height as usize),
            (width, height),
            "sizes differ"
        );
        let bgra: Vec<u8> = cpu
            .pixels
            .iter()
            .flat_map(|rgb| {
                let [r, g, b] = rgb.map(|c| (c / 257) as u8);
                [b, g, r, 255]
            })
            .collect();
        let to_png = |name: &str, rgb: &dyn Fn(usize) -> [u8; 3]| {
            let pixels = (0..width * height).flat_map(rgb).collect();
            let png = out_dir.join(format!("dolby-vision-{file}-{time}-{name}.png"));
            image::RgbImage::from_raw(width as u32, height as u32, pixels)
                .unwrap()
                .save(&png)
                .unwrap();
            eprintln!("{}", png.display());
        };
        to_png("gpu", &|i| {
            std::array::from_fn(|c| gpu.rgb[i * 3 + c].round() as u8)
        });
        to_png("cpu", &|i| [bgra[i * 4 + 2], bgra[i * 4 + 1], bgra[i * 4]]);

        for (what, surface) in [("on the GPU", &gpu), ("in software", &from_software)] {
            let (mean, p90) = block_differences(
                width,
                height,
                |x, y, c| surface.get(x, y, c),
                |x, y, c| f64::from(bgra[(y * width + x) * 4 + 2 - c]),
            );
            eprintln!(
                "{file} at {time}s, {what}: {mean:.2} levels apart on average, {p90:.2} at the 90th percentile"
            );
            // The model does each of the shader's steps, so it comes within
            // a tenth of a level. Without the shot's saturation, the
            // sample's picture is nearly a level apart.
            assert!(
                mean < 0.5 && p90 < 1.0,
                "{file} at {time}s, {what}: colors differ by {mean:.2} levels on average, {p90:.2} at the 90th percentile"
            );
        }
    }
}

/// The reshaping a Dolby Vision surface carries for gpui's shader.
fn dovi_params(buffer: &core_video::pixel_buffer::CVPixelBuffer) -> ::hdr::ShaderParams {
    use core_foundation::base::TCFType;
    use core_foundation::data::{CFData, CFDataRef};
    use core_foundation::string::CFString;
    use core_video::buffer::CVBufferGetAttachment;

    use crate::videotoolbox::DOLBY_VISION_ATTACHMENT;
    use ::hdr::ShaderParams;

    let key = CFString::from_static_string(DOLBY_VISION_ATTACHMENT);
    // SAFETY: reading an attachment of a valid buffer.
    unsafe {
        let value = CVBufferGetAttachment(
            buffer.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            std::ptr::null_mut(),
        );
        assert!(!value.is_null(), "surfaces should carry the reshaping");
        ShaderParams::from_bytes(CFData::wrap_under_get_rule(value as CFDataRef).bytes())
            .expect("the reshaping, whole")
    }
}

/// RGB (0-255) of a Dolby Vision `surface` as gpui's
/// `surface_dovi_fragment` computes it for an SDR screen: reshaped by the
/// frame's reshaping, then tone mapped by the curve for its shot and its
/// trims, from its RPU, as the app hands them to gpui to draw it with.
fn dovi_surface_to_sdr(surface: &crate::picture::Frame) -> SurfaceRgb {
    use core_video::pixel_buffer::kCVPixelBufferLock_ReadOnly;

    use ::hdr::{
        GRADED_WHITE_NITS, REFERENCE_WHITE_NITS, ToneMapping, bt2020_to_bt709, srgb_encode,
    };

    let buffer = surface.buffer();
    let params = dovi_params(buffer);
    let (_, look) = surface.for_drawing(ToneMapping::default());
    // Fitted to an SDR screen, its white Dolby's 100 nits, as the
    // renderer fits it under a headroom of 1.
    let shot = look
        .shot_curve
        .expect("its shot's curve, from its RPU")
        .fitted(GRADED_WHITE_NITS, ::hdr::Primaries::Bt709);

    let (width, height) = (buffer.get_width(), buffer.get_height());
    assert_eq!(buffer.lock_base_address(kCVPixelBufferLock_ReadOnly), 0);
    let plane = |index: usize| {
        let rows = buffer.get_height_of_plane(index);
        let stride = buffer.get_bytes_per_row_of_plane(index) / 2;
        // SAFETY: the buffer is locked, and a plane is `rows` rows of
        // `stride` 16-bit samples.
        let samples = unsafe {
            std::slice::from_raw_parts(
                buffer.get_base_address_of_plane(index) as *const u16,
                rows * stride,
            )
        };
        (samples, stride)
    };
    let ((luma, luma_stride), (chroma, chroma_stride)) = (plane(0), plane(1));
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let i = (y / 2) * chroma_stride + (x / 2) * 2;
            let samples = [luma[y * luma_stride + x], chroma[i], chroma[i + 1]]
                .map(|s| f32::from(s) / 65536.0);
            let light = params
                .light(samples)
                .map(|nits| nits / REFERENCE_WHITE_NITS);
            let mapped = shot_tone_map(bt2020_to_bt709(light), &shot);
            rgb.extend(mapped.map(|v| f64::from(srgb_encode(v.clamp(0.0, 1.0)) * 255.0)));
        }
    }
    buffer.unlock_base_address(kCVPixelBufferLock_ReadOnly);
    SurfaceRgb { width, height, rgb }
}

/// BT.709 light relative to SDR white, tone mapped by `shot` as gpui's
/// `shot_tone_map` does: the brightest channel through the shot's curve
/// and trims, the others scaled with it, then the colors' saturation (ST
/// 2094-10's equation 9), no more than the screen's peak.
fn shot_tone_map(rgb: [f32; 3], shot: &::hdr::ShotFit) -> [f32; 3] {
    use ::hdr::BT709_LUMA;

    let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
    if brightest <= 0.0 {
        return rgb;
    }
    let fitted = rgb.map(|c| c * shot.light(brightest) / brightest);
    let [.., chroma, gain] = shot.trims;
    if gain == 0.0 {
        return fitted;
    }
    let luminance: f32 = (0..3).map(|c| fitted[c] * BT709_LUMA[c]).sum();
    if luminance <= 0.0 {
        return fitted;
    }
    fitted.map(|c| {
        let ratio = (1.0 + chroma) * c / luminance;
        if ratio > 0.0 {
            (c * ratio.powf(gain)).min(shot.peak_light)
        } else {
            c
        }
    })
}
