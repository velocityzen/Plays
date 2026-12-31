// Plays: HDR video, see `hdr_video.rs`.
mod hdr_video;
pub(crate) use hdr_video::{is_hdr, light_of};
use hdr_video::HdrSurfaceParams;
/// Plays: how a surface's samples code its picture, see `ycbcr.rs`.
mod ycbcr;
/// Plays: Dolby Vision's colors squeezed into the screen's gamut, see
/// `gamut.rs`.
mod gamut;
/// Plays: Dolby Vision's tone detail, see `tone_detail.rs`.
mod tone_detail;
// Plays: see `Backdrop`.
mod backdrop;
// Plays: see `BlurLayer`.
mod blur;
// Plays: see `Window::paint_video`.
mod layered_videos;
// Plays: see `OffscreenRenderer`.
mod offscreen;
use backdrop::build_backdrop_pass_pipeline_state;
use blur::{Blending, ShapePipelineStates, build_blur_pass_pipeline_state};
use layered_videos::video_hole;
pub(crate) use offscreen::MetalOffscreen;
// Plays: ProRes RAW, see `raw.rs`.
mod raw;
// Plays: see `Visualizer`.
mod visualizer;
// Plays: see `DrawableAsker`.
mod drawables;
pub(crate) use drawables::{DrawableAsker, Late};
// Plays: see `render_offscreen`.
#[cfg(any(test, feature = "test-support"))]
mod render_offscreen;
#[cfg(test)]
pub(crate) use render_offscreen::read_back;
#[cfg(any(test, feature = "test-support"))]
pub use render_offscreen::{OffscreenSurfaces, render_offscreen, render_offscreen_surfaces};

use super::metal_atlas::MetalAtlas;
use crate::{
    AtlasTextureId, Background, Bounds, ContentMask, ContentTransform, DevicePixels,
    MonochromeSprite, PaintSurface, Path, Point, PolychromeSprite, PrimitiveBatch, Quad,
    ScaledPixels, Scene, Shadow, Size, Surface, Underline, point, size,
};
use anyhow::Result;
use block::ConcreteBlock;
use cocoa::{
    base::{NO, YES},
    foundation::{NSSize, NSUInteger},
    quartzcore::AutoresizingMask,
};

use core_foundation::base::TCFType;
use core_graphics::color_space::{CGColorSpace, kCGColorSpaceExtendedSRGB};
use core_video::{
    metal_texture::CVMetalTextureGetTexture, metal_texture_cache::CVMetalTextureCache,
};
use foreign_types::{ForeignType, ForeignTypeRef};
use metal::{
    CAMetalLayer, CommandQueue, MTLPixelFormat, MTLResourceOptions, NSRange,
    RenderPassColorAttachmentDescriptorRef,
};
use objc::{self, msg_send, sel, sel_impl};
use parking_lot::Mutex;

use std::{cell::Cell, ffi::c_void, mem, ptr, sync::Arc};

// Exported to metal
pub(crate) type PointF = crate::Point<f32>;

#[cfg(not(feature = "runtime_shaders"))]
const SHADERS_METALLIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shaders.metallib"));
#[cfg(feature = "runtime_shaders")]
const SHADERS_SOURCE_FILE: &str = include_str!(concat!(env!("OUT_DIR"), "/stitched_shaders.metal"));
// Use 4x MSAA, all devices support it.
// https://developer.apple.com/documentation/metal/mtldevice/1433355-supportstexturesamplecount
const PATH_SAMPLE_COUNT: u32 = 4;
/// Plays: the drawable is in half floats and extended sRGB, so HDR video can
/// be brighter than SDR white. Everything else draws exactly as it did in
/// 8-bit sRGB. See PLAYS.md.
const DRAWABLE_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA16Float;
pub type Context = Arc<Mutex<InstanceBufferPool>>;
pub type Renderer = MetalRenderer;

pub unsafe fn new_renderer(
    context: self::Context,
    _native_window: *mut c_void,
    _native_view: *mut c_void,
    _bounds: crate::Size<f32>,
    _transparent: bool,
) -> Renderer {
    MetalRenderer::new(context)
}

pub(crate) struct InstanceBufferPool {
    buffer_size: usize,
    buffers: Vec<metal::Buffer>,
}

impl Default for InstanceBufferPool {
    fn default() -> Self {
        Self {
            buffer_size: 2 * 1024 * 1024,
            buffers: Vec::new(),
        }
    }
}

pub(crate) struct InstanceBuffer {
    metal_buffer: metal::Buffer,
    size: usize,
}

impl InstanceBufferPool {
    pub(crate) fn reset(&mut self, buffer_size: usize) {
        self.buffer_size = buffer_size;
        self.buffers.clear();
    }

    pub(crate) fn acquire(&mut self, device: &metal::Device) -> InstanceBuffer {
        let buffer = self.buffers.pop().unwrap_or_else(|| {
            device.new_buffer(
                self.buffer_size as u64,
                MTLResourceOptions::StorageModeManaged,
            )
        });
        InstanceBuffer {
            metal_buffer: buffer,
            size: self.buffer_size,
        }
    }

    pub(crate) fn release(&mut self, buffer: InstanceBuffer) {
        if buffer.size == self.buffer_size {
            self.buffers.push(buffer.metal_buffer)
        }
    }
}

pub(crate) struct MetalRenderer {
    device: metal::Device,
    /// Plays: none for one drawing into textures (`MetalOffscreen`).
    layer: Option<metal::MetalLayer>,
    presents_with_transaction: bool,
    command_queue: CommandQueue,
    paths_rasterization_pipeline_state: metal::RenderPipelineState,
    path_sprites_pipeline_state: metal::RenderPipelineState,
    shadows_pipeline_state: metal::RenderPipelineState,
    quads_pipeline_state: metal::RenderPipelineState,
    underlines_pipeline_state: metal::RenderPipelineState,
    monochrome_sprites_pipeline_state: metal::RenderPipelineState,
    polychrome_sprites_pipeline_state: metal::RenderPipelineState,
    surfaces_pipeline_state: metal::RenderPipelineState,
    hdr_surfaces_pipeline_state: metal::RenderPipelineState,
    dovi_surfaces_pipeline_state: metal::RenderPipelineState,
    /// Plays: ProRes RAW's pictures, as `raw_develop` develops them.
    raw_surfaces_pipeline_state: metal::RenderPipelineState,
    /// Plays: develops ProRes RAW's mosaics, once a frame.
    raw_develop_pipeline_state: metal::ComputePipelineState,
    /// Plays: the ProRes RAW frames last drawn, developed.
    developed: Vec<raw::Developed>,
    /// Plays: what readies tone detail, and what it readied this frame.
    tone_detail_pipelines: tone_detail::Pipelines,
    tone_detail: Vec<tone_detail::Readied>,
    /// Plays: the textures of Dolby Vision's squeezes into the screen's
    /// gamut.
    gamuts: gamut::Gamuts,
    /// Plays: how many mosaics it has developed, for tests.
    mosaics_developed: usize,
    /// Plays: halves what's under backdrops, a level at a time.
    backdrop_pass_pipeline_state: metal::RenderPipelineState,
    /// Plays: draws backdrops from those levels.
    backdrops_pipeline_state: metal::RenderPipelineState,
    /// Plays: draws visualizers, each by its own shader.
    visualizers_pipeline_state: metal::RenderPipelineState,
    /// Plays: blurs what's drawn in a blur by a kernel along an axis, and
    /// lays it over what's under it.
    blur_pass_pipeline_state: metal::RenderPipelineState,
    blur_lay_pipeline_state: metal::RenderPipelineState,
    /// Plays: draws quads, glyphs and images as one shape, and as cutting
    /// one out, and grows one (see `BlurLayer`).
    shape_pipeline_states: ShapePipelineStates,
    /// Plays: how quads and sprites are being drawn.
    blending: Blending,
    /// Plays: what's drawn in a blur, and room to blur it, made for the
    /// viewport size it holds when a frame first has a blur.
    blur_textures: Option<(Size<DevicePixels>, [metal::Texture; 2])>,
    /// Plays: what's under backdrops, from half the viewport down, then a
    /// copy of the frame they read sharp, made for the viewport size it
    /// holds when a frame first has backdrops.
    backdrop_levels: Option<(Size<DevicePixels>, Vec<metal::Texture>)>,
    /// Plays: the videos drawn in layers of their own (`video_layers`),
    /// by their keys, which it leaves holes for.
    layered_videos: Vec<usize>,
    /// Plays: what backdrops over those videos see, the videos under what
    /// was drawn, made for the viewport size it holds when a frame first
    /// has them under backdrops.
    seen: Option<(Size<DevicePixels>, metal::Texture)>,
    /// How bright the screen can go now, relative to SDR white; read each frame.
    edr_headroom: f32,
    /// Plays: the screen's primaries, which pick a Dolby Vision shot's
    /// trims; read each frame.
    screen_primaries: hdr::Primaries,
    /// Frames since one had an HDR surface, while EDR is on.
    frames_without_hdr: Option<u32>,
    unit_vertices: metal::Buffer,
    #[allow(clippy::arc_with_non_send_sync)]
    instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
    sprite_atlas: Arc<MetalAtlas>,
    core_video_texture_cache: core_video::metal_texture_cache::CVMetalTextureCache,
    path_intermediate_texture: Option<metal::Texture>,
    path_intermediate_msaa_texture: Option<metal::Texture>,
    path_sample_count: u32,
    /// Plays: asks for drawables off the main thread; none for one
    /// drawing into textures.
    drawables: Option<DrawableAsker>,
}

#[repr(C)]
pub struct PathRasterizationVertex {
    pub xy_position: Point<ScaledPixels>,
    pub st_position: Point<f32>,
    pub color: Background,
    pub bounds: Bounds<ScaledPixels>,
}

impl MetalRenderer {
    pub fn new(instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>) -> Self {
        let Some(device) = default_device() else {
            log::error!("unable to access a compatible graphics device");
            std::process::exit(1);
        };
        let layer = window_layer(&device);
        Self::with_device(instance_buffer_pool, device, Some(layer))
    }

    /// Plays: one drawing into `layer`, or, with none, into textures.
    fn with_device(
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
        device: metal::Device,
        layer: Option<metal::MetalLayer>,
    ) -> Self {
        #[cfg(feature = "runtime_shaders")]
        let library = device
            .new_library_with_source(&SHADERS_SOURCE_FILE, &metal::CompileOptions::new())
            .expect("error building metal library");
        #[cfg(not(feature = "runtime_shaders"))]
        let library = device
            .new_library_with_data(SHADERS_METALLIB)
            .expect("error building metal library");

        fn to_float2_bits(point: PointF) -> u64 {
            let mut output = point.y.to_bits() as u64;
            output <<= 32;
            output |= point.x.to_bits() as u64;
            output
        }

        let unit_vertices = [
            to_float2_bits(point(0., 0.)),
            to_float2_bits(point(1., 0.)),
            to_float2_bits(point(0., 1.)),
            to_float2_bits(point(0., 1.)),
            to_float2_bits(point(1., 0.)),
            to_float2_bits(point(1., 1.)),
        ];
        let unit_vertices = device.new_buffer_with_data(
            unit_vertices.as_ptr() as *const c_void,
            mem::size_of_val(&unit_vertices) as u64,
            MTLResourceOptions::StorageModeManaged,
        );

        let paths_rasterization_pipeline_state = build_path_rasterization_pipeline_state(
            &device,
            &library,
            "paths_rasterization",
            "path_rasterization_vertex",
            "path_rasterization_fragment",
            MTLPixelFormat::BGRA8Unorm,
            PATH_SAMPLE_COUNT,
        );
        let path_sprites_pipeline_state = build_path_sprite_pipeline_state(
            &device,
            &library,
            "path_sprites",
            "path_sprite_vertex",
            "path_sprite_fragment",
            DRAWABLE_FORMAT,
        );
        let shadows_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "shadows",
            "shadow_vertex",
            "shadow_fragment",
            DRAWABLE_FORMAT,
        );
        let quads_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "quads",
            "quad_vertex",
            "quad_fragment",
            DRAWABLE_FORMAT,
        );
        // Plays: see `Visualizer`.
        let visualizers_pipeline_state = visualizer::pipeline_state(&device, &library);
        let underlines_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "underlines",
            "underline_vertex",
            "underline_fragment",
            DRAWABLE_FORMAT,
        );
        let monochrome_sprites_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "monochrome_sprites",
            "monochrome_sprite_vertex",
            "monochrome_sprite_fragment",
            DRAWABLE_FORMAT,
        );
        let polychrome_sprites_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "polychrome_sprites",
            "polychrome_sprite_vertex",
            "polychrome_sprite_fragment",
            DRAWABLE_FORMAT,
        );
        let surfaces_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "surfaces",
            "surface_vertex",
            "surface_fragment",
            DRAWABLE_FORMAT,
        );
        let hdr_surfaces_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "hdr_surfaces",
            "surface_vertex",
            "surface_hdr_fragment",
            DRAWABLE_FORMAT,
        );
        let dovi_surfaces_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "dovi_surfaces",
            "surface_vertex",
            "surface_dovi_fragment",
            DRAWABLE_FORMAT,
        );
        let raw_surfaces_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "raw_surfaces",
            "surface_vertex",
            "surface_raw_fragment",
            DRAWABLE_FORMAT,
        );
        let raw_develop_pipeline_state = raw::develop_pipeline_state(&device, &library);
        let tone_detail_pipelines = tone_detail::Pipelines::new(&device, &library);
        let gamuts = gamut::Gamuts::new(&device);

        let backdrop_pass_pipeline_state = build_backdrop_pass_pipeline_state(&device, &library);
        let backdrops_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "backdrops",
            "backdrop_vertex",
            "backdrop_fragment",
            DRAWABLE_FORMAT,
        );

        let blur_pass_pipeline_state = build_blur_pass_pipeline_state(&device, &library);
        let blur_lay_pipeline_state = build_path_sprite_pipeline_state(
            &device,
            &library,
            "blur_lay",
            "blur_lay_vertex",
            "blur_lay_fragment",
            DRAWABLE_FORMAT,
        );

        let shape_pipeline_states = ShapePipelineStates::new(&device, &library);

        let command_queue = device.new_command_queue();
        let sprite_atlas = Arc::new(MetalAtlas::new(device.clone()));
        let core_video_texture_cache =
            CVMetalTextureCache::new(None, device.clone(), None).unwrap();

        Self {
            device,
            drawables: layer.clone().map(DrawableAsker::for_layer),
            layer,
            presents_with_transaction: false,
            command_queue,
            paths_rasterization_pipeline_state,
            path_sprites_pipeline_state,
            shadows_pipeline_state,
            quads_pipeline_state,
            underlines_pipeline_state,
            monochrome_sprites_pipeline_state,
            polychrome_sprites_pipeline_state,
            surfaces_pipeline_state,
            hdr_surfaces_pipeline_state,
            dovi_surfaces_pipeline_state,
            raw_surfaces_pipeline_state,
            raw_develop_pipeline_state,
            developed: Vec::new(),
            tone_detail_pipelines,
            tone_detail: Vec::new(),
            gamuts,
            mosaics_developed: 0,
            backdrop_pass_pipeline_state,
            backdrops_pipeline_state,
            visualizers_pipeline_state,
            blur_pass_pipeline_state,
            blur_lay_pipeline_state,
            shape_pipeline_states,
            blending: Blending::Over,
            blur_textures: None,
            backdrop_levels: None,
            layered_videos: Vec::new(),
            seen: None,
            edr_headroom: 1.0,
            screen_primaries: hdr::Primaries::Bt709,
            frames_without_hdr: None,
            unit_vertices,
            instance_buffer_pool,
            sprite_atlas,
            core_video_texture_cache,
            path_intermediate_texture: None,
            path_intermediate_msaa_texture: None,
            path_sample_count: PATH_SAMPLE_COUNT,
        }
    }

    pub fn layer(&self) -> &metal::MetalLayerRef {
        self.window_layer()
    }

    pub fn layer_ptr(&self) -> *mut CAMetalLayer {
        self.window_layer().as_ptr()
    }

    /// Plays: the window's layer this draws into.
    fn window_layer(&self) -> &metal::MetalLayer {
        self.layer
            .as_ref()
            .expect("only a window's renderer is asked for its layer")
    }

    pub fn sprite_atlas(&self) -> &Arc<MetalAtlas> {
        &self.sprite_atlas
    }

    pub fn set_presents_with_transaction(&mut self, presents_with_transaction: bool) {
        self.presents_with_transaction = presents_with_transaction;
        self.window_layer()
            .set_presents_with_transaction(presents_with_transaction);
    }

    pub fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        let size = NSSize {
            width: size.width.0 as f64,
            height: size.height.0 as f64,
        };
        unsafe {
            let _: () = msg_send![
                self.layer(),
                setDrawableSize: size
            ];
        }
        let device_pixels_size = Size {
            width: DevicePixels(size.width as i32),
            height: DevicePixels(size.height as i32),
        };
        self.update_path_intermediate_textures(device_pixels_size);
    }

    fn update_path_intermediate_textures(&mut self, size: Size<DevicePixels>) {
        // We are uncertain when this happens, but sometimes size can be 0 here. Most likely before
        // the layout pass on window creation. Zero-sized texture creation causes SIGABRT.
        // https://github.com/zed-industries/zed/issues/36229
        if size.width.0 <= 0 || size.height.0 <= 0 {
            self.path_intermediate_texture = None;
            self.path_intermediate_msaa_texture = None;
            return;
        }

        let texture_descriptor = metal::TextureDescriptor::new();
        texture_descriptor.set_width(size.width.0 as u64);
        texture_descriptor.set_height(size.height.0 as u64);
        texture_descriptor.set_pixel_format(metal::MTLPixelFormat::BGRA8Unorm);
        texture_descriptor
            .set_usage(metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead);
        self.path_intermediate_texture = Some(self.device.new_texture(&texture_descriptor));

        if self.path_sample_count > 1 {
            let mut msaa_descriptor = texture_descriptor;
            msaa_descriptor.set_texture_type(metal::MTLTextureType::D2Multisample);
            msaa_descriptor.set_storage_mode(metal::MTLStorageMode::Private);
            msaa_descriptor.set_sample_count(self.path_sample_count as _);
            self.path_intermediate_msaa_texture = Some(self.device.new_texture(&msaa_descriptor));
        } else {
            self.path_intermediate_msaa_texture = None;
        }
    }

    pub fn update_transparency(&self, _transparent: bool) {
        // todo(mac)?
    }

    pub fn destroy(&self) {
        // nothing to do
    }

    /// Draw `scene`, or leave it out, handing back false, as the screen
    /// hasn't let a drawable go for it (Plays).
    pub fn draw(&mut self, scene: &Scene) -> bool {
        self.read_screen();
        let has_hdr = scene.surfaces.iter().any(|s| is_hdr(&s.image_buffer));
        self.update_edr(has_hdr);
        let layer = self.window_layer().clone();
        let viewport_size = layer.drawable_size();
        let viewport_size: Size<DevicePixels> = size(
            (viewport_size.width.ceil() as i32).into(),
            (viewport_size.height.ceil() as i32).into(),
        );
        let drawables = self
            .drawables
            .as_mut()
            .expect("a window's renderer asks for drawables");
        let drawable = match drawables.next() {
            Ok(Some(drawable)) => drawable,
            Ok(None) => {
                log::error!(
                    "failed to retrieve next drawable, drawable size: {:?}",
                    viewport_size
                );
                return true;
            }
            Err(Late) => return false,
        };

        loop {
            let mut instance_buffer = self.instance_buffer_pool.lock().acquire(&self.device);

            let command_buffer = self.draw_primitives(
                scene,
                &mut instance_buffer,
                drawable.texture(),
                viewport_size,
            );

            match command_buffer {
                Ok(command_buffer) => {
                    let instance_buffer_pool = self.instance_buffer_pool.clone();
                    let instance_buffer = Cell::new(Some(instance_buffer));
                    let block = ConcreteBlock::new(move |_| {
                        if let Some(instance_buffer) = instance_buffer.take() {
                            instance_buffer_pool.lock().release(instance_buffer);
                        }
                    });
                    let block = block.copy();
                    command_buffer.add_completed_handler(&block);

                    if self.presents_with_transaction {
                        command_buffer.commit();
                        command_buffer.wait_until_scheduled();
                        drawable.present();
                    } else {
                        command_buffer.present_drawable(&drawable);
                        command_buffer.commit();
                    }
                    return true;
                }
                Err(err) => {
                    log::error!(
                        "failed to render: {}. retrying with larger instance buffer size",
                        err
                    );
                    let mut instance_buffer_pool = self.instance_buffer_pool.lock();
                    let buffer_size = instance_buffer_pool.buffer_size;
                    if buffer_size >= 256 * 1024 * 1024 {
                        log::error!("instance buffer size grew too large: {}", buffer_size);
                        break;
                    }
                    instance_buffer_pool.reset(buffer_size * 2);
                    log::info!(
                        "increased instance buffer size to {}",
                        instance_buffer_pool.buffer_size
                    );
                }
            }
        }
        true
    }

    fn draw_primitives(
        &mut self,
        scene: &Scene,
        instance_buffer: &mut InstanceBuffer,
        target: &metal::TextureRef,
        viewport_size: Size<DevicePixels>,
    ) -> Result<metal::CommandBuffer> {
        self.develop_mosaics(scene);
        self.ready_tone_detail(scene);
        let command_queue = self.command_queue.clone();
        let command_buffer = command_queue.new_command_buffer();
        let opaque = self.layer.as_ref().is_some_and(|layer| layer.is_opaque());
        let alpha = if opaque { 1. } else { 0. };
        let mut instance_offset = 0;

        let mut command_encoder =
            new_command_encoder(command_buffer, target, viewport_size, |color_attachment| {
                color_attachment.set_load_action(metal::MTLLoadAction::Clear);
                color_attachment.set_clear_color(metal::MTLClearColor::new(0., 0., 0., alpha));
            });

        // Plays: the shapes quads and sprites are clipped to, and the
        // projections sprites are drawn through, for the whole frame.
        let shapes = write_instances(&scene.clip_shapes, instance_buffer, &mut instance_offset);
        let edges = write_instances(&scene.clip_edges, instance_buffer, &mut instance_offset);
        let bands = write_instances(&scene.clip_bands, instance_buffer, &mut instance_offset);
        let projections =
            write_instances(&scene.projections, instance_buffer, &mut instance_offset);
        // And the views into spheres its images are drawn with.
        let spheres = write_instances(&scene.spheres, instance_buffer, &mut instance_offset);
        let clip_shapes = (shapes.zip(edges).zip(bands))
            .zip(projections.zip(spheres))
            .map(
                |(((shapes, edges), bands), (projections, spheres))| ClipShapesAt {
                    shapes,
                    edges,
                    bands,
                    projections,
                    spheres,
                },
            );
        let Some(clip_shapes) = clip_shapes else {
            command_encoder.end_encoding();
            anyhow::bail!(
                "scene too large: {} clip shapes, {} clip edges, {} in their bands, \
                 {} projections, {} spheres",
                scene.clip_shapes.len(),
                scene.clip_edges.len(),
                scene.clip_bands.len(),
                scene.projections.len(),
                scene.spheres.len(),
            );
        };

        // Plays: what's in a blur is drawn into the first of these, then
        // blurred and laid over the target; a shape's is grown into either,
        // the one it's in once it's grown.
        let mut blurring: Option<[metal::Texture; 2]> = None;
        let mut grown: Option<usize> = None;
        // Plays: the frames of videos layers of their own draw, under what
        // follows them, in holes left for them.
        let mut layered: Vec<&PaintSurface> = Vec::new();
        self.blending = Blending::Over;
        for batch in scene.batches() {
            let drawing_into =
                (blurring.as_ref()).map_or(target, |textures| &*textures[grown.unwrap_or(0)]);
            let ok = match batch {
                PrimitiveBatch::Shadows(shadows) => self.draw_shadows(
                    shadows,
                    instance_buffer,
                    &mut instance_offset,
                    viewport_size,
                    command_encoder,
                ),
                PrimitiveBatch::Quads(quads) => self.draw_quads(
                    quads,
                    clip_shapes,
                    instance_buffer,
                    &mut instance_offset,
                    viewport_size,
                    command_encoder,
                ),
                PrimitiveBatch::Visualizers(visualizers) => self.draw_visualizers(
                    visualizers,
                    instance_buffer,
                    &mut instance_offset,
                    viewport_size,
                    command_encoder,
                ),
                // Plays: quads that take away what's under them, as much as
                // they cover it.
                PrimitiveBatch::Holes(holes) => {
                    let blending = mem::replace(&mut self.blending, Blending::Cut);
                    let ok = self.draw_quads(
                        holes,
                        clip_shapes,
                        instance_buffer,
                        &mut instance_offset,
                        viewport_size,
                        command_encoder,
                    );
                    self.blending = blending;
                    ok
                }
                PrimitiveBatch::Paths(paths) => {
                    command_encoder.end_encoding();

                    let did_draw = self.draw_paths_to_intermediate(
                        paths,
                        instance_buffer,
                        &mut instance_offset,
                        viewport_size,
                        command_buffer,
                    );

                    command_encoder = new_command_encoder(
                        command_buffer,
                        drawing_into,
                        viewport_size,
                        |color_attachment| {
                            color_attachment.set_load_action(metal::MTLLoadAction::Load);
                        },
                    );

                    if did_draw {
                        self.draw_paths_from_intermediate(
                            paths,
                            instance_buffer,
                            &mut instance_offset,
                            viewport_size,
                            command_encoder,
                        )
                    } else {
                        false
                    }
                }
                PrimitiveBatch::Underlines(underlines) => self.draw_underlines(
                    underlines,
                    instance_buffer,
                    &mut instance_offset,
                    viewport_size,
                    command_encoder,
                ),
                PrimitiveBatch::MonochromeSprites {
                    texture_id,
                    sprites,
                } => self.draw_monochrome_sprites(
                    texture_id,
                    sprites,
                    clip_shapes,
                    instance_buffer,
                    &mut instance_offset,
                    viewport_size,
                    command_encoder,
                ),
                PrimitiveBatch::PolychromeSprites {
                    texture_id,
                    sprites,
                } => self.draw_polychrome_sprites(
                    texture_id,
                    sprites,
                    clip_shapes,
                    instance_buffer,
                    &mut instance_offset,
                    viewport_size,
                    command_encoder,
                ),
                // Plays: a video a layer of its own draws leaves a hole.
                PrimitiveBatch::Surfaces(surfaces) => {
                    let mut ok = true;
                    let mut start = 0;
                    while start < surfaces.len() {
                        let holed = self.layered(&surfaces[start]);
                        let end = (start..surfaces.len())
                            .find(|&at| self.layered(&surfaces[at]) != holed)
                            .unwrap_or(surfaces.len());
                        let run = &surfaces[start..end];
                        start = end;
                        ok &= if holed {
                            layered.extend(run);
                            let holes: Vec<Quad> = run.iter().map(video_hole).collect();
                            let blending = mem::replace(&mut self.blending, Blending::Cut);
                            let ok = self.draw_quads(
                                &holes,
                                clip_shapes,
                                instance_buffer,
                                &mut instance_offset,
                                viewport_size,
                                command_encoder,
                            );
                            self.blending = blending;
                            ok
                        } else {
                            self.draw_surfaces(
                                run,
                                instance_buffer,
                                &mut instance_offset,
                                viewport_size,
                                command_encoder,
                            )
                        };
                    }
                    ok
                }
                // Plays: what's drawn so far is read and halved, then the
                // backdrops drawn from it, over the videos in holes under it.
                PrimitiveBatch::Backdrops(backdrops) => {
                    command_encoder.end_encoding();
                    let seen = if layered.is_empty() {
                        None
                    } else {
                        self.see_videos_under(
                            &layered,
                            drawing_into,
                            clip_shapes,
                            instance_buffer,
                            &mut instance_offset,
                            viewport_size,
                            command_buffer,
                        )
                    };
                    let levels = self.halve_under_backdrops(
                        backdrops,
                        seen.as_deref().unwrap_or(drawing_into),
                        viewport_size,
                        command_buffer,
                    );
                    command_encoder = new_command_encoder(
                        command_buffer,
                        drawing_into,
                        viewport_size,
                        |color_attachment| {
                            color_attachment.set_load_action(metal::MTLLoadAction::Load);
                        },
                    );
                    match levels {
                        Some(levels) => self.draw_backdrops(
                            backdrops,
                            &levels,
                            instance_buffer,
                            &mut instance_offset,
                            viewport_size,
                            command_encoder,
                        ),
                        None => true,
                    }
                }
                // Plays: what's in a blur is drawn alone, cleared first,
                // then blurred and laid over what's under it.
                PrimitiveBatch::BlurStart(layer) => {
                    command_encoder.end_encoding();
                    blurring = self.blur_textures(viewport_size);
                    let (into, load) = match &blurring {
                        Some([content, _]) => (&**content, metal::MTLLoadAction::Clear),
                        None => (target, metal::MTLLoadAction::Load),
                    };
                    command_encoder =
                        new_command_encoder(command_buffer, into, viewport_size, |attachment| {
                            attachment.set_load_action(load);
                            attachment.set_clear_color(metal::MTLClearColor::new(0., 0., 0., 0.));
                        });
                    if layer.grown.is_some() {
                        self.blending = Blending::Most;
                    }
                    true
                }
                // Plays: a shape's grown, then cut out by what's drawn over
                // it.
                PrimitiveBatch::BlurCut(layer) => {
                    command_encoder.end_encoding();
                    let at = (blurring.as_ref())
                        .map(|textures| self.grow(layer, textures, viewport_size, command_buffer));
                    grown = at;
                    let into = match (&blurring, at) {
                        (Some(textures), Some(at)) => &*textures[at],
                        _ => target,
                    };
                    command_encoder =
                        new_command_encoder(command_buffer, into, viewport_size, |attachment| {
                            attachment.set_load_action(metal::MTLLoadAction::Load);
                        });
                    self.blending = Blending::Cut;
                    true
                }
                PrimitiveBatch::BlurEnd(layer) => {
                    command_encoder.end_encoding();
                    self.blending = Blending::Over;
                    let blurred = blurring.take().map(|textures| {
                        let at = grown.take().unwrap_or_else(|| {
                            self.grow(layer, &textures, viewport_size, command_buffer)
                        });
                        let at = self.blur(layer, &textures, at, viewport_size, command_buffer);
                        textures[at].clone()
                    });
                    command_encoder = new_command_encoder(
                        command_buffer,
                        target,
                        viewport_size,
                        |color_attachment| {
                            color_attachment.set_load_action(metal::MTLLoadAction::Load);
                        },
                    );
                    match blurred {
                        Some(blurred) => self.lay_blurred(
                            layer,
                            &blurred,
                            clip_shapes,
                            instance_buffer,
                            viewport_size,
                            command_encoder,
                        ),
                        None => true,
                    }
                }
            };
            if !ok {
                command_encoder.end_encoding();
                anyhow::bail!(
                    "scene too large: {} paths, {} shadows, {} quads, {} underlines, {} mono, {} poly, {} surfaces, {} backdrops, {} visualizers",
                    scene.paths.len(),
                    scene.shadows.len(),
                    scene.quads.len(),
                    scene.underlines.len(),
                    scene.monochrome_sprites.len(),
                    scene.polychrome_sprites.len(),
                    scene.surfaces.len(),
                    scene.backdrops.len(),
                    scene.visualizers.len(),
                );
            }
        }

        command_encoder.end_encoding();

        instance_buffer.metal_buffer.did_modify_range(NSRange {
            location: 0,
            length: instance_offset as NSUInteger,
        });
        Ok(command_buffer.to_owned())
    }

    fn draw_paths_to_intermediate(
        &self,
        paths: &[Path<ScaledPixels>],
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_buffer: &metal::CommandBufferRef,
    ) -> bool {
        if paths.is_empty() {
            return true;
        }
        let Some(intermediate_texture) = &self.path_intermediate_texture else {
            return false;
        };

        let render_pass_descriptor = metal::RenderPassDescriptor::new();
        let color_attachment = render_pass_descriptor
            .color_attachments()
            .object_at(0)
            .unwrap();
        color_attachment.set_load_action(metal::MTLLoadAction::Clear);
        color_attachment.set_clear_color(metal::MTLClearColor::new(0., 0., 0., 0.));

        if let Some(msaa_texture) = &self.path_intermediate_msaa_texture {
            color_attachment.set_texture(Some(msaa_texture));
            color_attachment.set_resolve_texture(Some(intermediate_texture));
            color_attachment.set_store_action(metal::MTLStoreAction::MultisampleResolve);
        } else {
            color_attachment.set_texture(Some(intermediate_texture));
            color_attachment.set_store_action(metal::MTLStoreAction::Store);
        }

        let command_encoder = command_buffer.new_render_command_encoder(render_pass_descriptor);
        command_encoder.set_render_pipeline_state(&self.paths_rasterization_pipeline_state);

        align_offset(instance_offset);
        let mut vertices = Vec::new();
        for path in paths {
            vertices.extend(path.vertices.iter().map(|v| PathRasterizationVertex {
                xy_position: v.xy_position,
                st_position: v.st_position,
                color: path.color,
                bounds: path.bounds.intersect(&path.content_mask.bounds),
            }));
        }
        let vertices_bytes_len = mem::size_of_val(vertices.as_slice());
        let next_offset = *instance_offset + vertices_bytes_len;
        if next_offset > instance_buffer.size {
            command_encoder.end_encoding();
            return false;
        }
        command_encoder.set_vertex_buffer(
            PathRasterizationInputIndex::Vertices as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_vertex_bytes(
            PathRasterizationInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );
        command_encoder.set_fragment_buffer(
            PathRasterizationInputIndex::Vertices as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        let buffer_contents =
            unsafe { (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset) };
        unsafe {
            ptr::copy_nonoverlapping(
                vertices.as_ptr() as *const u8,
                buffer_contents,
                vertices_bytes_len,
            );
        }
        command_encoder.draw_primitives(
            metal::MTLPrimitiveType::Triangle,
            0,
            vertices.len() as u64,
        );
        *instance_offset = next_offset;

        command_encoder.end_encoding();
        true
    }

    fn draw_shadows(
        &self,
        shadows: &[Shadow],
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        if shadows.is_empty() {
            return true;
        }
        align_offset(instance_offset);

        command_encoder.set_render_pipeline_state(&self.shadows_pipeline_state);
        command_encoder.set_vertex_buffer(
            ShadowInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_buffer(
            ShadowInputIndex::Shadows as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_fragment_buffer(
            ShadowInputIndex::Shadows as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );

        command_encoder.set_vertex_bytes(
            ShadowInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );

        let shadow_bytes_len = mem::size_of_val(shadows);
        let buffer_contents =
            unsafe { (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset) };

        let next_offset = *instance_offset + shadow_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }

        unsafe {
            ptr::copy_nonoverlapping(
                shadows.as_ptr() as *const u8,
                buffer_contents,
                shadow_bytes_len,
            );
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            shadows.len() as u64,
        );
        *instance_offset = next_offset;
        true
    }

    fn draw_quads(
        &self,
        quads: &[Quad],
        clip_shapes: ClipShapesAt,
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        if quads.is_empty() {
            return true;
        }
        align_offset(instance_offset);

        command_encoder.set_render_pipeline_state(self.blended(&self.quads_pipeline_state, 0));
        command_encoder.set_vertex_buffer(
            QuadInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_buffer(
            QuadInputIndex::Quads as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_fragment_buffer(
            QuadInputIndex::Quads as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        bind_clip_shapes(
            command_encoder,
            instance_buffer,
            clip_shapes,
            (
                QuadInputIndex::ClipShapes as u64,
                QuadInputIndex::ClipEdges as u64,
                QuadInputIndex::ClipBands as u64,
            ),
        );

        command_encoder.set_vertex_bytes(
            QuadInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );

        let quad_bytes_len = mem::size_of_val(quads);
        let buffer_contents =
            unsafe { (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset) };

        let next_offset = *instance_offset + quad_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }

        unsafe {
            ptr::copy_nonoverlapping(quads.as_ptr() as *const u8, buffer_contents, quad_bytes_len);
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            quads.len() as u64,
        );
        *instance_offset = next_offset;
        true
    }

    fn draw_paths_from_intermediate(
        &self,
        paths: &[Path<ScaledPixels>],
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        let Some(first_path) = paths.first() else {
            return true;
        };

        let Some(ref intermediate_texture) = self.path_intermediate_texture else {
            return false;
        };

        command_encoder.set_render_pipeline_state(&self.path_sprites_pipeline_state);
        command_encoder.set_vertex_buffer(
            SpriteInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_bytes(
            SpriteInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );

        command_encoder.set_fragment_texture(
            SpriteInputIndex::AtlasTexture as u64,
            Some(intermediate_texture),
        );

        // When copying paths from the intermediate texture to the drawable,
        // each pixel must only be copied once, in case of transparent paths.
        //
        // If all paths have the same draw order, then their bounds are all
        // disjoint, so we can copy each path's bounds individually. If this
        // batch combines different draw orders, we perform a single copy
        // for a minimal spanning rect.
        let sprites;
        if paths.last().unwrap().order == first_path.order {
            sprites = paths
                .iter()
                .map(|path| PathSprite {
                    bounds: path.clipped_bounds(),
                })
                .collect();
        } else {
            let mut bounds = first_path.clipped_bounds();
            for path in paths.iter().skip(1) {
                bounds = bounds.union(&path.clipped_bounds());
            }
            sprites = vec![PathSprite { bounds }];
        }

        align_offset(instance_offset);
        let sprite_bytes_len = mem::size_of_val(sprites.as_slice());
        let next_offset = *instance_offset + sprite_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }

        command_encoder.set_vertex_buffer(
            SpriteInputIndex::Sprites as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );

        let buffer_contents =
            unsafe { (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset) };
        unsafe {
            ptr::copy_nonoverlapping(
                sprites.as_ptr() as *const u8,
                buffer_contents,
                sprite_bytes_len,
            );
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            sprites.len() as u64,
        );
        *instance_offset = next_offset;

        true
    }

    fn draw_underlines(
        &self,
        underlines: &[Underline],
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        if underlines.is_empty() {
            return true;
        }
        align_offset(instance_offset);

        command_encoder.set_render_pipeline_state(&self.underlines_pipeline_state);
        command_encoder.set_vertex_buffer(
            UnderlineInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_buffer(
            UnderlineInputIndex::Underlines as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_fragment_buffer(
            UnderlineInputIndex::Underlines as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );

        command_encoder.set_vertex_bytes(
            UnderlineInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );

        let underline_bytes_len = mem::size_of_val(underlines);
        let buffer_contents =
            unsafe { (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset) };

        let next_offset = *instance_offset + underline_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }

        unsafe {
            ptr::copy_nonoverlapping(
                underlines.as_ptr() as *const u8,
                buffer_contents,
                underline_bytes_len,
            );
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            underlines.len() as u64,
        );
        *instance_offset = next_offset;
        true
    }

    fn draw_monochrome_sprites(
        &self,
        texture_id: AtlasTextureId,
        sprites: &[MonochromeSprite],
        clip_shapes: ClipShapesAt,
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        if sprites.is_empty() {
            return true;
        }
        align_offset(instance_offset);

        let sprite_bytes_len = mem::size_of_val(sprites);
        let buffer_contents =
            unsafe { (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset) };

        let next_offset = *instance_offset + sprite_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }

        let texture = self.sprite_atlas.metal_texture(texture_id);
        let texture_size = size(
            DevicePixels(texture.width() as i32),
            DevicePixels(texture.height() as i32),
        );
        command_encoder
            .set_render_pipeline_state(self.blended(&self.monochrome_sprites_pipeline_state, 1));
        command_encoder.set_vertex_buffer(
            SpriteInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_buffer(
            SpriteInputIndex::Sprites as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_vertex_bytes(
            SpriteInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );
        command_encoder.set_vertex_bytes(
            SpriteInputIndex::AtlasTextureSize as u64,
            mem::size_of_val(&texture_size) as u64,
            &texture_size as *const Size<DevicePixels> as *const _,
        );
        command_encoder.set_fragment_buffer(
            SpriteInputIndex::Sprites as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_fragment_texture(SpriteInputIndex::AtlasTexture as u64, Some(&texture));
        bind_clip_shapes(
            command_encoder,
            instance_buffer,
            clip_shapes,
            (
                SpriteInputIndex::ClipShapes as u64,
                SpriteInputIndex::ClipEdges as u64,
                SpriteInputIndex::ClipBands as u64,
            ),
        );
        command_encoder.set_vertex_buffer(
            SpriteInputIndex::Projections as u64,
            Some(&instance_buffer.metal_buffer),
            clip_shapes.projections,
        );

        unsafe {
            ptr::copy_nonoverlapping(
                sprites.as_ptr() as *const u8,
                buffer_contents,
                sprite_bytes_len,
            );
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            sprites.len() as u64,
        );
        *instance_offset = next_offset;
        true
    }

    fn draw_polychrome_sprites(
        &self,
        texture_id: AtlasTextureId,
        sprites: &[PolychromeSprite],
        clip_shapes: ClipShapesAt,
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        if sprites.is_empty() {
            return true;
        }
        align_offset(instance_offset);

        let texture = self.sprite_atlas.metal_texture(texture_id);
        let texture_size = size(
            DevicePixels(texture.width() as i32),
            DevicePixels(texture.height() as i32),
        );
        command_encoder
            .set_render_pipeline_state(self.blended(&self.polychrome_sprites_pipeline_state, 2));
        command_encoder.set_fragment_buffer(
            SpriteInputIndex::Spheres as u64,
            Some(&instance_buffer.metal_buffer),
            clip_shapes.spheres,
        );
        command_encoder.set_vertex_buffer(
            SpriteInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_buffer(
            SpriteInputIndex::Sprites as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_vertex_bytes(
            SpriteInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );
        command_encoder.set_vertex_bytes(
            SpriteInputIndex::AtlasTextureSize as u64,
            mem::size_of_val(&texture_size) as u64,
            &texture_size as *const Size<DevicePixels> as *const _,
        );
        command_encoder.set_fragment_buffer(
            SpriteInputIndex::Sprites as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_fragment_texture(SpriteInputIndex::AtlasTexture as u64, Some(&texture));
        bind_clip_shapes(
            command_encoder,
            instance_buffer,
            clip_shapes,
            (
                SpriteInputIndex::ClipShapes as u64,
                SpriteInputIndex::ClipEdges as u64,
                SpriteInputIndex::ClipBands as u64,
            ),
        );
        command_encoder.set_vertex_buffer(
            SpriteInputIndex::Projections as u64,
            Some(&instance_buffer.metal_buffer),
            clip_shapes.projections,
        );

        let sprite_bytes_len = mem::size_of_val(sprites);
        let buffer_contents =
            unsafe { (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset) };

        let next_offset = *instance_offset + sprite_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }

        unsafe {
            ptr::copy_nonoverlapping(
                sprites.as_ptr() as *const u8,
                buffer_contents,
                sprite_bytes_len,
            );
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            sprites.len() as u64,
        );
        *instance_offset = next_offset;
        true
    }

    fn draw_surfaces(
        &mut self,
        surfaces: &[PaintSurface],
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        command_encoder.set_vertex_buffer(
            SurfaceInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_bytes(
            SurfaceInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );

        for surface in surfaces {
            let texture_size = size(
                DevicePixels::from(surface.image_buffer.get_width() as i32),
                DevicePixels::from(surface.image_buffer.get_height() as i32),
            );

            // Plays: 10-bit surfaces tagged with PQ or HLG are HDR video (see
            // PLAYS.md), as is ProRes RAW's mosaic, drawn as
            // `develop_mosaics` developed it.
            let raw = raw::params(&surface.image_buffer);
            let developed = match &raw {
                Some(raw) => match self.developed_picture(raw) {
                    Some(picture) => Some(picture),
                    None => continue,
                },
                None => None,
            };
            let hdr = is_hdr(&surface.image_buffer);
            let coding = ycbcr::Coding::of(&surface.image_buffer);
            assert!(
                coding.is_some() || raw.is_some(),
                "a surface in pixel format {:#x}",
                surface.image_buffer.get_pixel_format()
            );
            if hdr {
                let dovi = surface.look.reshaping.as_deref();
                command_encoder.set_render_pipeline_state(if raw.is_some() {
                    &self.raw_surfaces_pipeline_state
                } else if dovi.is_some() {
                    &self.dovi_surfaces_pipeline_state
                } else {
                    &self.hdr_surfaces_pipeline_state
                });
                let squeeze = self.gamuts.squeeze(&surface.look, self.screen_primaries);
                let mut params = HdrSurfaceParams::new(
                    &surface.image_buffer,
                    &surface.look,
                    self.edr_headroom,
                    self.screen_primaries,
                    squeeze.is_some(),
                );
                let detail = self.tone_detail_of(surface, &mut params);
                command_encoder
                    .set_fragment_texture(SurfaceInputIndex::DetailTexture as u64, Some(&detail));
                let gamut = self.gamuts.texture(&self.device, squeeze.as_ref());
                command_encoder
                    .set_fragment_texture(SurfaceInputIndex::GamutTexture as u64, Some(&gamut));
                command_encoder.set_fragment_bytes(
                    SurfaceInputIndex::HdrParams as u64,
                    mem::size_of_val(&params) as u64,
                    &params as *const HdrSurfaceParams as *const _,
                );
                if let Some(dovi) = dovi {
                    command_encoder.set_fragment_bytes(
                        SurfaceInputIndex::DoviParams as u64,
                        dovi.len() as u64,
                        dovi.as_ptr() as *const _,
                    );
                }
            } else {
                command_encoder.set_render_pipeline_state(&self.surfaces_pipeline_state);
                // Plays: by its own matrix and range.
                let to_rgb = coding.expect("only a mosaic, HDR, has none").to_rgb();
                command_encoder.set_fragment_bytes(
                    SurfaceInputIndex::YcbcrToRgb as u64,
                    mem::size_of_val(&to_rgb) as u64,
                    to_rgb.as_ptr() as *const _,
                );
            }
            let gamma = surface.look.gamma;
            command_encoder.set_fragment_bytes(
                SurfaceInputIndex::Gamma as u64,
                mem::size_of_val(&gamma) as u64,
                &gamma as *const f32 as *const _,
            );
            // Plays: how it's scaled up, as `upscaled_position` numbers it.
            let upscaling = surface.upscaling as u32;
            command_encoder.set_fragment_bytes(
                SurfaceInputIndex::Upscaling as u64,
                mem::size_of_val(&upscaling) as u64,
                &upscaling as *const u32 as *const _,
            );

            // Plays: the view into the sphere it covers, if it's one.
            command_encoder.set_fragment_bytes(
                SurfaceInputIndex::Content as u64,
                mem::size_of_val(&surface.content) as u64,
                &surface.content as *const crate::Content as *const _,
            );

            // Plays: the mosaic's picture is drawn as it was developed.
            let buffer = &surface.image_buffer;
            let planes = match coding.filter(|_| developed.is_none()) {
                None => Vec::new(),
                Some(coding) => {
                    let (y_format, cb_cr_format) = coding.textures();
                    vec![
                        (
                            y_format,
                            buffer.get_width_of_plane(0),
                            buffer.get_height_of_plane(0),
                        ),
                        (
                            cb_cr_format,
                            buffer.get_width_of_plane(1),
                            buffer.get_height_of_plane(1),
                        ),
                    ]
                }
            };
            let textures: Vec<_> = planes
                .into_iter()
                .enumerate()
                .map(|(plane, (format, width, height))| {
                    self.core_video_texture_cache
                        .create_texture_from_image(
                            buffer.as_concrete_TypeRef(),
                            None,
                            format,
                            width,
                            height,
                            plane,
                        )
                        .unwrap()
                })
                .collect();

            align_offset(instance_offset);
            let next_offset = *instance_offset + mem::size_of::<Surface>();
            if next_offset > instance_buffer.size {
                return false;
            }

            command_encoder.set_vertex_buffer(
                SurfaceInputIndex::Surfaces as u64,
                Some(&instance_buffer.metal_buffer),
                *instance_offset as u64,
            );
            command_encoder.set_vertex_bytes(
                SurfaceInputIndex::TextureSize as u64,
                mem::size_of_val(&texture_size) as u64,
                &texture_size as *const Size<DevicePixels> as *const _,
            );
            for (index, texture) in [SurfaceInputIndex::YTexture, SurfaceInputIndex::CbCrTexture]
                .into_iter()
                .zip(&textures)
            {
                command_encoder.set_fragment_texture(index as u64, unsafe {
                    let texture = CVMetalTextureGetTexture(texture.as_concrete_TypeRef());
                    Some(metal::TextureRef::from_ptr(texture as *mut _))
                });
            }
            if let Some(developed) = &developed {
                command_encoder
                    .set_fragment_texture(SurfaceInputIndex::YTexture as u64, Some(developed));
            }

            unsafe {
                let buffer_contents = (instance_buffer.metal_buffer.contents() as *mut u8)
                    .add(*instance_offset)
                    as *mut SurfaceBounds;
                ptr::write(
                    buffer_contents,
                    SurfaceBounds {
                        bounds: surface.bounds,
                        content_mask: surface.content_mask.clone(),
                        content: surface.content.corners(),
                    },
                );
            }

            command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
            *instance_offset = next_offset;
        }
        true
    }
}

fn new_command_encoder<'a>(
    command_buffer: &'a metal::CommandBufferRef,
    target: &metal::TextureRef,
    viewport_size: Size<DevicePixels>,
    configure_color_attachment: impl Fn(&RenderPassColorAttachmentDescriptorRef),
) -> &'a metal::RenderCommandEncoderRef {
    let render_pass_descriptor = metal::RenderPassDescriptor::new();
    let color_attachment = render_pass_descriptor
        .color_attachments()
        .object_at(0)
        .unwrap();
    color_attachment.set_texture(Some(target));
    color_attachment.set_store_action(metal::MTLStoreAction::Store);
    configure_color_attachment(color_attachment);

    let command_encoder = command_buffer.new_render_command_encoder(render_pass_descriptor);
    command_encoder.set_viewport(metal::MTLViewport {
        originX: 0.0,
        originY: 0.0,
        width: i32::from(viewport_size.width) as f64,
        height: i32::from(viewport_size.height) as f64,
        znear: 0.0,
        zfar: 1.0,
    });
    command_encoder
}

/// Plays: the GPU to draw with: a low-power integrated one on an Intel
/// Mac. On Apple Silicon, there is only ever one GPU, so this is
/// `metal::Device::system_default()`.
pub(crate) fn default_device() -> Option<metal::Device> {
    let mut devices = metal::Device::all();
    devices.sort_by_key(|device| (device.is_removable(), device.is_low_power()));
    devices.pop()
}

/// Plays: a layer for a window to show what's drawn with `device`.
pub(crate) fn window_layer(device: &metal::DeviceRef) -> metal::MetalLayer {
    let layer = metal::MetalLayer::new();
    layer.set_device(device);
    layer.set_pixel_format(DRAWABLE_FORMAT);
    if let Some(extended_srgb) =
        CGColorSpace::create_with_name(unsafe { kCGColorSpaceExtendedSRGB })
    {
        unsafe {
            let _: () = msg_send![&*layer, setColorspace: extended_srgb.as_ptr()];
        }
    }
    layer.set_opaque(false);
    layer.set_maximum_drawable_count(3);
    // Plays: backdrops read what was drawn so far.
    layer.set_framebuffer_only(false);
    unsafe {
        let _: () = msg_send![&*layer, setAllowsNextDrawableTimeout: NO];
        let _: () = msg_send![&*layer, setNeedsDisplayOnBoundsChange: YES];
        let _: () = msg_send![
            &*layer,
            setAutoresizingMask: AutoresizingMask::WIDTH_SIZABLE
                | AutoresizingMask::HEIGHT_SIZABLE
        ];
    }
    layer
}

fn build_pipeline_state(
    device: &metal::DeviceRef,
    library: &metal::LibraryRef,
    label: &str,
    vertex_fn_name: &str,
    fragment_fn_name: &str,
    pixel_format: metal::MTLPixelFormat,
) -> metal::RenderPipelineState {
    let vertex_fn = library
        .get_function(vertex_fn_name, None)
        .expect("error locating vertex function");
    let fragment_fn = library
        .get_function(fragment_fn_name, None)
        .expect("error locating fragment function");

    let descriptor = metal::RenderPipelineDescriptor::new();
    descriptor.set_label(label);
    descriptor.set_vertex_function(Some(vertex_fn.as_ref()));
    descriptor.set_fragment_function(Some(fragment_fn.as_ref()));
    let color_attachment = descriptor.color_attachments().object_at(0).unwrap();
    color_attachment.set_pixel_format(pixel_format);
    color_attachment.set_blending_enabled(true);
    color_attachment.set_rgb_blend_operation(metal::MTLBlendOperation::Add);
    color_attachment.set_alpha_blend_operation(metal::MTLBlendOperation::Add);
    color_attachment.set_source_rgb_blend_factor(metal::MTLBlendFactor::SourceAlpha);
    color_attachment.set_source_alpha_blend_factor(metal::MTLBlendFactor::One);
    color_attachment.set_destination_rgb_blend_factor(metal::MTLBlendFactor::OneMinusSourceAlpha);
    // Plays: alpha too is laid over what's there, never past 1: the
    // drawable is half floats, which don't clamp, and a window that isn't
    // opaque shows what's behind it as much as alpha's short of 1, taking
    // it away where it's past.
    color_attachment.set_destination_alpha_blend_factor(metal::MTLBlendFactor::OneMinusSourceAlpha);

    device
        .new_render_pipeline_state(&descriptor)
        .expect("could not create render pipeline state")
}

fn build_path_sprite_pipeline_state(
    device: &metal::DeviceRef,
    library: &metal::LibraryRef,
    label: &str,
    vertex_fn_name: &str,
    fragment_fn_name: &str,
    pixel_format: metal::MTLPixelFormat,
) -> metal::RenderPipelineState {
    let vertex_fn = library
        .get_function(vertex_fn_name, None)
        .expect("error locating vertex function");
    let fragment_fn = library
        .get_function(fragment_fn_name, None)
        .expect("error locating fragment function");

    let descriptor = metal::RenderPipelineDescriptor::new();
    descriptor.set_label(label);
    descriptor.set_vertex_function(Some(vertex_fn.as_ref()));
    descriptor.set_fragment_function(Some(fragment_fn.as_ref()));
    let color_attachment = descriptor.color_attachments().object_at(0).unwrap();
    color_attachment.set_pixel_format(pixel_format);
    color_attachment.set_blending_enabled(true);
    color_attachment.set_rgb_blend_operation(metal::MTLBlendOperation::Add);
    color_attachment.set_alpha_blend_operation(metal::MTLBlendOperation::Add);
    color_attachment.set_source_rgb_blend_factor(metal::MTLBlendFactor::One);
    color_attachment.set_source_alpha_blend_factor(metal::MTLBlendFactor::One);
    color_attachment.set_destination_rgb_blend_factor(metal::MTLBlendFactor::OneMinusSourceAlpha);
    // Plays: alpha laid over what's there, as `build_pipeline_state` has it.
    color_attachment.set_destination_alpha_blend_factor(metal::MTLBlendFactor::OneMinusSourceAlpha);

    device
        .new_render_pipeline_state(&descriptor)
        .expect("could not create render pipeline state")
}

fn build_path_rasterization_pipeline_state(
    device: &metal::DeviceRef,
    library: &metal::LibraryRef,
    label: &str,
    vertex_fn_name: &str,
    fragment_fn_name: &str,
    pixel_format: metal::MTLPixelFormat,
    path_sample_count: u32,
) -> metal::RenderPipelineState {
    let vertex_fn = library
        .get_function(vertex_fn_name, None)
        .expect("error locating vertex function");
    let fragment_fn = library
        .get_function(fragment_fn_name, None)
        .expect("error locating fragment function");

    let descriptor = metal::RenderPipelineDescriptor::new();
    descriptor.set_label(label);
    descriptor.set_vertex_function(Some(vertex_fn.as_ref()));
    descriptor.set_fragment_function(Some(fragment_fn.as_ref()));
    if path_sample_count > 1 {
        descriptor.set_raster_sample_count(path_sample_count as _);
        descriptor.set_alpha_to_coverage_enabled(false);
    }
    let color_attachment = descriptor.color_attachments().object_at(0).unwrap();
    color_attachment.set_pixel_format(pixel_format);
    color_attachment.set_blending_enabled(true);
    color_attachment.set_rgb_blend_operation(metal::MTLBlendOperation::Add);
    color_attachment.set_alpha_blend_operation(metal::MTLBlendOperation::Add);
    color_attachment.set_source_rgb_blend_factor(metal::MTLBlendFactor::One);
    color_attachment.set_source_alpha_blend_factor(metal::MTLBlendFactor::One);
    color_attachment.set_destination_rgb_blend_factor(metal::MTLBlendFactor::OneMinusSourceAlpha);
    color_attachment.set_destination_alpha_blend_factor(metal::MTLBlendFactor::OneMinusSourceAlpha);

    device
        .new_render_pipeline_state(&descriptor)
        .expect("could not create render pipeline state")
}

// Align to multiples of 256 make Metal happy.
fn align_offset(offset: &mut usize) {
    *offset = (*offset).div_ceil(256) * 256;
}

/// Plays: where in the instance buffer a frame's clip shapes, their edges
/// and their bands are, which its quads and sprites read, and the
/// projections its sprites are drawn through, and the spheres they view.
#[derive(Clone, Copy)]
struct ClipShapesAt {
    shapes: u64,
    edges: u64,
    bands: u64,
    projections: u64,
    spheres: u64,
}

/// Plays: copy `items` into the instance buffer from `instance_offset`,
/// aligned, or one default one if there are none, so there's something to
/// bind; where they went, if they fit.
fn write_instances<T: Copy + Default>(
    items: &[T],
    instance_buffer: &InstanceBuffer,
    instance_offset: &mut usize,
) -> Option<u64> {
    align_offset(instance_offset);
    let at = *instance_offset;
    let one = [T::default()];
    let items = if items.is_empty() { &one[..] } else { items };
    let len = mem::size_of_val(items);
    if at + len > instance_buffer.size {
        return None;
    }
    unsafe {
        let contents = (instance_buffer.metal_buffer.contents() as *mut u8).add(at);
        ptr::copy_nonoverlapping(items.as_ptr() as *const u8, contents, len);
    }
    *instance_offset = at + len;
    Some(at as u64)
}

/// Plays: bind a frame's clip shapes, their edges and their bands, at
/// `shapes`, `edges` and `bands`, for a fragment shader.
fn bind_clip_shapes(
    command_encoder: &metal::RenderCommandEncoderRef,
    instance_buffer: &InstanceBuffer,
    at: ClipShapesAt,
    (shapes, edges, bands): (u64, u64, u64),
) {
    let buffer = Some(&*instance_buffer.metal_buffer);
    command_encoder.set_fragment_buffer(shapes, buffer, at.shapes);
    command_encoder.set_fragment_buffer(edges, buffer, at.edges);
    command_encoder.set_fragment_buffer(bands, buffer, at.bands);
}

#[repr(C)]
enum ShadowInputIndex {
    Vertices = 0,
    Shadows = 1,
    ViewportSize = 2,
}

#[repr(C)]
enum QuadInputIndex {
    Vertices = 0,
    Quads = 1,
    ViewportSize = 2,
    /// Plays: see `ClipShape`.
    ClipShapes = 3,
    ClipEdges = 4,
    ClipBands = 5,
}

#[repr(C)]
enum UnderlineInputIndex {
    Vertices = 0,
    Underlines = 1,
    ViewportSize = 2,
}

#[repr(C)]
enum SpriteInputIndex {
    Vertices = 0,
    Sprites = 1,
    ViewportSize = 2,
    AtlasTextureSize = 3,
    AtlasTexture = 4,
    /// Plays: see `ClipShape`.
    ClipShapes = 5,
    ClipEdges = 6,
    /// Plays: see `Projection`.
    Projections = 7,
    ClipBands = 8,
    /// Plays: see `SphereView`.
    Spheres = 9,
}

#[repr(C)]
enum SurfaceInputIndex {
    Vertices = 0,
    Surfaces = 1,
    ViewportSize = 2,
    TextureSize = 3,
    YTexture = 4,
    CbCrTexture = 5,
    HdrParams = 6,
    DoviParams = 7,
    Gamma = 8,
    Upscaling = 9,
    /// Plays: an HDR surface's tone detail, see `tone_detail.rs`.
    DetailTexture = 10,
    /// Plays: a Dolby Vision surface's squeeze into the screen's gamut,
    /// see `gamut.rs`.
    GamutTexture = 11,
    /// Plays: an SDR surface's matrix to R'G'B', see `ycbcr.rs`.
    YcbcrToRgb = 12,
    /// Plays: what of the surface shows, see `Content`.
    Content = 13,
}

#[repr(C)]
enum PathRasterizationInputIndex {
    Vertices = 0,
    ViewportSize = 1,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct PathSprite {
    pub bounds: Bounds<ScaledPixels>,
}

#[derive(Clone, Debug, PartialEq)]
#[repr(C)]
pub struct SurfaceBounds {
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    /// Plays: the part of the surface shown, and turned or mirrored how.
    pub content: ContentTransform,
}
