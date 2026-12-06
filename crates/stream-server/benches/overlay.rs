//! Subtitles drawn into a cast's 1080p frames, 8-bit NV12 in SDR and
//! 10-bit P010 in HDR10: a PGS line and a text line drawn into patches of
//! a frame, once for as long as they show, and those blended into each
//! frame; and on macOS (`gpu`), drawn into the frames' layer on the GPU,
//! and each frame copied into a pixel buffer and the layer blended in.

use std::sync::Arc;

use divan::counter::ItemsCount;
use divan::{AllocProfiler, Bencher, black_box};
use gpui::{SharedString, TestAppContext};
use stream_server::testing::{self, Bitmap, Drawn, TextTiles};
use subtitles::render::CueLayout;
use subtitles::render::Places;
use subtitles::render::raster::{self, Paint};
use subtitles::text::parse_plain;
use subtitles::{CueContent, SubtitleStyle};

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

const SIZE: (u32, u32) = (1920, 1080);

/// A PGS line 1440 × 120, near the bottom of a 1080p canvas, in four
/// colors: clear, white, black and grey, as the subtitles crate's.
fn pgs_line() -> Bitmap {
    let (width, height) = (1440, 120);
    let indices = (0..width * height).map(|i| (i % 7 % 4) as u8).collect();
    let palette = vec![0, 0xffff_ffff, 0xff00_0000, 0x8080_8080];
    Bitmap::new(SIZE, (240, 900), (width, height), indices, palette)
}

/// A font every Mac has.
const FONT: &str = "Helvetica";

/// Two lines of text laid out for a frame, and the text system that drew
/// them, with its app.
fn text_line() -> (Vec<Paint>, Arc<gpui::TextSystem>, TestAppContext) {
    let text = parse_plain("Where are you going,\nso late at night?").expect("words");
    let cues = [Arc::new(CueContent {
        texts: vec![text],
        bitmaps: Vec::new(),
    })];
    let mut cx = TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let paints = cx.add_empty_window().update(|window, _| {
        raster::text_overlay(
            CueLayout {
                cues: &cues,
                style: &SubtitleStyle::default(),
                font: &SharedString::from(FONT),
                framing: None,
                places: &mut Places::default(),
                text_system: window.text_system(),
            },
            (SIZE.0 as f32, SIZE.1 as f32),
        )
    });
    (paints, text_system, cx)
}

/// The text line, drawn into a frame's tiles.
fn text_tiles(ten_bit: bool) -> TextTiles {
    let (paints, text_system, _cx) = text_line();
    let mut tiles = TextTiles::new(SIZE, ten_bit);
    raster::draw_text(&mut tiles, &paints, &text_system);
    tiles
}

/// `drawn` blended into a frame, P010 if `ten_bit`, else NV12, over and
/// over: a pixel of its patches an item.
fn blended(bencher: Bencher, drawn: &Drawn, ten_bit: bool) {
    let mut frame = testing::frame(SIZE, ten_bit);
    bencher
        .counter(ItemsCount::new(drawn.size().1))
        .bench_local(|| testing::blend(black_box(&mut frame), black_box(drawn)));
}

#[divan::bench]
fn pgs_line_drawn(bencher: Bencher) {
    let line = pgs_line();
    bencher.bench_local(|| black_box(&line).drawn(SIZE, false));
}

#[divan::bench]
fn pgs_line_drawn_in_hdr10(bencher: Bencher) {
    let line = pgs_line();
    bencher.bench_local(|| black_box(&line).drawn(SIZE, true));
}

#[divan::bench]
fn pgs_line_into_nv12(bencher: Bencher) {
    blended(bencher, &pgs_line().drawn(SIZE, false), false);
}

#[divan::bench]
fn pgs_line_into_p010(bencher: Bencher) {
    blended(bencher, &pgs_line().drawn(SIZE, true), true);
}

/// The text drawn into tiles and those into patches, as when it shows.
#[divan::bench]
fn text_drawn(bencher: Bencher) {
    let (paints, text_system, _cx) = text_line();
    bencher.bench_local(|| {
        let mut tiles = TextTiles::new(SIZE, false);
        raster::draw_text(&mut tiles, black_box(&paints), &text_system);
        tiles.drawn()
    });
}

/// Of that, the tiles into patches.
#[divan::bench]
fn text_tiles_into_patches(bencher: Bencher) {
    let (paints, text_system, _cx) = text_line();
    bencher
        .with_inputs(|| {
            let mut tiles = TextTiles::new(SIZE, false);
            raster::draw_text(&mut tiles, &paints, &text_system);
            tiles
        })
        .bench_local_values(TextTiles::drawn);
}

#[divan::bench]
fn text_into_nv12(bencher: Bencher) {
    blended(bencher, &text_tiles(false).drawn(), false);
}

#[divan::bench]
fn text_into_p010(bencher: Bencher) {
    blended(bencher, &text_tiles(true).drawn(), true);
}

/// On the GPU, as macOS re-encodes: what shows drawn into the frames'
/// layer, and each frame copied into a pixel buffer, the layer blended into
/// another while anything shows. Each pass is waited for.
#[cfg(target_os = "macos")]
mod gpu {
    use gpui::WindowTextSystem;
    use stream_server::testing::Gpu;
    use subtitles::Showing;

    use super::*;

    /// The text line's cues, and the text systems that lay them out and
    /// rasterize their glyphs, with their app.
    fn text_cues() -> (
        Showing,
        WindowTextSystem,
        Arc<gpui::TextSystem>,
        TestAppContext,
    ) {
        let text = parse_plain("Where are you going,\nso late at night?").expect("words");
        let cues: Showing = Arc::from(vec![Arc::new(CueContent {
            texts: vec![text],
            bitmaps: Vec::new(),
        })]);
        let cx = TestAppContext::with_native_text();
        let fonts = cx.update(|cx| cx.text_system().clone());
        (cues, WindowTextSystem::new(Arc::clone(&fonts)), fonts, cx)
    }

    /// The PGS line drawn into a layer, P010's if `ten_bit`, over and
    /// over.
    fn pgs_line_drawn_into(bencher: Bencher, ten_bit: bool) {
        let line = pgs_line();
        let mut gpu = Gpu::new(SIZE, ten_bit);
        // The GPU's made when first drawn with.
        gpu.draw_bitmap(&line);
        bencher.bench_local(|| gpu.draw_bitmap(black_box(&line)));
    }

    /// The text line drawn into a layer, P010's if `ten_bit`, over and
    /// over.
    fn text_drawn_into(bencher: Bencher, ten_bit: bool) {
        let (cues, text_system, fonts, _cx) = text_cues();
        let (style, font) = (SubtitleStyle::default(), SharedString::from(FONT));
        let mut gpu = Gpu::new(SIZE, ten_bit);
        // The GPU's made when first drawn with.
        gpu.draw_text(&cues, (&style, &font), &text_system, &fonts);
        bencher
            .bench_local(|| gpu.draw_text(black_box(&cues), (&style, &font), &text_system, &fonts));
    }

    /// Frames sent through `gpu`, P010 if `ten_bit`, else NV12, over and
    /// over: one blended into while the next is copied.
    fn sent(bencher: Bencher, gpu: &mut Gpu, ten_bit: bool) {
        let frame = testing::frame(SIZE, ten_bit);
        bencher.bench_local(|| gpu.send(black_box(&frame)));
    }

    #[divan::bench]
    fn pgs_line_drawn(bencher: Bencher) {
        pgs_line_drawn_into(bencher, false);
    }

    #[divan::bench]
    fn pgs_line_drawn_in_hdr10(bencher: Bencher) {
        pgs_line_drawn_into(bencher, true);
    }

    #[divan::bench]
    fn text_drawn(bencher: Bencher) {
        text_drawn_into(bencher, false);
    }

    #[divan::bench]
    fn text_drawn_in_hdr10(bencher: Bencher) {
        text_drawn_into(bencher, true);
    }

    /// A frame copied into a pixel buffer with nothing showing.
    #[divan::bench]
    fn nothing_into_nv12(bencher: Bencher) {
        sent(bencher, &mut Gpu::new(SIZE, false), false);
    }

    #[divan::bench]
    fn nothing_into_p010(bencher: Bencher) {
        sent(bencher, &mut Gpu::new(SIZE, true), true);
    }

    /// A frame copied into a pixel buffer and the PGS line blended into
    /// another.
    #[divan::bench]
    fn pgs_line_into_nv12(bencher: Bencher) {
        let mut gpu = Gpu::new(SIZE, false);
        gpu.draw_bitmap(&pgs_line());
        sent(bencher, &mut gpu, false);
    }

    #[divan::bench]
    fn pgs_line_into_p010(bencher: Bencher) {
        let mut gpu = Gpu::new(SIZE, true);
        gpu.draw_bitmap(&pgs_line());
        sent(bencher, &mut gpu, true);
    }

    #[divan::bench]
    fn text_into_nv12(bencher: Bencher) {
        let (cues, text_system, fonts, _cx) = text_cues();
        let mut gpu = Gpu::new(SIZE, false);
        let font = SharedString::from(FONT);
        gpu.draw_text(
            &cues,
            (&SubtitleStyle::default(), &font),
            &text_system,
            &fonts,
        );
        sent(bencher, &mut gpu, false);
    }

    #[divan::bench]
    fn text_into_p010(bencher: Bencher) {
        let (cues, text_system, fonts, _cx) = text_cues();
        let mut gpu = Gpu::new(SIZE, true);
        let font = SharedString::from(FONT);
        gpu.draw_text(
            &cues,
            (&SubtitleStyle::default(), &font),
            &text_system,
            &fonts,
        );
        sent(bencher, &mut gpu, true);
    }
}
