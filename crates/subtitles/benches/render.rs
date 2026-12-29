//! A frame of subtitles drawn, with the system's own text system: laid
//! out and then drawn into pixels, as screenshots and Picture in Picture
//! have them, and laid out and painted in a window.

use std::sync::Arc;

use divan::{AllocProfiler, Bencher};
use gpui::{
    AnyElement, IntoElement, ParentElement, SharedString, Styled, TestAppContext, Window, div,
    point, px, size,
};
use subtitles::render::raster::{self, Paint, Target};
use subtitles::render::{CueLayout, Layout, Places, overlay};
use subtitles::text::parse_plain;
use subtitles::{CueContent, Showing, SubtitleStyle};

mod common;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// A font every Mac has.
const FONT: &str = "Helvetica";

fn plain() -> Showing {
    let text = parse_plain("Where are you going,\nso late at night?").expect("words");
    Arc::new([Arc::new(CueContent {
        texts: vec![text],
        bitmaps: Vec::new(),
    })])
}

fn styled() -> Showing {
    script_line(common::LINE)
}

/// `line` of the script, alone.
fn script_line(line: &str) -> Showing {
    let script = common::script();
    Arc::new([Arc::new(CueContent {
        texts: vec![common::line(&script, line)],
        bitmaps: Vec::new(),
    })])
}

/// The line blurred, its outline and shadow with it.
const BLURRED: &str = r"0,0,Default,,0,0,0,,{\blur4}Where are you going,\Nso late at night?";

/// The line turned, about each axis.
const TURNED: &str =
    r"0,0,Default,,0,0,0,,{\frx20\fry-15\frz8}Where are you going,\Nso late at night?";

/// A screenshot's pixels, 1920 × 1080, in sRGB.
struct Picture {
    pixels: Vec<[f32; 3]>,
}

impl Picture {
    const SIZE: (usize, usize) = (1920, 1080);

    fn new() -> Self {
        Self {
            pixels: vec![[0.5; 3]; Self::SIZE.0 * Self::SIZE.1],
        }
    }
}

impl Target for Picture {
    fn size(&self) -> (usize, usize) {
        Self::SIZE
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        self.blend_span(x, y, signal, &[alpha]);
    }

    fn blend_span(&mut self, x: usize, y: usize, signal: [f32; 3], alphas: &[f32]) {
        let width = Self::SIZE.0;
        let row = self.pixels.get_mut(y * width + x..(y + 1) * width);
        let pixels = row.unwrap_or_default();
        for (pixel, &alpha) in pixels.iter_mut().zip(alphas) {
            for (channel, value) in pixel.iter_mut().zip(signal) {
                *channel = value * alpha + *channel * (1.0 - alpha);
            }
        }
    }
}

/// `cues` laid out for a screenshot's pixels.
fn lay_out(cues: &[Arc<CueContent>], window: &mut Window) -> Vec<Paint> {
    let (width, height) = Picture::SIZE;
    let font = SharedString::from(FONT);
    let picture = (width as f32, height as f32);
    raster::text_overlay(
        CueLayout {
            cues,
            style: &SubtitleStyle::default(),
            font: &font,
            framing: None,
            places: &mut Places::default(),
            controls_top: None,
            text_system: window.text_system(),
        },
        picture,
    )
}

fn laid_out(bencher: Bencher, cues: &[Arc<CueContent>]) {
    let mut cx = TestAppContext::with_native_text();
    cx.add_empty_window()
        .update(|window, _| bencher.bench_local(|| lay_out(cues, window)));
}

/// `cues`, laid out, drawn into a screenshot's pixels.
fn into_pixels(bencher: Bencher, cues: &[Arc<CueContent>]) {
    let mut cx = TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let paints = cx
        .add_empty_window()
        .update(|window, _| lay_out(cues, window));
    let mut picture = Picture::new();
    bencher.bench_local(|| raster::draw_text(&mut picture, &paints, &text_system));
}

#[divan::bench]
fn plain_laid_out(bencher: Bencher) {
    laid_out(bencher, &plain());
}

#[divan::bench]
fn styled_laid_out(bencher: Bencher) {
    laid_out(bencher, &styled());
}

#[divan::bench]
fn plain_into_pixels(bencher: Bencher) {
    into_pixels(bencher, &plain());
}

#[divan::bench]
fn styled_into_pixels(bencher: Bencher) {
    into_pixels(bencher, &styled());
}

#[divan::bench]
fn blurred_into_pixels(bencher: Bencher) {
    into_pixels(bencher, &script_line(BLURRED));
}

#[divan::bench]
fn turned_into_pixels(bencher: Bencher) {
    into_pixels(bencher, &script_line(TURNED));
}

/// A 1280 × 720 block drawn with what `element` makes it each frame.
fn painted(bencher: Bencher, element: impl Fn() -> AnyElement) {
    let mut cx = TestAppContext::with_native_text();
    let window = cx.add_empty_window();
    bencher.bench_local(|| {
        window.draw(point(px(0.), px(0.)), size(px(1280.), px(720.)), |_, _| {
            element()
        });
    });
}

/// The block with subtitles over it, as Plays makes it each frame.
fn subtitled(cues: &Showing) -> AnyElement {
    let layout = Layout {
        framing: None,
        cover: false,
        controls_height: px(0.),
        controls_pinned: false,
        mouse_in_window: false,
        font: SharedString::from(FONT),
        style: SubtitleStyle::default(),
    };
    div()
        .size_full()
        .child(overlay(cues.clone(), layout))
        .into_any_element()
}

/// What gpui's drawing takes without subtitles, to tell theirs apart.
#[divan::bench]
fn nothing_painted(bencher: Bencher) {
    painted(bencher, || div().size_full().into_any_element());
}

#[divan::bench]
fn plain_painted(bencher: Bencher) {
    let cues = plain();
    painted(bencher, || subtitled(&cues));
}

#[divan::bench]
fn styled_painted(bencher: Bencher) {
    let cues = styled();
    painted(bencher, || subtitled(&cues));
}
