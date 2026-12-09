use super::*;
use crate::media::hdr::ToneMapping;

/// Hardware-decoded frames stay on the GPU, and SDR 4:2:0 ones decoded in
/// software are uploaded to it, both drawn by gpui's surface shader, which
/// always converts with the BT.601 matrix from full-range NV12. Whatever
/// the video's own matrix and range, they must come out in the same colors
/// as the same frame converted to BGRA in software.
#[test]
fn surfaces_match_software_colors() {
    use crate::media::picture::Picture;

    let cases: &[(&str, &str, &[&str])] = &[
        // Untagged video is assumed BT.601 below 720 lines and BT.709 from there.
        ("colors-sd.mp4", "640x360", &["-pix_fmt", "yuv420p"]),
        ("colors-hd.mp4", "1280x720", &["-pix_fmt", "yuv420p"]),
        (
            "colors-709-sd.mp4",
            "640x360",
            &["-pix_fmt", "yuv420p", "-colorspace", "bt709"],
        ),
        (
            "colors-601-hd.mp4",
            "1280x720",
            &["-pix_fmt", "yuv420p", "-colorspace", "smpte170m"],
        ),
        (
            "colors-full.mp4",
            "640x360",
            &["-pix_fmt", "yuvj420p", "-color_range", "pc"],
        ),
    ];
    let mut failed = Vec::new();
    for &(name, size, extra) in cases {
        let source = format!("testsrc2=size={size}:rate=30:duration=1");
        let mut args = vec!["-f", "lavfi", "-i", &source, "-c:v", "libx264", "-crf", "8"];
        args.extend_from_slice(extra);
        let path = media(name, &args);
        let Picture::Frame(hardware) = first_frame(&path, true) else {
            panic!("{name}: hardware frames should stay on the GPU");
        };
        let Picture::Frame(uploaded) = first_frame(&path, false) else {
            panic!("{name}: software frames should be uploaded to the GPU");
        };
        let (width, height, bgra) = converted_first_frame(&path);
        let software = |x: usize, y: usize, c: usize| f64::from(bgra[(y * width + x) * 4 + 2 - c]);

        for (how, surface) in [("decoded on", hardware), ("uploaded to", uploaded)] {
            let surface = surface_to_rgb(surface.buffer());
            assert_eq!(
                (surface.width, surface.height),
                (width, height),
                "{name}: sizes differ"
            );
            // Compare 8x8 block averages away from sharp color edges (the
            // timecode, the thin rainbow line), where VideoToolbox
            // resamples chroma differently from swscale. Done right, 90% of
            // blocks are within about a level; a wrong matrix puts that at
            // 24 levels, a wrong range at 19.
            let shown = |x: usize, y: usize, c: usize| surface.get(x, y, c);
            let (mean, p90) = block_differences(width, height, shown, software);
            if !(mean < 1.5 && p90 < 3.0) {
                let lean = lean(width, height, shown, software);
                failed.push(format!(
                    "{name}, {how} the GPU: colors differ by {mean:.2} levels on average, {p90:.2} at the 90th percentile, leaning {lean:.2?}"
                ));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// A surface's buffer carries the gamma it's drawn with, set as it's drawn
/// and only when that changed: one Picture in Picture had is left as it is.
#[test]
fn a_surface_is_tagged_with_its_gamma_only_when_that_changed() {
    use core_foundation::base::TCFType;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use core_video::buffer::{
        CVAttachmentMode, TCVBuffer, kCVAttachmentMode_ShouldNotPropagate,
        kCVAttachmentMode_ShouldPropagate,
    };

    use crate::media::picture::{self, Picture};
    use crate::media::videotoolbox::GAMMA_ATTACHMENT;

    let source = "testsrc2=size=640x360:rate=30:duration=1";
    let args = [
        "-f", "lavfi", "-i", source, "-c:v", "libx264", "-pix_fmt", "yuv420p",
    ];
    let path = media("gamma-tagged.mp4", &args);
    let Picture::Frame(surface) = first_frame(&path, true) else {
        panic!("hardware frames should stay on the GPU");
    };
    let buffer = surface.buffer().as_buffer();
    let key = CFString::from_static_string(GAMMA_ATTACHMENT);
    let tagged = || {
        let mut mode: CVAttachmentMode = kCVAttachmentMode_ShouldPropagate;
        let gamma = buffer
            .get_attachment(&key, Some(&mut mode))
            .and_then(|value| value.downcast::<CFNumber>())
            .and_then(|number| number.to_f32());
        (gamma, mode)
    };
    let tag = |gamma: f32| {
        let gamma = CFNumber::from(gamma).as_CFType();
        buffer.set_attachment(&key, &gamma, kCVAttachmentMode_ShouldPropagate);
    };
    let gamma = picture::gamma(false);
    let drawn = (Some(gamma), kCVAttachmentMode_ShouldNotPropagate);

    surface.for_drawing(ToneMapping::default());
    assert_eq!(tagged(), drawn);

    // Already its gamma, though set another way: left as it is.
    tag(gamma);
    surface.for_drawing(ToneMapping::default());
    let kept = (Some(gamma), kCVAttachmentMode_ShouldPropagate);
    assert_eq!(tagged(), kept, "set again");

    // Another: set to its own.
    tag(gamma + 1.);
    surface.for_drawing(ToneMapping::default());
    assert_eq!(tagged(), drawn);
}

/// The first frame of the video at `path`, decoded on the GPU or in
/// software.
pub(in crate::media) fn first_frame(
    path: &std::path::Path,
    hardware: bool,
) -> crate::media::picture::Picture {
    let mut player = Player::open(
        Source::File(path.to_path_buf()),
        None,
        PlayerOptions {
            hardware_decoding: hardware,
            ..options(false, false)
        },
    );
    assert!(wait_until(Duration::from_secs(5), || {
        player.tick();
        player.frame_pts().is_some()
    }));
    player.frame().unwrap()
}

/// The first frame of `path` decoded in software and converted on the
/// CPU, as a picture in memory is, HDR tone mapped: its width, height and
/// BGRA.
pub(in crate::media) fn converted_first_frame(path: &std::path::Path) -> (usize, usize, Vec<u8>) {
    let frame = decoded_first_frame(path);
    let (width, height, bgra) =
        crate::media::decoder::convert_pixels(&mut None, None, &frame).unwrap();
    (width as usize, height as usize, bgra)
}

/// The first frame of `path`, decoded in software.
pub(in crate::media) fn decoded_first_frame(path: &std::path::Path) -> ffmpeg_next::frame::Video {
    ffmpeg_next::init().unwrap();
    let input = ffmpeg_safe::input_file(path).unwrap();
    let stream = input
        .streams()
        .best(ffmpeg_next::media::Type::Video)
        .unwrap();
    decoded_first_frame_of(path, stream.index())
}

/// The first frame of stream `index` of `path`, decoded in software on its
/// own.
fn decoded_first_frame_of(path: &std::path::Path, index: usize) -> ffmpeg_next::frame::Video {
    use crate::media::decoder::open_video;

    ffmpeg_next::init().unwrap();
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let parameters = input.stream(index).unwrap().parameters();
    let (mut decoder, _) = open_video(&parameters, false).unwrap();
    let mut frame = ffmpeg_next::frame::Video::empty();
    let mut packets = input.packets();
    let mut ended = false;
    while decoder.receive_frame(&mut frame).is_err() {
        assert!(!ended, "no frame in {}", path.display());
        match packets.next() {
            Some((stream, packet)) if stream.index() == index => {
                decoder.send_packet(&packet).unwrap();
            }
            Some(_) => {}
            None => {
                decoder.send_eof().unwrap();
                ended = true;
            }
        }
    }
    frame
}

/// The Dolby Vision files of one of `profiles` in the folder
/// `PLAYS_DOLBY_VISION_SAMPLES` names, by name: the ffmpeg tool can't make
/// them, so these tests run on files of your own, each on those of the
/// profiles it's about.
fn dolby_vision_samples(profiles: &[u8]) -> Vec<PathBuf> {
    let folder = std::env::var_os("PLAYS_DOLBY_VISION_SAMPLES")
        .map(PathBuf::from)
        .expect("PLAYS_DOLBY_VISION_SAMPLES names a folder of Dolby Vision files");
    ffmpeg_next::init().unwrap();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.is_file()
                && ffmpeg_safe::input_file(path).is_ok_and(|input| {
                    input.streams().any(|stream| {
                        ffmpeg_safe::DolbyVision::of(&stream.parameters())
                            .is_some_and(|c| profiles.contains(&c.profile))
                    })
                })
        })
        .collect();
    paths.sort();
    assert!(
        !paths.is_empty(),
        "no Dolby Vision profile {profiles:?} files in {}",
        folder.display()
    );
    paths
}

/// The first frame of `path`, decoded on the GPU or in software and as its
/// screenshot, of its video in the stream `index` at `timestamp`: HDR on
/// the GPU at `peak`, all three alike, and each saved as a PNG next to the
/// generated test media, named from `name`. The software one.
fn shown_alike(
    path: &std::path::Path,
    (index, timestamp): (usize, i64),
    peak: Option<f32>,
    name: &str,
) -> crate::media::still::Still {
    use crate::media::hdr::peak_nits;
    use crate::media::picture::Picture;
    use crate::media::still;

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
fn channel(still: &crate::media::still::Still) -> impl Fn(usize, usize, usize) -> f64 + '_ {
    let width = still.width as usize;
    move |x, y, c| f64::from(still.pixels[y * width + x][c]) / 257.0
}

/// Each Dolby Vision profile 7 file's first frame, decoded on the GPU or
/// in software, and its screenshot, show both layers composed: HDR10 with
/// the peak its RPU says, all three alike. The pictures are saved as PNGs,
/// with the base layer's own beside them and how far apart they are said.
#[test]
#[ignore = "needs Dolby Vision files in the folder PLAYS_DOLBY_VISION_SAMPLES names"]
fn dolby_vision_profile_7_shows_both_layers() {
    use ::hdr::{peak_nits, rpu_peak};
    use ffmpeg_safe::DolbyVision;

    for path in &dolby_vision_samples(&[7]) {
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
    }
}

/// Dolby Vision profiles 8 and 10 are HDR10 or HLG with an RPU beside
/// them, which shows as it is: each such file's first frame, decoded on the
/// GPU or in software, and its screenshot, alike, at the peak its own HDR
/// metadata says, reshaped by nothing.
#[test]
#[ignore = "needs Dolby Vision files in the folder PLAYS_DOLBY_VISION_SAMPLES names"]
fn dolby_vision_over_hdr10_or_hlg_shows_its_base_layer() {
    use crate::media::hdr::{Transfer, peak_nits};

    for path in &dolby_vision_samples(&[8, 10]) {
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
            crate::media::dovi::reshaping(&base).is_none(),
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
fn sdr_still(frame: &ffmpeg_next::frame::Video) -> crate::media::still::Still {
    let (width, height, bgra) =
        crate::media::decoder::convert_pixels(&mut None, None, frame).unwrap();
    crate::media::still::Still {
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
fn save_still(still: &crate::media::still::Still, png: &std::path::Path) {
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

/// How far apart two pictures of `width` by `height` are, by the averages
/// of 8x8 blocks of each channel (0-255) of `a` and `b`: the mean
/// difference, and the 90th percentile. Only blocks where `b`, the one
/// trusted, is flat to within `FLAT` levels two pixels around are judged:
/// along sharp edges each converter resamples chroma its own way, a few
/// levels apart, some Macs' VideoToolbox more than others, while a wrong
/// matrix or range shows as much elsewhere.
pub(in crate::media) fn block_differences(
    width: usize,
    height: usize,
    a: impl Fn(usize, usize, usize) -> f64,
    b: impl Fn(usize, usize, usize) -> f64,
) -> (f64, f64) {
    const FLAT: f64 = 32.0;
    let flat = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| {
        (0..3).all(|c| {
            let (mut low, mut high) = (f64::MAX, f64::MIN);
            for y in ys.start.saturating_sub(2)..(ys.end + 2).min(height) {
                for x in xs.start.saturating_sub(2)..(xs.end + 2).min(width) {
                    let level = b(x, y, c);
                    (low, high) = (low.min(level), high.max(level));
                }
            }
            high - low <= FLAT
        })
    };
    let (mut diffs, mut blocks) = (Vec::new(), 0);
    for by in (0..height).step_by(8) {
        for bx in (0..width).step_by(8) {
            let (ys, xs) = (by..(by + 8).min(height), bx..(bx + 8).min(width));
            blocks += 1;
            if !flat(xs.clone(), ys.clone()) {
                continue;
            }
            let n = (ys.len() * xs.len()) as f64;
            for c in 0..3 {
                let (mut sum_a, mut sum_b) = (0.0, 0.0);
                for y in ys.clone() {
                    for x in xs.clone() {
                        sum_a += a(x, y, c);
                        sum_b += b(x, y, c);
                    }
                }
                diffs.push((sum_a - sum_b).abs() / n);
            }
        }
    }
    assert!(
        diffs.len() * 4 >= blocks * 3,
        "only {} of {blocks} blocks flat enough to judge",
        diffs.len() / 3
    );
    diffs.sort_by(f64::total_cmp);
    let mean = diffs.iter().sum::<f64>() / diffs.len() as f64;
    let p90 = diffs[diffs.len() * 9 / 10];
    (mean, p90)
}

/// How far `a` is from `b` on average, each channel (0-255) apart and
/// signed: a matrix or range taken wrongly leans one way, resampling
/// doesn't.
pub(in crate::media) fn lean(
    width: usize,
    height: usize,
    a: impl Fn(usize, usize, usize) -> f64,
    b: impl Fn(usize, usize, usize) -> f64,
) -> [f64; 3] {
    let mut sums = [0.0; 3];
    for y in 0..height {
        for x in 0..width {
            for (c, sum) in sums.iter_mut().enumerate() {
                *sum += a(x, y, c) - b(x, y, c);
            }
        }
    }
    sums.map(|sum| sum / (width * height) as f64)
}

/// RGB (0-255) of a surface as gpui's Metal shader computes it.
struct SurfaceRgb {
    width: usize,
    height: usize,
    rgb: Vec<f64>,
}

impl SurfaceRgb {
    fn get(&self, x: usize, y: usize, c: usize) -> f64 {
        self.rgb[(y * self.width + x) * 3 + c]
    }
}

fn surface_to_rgb(buffer: &core_video::pixel_buffer::CVPixelBuffer) -> SurfaceRgb {
    use core_video::pixel_buffer::{
        kCVPixelBufferLock_ReadOnly, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    };

    assert_eq!(
        buffer.get_pixel_format(),
        kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
    );
    let (width, height) = (buffer.get_width(), buffer.get_height());
    assert_eq!(buffer.lock_base_address(kCVPixelBufferLock_ReadOnly), 0);
    let plane = |index: usize| {
        let rows = buffer.get_height_of_plane(index);
        let stride = buffer.get_bytes_per_row_of_plane(index);
        // SAFETY: the buffer is locked, and a plane is `rows * stride` bytes.
        unsafe {
            std::slice::from_raw_parts(
                buffer.get_base_address_of_plane(index) as *const u8,
                rows * stride,
            )
        }
    };
    let (luma, chroma) = (plane(0), plane(1));
    let luma_stride = buffer.get_bytes_per_row_of_plane(0);
    let chroma_stride = buffer.get_bytes_per_row_of_plane(1);
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let l = f64::from(luma[y * luma_stride + x]) / 255.0;
            let i = (y / 2) * chroma_stride + (x / 2) * 2;
            let cb = f64::from(chroma[i]) / 255.0;
            let cr = f64::from(chroma[i + 1]) / 255.0;
            // gpui's `surface_fragment` matrix.
            let r = l + 1.402 * cr - 0.701;
            let g = l - 0.3441 * cb - 0.7141 * cr + 0.5291;
            let b = l + 1.772 * cb - 0.886;
            rgb.extend([r, g, b].map(|v| v.clamp(0.0, 1.0) * 255.0));
        }
    }
    buffer.unlock_base_address(kCVPixelBufferLock_ReadOnly);
    SurfaceRgb { width, height, rgb }
}

/// HDR video becomes 10-bit BT.2020 surfaces tagged with their transfer
/// function, which Plays' gpui draws with its HDR shader, decoded on the
/// GPU or in software. For an SDR screen that shader must give the same
/// picture as the CPU's tone mapping of the same frame decoded in software.
#[test]
fn hdr_surfaces_match_software_tone_mapping() {
    use core_foundation::base::TCFType;
    use core_video::buffer::CVBufferGetAttachment;
    use core_video::image_buffer::{
        CVTransferFunctionGetIntegerCodePointForString, kCVImageBufferTransferFunctionKey,
    };
    use core_video::pixel_buffer::kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;

    use crate::media::hdr::Transfer;
    use crate::media::picture::Picture;

    let cases = [
        (hdr_media("hdr10.mp4", "smpte2084"), Transfer::Pq, 16, None),
        (
            hdr_media("hlg.mp4", "arib-std-b67"),
            Transfer::Hlg,
            18,
            Some(1000.0),
        ),
        (
            hdr_media_in("hdr10-full.mp4", "smpte2084", true, ""),
            Transfer::Pq,
            16,
            None,
        ),
        (
            hdr_media_in(
                "hdr10-mastered.mp4",
                "smpte2084",
                false,
                MASTERED_AT_1000_NITS,
            ),
            Transfer::Pq,
            16,
            Some(1000.0),
        ),
    ];
    for (path, transfer, code_point, peak) in cases {
        let name = path.file_name().unwrap().display();
        let decoded = crate::media::hdr::peak_nits(&decoded_first_frame(&path));
        assert_eq!(decoded, peak, "{name}: the peak its frames say");
        let (width, height, bgra) = converted_first_frame(&path);
        let software = |x: usize, y: usize, c: usize| f64::from(bgra[(y * width + x) * 4 + 2 - c]);
        for (decoded, hardware) in [("on the GPU", true), ("in software", false)] {
            let Picture::Frame(surface) = first_frame(&path, hardware) else {
                panic!("{name}: HDR decoded {decoded} should go to the GPU");
            };
            let buffer = surface.buffer();
            assert_eq!(
                buffer.get_pixel_format(),
                kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
                "{name}, {decoded}: HDR surfaces should be 10-bit"
            );
            // SAFETY: reading a tag of a valid buffer.
            let tagged = unsafe {
                let value = CVBufferGetAttachment(
                    buffer.as_concrete_TypeRef(),
                    kCVImageBufferTransferFunctionKey,
                    std::ptr::null_mut(),
                );
                (!value.is_null())
                    .then(|| CVTransferFunctionGetIntegerCodePointForString(value.cast()))
            };
            assert_eq!(
                tagged,
                Some(code_point),
                "{name}, {decoded}: transfer function tag"
            );
            assert_eq!(attached_peak(buffer), peak, "{name}, {decoded}: peak");

            let surface = hdr_surface_to_sdr(buffer, transfer);
            assert_eq!(
                (surface.width, surface.height),
                (width, height),
                "{name}, {decoded}: sizes differ"
            );
            // As in `surfaces_match_software_colors`, compare 8x8 block averages.
            let (mean, p90) =
                block_differences(width, height, |x, y, c| surface.get(x, y, c), software);
            assert!(
                mean < 1.5 && p90 < 3.0,
                "{name}, {decoded}: colors differ by {mean:.2} levels on average, {p90:.2} at the 90th percentile"
            );
        }
    }
}

/// A second of 10-bit BT.2020 HEVC, `name`, with the transfer `trc`
/// (`smpte2084` or `arib-std-b67`).
pub(in crate::media) fn hdr_media(name: &str, trc: &str) -> PathBuf {
    hdr_media_in(name, trc, false, "")
}

/// HDR10 metadata for x265: mastered on a 1,000-nit BT.2020 display,
/// MaxCLL 1,000 and MaxFALL 400.
pub(in crate::media) const MASTERED_AT_1000_NITS: &str = ":master-display=G(8500,39850)B(6550,2300)R(35400,14600)\
    WP(15635,16450)L(10000000,50):max-cll=1000,400";

/// As `hdr_media`, in full range if `full_range`, with `metadata` among
/// x265's parameters.
pub(in crate::media) fn hdr_media_in(
    name: &str,
    trc: &str,
    full_range: bool,
    metadata: &str,
) -> PathBuf {
    let range = if full_range { "full" } else { "limited" };
    let x265 = format!(
        "log-level=error:colorprim=bt2020:transfer={trc}:colormatrix=bt2020nc:range={range}\
         {metadata}"
    );
    let args = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=640x360:rate=30:duration=1",
        "-c:v",
        "libx265",
        "-tag:v",
        "hvc1",
        "-crf",
        "8",
        "-pix_fmt",
        "yuv420p10le",
        "-color_primaries",
        "bt2020",
        "-color_trc",
        trc,
        "-colorspace",
        "bt2020nc",
        "-color_range",
        if full_range { "pc" } else { "tv" },
        "-x265-params",
        &x265,
    ];
    media(name, &args)
}

/// The peak, in nits, a surface carries for gpui to tone map to, as gpui
/// reads it.
pub(in crate::media) fn attached_peak(
    buffer: &core_video::pixel_buffer::CVPixelBuffer,
) -> Option<f32> {
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use core_video::buffer::TCVBuffer;

    let key = CFString::from_static_string(crate::media::videotoolbox::PEAK_ATTACHMENT);
    buffer
        .as_buffer()
        .get_attachment(&key, None)
        .and_then(|value| value.downcast::<CFNumber>())
        .and_then(|number| number.to_f32())
}

/// RGB (0-255) of a 10-bit HDR surface as gpui's `surface_hdr_fragment`
/// computes it for an SDR screen (EDR headroom 1).
fn hdr_surface_to_sdr(
    buffer: &core_video::pixel_buffer::CVPixelBuffer,
    transfer: crate::media::hdr::Transfer,
) -> SurfaceRgb {
    use core_video::pixel_buffer::kCVPixelBufferLock_ReadOnly;

    use ::hdr::{
        REFERENCE_WHITE_NITS, Transfer, bt2020_to_bt709, hlg_scene_to_nits, hlg_to_scene,
        pq_to_nits, srgb_encode, tone_map,
    };

    let (width, height) = (buffer.get_width(), buffer.get_height());
    assert_eq!(buffer.lock_base_address(kCVPixelBufferLock_ReadOnly), 0);
    let plane = |index: usize| {
        let rows = buffer.get_height_of_plane(index);
        let stride = buffer.get_bytes_per_row_of_plane(index);
        // SAFETY: the buffer is locked, and a plane is `rows * stride` bytes
        // of 16-bit samples.
        unsafe {
            std::slice::from_raw_parts(
                buffer.get_base_address_of_plane(index) as *const u16,
                rows * stride / 2,
            )
        }
    };
    let (luma, chroma) = (plane(0), plane(1));
    let peak = attached_peak(buffer).map(|nits| nits / REFERENCE_WHITE_NITS);
    let luma_stride = buffer.get_bytes_per_row_of_plane(0) / 2;
    let chroma_stride = buffer.get_bytes_per_row_of_plane(1) / 2;
    // BT.2020, video range; the 10 bits are the top ones of each sample.
    let (kr, kb) = (0.2627f32, 0.0593f32);
    let kg = 1.0 - kr - kb;
    let code = |sample: u16| f32::from(sample >> 6);
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let l = (code(luma[y * luma_stride + x]) - 64.0) / 876.0;
            let i = (y / 2) * chroma_stride + (x / 2) * 2;
            let cb = (code(chroma[i]) - 512.0) / 896.0;
            let cr = (code(chroma[i + 1]) - 512.0) / 896.0;
            let signal = [
                l + 2.0 * (1.0 - kr) * cr,
                l - 2.0 * kb * (1.0 - kb) / kg * cb - 2.0 * kr * (1.0 - kr) / kg * cr,
                l + 2.0 * (1.0 - kb) * cb,
            ]
            .map(|v| v.clamp(0.0, 1.0));
            let light = match transfer {
                Transfer::Pq => signal.map(|s| pq_to_nits(s) / REFERENCE_WHITE_NITS),
                Transfer::Hlg => hlg_scene_to_nits(signal.map(hlg_to_scene))
                    .map(|nits| nits / REFERENCE_WHITE_NITS),
            };
            let mapped = tone_map(bt2020_to_bt709(light), 1.0, peak);
            rgb.extend(mapped.map(|v| f64::from(srgb_encode(v.clamp(0.0, 1.0))) * 255.0));
        }
    }
    buffer.unlock_base_address(kCVPixelBufferLock_ReadOnly);
    SurfaceRgb { width, height, rgb }
}

/// Each Dolby Vision profile 5 or 20 file, decoded on the GPU or in
/// software, gives surfaces that carry the frame's reshaping and, through
/// the Dolby Vision shader's math, show what the CPU's reshaping and tone
/// mapping of the software one shows. The pictures are saved as PNGs next
/// to the generated test media.
#[test]
#[ignore = "needs Dolby Vision files in the folder PLAYS_DOLBY_VISION_SAMPLES names"]
fn dolby_vision_surfaces_match_software() {
    for path in dolby_vision_samples(&[5, 20]) {
        dolby_vision_surfaces_of(&path);
    }
}

/// `dolby_vision_surfaces_match_software` for the file at `path`.
fn dolby_vision_surfaces_of(path: &std::path::Path) {
    use crate::media::picture::Picture;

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
            assert!(wait_until(Duration::from_secs(10), || {
                player.tick();
                player.duration().is_some()
            }));
            let time = (player.duration().unwrap() * share).round();
            player.seek(time);
            assert!(wait_until(Duration::from_secs(30), || {
                player.tick();
                player.frame_pts().is_some_and(|pts| pts >= time - 1.0)
            }));
            // Software frames are surfaces too: these are the GPU's.
            let decoded_on = player.info().unwrap().hardware;
            assert_eq!(
                decoded_on,
                hardware.then_some("VideoToolbox"),
                "{file}: decoded on {decoded_on:?}"
            );
            (player.frame().unwrap(), time)
        };
        let (Picture::Frame(surface), time) = frame_at(true) else {
            panic!("hardware frames should stay on the GPU");
        };
        let (software, _) = frame_at(false);
        let Picture::Frame(uploaded) = &software else {
            panic!("software frames should go to the GPU too");
        };
        let cpu = crate::media::still::shown(&software, false).unwrap();

        let gpu = dovi_surface_to_sdr(surface.buffer(), &dovi_params(surface.buffer()));
        let from_software = dovi_surface_to_sdr(uploaded.buffer(), &dovi_params(uploaded.buffer()));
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
            assert!(
                mean < 1.5 && p90 < 3.0,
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

    use crate::media::videotoolbox::DOLBY_VISION_ATTACHMENT;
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

/// RGB (0-255) of a Dolby Vision surface as gpui's `surface_dovi_fragment`
/// computes it for an SDR screen, with the frame's reshaping `params`.
fn dovi_surface_to_sdr(
    buffer: &core_video::pixel_buffer::CVPixelBuffer,
    params: &::hdr::ShaderParams,
) -> SurfaceRgb {
    use core_video::pixel_buffer::kCVPixelBufferLock_ReadOnly;

    use ::hdr::{REFERENCE_WHITE_NITS, bt2020_to_bt709, srgb_encode, tone_map};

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
    let peak = attached_peak(buffer).map(|nits| nits / REFERENCE_WHITE_NITS);
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let i = (y / 2) * chroma_stride + (x / 2) * 2;
            let samples = [luma[y * luma_stride + x], chroma[i], chroma[i + 1]]
                .map(|s| f32::from(s) / 65536.0);
            let light = params
                .light(samples)
                .map(|nits| nits / REFERENCE_WHITE_NITS);
            let mapped = tone_map(bt2020_to_bt709(light), 1.0, peak);
            rgb.extend(mapped.map(|v| f64::from(srgb_encode(v.clamp(0.0, 1.0)) * 255.0)));
        }
    }
    buffer.unlock_base_address(kCVPixelBufferLock_ReadOnly);
    SurfaceRgb { width, height, rgb }
}

/// That the frame `player` shows, on the GPU, keeps its master's peak.
pub(super) fn keeps_the_masters_peak(player: &Player, what: &str) {
    if let crate::media::picture::Picture::Frame(surface) = player.frame().unwrap() {
        let peak = crate::media::hdr::peak_nits(&surface.read().unwrap());
        assert_eq!(peak, Some(4000.0), "{what}: the master's peak");
    }
}
