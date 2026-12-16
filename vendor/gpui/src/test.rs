//! Test support for GPUI.
//!
//! GPUI provides first-class support for testing, which includes a macro to run test that rely on having a context,
//! and a test implementation of the `ForegroundExecutor` and `BackgroundExecutor` which ensure that your tests run
//! deterministically even in the face of arbitrary parallelism.
//!
//! The output of the `gpui::test` macro is understood by other rust test runners, so you can use it with `cargo test`
//! or `cargo-nextest`, or another runner of your choice.
//!
//! To make it possible to test collaborative user interfaces (like Zed) you can ask for as many different contexts
//! as you need.
//!
//! ## Example
//!
//! ```
//! use gpui;
//!
//! #[gpui::test]
//! async fn test_example(cx: &TestAppContext) {
//!   assert!(true)
//! }
//!
//! #[gpui::test]
//! async fn test_collaboration_example(cx_a: &TestAppContext, cx_b: &TestAppContext) {
//!   assert!(true)
//! }
//! ```
use crate::{Entity, Subscription, TestAppContext, TestDispatcher};
use futures::StreamExt as _;
use rand::prelude::*;
use smol::channel;
use std::{
    env,
    panic::{self, RefUnwindSafe},
    pin::Pin,
};

/// Run the given test function with the configured parameters.
/// This is intended for use with the `gpui::test` macro
/// and generally should not be used directly.
pub fn run_test(
    num_iterations: usize,
    explicit_seeds: &[u64],
    max_retries: usize,
    test_fn: &mut (dyn RefUnwindSafe + Fn(TestDispatcher, u64)),
    on_fail_fn: Option<fn()>,
) {
    let (seeds, is_multiple_runs) = calculate_seeds(num_iterations as u64, explicit_seeds);

    for seed in seeds {
        let mut attempt = 0;
        loop {
            if is_multiple_runs {
                eprintln!("seed = {seed}");
            }
            let result = panic::catch_unwind(|| {
                let dispatcher = TestDispatcher::new(StdRng::seed_from_u64(seed));
                test_fn(dispatcher, seed);
            });

            match result {
                Ok(_) => break,
                Err(error) => {
                    if attempt < max_retries {
                        println!("attempt {} failed, retrying", attempt);
                        attempt += 1;
                        // The panic payload might itself trigger an unwind on drop:
                        // https://doc.rust-lang.org/std/panic/fn.catch_unwind.html#notes
                        std::mem::forget(error);
                    } else {
                        if is_multiple_runs {
                            eprintln!("failing seed: {}", seed);
                        }
                        if let Some(on_fail_fn) = on_fail_fn {
                            on_fail_fn()
                        }
                        panic::resume_unwind(error);
                    }
                }
            }
        }
    }
}

fn calculate_seeds(
    iterations: u64,
    explicit_seeds: &[u64],
) -> (impl Iterator<Item = u64> + '_, bool) {
    let iterations = env::var("ITERATIONS")
        .ok()
        .map(|var| var.parse().expect("invalid ITERATIONS variable"))
        .unwrap_or(iterations);

    let env_num = env::var("SEED")
        .map(|seed| seed.parse().expect("invalid SEED variable as integer"))
        .ok();

    let empty_range = || 0..0;

    let iter = {
        let env_range = if let Some(env_num) = env_num {
            env_num..env_num + 1
        } else {
            empty_range()
        };

        // if `iterations` is 1 and !(`explicit_seeds` is non-empty || `SEED` is set), then add     the run `0`
        // if `iterations` is 1 and  (`explicit_seeds` is non-empty || `SEED` is set), then discard the run `0`
        // if `iterations` isn't 1 and `SEED` is set, do `SEED..SEED+iterations`
        // otherwise, do `0..iterations`
        let iterations_range = match (iterations, env_num) {
            (1, None) if explicit_seeds.is_empty() => 0..1,
            (1, None) | (1, Some(_)) => empty_range(),
            (iterations, Some(env)) => env..env + iterations,
            (iterations, None) => 0..iterations,
        };

        // if `SEED` is set, ignore `explicit_seeds`
        let explicit_seeds = if env_num.is_some() {
            &[]
        } else {
            explicit_seeds
        };

        env_range
            .chain(iterations_range)
            .chain(explicit_seeds.iter().copied())
    };
    let is_multiple_runs = iter.clone().nth(1).is_some();
    (iter, is_multiple_runs)
}

/// A test struct for converting an observation callback into a stream.
pub struct Observation<T> {
    rx: Pin<Box<channel::Receiver<T>>>,
    _subscription: Subscription,
}

impl<T: 'static> futures::Stream for Observation<T> {
    type Item = T;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.rx.poll_next_unpin(cx)
    }
}

/// observe returns a stream of the change events from the given `Entity`
pub fn observe<T: 'static>(entity: &Entity<T>, cx: &mut TestAppContext) -> Observation<()> {
    let (tx, rx) = smol::channel::unbounded();
    let _subscription = cx.update(|cx| {
        cx.observe(entity, move |_, _| {
            let _ = smol::block_on(tx.send(()));
        })
    });
    let rx = Box::pin(rx);

    Observation { rx, _subscription }
}

/// Plays: draws `quads` (each its bounds and background), then
/// `visualizers` (each its bounds, shader and color), then `backdrops`
/// (each its bounds, corners and style, its corners superellipses) over
/// them, with the renderer windows use but off screen, at a scale of 1,
/// and reads back the `size` pixels it made, row by row, as RGBA with the
/// colors unmultiplied. On Metal, for now.
#[cfg(target_os = "macos")]
pub fn render_offscreen(
    size: crate::Size<crate::DevicePixels>,
    quads: &[(crate::Bounds<crate::Pixels>, crate::Background)],
    visualizers: &[(
        crate::Bounds<crate::Pixels>,
        crate::VisualizerShader,
        crate::Hsla,
    )],
    backdrops: &[(
        crate::Bounds<crate::Pixels>,
        crate::Corners<crate::Pixels>,
        crate::BackdropStyle,
    )],
) -> Vec<[f32; 4]> {
    crate::platform::metal_renderer::render_offscreen(
        size,
        quads,
        visualizers,
        backdrops,
        &[],
        &[],
        None,
        None,
        None,
        &[],
    )
}

/// Plays: draws `quads` as `render_offscreen` does, then `sprites` of
/// white tiles (each its bounds, and whether it's an image's rather than a
/// glyph's), each clipped to `shapes`, each within the one before: a shape
/// of edges, or (if inverse) out of it, as `Window::with_clip_shape` clips.
/// On Metal, for now.
#[cfg(target_os = "macos")]
pub fn render_offscreen_clipped(
    size: crate::Size<crate::DevicePixels>,
    quads: &[(crate::Bounds<crate::Pixels>, crate::Background)],
    sprites: &[(crate::Bounds<crate::Pixels>, bool)],
    shapes: &[(&[[crate::Point<crate::Pixels>; 2]], bool)],
) -> Vec<[f32; 4]> {
    crate::platform::metal_renderer::render_offscreen(
        size,
        quads,
        &[],
        &[],
        shapes,
        sprites,
        None,
        None,
        None,
        &[],
    )
}

/// Plays: draws `sprites` as `render_offscreen_clipped` does, but through
/// `projection` (see `Window::with_projection`), their tiles fading in from
/// none at their left texels to all at their right ones. On Metal, for
/// now.
#[cfg(target_os = "macos")]
pub fn render_offscreen_projected(
    size: crate::Size<crate::DevicePixels>,
    sprites: &[(crate::Bounds<crate::Pixels>, bool)],
    projection: crate::Projection,
) -> Vec<[f32; 4]> {
    crate::platform::metal_renderer::render_offscreen(
        size,
        &[],
        &[],
        &[],
        &[],
        sprites,
        Some(projection),
        None,
        None,
        &[],
    )
}

/// Plays: draws `quads` and `sprites` as `render_offscreen_clipped` does,
/// but alone, blurred by `blur`, in device pixels, then laid over what's
/// under them clipped to `shapes` (see `Window::with_blur`). On Metal, for
/// now.
#[cfg(target_os = "macos")]
pub fn render_offscreen_blurred(
    size: crate::Size<crate::DevicePixels>,
    quads: &[(crate::Bounds<crate::Pixels>, crate::Background)],
    sprites: &[(crate::Bounds<crate::Pixels>, bool)],
    shapes: &[(&[[crate::Point<crate::Pixels>; 2]], bool)],
    blur: crate::Blur,
) -> Vec<[f32; 4]> {
    crate::platform::metal_renderer::render_offscreen(
        size,
        quads,
        &[],
        &[],
        shapes,
        sprites,
        None,
        Some(blur),
        None,
        &[],
    )
}

/// Plays: draws `quads` and `sprites` as `render_offscreen_blurred` does,
/// but as one shape (see `Window::with_shape`): each pixel the most of
/// them, grown by an ellipse `grown` device pixels wide across and down,
/// cut out by `cuts`, then blurred by `blur`. On Metal, for now.
#[cfg(target_os = "macos")]
pub fn render_offscreen_shaped(
    size: crate::Size<crate::DevicePixels>,
    quads: &[(crate::Bounds<crate::Pixels>, crate::Background)],
    sprites: &[(crate::Bounds<crate::Pixels>, bool)],
    shapes: &[(&[[crate::Point<crate::Pixels>; 2]], bool)],
    (grown, cuts): (
        [f32; 2],
        &[(crate::Bounds<crate::Pixels>, crate::Background)],
    ),
    blur: crate::Blur,
) -> Vec<[f32; 4]> {
    crate::platform::metal_renderer::render_offscreen(
        size,
        quads,
        &[],
        &[],
        shapes,
        sprites,
        None,
        Some(blur),
        Some((grown, cuts)),
        &[],
    )
}

/// Plays: draws `quads` as `render_offscreen` does, then clears `holes`
/// (each its bounds and corners) as `Window::paint_hole` does, then
/// `sprites` as `render_offscreen_clipped` does, then `backdrops` as
/// `render_offscreen` does. On Metal, for now.
#[cfg(target_os = "macos")]
pub fn render_offscreen_holed(
    size: crate::Size<crate::DevicePixels>,
    quads: &[(crate::Bounds<crate::Pixels>, crate::Background)],
    holes: &[(crate::Bounds<crate::Pixels>, crate::Corners<crate::Pixels>)],
    sprites: &[(crate::Bounds<crate::Pixels>, bool)],
    backdrops: &[(
        crate::Bounds<crate::Pixels>,
        crate::Corners<crate::Pixels>,
        crate::BackdropStyle,
    )],
) -> Vec<[f32; 4]> {
    crate::platform::metal_renderer::render_offscreen(
        size,
        quads,
        &[],
        backdrops,
        &[],
        sprites,
        None,
        None,
        None,
        holes,
    )
}

/// Plays: draws surfaces as a window draws video, frame after frame, with
/// the renderer windows use but off screen. On Metal.
#[cfg(target_os = "macos")]
pub use crate::platform::metal_renderer::OffscreenSurfaces;

/// Plays: draws `surfaces` (each its bounds, pixel buffer and how it's
/// drawn) as a window draws video, on a screen whose EDR headroom is `edr_headroom` (1 for
/// SDR), with the renderer windows use but off screen, at a scale of 1, and
/// reads back the `size` pixels it made as `render_offscreen` does. On
/// Metal, for now.
#[cfg(target_os = "macos")]
pub fn render_offscreen_surfaces(
    size: crate::Size<crate::DevicePixels>,
    surfaces: &[(
        crate::Bounds<crate::Pixels>,
        core_video::pixel_buffer::CVPixelBuffer,
        crate::SurfaceLook,
    )],
    edr_headroom: f32,
) -> Vec<[f32; 4]> {
    crate::platform::metal_renderer::render_offscreen_surfaces(size, surfaces, edr_headroom)
}

/// Plays: draws `frames` (each its bounds and frame) as a window draws
/// video, each with `gamma` and fitted to SDR white by `tone_curve` where
/// it's HDR, with the renderer windows use but off screen, at a scale of
/// 1, and reads back the `size` pixels it made, row by row, as RGBA; or
/// why there's no GPU to draw with. On Blade.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn render_offscreen_frames(
    size: crate::Size<crate::DevicePixels>,
    frames: &[(crate::Bounds<crate::Pixels>, crate::YuvFrame)],
    gamma: f32,
    tone_curve: crate::ToneCurve,
) -> anyhow::Result<Vec<[f32; 4]>> {
    render_offscreen_frames_upscaled(size, frames, gamma, tone_curve, crate::Upscaling::Smooth)
}

/// Plays: `render_offscreen_frames`, each frame scaled up as `upscaling`
/// says. On Blade.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn render_offscreen_frames_upscaled(
    size: crate::Size<crate::DevicePixels>,
    frames: &[(crate::Bounds<crate::Pixels>, crate::YuvFrame)],
    gamma: f32,
    tone_curve: crate::ToneCurve,
    upscaling: crate::Upscaling,
) -> anyhow::Result<Vec<[f32; 4]>> {
    use crate::{ContentMask, ContentTransform, PaintSurface, point, px};

    let mut offscreen = crate::platform::PlatformOffscreen::new()?;
    let viewport = crate::Bounds::new(point(px(0.), px(0.)), size.map(|v| px(v.0 as f32)));
    let content_mask = ContentMask { bounds: viewport }.scale(1.);
    let mut scene = crate::Scene::default();
    for (bounds, frame) in frames {
        scene.insert_primitive(PaintSurface {
            order: 0,
            bounds: bounds.scale(1.),
            content_mask: content_mask.clone(),
            frame: frame.clone(),
            gamma,
            scene_curve: None,
            shot_curve: None,
            tone_curve,
            content: ContentTransform::IDENTITY,
            upscaling,
        });
    }
    scene.finish();
    offscreen.render(&scene, size)?;
    let mut halves = Vec::new();
    offscreen.read(&mut halves);
    Ok(halves
        .chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]].map(crate::offscreen::half_to_f32))
        .collect())
}
