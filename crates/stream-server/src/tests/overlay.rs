use super::*;

const SDR: Coding = Coding {
    kr: 0.2126,
    kb: 0.0722,
    transfer: Transfer::Sdr,
};

fn bar(x: i32, y: i32, width: usize, height: usize) -> Image {
    // White, outlined in black, on nothing.
    let indices = (0..height)
        .flat_map(|row| {
            (0..width).map(move |column| {
                if row == 0 || column == 0 || row == height - 1 || column == width - 1 {
                    2
                } else {
                    1
                }
            })
        })
        .collect();
    Image {
        x,
        y,
        width,
        height,
        indices,
        palette: vec![0x0000_0000, 0xFFFF_FFFF, 0xFF00_0000],
    }
}

/// A canvas over all of the frame.
const WHOLE: [f64; 2] = [0.0, 1.0];

fn sets() -> Sets {
    let mut sets = Sets::default();
    sets.add(0.2, Some(1.0), vec![bar(0, 0, 4, 4)], (8, 8));
    sets.add(1.2, None, vec![bar(4, 4, 4, 4)], (8, 8));
    sets.add(2.0, None, Vec::new(), (8, 8));
    sets
}

#[test]
fn shows_each_set_from_its_start_to_its_end_or_the_next() {
    let mut sets = sets();
    let showing = |sets: &mut Sets, time| sets.at(time).map(|set| set.id);
    assert_eq!(showing(&mut sets, 0.0), None);
    assert_eq!(showing(&mut sets, 0.2), Some(1));
    assert_eq!(showing(&mut sets, 0.96), Some(1));
    assert_eq!(showing(&mut sets, 1.0), None, "it ends");
    assert_eq!(showing(&mut sets, 1.2), Some(2));
    assert_eq!(showing(&mut sets, 1.96), Some(2), "it has no end");
    assert_eq!(showing(&mut sets, 2.0), None, "an empty set clears it");
    assert_eq!(sets.sets.len(), 1, "sets replaced go");
}

#[test]
fn keeps_sets_in_order_however_they_come() {
    let mut sets = Sets::default();
    sets.add(1.2, None, vec![bar(0, 0, 2, 2)], (8, 8));
    sets.add(0.2, None, vec![bar(0, 0, 2, 2)], (8, 8));
    sets.add(0.7, None, vec![bar(0, 0, 2, 2)], (8, 8));
    assert_eq!(sets.at(0.5).map(|set| set.id), Some(2));
    assert_eq!(sets.at(0.8).map(|set| set.id), Some(3));
    assert_eq!(sets.at(1.5).map(|set| set.id), Some(1));
}

#[test]
fn converts_palette_colors_premultiplied() {
    let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
    assert!(close(SDR.color(0xFFFF_FFFF), [1.0, 0.0, 0.0, 1.0]));
    assert!(close(SDR.color(0xFF00_0000), [0.0, 0.0, 0.0, 1.0]));
    assert!(close(SDR.color(0x80FF_FFFF), [0.502, 0.0, 0.0, 0.502]));
    assert!(close(SDR.color(0x0012_3456), [0.0; 4]));
    let red = SDR.color(0xFFFF_0000);
    assert!((red[0] - 0.2126).abs() < 1e-3 && (red[2] - 0.5).abs() < 1e-3);
    let blue = SDR.color(0xFF00_00FF);
    assert!((blue[0] - 0.0722).abs() < 1e-3 && (blue[1] - 0.5).abs() < 1e-3);
    // HDR's white is graphics white, not the brightest.
    let pq = Coding {
        transfer: Transfer::Pq,
        ..SDR
    };
    assert!((pq.color(0xFFFF_FFFF)[0] - 0.58).abs() < 0.01);
    let hlg = Coding {
        transfer: Transfer::Hlg,
        ..SDR
    };
    assert!((hlg.color(0xFFFF_FFFF)[0] - 0.75).abs() < 0.01);
}

#[test]
fn colors_go_into_hdr_in_bt2020s_primaries() {
    let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4);
    for transfer in [Transfer::Pq, Transfer::Hlg] {
        // Gray, whose light is the same in either primaries, as coded.
        let gray = |light: f64| transfer.encode([light.powf(1.0 / 2.4); 3])[0];
        // BT.709's red is BT.2020's red with some green and blue.
        let red = transfer.encode([1.0, 0.0, 0.0]);
        assert!(
            close(red, [gray(0.627_404), gray(0.069_097), gray(0.016_391)]),
            "{transfer:?}: {red:?}"
        );
        let blue = transfer.encode([0.0, 0.0, 1.0]);
        assert!(
            close(blue, [gray(0.043_313), gray(0.011_362), gray(0.895_595)]),
            "{transfer:?}: {blue:?}"
        );
        let white = transfer.encode([1.0; 3]);
        assert!(close(white, [white[0]; 3]), "white stays white: {white:?}");
    }
    // SDR goes as BT.709, as it is.
    assert_eq!(Transfer::Sdr.encode([1.0, 0.5, 0.0]), [1.0, 0.5, 0.0]);
}

#[test]
fn copies_a_picture_at_the_canvas_size() {
    let patch = patch(&bar(2, 1, 4, 3), ((8, 8), WHOLE), (8, 8), &SDR).unwrap();
    // A pixel of nothing either side.
    assert_eq!((patch.x, patch.y), (1, 0));
    assert_eq!((patch.width, patch.height), (6, 5));
    let alpha: Vec<f32> = patch.pixels.iter().map(|pixel| pixel[3]).collect();
    assert_eq!(&alpha[..6], &[0.0; 6]);
    assert_eq!(&alpha[6..12], &[0.0, 1.0, 1.0, 1.0, 1.0, 0.0]);
    let luma: Vec<f32> = patch.pixels[12..18].iter().map(|pixel| pixel[0]).collect();
    assert_eq!(luma, [0.0, 0.0, 1.0, 1.0, 0.0, 0.0]);
}

#[test]
fn scales_a_picture_with_its_canvas() {
    // Twice the size, interpolated.
    let big = patch(&bar(2, 2, 4, 4), ((8, 8), WHOLE), (16, 16), &SDR).unwrap();
    let opaque = |patch: &Patch| {
        let mut found = (usize::MAX, usize::MAX, 0, 0);
        for (index, pixel) in patch.pixels.iter().enumerate() {
            let (x, y) = (patch.x + index % patch.width, patch.y + index / patch.width);
            if pixel[3] > 0.99 {
                found = (
                    found.0.min(x),
                    found.1.min(y),
                    found.2.max(x),
                    found.3.max(y),
                );
            }
        }
        found
    };
    // It covers 4 to 11; its edges are part covered.
    assert_eq!(opaque(&big), (5, 5, 10, 10));
    let edge = big.pixels[(8 - big.y) * big.width + (4 - big.x)];
    assert!((edge[3] - 0.75).abs() < 1e-3, "{edge:?}");
    // Half the size, averaged: its outline and middle mix to gray.
    let small = patch(&bar(2, 2, 4, 4), ((8, 8), WHOLE), (4, 4), &SDR).unwrap();
    assert_eq!(opaque(&small), (1, 1, 2, 2));
    let inside = small.pixels[(1 - small.y) * small.width + (1 - small.x)];
    assert!((inside[0] - 0.25).abs() < 1e-3, "{inside:?}");
    // A quarter of the size: all of a corner's 4x4 pixels averaged,
    // 7 of the 16 outline.
    let quarter = patch(&bar(0, 0, 8, 8), ((8, 8), WHOLE), (2, 2), &SDR).unwrap();
    assert!(
        (quarter.pixels[0][0] - 9.0 / 16.0).abs() < 1e-3,
        "{quarter:?}"
    );
    // Off the frame, nothing.
    assert!(patch(&bar(20, 2, 4, 4), ((8, 8), WHOLE), (8, 8), &SDR).is_none());
}

#[test]
fn a_pgs_canvas_is_fitted_to_the_frames_height_and_others_stretch_over_it() {
    let near = |seen: [f64; 2], expected: [f64; 2]| {
        assert!(
            seen.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-4),
            "{seen:?}, not {expected:?}"
        );
    };
    // 1920×1080 on a 1920×800 encode, sent at 960×400: 26% narrower.
    near(
        across((1920, 1080), Some((1920, 800)), (960, 400)),
        [0.129_63, 0.740_74],
    );
    // On 720×576 video, its pixels the video's, however it's sent.
    near(
        across((1920, 1080), Some((720, 576)), (1024, 576)),
        [-0.211_11, 1.422_22],
    );
    near(across((720, 576), Some((720, 576)), (1024, 576)), WHOLE);
    // Others' over all of it.
    near(across((1920, 1080), None, (960, 400)), WHOLE);
}

#[test]
fn draws_a_picture_across_the_part_its_canvas_takes() {
    // An 8-wide canvas over the middle half of an 8-wide frame: half the
    // size, from 2.
    let patch = patch(&bar(0, 0, 8, 8), ((8, 8), [0.25, 0.5]), (8, 8), &SDR).unwrap();
    assert_eq!((patch.x, patch.width), (1, 6));
    let alpha: Vec<f32> = patch.pixels[..6].iter().map(|pixel| pixel[3]).collect();
    assert_eq!(alpha, [0.0, 1.0, 1.0, 1.0, 1.0, 0.0]);
    // Down, as it was.
    assert_eq!((patch.y, patch.height), (0, 8));
}

/// `bytes` written to a file of its own, named `name`.
fn written(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("stream-server-overlay-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The overlay of the subtitles of the file at `path`, over video of
/// `size`, with all of them taken.
fn taken(path: &std::path::Path, size: (u32, u32)) -> Overlay {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let source = Source::File(path.to_path_buf());
    let mut overlay = Overlay::open(&input, 0, size, SDR, &source).unwrap();
    for (_, packet) in input.packets() {
        overlay.take(&packet);
    }
    overlay
}

/// Where the images showing at `time` go in a frame of `size`: their
/// left and width.
fn drawn(overlay: &mut Overlay, time: f64, size: (u32, u32)) -> Vec<(usize, usize)> {
    let mut frame = frame::Video::new(Pixel::NV12, size.0, size.1);
    overlay.draw(&mut frame, time);
    let (_, patches) = overlay.patches.as_ref().expect("drawn");
    patches.iter().map(|patch| (patch.x, patch.width)).collect()
}

#[test]
fn draws_pgs_fitted_to_the_frames_height() {
    // A line across the middle half of a 1920×1080 canvas, on a 1920×800
    // encode sent at 192×80: from 60 to 132, not 47 to 145.
    let sup = subtitles::testing::pgs((1920, 1080), (480, 960), (960, 54));
    let mut overlay = taken(&written("canvas.sup", &sup), (1920, 800));
    assert_eq!(drawn(&mut overlay, 1.5, (192, 80)), [(60, 72)]);
}

#[test]
fn draws_the_part_of_a_pgs_object_its_composition_crops() {
    // 50×8 of a 200×20 box, at (100, 400) of 720×480.
    let sup = subtitles::testing::pgs_cropped((720, 480), ((100, 400), (200, 20)), [10, 5, 50, 8]);
    let overlay = taken(&written("cropped.sup", &sup), (720, 480));
    assert!(overlay.pgs.is_some());
    let images: Vec<_> = overlay
        .sets
        .sets
        .iter()
        .flat_map(|set| &set.images)
        .map(|image| {
            let opaque = image.indices.iter().all(|&index| index == 1);
            (image.x, image.y, image.width, image.height, opaque)
        })
        .collect();
    assert_eq!(images, [(100, 400, 50, 8, true)]);
    assert_eq!(overlay.sets.sets[0].images[0].indices.len(), 50 * 8);
}

#[test]
fn takes_dvb_without_a_display_definition_to_be_on_720_by_576() {
    // `clip-dvdsub.mkv`'s bars through a VobSub of no size, so made DVB
    // that says none.
    let dvd = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/clip-dvdsub.mkv");
    let sizeless = written("sizeless.sub", &[]);
    let dvb = written("no-display.ts", &[]);
    for (from, to, how) in [
        (&dvd, &sizeless, ["-c:s", "copy", "-f", "vob"]),
        (&sizeless, &dvb, ["-c:s", "dvbsub", "-f", "mpegts"]),
    ] {
        let made = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(from)
            .args(["-map", "0:s"])
            .args(how)
            .arg(to)
            .status()
            .expect("ffmpeg makes the test's DVB");
        assert!(made.success());
    }
    let overlay = taken(&dvb, (160, 120));
    // Not read for PGS's crops.
    assert!(overlay.pgs.is_none());
    let canvases: Vec<_> = overlay
        .sets
        .sets
        .iter()
        .filter(|set| !set.images.is_empty())
        .map(|set| set.canvas)
        .collect();
    assert_eq!(canvases, [(720, 576), (720, 576)]);
}

/// Two boxes 200×20 at (100, 400) of 720×480, the second forced, shown
/// at 1 and 3, as a VobSub's DVD subpictures, a pack each, at `to`: made
/// from a `.sup` of its name.
fn boxes_sub(to: &std::path::Path) {
    let shape = ((100, 400), (200, 20));
    let boxes = [
        subtitles::testing::pgs_shown((720, 480), shape, false, (1.0, 2.0)),
        subtitles::testing::pgs_shown((720, 480), shape, true, (3.0, 4.0)),
    ];
    let name = to.with_extension("sup");
    let sup = written(name.file_name().unwrap().to_str().unwrap(), &boxes.concat());
    let made = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(sup)
        .args(["-c:s", "dvdsub", "-f", "vob"])
        .arg(to)
        .status()
        .expect("ffmpeg makes the test's VobSub");
    assert!(made.success());
}

/// The images of the sets of `overlay` that show some: when, where and
/// in what colors.
fn images(overlay: &Overlay) -> Vec<(f64, (i32, i32), Vec<u32>)> {
    overlay
        .sets
        .sets
        .iter()
        .flat_map(|set| {
            set.images
                .iter()
                .map(|image| (set.start, (image.x, image.y), image.palette.clone()))
        })
        .collect()
}

#[test]
fn takes_a_vobsubs_forced_subpictures_alone_moved_and_in_its_indexs_colors() {
    let index = written("forced.idx", &[]);
    boxes_sub(&index.with_extension("sub"));
    let header = "# VobSub index file, v7 (do not modify this line!)\n\
                  size: 720x480\norg: 10, -20\n\
                  custom colors: ON, tridx: 1000, colors: 000000, ff0000, 00ff00, 0000ff\n\
                  forced subs: ON\nid: en, index: 0\n\
                  timestamp: 00:00:01:000, filepos: 000000000\n\
                  timestamp: 00:00:03:000, filepos: 000000800\n";
    std::fs::write(&index, header).unwrap();
    let colors = vec![0, 0xFF_FF_00_00, 0xFF_00_FF_00, 0xFF_00_00_FF];
    assert_eq!(
        images(&taken(&index, (720, 480))),
        [(3.0, (110, 380), colors)]
    );
    // Asked for all, its forced alone still, as its index says.
    let mut input = ffmpeg_safe::input_file(&index).unwrap();
    let source = Source::File(index.clone());
    let mut all = Overlay::open(&input, 0, (720, 480), SDR, &source)
        .unwrap()
        .forced_alone(false);
    for (_, packet) in input.packets() {
        all.take(&packet);
    }
    assert_eq!(images(&all).len(), 1);
}

#[test]
fn takes_a_tracks_forced_pictures_alone_where_asked() {
    let shape = ((100, 400), (200, 20));
    let boxes = [
        subtitles::testing::pgs_shown((720, 480), shape, false, (1.0, 2.0)),
        subtitles::testing::pgs_shown((720, 480), shape, true, (3.0, 4.0)),
    ];
    let sup = written("forced.sup", &boxes.concat());
    let starts = |overlay: Overlay| {
        let mut input = ffmpeg_safe::input_file(&sup).unwrap();
        let mut overlay = overlay;
        for (_, packet) in input.packets() {
            overlay.take(&packet);
        }
        images(&overlay)
            .into_iter()
            .map(|(start, _, _)| start)
            .collect::<Vec<_>>()
    };
    let input = ffmpeg_safe::input_file(&sup).unwrap();
    let source = Source::File(sup.clone());
    let opened = || Overlay::open(&input, 0, (720, 480), SDR, &source).unwrap();
    assert_eq!(starts(opened()), [1.0, 3.0]);
    assert_eq!(starts(opened().forced_alone(false)), [1.0, 3.0]);
    assert_eq!(starts(opened().forced_alone(true)), [3.0]);
    let file = Overlay::file((&sup, 0), (0.0, 0.0), (720, 480), SDR).unwrap();
    assert_eq!(starts(file.forced_alone(true)), [3.0]);
}

#[test]
fn draws_a_dvd_title_sets_subpictures_in_the_palette_of_the_ifo_beside_its_vob() {
    let vob = written("VTS_01_1.VOB", &[]);
    boxes_sub(&vob);
    // Every color of its palette CCIR's red.
    written("VTS_01_0.IFO", &subtitles::testing::ifo([81, 240, 90]));
    let shown = images(&taken(&vob, (720, 480)));
    assert_eq!(shown.len(), 2);
    for (_, _, palette) in shown {
        let seen: Vec<_> = palette.iter().filter(|color| *color >> 24 != 0).collect();
        assert!(!seen.is_empty());
        assert!(
            seen.iter().all(|color| *color & 0xF0_F0_F0 == 0xF0_00_00),
            "{palette:08x?}"
        );
    }
}

#[test]
fn reads_a_files_subtitles_as_the_video_plays_timed_from_the_medias_start() {
    let shape = ((100, 400), (200, 20));
    let sets = [(1.0, 2.0), (3.0, 4.0), (45.0, 46.0)]
        .map(|shown| subtitles::testing::pgs_shown((720, 480), shape, false, shown));
    let sup = written("played.sup", &sets.concat());
    // The media starts at 10; what shows at `time`, read to there.
    let opened = |from| Overlay::file((&sup, 0), (10.0, from), (720, 480), SDR).unwrap();
    let at = |overlay: &mut Overlay, time| {
        overlay.read_to(time);
        overlay.sets.at(time).map(|set| set.start)
    };
    let mut overlay = opened(10.0);
    assert_eq!(overlay.stream(), None);
    assert_eq!(at(&mut overlay, 10.5), None);
    assert_eq!(at(&mut overlay, 11.5), Some(11.0));
    // Read no further than that.
    assert_eq!(overlay.sets.made, 1);
    assert_eq!(at(&mut overlay, 12.5), None);
    assert_eq!(at(&mut overlay, 13.5), Some(13.0));
    assert_eq!(at(&mut overlay, 55.5), Some(55.0));
    // Only what may still show is kept, and once the file's read, it's
    // read no more.
    assert_eq!(overlay.sets.sets.len(), 1);
    overlay.read_to(100.0);
    assert!(overlay.file.as_ref().is_some_and(|file| file.ended));
    // Played from later, read from 30 seconds before: past the sets that
    // started before then, all of them where none did, keeping as it
    // reads only what may still show.
    for (from, made) in [(40.5, 4), (41.5, 3), (43.5, 1), (44.5, 0)] {
        let mut later = opened(from);
        later.read_to(54.0);
        assert_eq!(later.sets.made, made, "from {from}");
        assert!(later.sets.sets.len() <= 1, "from {from}");
        assert_eq!(at(&mut later, 55.5), Some(55.0), "from {from}");
    }
    // A set showing from before then, the file's first, is read whole.
    let long = written(
        "long.sup",
        &subtitles::testing::pgs_shown((720, 480), shape, false, (35.0, 50.0)),
    );
    let mut later = Overlay::file((&long, 0), (0.0, 40.0), (720, 480), SDR).unwrap();
    assert_eq!(at(&mut later, 40.5), Some(35.0));
    // Its stream, of those there are.
    assert!(Overlay::file((&sup, 1), (0.0, 0.0), (720, 480), SDR).is_err());
}

#[test]
fn takes_the_frames_colors() {
    use ffi::AVColorSpace::*;
    use ffi::AVColorTransferCharacteristic::*;
    let colors = |space, transfer| Colors {
        primaries: None,
        transfer: Some(transfer),
        space: Some(space),
    };
    let bt2020 = Coding {
        kr: 0.2627,
        kb: 0.0593,
        transfer: Transfer::Sdr,
    };
    let hdr10 = colors(AVCOL_SPC_BT2020_NCL, AVCOL_TRC_SMPTE2084);
    assert_eq!(
        Coding::of(Some(&hdr10), 2160),
        Coding {
            transfer: Transfer::Pq,
            ..bt2020
        }
    );
    let hlg = colors(AVCOL_SPC_BT2020_NCL, AVCOL_TRC_ARIB_STD_B67);
    assert_eq!(
        Coding::of(Some(&hlg), 2160),
        Coding {
            transfer: Transfer::Hlg,
            ..bt2020
        }
    );
    let weights = |space, height| {
        let coding = Coding::of(Some(&colors(space, AVCOL_TRC_BT709)), height);
        (coding.kr, coding.kb)
    };
    assert_eq!(weights(AVCOL_SPC_SMPTE170M, 480), (0.299, 0.114));
    assert_eq!(weights(AVCOL_SPC_BT470BG, 576), (0.299, 0.114));
    assert_eq!(weights(AVCOL_SPC_BT709, 480), (0.2126, 0.0722));
    assert_eq!(weights(AVCOL_SPC_FCC, 480), (0.30, 0.11));
    assert_eq!(weights(AVCOL_SPC_SMPTE240M, 1080), (0.212, 0.087));
    // A matrix unsaid is BT.709's from 720 lines, BT.601's below.
    let unsaid = |height| Coding::of(Some(&Colors::default()), height);
    assert_eq!(unsaid(720), SDR);
    assert_eq!((unsaid(719).kr, unsaid(719).kb), (0.299, 0.114));
    // Encodings not keeping the source's colors are BT.709 SDR, whatever
    // the source was.
    assert_eq!(Coding::of(None, 480), SDR);
}

#[test]
fn blends_into_nv12_in_limited_range() {
    let (width, height) = (8, 4);
    let mut luma = vec![100u8; width * height];
    let mut chroma = vec![128u8; width * height / 2];
    let patch = Patch {
        x: 2,
        y: 0,
        width: 2,
        height: 2,
        pixels: vec![
            [1.0, 0.0, 0.0, 1.0],
            [0.5, 0.0, 0.25, 0.5],
            [0.0, 0.0, 0.0, 1.0],
            [0.0; 4],
        ],
    };
    blend_luma(&mut luma, width, &patch, false);
    blend_chroma(&mut chroma, width, &patch, false);
    assert_eq!(&luma[..width], &[100, 100, 235, 168, 100, 100, 100, 100]);
    assert_eq!(
        &luma[width..2 * width],
        &[100, 100, 16, 100, 100, 100, 100, 100]
    );
    assert_eq!(&luma[2 * width..], &[100; 16]);
    // The chroma pair over x 2-3, y 0-1: 5/8 covered, red a little.
    assert_eq!(&chroma[2..4], &[128, 142]);
    assert_eq!(&chroma[..2], &[128, 128]);
}

#[test]
fn blends_into_p010_in_its_top_ten_bits() {
    let mut luma = vec![0u8; 8];
    let mut chroma = vec![0u8; 8];
    for plane in [&mut luma, &mut chroma] {
        for sample in plane.chunks_mut(2) {
            sample.copy_from_slice(&(512u16 << 6).to_le_bytes());
        }
    }
    let patch = Patch {
        x: 0,
        y: 0,
        width: 2,
        height: 2,
        pixels: vec![[1.0, 0.0, 0.0, 1.0]; 4],
    };
    blend_luma(&mut luma, 4, &patch, true);
    blend_chroma(&mut chroma, 4, &patch, true);
    assert_eq!(u16::from_le_bytes([luma[0], luma[1]]), 940 << 6);
    assert_eq!(u16::from_le_bytes([luma[6], luma[7]]), 940 << 6);
    assert_eq!(u16::from_le_bytes([chroma[0], chroma[1]]), 512 << 6);
    assert_eq!(u16::from_le_bytes([chroma[4], chroma[5]]), 512 << 6);
}
