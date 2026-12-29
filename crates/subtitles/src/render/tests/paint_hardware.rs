//! Drawing with no window, which needs a GPU.

use gpui::TestAppContext;

use super::tests::events;
use super::*;

#[cfg(not(target_os = "windows"))]
#[test]
fn subtitles_drawn_with_no_window_are_what_the_rasterizer_draws() {
    if let Err(err) = gpui::OffscreenRenderer::new() {
        test_skipped::skip(test_skipped::Need::Gpu, &format!("no GPU here ({err:#})"));
        return;
    }
    let grey = f32::from(crate::render::testing::GREY) / 65535.0;
    let lines: [(&[(i32, &str)], bool); 5] = [
        (&[(0, "Plain words, two rows of them\\Nhere")], false),
        (
            &[(0, r"{\bord3\shad2\3c&H0000FF&}Outlined, shadowed")],
            false,
        ),
        (&[(0, r"{\blur3}Blurred"), (1, r"{\an8\be2}Edges")], false),
        (
            &[(
                0,
                r"{\clip(m 0 200 l 640 360 0 360)\bord2}Clipped to a drawing",
            )],
            false,
        ),
        (&[(0, r"{\frx20\fry30\frz10}Turned")], true),
    ];
    for (lines, turned) in lines {
        let (gpu, cpu) = drawn_both_ways(&events(lines), (640, 360));
        // Premultiplied, each pixel covering what it's laid over as much
        // as its alpha says.
        for &[r, g, b, a] in &gpu {
            assert!((0.0..=1.0).contains(&a), "{lines:?}: alpha {a}");
            assert!(
                r.max(g).max(b) <= a + 1e-3,
                "{lines:?}: {r}, {g}, {b} over {a}"
            );
        }
        let over_grey: Vec<[f32; 3]> = gpu
            .iter()
            .map(|&[r, g, b, a]| [r, g, b].map(|c| c + grey * (1.0 - a)))
            .collect();
        let (gpu_ink, gpu_extent) = ink(&over_grey, 640);
        let (cpu_ink, cpu_extent) = ink(&cpu, 640);
        assert!(cpu_ink > 100.0, "{lines:?}: {cpu_ink} drawn");
        // A turned line's letters are warped into place rather than sampled
        // through the projection: their edges differ; where they show, and
        // about how much of them, don't.
        if turned {
            assert!(
                (gpu_ink / cpu_ink - 1.0).abs() < 0.03,
                "{lines:?}: {gpu_ink}, {cpu_ink}"
            );
            for (gpu, cpu) in gpu_extent.iter().zip(cpu_extent) {
                assert!(
                    gpu.abs_diff(cpu) <= 2,
                    "{lines:?}: {gpu_extent:?}, {cpu_extent:?}"
                );
            }
        } else {
            for (at, (gpu, cpu)) in over_grey.iter().zip(&cpu).enumerate() {
                for (gpu, cpu) in gpu.iter().zip(cpu) {
                    assert!(
                        (gpu - cpu).abs() < 4e-3,
                        "{lines:?}: {gpu}, not {cpu}, at {at}"
                    );
                }
            }
        }
    }
}

/// `cues` drawn over a picture `width` × `height` by gpui's renderer with
/// no window, each pixel premultiplied sRGB and alpha, and by the
/// rasterizer over mid grey, each pixel's sRGB.
#[cfg(not(target_os = "windows"))]
fn drawn_both_ways(cues: &Showing, (width, height): (u32, u32)) -> (Vec<[f32; 4]>, Vec<[f32; 3]>) {
    use crate::render::raster;
    use crate::render::testing::{GREY, canvas};

    let cx = TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let style = SubtitleStyle::default();
    let font = SharedString::from("Helvetica");
    let laying = WindowTextSystem::new(text_system.clone());

    let mut renderer = gpui::OffscreenRenderer::new().expect("a GPU");
    let mut painter = picture_painter(&renderer, text_system.clone(), (width, height));
    paint_cues(
        CueLayout {
            cues,
            style: &style,
            font: &font,
            framing: None,
            places: &mut Places::default(),
            controls_top: None,
            text_system: &laying,
        },
        &mut painter,
    );
    renderer.render(painter).expect("rendered");
    let mut gpu = Vec::new();
    renderer.read(&mut gpu);

    let paints = raster::text_overlay(
        CueLayout {
            cues,
            style: &style,
            font: &font,
            framing: None,
            places: &mut Places::default(),
            controls_top: None,
            text_system: &laying,
        },
        (width as f32, height as f32),
    );
    let mut target = canvas(width as usize, height as usize, |_, _| [GREY; 3]);
    raster::draw_text(&mut target, &paints, &text_system);
    let cpu = target
        .pixels
        .iter()
        .map(|pixel| pixel.map(|sample| f32::from(sample) / 65535.0))
        .collect();
    cx.quit();
    (gpu, cpu)
}

/// How far each pixel of `pixels`, `width` across, is from mid grey, all
/// told, and the left, top, right and bottom of those a little way off it.
#[cfg(not(target_os = "windows"))]
fn ink(pixels: &[[f32; 3]], width: usize) -> (f32, [usize; 4]) {
    let grey = f32::from(crate::render::testing::GREY) / 65535.0;
    let mut extent = [usize::MAX, usize::MAX, 0, 0];
    let mut all = 0.0;
    for (at, pixel) in pixels.iter().enumerate() {
        let off: f32 = pixel.iter().map(|sample| (sample - grey).abs()).sum();
        all += off;
        if off > 0.05 {
            let (x, y) = (at % width, at / width);
            extent = [
                extent[0].min(x),
                extent[1].min(y),
                extent[2].max(x),
                extent[3].max(y),
            ];
        }
    }
    (all, extent)
}
