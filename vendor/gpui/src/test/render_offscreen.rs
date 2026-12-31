//! Plays: scenes of given parts, or of video frames, drawn with the
//! renderer windows use but off screen, and read back, for tests (see
//! PLAYS.md).

/// Draws `quads` (each its bounds and background), then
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

/// Draws `quads` as `render_offscreen` does, then `sprites` of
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

/// Draws `sprites` as `render_offscreen_clipped` does, but through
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

/// Draws `quads` and `sprites` as `render_offscreen_clipped` does,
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

/// Draws `quads` and `sprites` as `render_offscreen_blurred` does,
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

/// Draws `quads` as `render_offscreen` does, then clears `holes`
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

/// Draws surfaces as a window draws video, frame after frame, with
/// the renderer windows use but off screen. On Metal.
#[cfg(target_os = "macos")]
pub use crate::platform::metal_renderer::OffscreenSurfaces;

/// Draws `surfaces` (each its bounds, pixel buffer and how it's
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

/// Draws `frames` (each its bounds and frame) as a window draws
/// video, each with `gamma` and fitted to SDR white by `tone_curve` where
/// it's HDR, with the renderer windows use but off screen, at a scale of
/// 1, and reads back the `size` pixels it made, row by row, as RGBA; or
/// why there's no GPU to draw with. On Blade.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn render_offscreen_frames(
    size: crate::Size<crate::DevicePixels>,
    frames: &[(crate::Bounds<crate::Pixels>, crate::YuvFrame)],
    gamma: f32,
    tone_curve: hdr::ToneCurve,
) -> anyhow::Result<Vec<[f32; 4]>> {
    render_offscreen_frames_upscaled(size, frames, gamma, tone_curve, crate::Upscaling::Smooth)
}

/// `render_offscreen_frames`, each frame scaled up as `upscaling`
/// says. On Blade.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn render_offscreen_frames_upscaled(
    size: crate::Size<crate::DevicePixels>,
    frames: &[(crate::Bounds<crate::Pixels>, crate::YuvFrame)],
    gamma: f32,
    tone_curve: hdr::ToneCurve,
    upscaling: crate::Upscaling,
) -> anyhow::Result<Vec<[f32; 4]>> {
    let content = crate::Content::default();
    render_offscreen_content(size, frames, gamma, tone_curve, content, upscaling)
}

/// `render_offscreen_frames_upscaled`, each frame showing `content` of it.
/// On Blade.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn render_offscreen_content(
    size: crate::Size<crate::DevicePixels>,
    frames: &[(crate::Bounds<crate::Pixels>, crate::YuvFrame)],
    gamma: f32,
    tone_curve: hdr::ToneCurve,
    content: crate::Content,
    upscaling: crate::Upscaling,
) -> anyhow::Result<Vec<[f32; 4]>> {
    use crate::{ContentMask, PaintSurface, point, px};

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
            content,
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
