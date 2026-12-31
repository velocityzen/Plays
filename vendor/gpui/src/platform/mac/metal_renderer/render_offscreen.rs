//! Plays: scenes of given parts, or of video frames, drawn with the
//! renderer windows use but off screen, and read back, for tests (see
//! PLAYS.md).

use std::{ffi::c_void, sync::Arc};

use core_video::pixel_buffer::CVPixelBuffer;
use parking_lot::Mutex;

use super::{DRAWABLE_FORMAT, InstanceBufferPool, MetalRenderer};
use crate::{
    Backdrop, Bounds, ContentMask, ContentTransform, DevicePixels, MonochromeSprite, PaintSurface,
    Point, PolychromeSprite, Quad, Scene, Size, point,
};

/// Draws `quads` (each its bounds and color), then `visualizers`
/// (each its bounds, shader and color), then `backdrops` (each its bounds,
/// corners and style) over them, with the renderer windows use but off
/// screen, at a scale of 1, and reads back the `size` pixels it made, row
/// by row, as the drawable has them: extended sRGB, unmultiplied. With
/// `clips`, shapes each within the one before, its quads, and `sprites`
/// of white tiles (each its bounds, and whether it's an image's rather
/// than a glyph's), are clipped to them all. Through a `projection`, the
/// sprites' tiles fade in from their left texels to their right ones. With
/// a `blur`, the quads and sprites are drawn alone, blurred by it, in
/// device pixels, and laid over what's under them, clipped to the shapes.
/// With a `shape`, they're drawn as one shape, grown by as much as it says,
/// cut out by its quads, then blurred and laid so.
pub fn render_offscreen(
    size: Size<DevicePixels>,
    quads: &[(Bounds<crate::Pixels>, crate::Background)],
    visualizers: &[(Bounds<crate::Pixels>, crate::VisualizerShader, crate::Hsla)],
    backdrops: &[(
        Bounds<crate::Pixels>,
        crate::Corners<crate::Pixels>,
        crate::BackdropStyle,
    )],
    clips: &[(&[[Point<crate::Pixels>; 2]], bool)],
    sprites: &[(Bounds<crate::Pixels>, bool)],
    projection: Option<crate::Projection>,
    blur: Option<crate::Blur>,
    shape: Option<([f32; 2], &[(Bounds<crate::Pixels>, crate::Background)])>,
    holes: &[(Bounds<crate::Pixels>, crate::Corners<crate::Pixels>)],
) -> Vec<[f32; 4]> {
    let mut renderer = MetalRenderer::new(Arc::new(Mutex::new(InstanceBufferPool::default())));
    let viewport = Bounds::new(
        point(crate::px(0.), crate::px(0.)),
        size.map(|v| crate::px(v.0 as f32)),
    );
    let content_mask = ContentMask { bounds: viewport };
    let mut scene = Scene::default();
    let clip_shape = clips.iter().fold(0, |outer, (edges, inverse)| {
        let edges = edges.iter().map(|edge| edge.map(|point| point.scale(1.)));
        scene.push_clip_shape(edges, *inverse, outer)
    });
    // Blurred or shaped, nothing clips them until they're laid.
    let laid_apart = blur.is_some() || shape.is_some();
    match (shape, blur) {
        (Some((grown, _)), blur) => {
            let blur = blur.unwrap_or_default();
            scene.push_shape(grown, blur, content_mask.scale(1.), clip_shape);
        }
        (None, Some(blur)) => scene.push_blur(blur, content_mask.scale(1.), clip_shape),
        (None, None) => {}
    }
    let clip_shape = if laid_apart { 0 } else { clip_shape };
    let quad = |(bounds, background): &(Bounds<crate::Pixels>, crate::Background)| Quad {
        order: 0,
        border_style: Default::default(),
        bounds: bounds.scale(1.),
        content_mask: content_mask.scale(1.),
        background: *background,
        border_color: Default::default(),
        corner_radii: Default::default(),
        border_widths: Default::default(),
        corner_smoothing: 0.,
        clip_shape,
    };
    for drawn in quads {
        scene.insert_primitive(quad(drawn));
    }
    for (bounds, corners) in holes {
        scene.insert_primitive(crate::scene::Primitive::Hole(Quad {
            background: crate::black().into(),
            corner_radii: corners.scale(1.),
            ..quad(&(*bounds, crate::Background::default()))
        }));
    }
    let projected = projection.map_or(0, |projection| scene.push_projection(&projection));
    for (at, (bounds, image)) in sprites.iter().enumerate() {
        let tile = white_tile(&renderer, at, bounds.size, *image, projected != 0);
        let (bounds, content_mask) = (bounds.scale(1.), content_mask.scale(1.));
        if *image {
            scene.insert_primitive(PolychromeSprite {
                order: 0,
                clip_shape,
                grayscale: false,
                opacity: 1.,
                bounds,
                content_mask,
                corner_radii: Default::default(),
                tile,
                corner_smoothing: 0.,
                upscaling: crate::Upscaling::Smooth as u32,
                content: ContentTransform::IDENTITY,
                projection: projected,
                sphere: 0,
            });
        } else {
            scene.insert_primitive(MonochromeSprite {
                order: 0,
                clip_shape,
                bounds,
                content_mask,
                color: crate::white(),
                tile,
                transformation: crate::TransformationMatrix::unit(),
                projection: projected,
                projection_pad: 0,
            });
        }
    }
    if let Some((_, cuts)) = shape {
        scene.cut_shape();
        for cut in cuts {
            scene.insert_primitive(quad(cut));
        }
    }
    if laid_apart {
        scene.pop_blur();
    }
    for (bounds, shader, color) in visualizers {
        let content_mask = content_mask.clone();
        scene.insert_primitive(crate::Visualizer::new(
            *shader,
            *bounds,
            content_mask,
            *color,
            1.,
        ));
    }
    for (bounds, corners, style) in backdrops {
        scene.insert_primitive(Backdrop::new(
            *bounds,
            *corners,
            crate::styled::SUPERELLIPSE_SMOOTHING,
            *style,
            content_mask.clone(),
            1.,
            1.,
        ));
    }
    scene.finish();
    read_back(&mut renderer, &scene, size)
}

/// Draws surfaces as windows draw video, with the renderer windows
/// use but off screen, on a screen of a given EDR headroom, BT.709's
/// primaries unless it's given others, at a scale of 1, frame after frame,
/// and reads back the pixels each made as `render_offscreen` does.
pub struct OffscreenSurfaces {
    renderer: MetalRenderer,
    size: Size<DevicePixels>,
}

impl OffscreenSurfaces {
    /// To draw `size` pixels on a screen whose EDR headroom is
    /// `edr_headroom`.
    pub fn new(size: Size<DevicePixels>, edr_headroom: f32) -> Self {
        let mut renderer = MetalRenderer::new(Arc::new(Mutex::new(InstanceBufferPool::default())));
        renderer.edr_headroom = edr_headroom;
        Self { renderer, size }
    }

    /// For a screen of `primaries`.
    pub fn on_screen_of(mut self, primaries: hdr::Primaries) -> Self {
        self.renderer.screen_primaries = primaries;
        self
    }

    /// `surfaces` (each its bounds, pixel buffer and how it's drawn) drawn,
    /// the pixels read back.
    pub fn draw(
        &mut self,
        surfaces: &[(Bounds<crate::Pixels>, CVPixelBuffer, crate::SurfaceLook)],
    ) -> Vec<[f32; 4]> {
        self.draw_upscaled(surfaces, crate::Upscaling::Smooth)
    }

    /// `draw`, each surface scaled up as `upscaling` says.
    pub fn draw_upscaled(
        &mut self,
        surfaces: &[(Bounds<crate::Pixels>, CVPixelBuffer, crate::SurfaceLook)],
        upscaling: crate::Upscaling,
    ) -> Vec<[f32; 4]> {
        self.draw_content(surfaces, crate::Content::default(), upscaling)
    }

    /// `draw_upscaled`, each surface showing `content` of it.
    pub fn draw_content(
        &mut self,
        surfaces: &[(Bounds<crate::Pixels>, CVPixelBuffer, crate::SurfaceLook)],
        content: crate::Content,
        upscaling: crate::Upscaling,
    ) -> Vec<[f32; 4]> {
        let viewport = Bounds::new(
            point(crate::px(0.), crate::px(0.)),
            self.size.map(|v| crate::px(v.0 as f32)),
        );
        let content_mask = ContentMask { bounds: viewport };
        let mut scene = Scene::default();
        for (bounds, image_buffer, look) in surfaces {
            scene.insert_primitive(PaintSurface {
                order: 0,
                bounds: bounds.scale(1.),
                content_mask: content_mask.scale(1.),
                image_buffer: image_buffer.clone(),
                look: look.clone(),
                content,
                upscaling,
                video: None,
            });
        }
        scene.finish();
        read_back(&mut self.renderer, &scene, self.size)
    }

    /// How many ProRes RAW frames it has developed.
    pub fn developed(&self) -> usize {
        self.renderer.mosaics_developed
    }
}

/// Draws `surfaces` as `OffscreenSurfaces` does, once.
pub fn render_offscreen_surfaces(
    size: Size<DevicePixels>,
    surfaces: &[(Bounds<crate::Pixels>, CVPixelBuffer, crate::SurfaceLook)],
    edr_headroom: f32,
) -> Vec<[f32; 4]> {
    OffscreenSurfaces::new(size, edr_headroom).draw(surfaces)
}

/// `scene` drawn by `renderer` off screen, its `size` pixels read
/// back row by row as the drawable has them, unmultiplied.
pub(crate) fn read_back(
    renderer: &mut MetalRenderer,
    scene: &Scene,
    size: Size<DevicePixels>,
) -> Vec<[f32; 4]> {
    let descriptor = metal::TextureDescriptor::new();
    descriptor.set_width(size.width.0 as u64);
    descriptor.set_height(size.height.0 as u64);
    descriptor.set_pixel_format(DRAWABLE_FORMAT);
    descriptor.set_storage_mode(metal::MTLStorageMode::Managed);
    descriptor.set_usage(metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead);
    let target = renderer.device.new_texture(&descriptor);

    let mut instance_buffer = renderer
        .instance_buffer_pool
        .lock()
        .acquire(&renderer.device);
    let command_buffer = renderer
        .draw_primitives(scene, &mut instance_buffer, &target, size)
        .expect("the scene fits");
    let blit = command_buffer.new_blit_command_encoder();
    blit.synchronize_resource(&target);
    blit.end_encoding();
    command_buffer.commit();
    command_buffer.wait_until_completed();

    let (width, height) = (size.width.0 as usize, size.height.0 as usize);
    let mut halves = vec![0u16; width * height * 4];
    target.get_bytes(
        halves.as_mut_ptr() as *mut c_void,
        (width * 8) as u64,
        metal::MTLRegion::new_2d(0, 0, width as u64, height as u64),
        0,
    );
    halves
        .chunks_exact(4)
        .map(|pixel| {
            let [r, g, b, a] =
                [pixel[0], pixel[1], pixel[2], pixel[3]].map(crate::offscreen::half_to_f32);
            // Quads blend as unmultiplied colors; so do backdrops.
            [r, g, b, a]
        })
        .collect()
}

/// A tile of `renderer`'s atlas `size` big, all white: an image's,
/// or a glyph's mask; the `at`th of its kind. A `ramp` fades in from none
/// at its left texels to all at its right ones.
fn white_tile(
    renderer: &MetalRenderer,
    at: usize,
    size: Size<crate::Pixels>,
    image: bool,
    ramp: bool,
) -> crate::AtlasTile {
    use crate::PlatformAtlas;

    let size = size.map(|side| DevicePixels(side.0 as i32));
    let key = if image {
        crate::AtlasKey::Image(crate::assets::RenderImageParams {
            image_id: crate::ImageId(at),
            frame_index: 0,
        })
    } else {
        crate::AtlasKey::Glyph(crate::text_system::RenderGlyphParams {
            font_id: crate::FontId(at),
            glyph_id: crate::GlyphId(0),
            font_size: crate::px(1.),
            subpixel_variant: point(0, 0),
            scale_factor: 1.,
            is_emoji: false,
        })
    };
    let (width, height) = (size.width.0 as usize, size.height.0 as usize);
    let channels = if image { 4 } else { 1 };
    let mut bytes = vec![255; width * height * channels];
    if ramp {
        for (texel, value) in bytes.chunks_exact_mut(channels).enumerate() {
            let x = texel % width;
            value.fill((x * 255 / (width - 1).max(1)) as u8);
        }
    }
    renderer
        .sprite_atlas
        .get_or_insert_with(&key, &mut || {
            Ok(Some((size, std::borrow::Cow::Owned(bytes.clone()))))
        })
        .ok()
        .flatten()
        .expect("room for a tile")
}
