use super::metal_atlas::MetalAtlas;
use crate::{
    AtlasTextureId, BACKDROP_LEVELS, Backdrop, Background, BlurLayer, Bounds, ContentMask,
    ContentTransform, DevicePixels, GRADED_WHITE_NITS, MonochromeSprite, PaintSurface, Path,
    PlatformAtlas, Point, PolychromeSprite, PrimitiveBatch, Quad, SCENE_CURVE_FLOATS,
    SHOT_CURVE_PARAMS, ScaledPixels, Scene, SceneCurve, Shadow, ShotCurve, Size, Surface,
    TONE_CURVE_PARAMS, ToneCurve, Underline, Visualizer, backdrop_level_region,
    backdrop_level_size, point, size,
};
use anyhow::Result;
use block::ConcreteBlock;
use cocoa::{
    base::{NO, YES},
    foundation::{NSSize, NSUInteger},
    quartzcore::AutoresizingMask,
};

use core_foundation::base::TCFType;
use core_foundation::data::{CFData, CFDataRef};
use core_foundation::number::{CFNumber, CFNumberRef};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::color_space::{CGColorSpace, kCGColorSpaceExtendedSRGB};
use core_video::{
    buffer::CVBufferGetAttachment,
    image_buffer::{
        CVColorPrimariesGetIntegerCodePointForString, CVTransferFunctionGetIntegerCodePointForString,
        CVYCbCrMatrixGetIntegerCodePointForString, kCVImageBufferColorPrimariesKey,
        kCVImageBufferTransferFunctionKey, kCVImageBufferYCbCrMatrixKey,
    },
    metal_texture::CVMetalTextureGetTexture,
    metal_texture_cache::CVMetalTextureCache,
    pixel_buffer::{
        CVPixelBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
        kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
        kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange, kCVPixelFormatType_OneComponent16,
    },
};
use foreign_types::{ForeignType, ForeignTypeRef};
use metal::{
    CAMetalLayer, CommandQueue, MTLPixelFormat, MTLResourceOptions, NSRange,
    RenderPassColorAttachmentDescriptorRef,
};
use objc::{self, msg_send, sel, sel_impl};
use parking_lot::Mutex;

use std::{
    cell::Cell,
    ffi::c_void,
    mem, ptr,
    sync::{Arc, mpsc},
    time::Duration,
};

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
/// Plays: how long a frame waits for a drawable before it's left out, the
/// screen not having let one go: three frames at 60 Hz. While the screen
/// takes frames, one comes within a frame.
const DRAWABLE_WAIT: Duration = Duration::from_millis(50);
/// Plays: what's under backdrops is kept in half floats, as the drawable is.
const BACKDROP_LEVEL_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA16Float;
/// Plays: frames without an HDR surface before EDR is turned off again, so a
/// paused or briefly hidden HDR video doesn't make the screen ramp up and down.
const EDR_LINGER_FRAMES: u32 = 120;
/// Plays: the pixel buffer attachment (`CFData`) that holds a Dolby Vision
/// frame's reshaping, as `DoviParams` in shaders.metal. Plays sets it.
const DOLBY_VISION_ATTACHMENT: &str = "PlaysDolbyVision";
/// Plays: the pixel buffer attachment (`CFData`) that makes a 16-bit
/// one-plane buffer ProRes RAW's mosaic, with how to develop it, as
/// `RawParams` in shaders.metal. Plays sets it.
const RAW_ATTACHMENT: &str = "PlaysRaw";
/// Plays: the pixel buffer attachment (`CFNumber`) with the gamma to draw a
/// surface with; 1 without it. Plays sets it.
const GAMMA_ATTACHMENT: &str = "PlaysGamma";
/// Plays: the pixel buffer attachment (`CFNumber`) with the brightest an HDR
/// surface's video gets, in nits, which tone mapping reaches the headroom
/// at; unknown without it. Plays sets it.
const PEAK_ATTACHMENT: &str = "PlaysPeak";
/// Plays: the pixel buffer attachment (`CFData`) with HDR10+'s curve for an
/// HDR surface's scene, as `SceneCurve::to_bytes`, which tone mapping
/// follows; its own curve without it. Plays sets it.
const SCENE_CURVE_ATTACHMENT: &str = "PlaysSceneCurve";
/// Plays: the pixel buffer attachment (`CFData`) with Dolby Vision's curve
/// for an HDR surface's shot and its trims, as `ShotCurve::to_bytes`, which
/// tone mapping follows before HDR10+'s. Plays sets it.
const SHOT_CURVE_ATTACHMENT: &str = "PlaysShotCurve";
/// Plays: the pixel buffer attachment (`CFNumber`) with which of Plays'
/// curves tone maps an HDR surface where neither of its video's own does,
/// as `ToneCurve::number`; BT.2390 without it. Plays sets it.
const TONE_CURVE_ATTACHMENT: &str = "PlaysToneCurve";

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
    developed: Vec<Developed>,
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

/// Plays: asks the layer for drawables on a thread of its own. With every
/// drawable holding a frame the screen hasn't taken, `nextDrawable` blocks
/// until it takes one: up to a second for a window just gone under
/// another, before macOS says it's covered and gpui stops drawing it.
/// Asked on the main thread, that held up all else the app does there.
pub(crate) struct DrawableAsker<D = metal::MetalDrawable> {
    ask: Arc<dyn Fn() -> Option<D> + Send + Sync>,
    asks: mpsc::Sender<()>,
    answers: mpsc::Receiver<Option<D>>,
    /// Whether an earlier frame's ask is unanswered.
    asked: bool,
}

/// Plays: no drawable came in time for the frame.
pub(crate) struct Late;

impl DrawableAsker {
    pub(crate) fn for_layer(layer: metal::MetalLayer) -> Self {
        Self::new(move || {
            objc::rc::autoreleasepool(|| layer.next_drawable().map(ToOwned::to_owned))
        })
    }
}

impl<D: Send + 'static> DrawableAsker<D> {
    /// One asking with `ask`, which may block until there's one to give.
    fn new(ask: impl Fn() -> Option<D> + Send + Sync + 'static) -> Self {
        let ask = Arc::new(ask);
        let (asks, asked) = mpsc::channel::<()>();
        let (answer, answers) = mpsc::channel();
        let asking = ask.clone();
        let started = std::thread::Builder::new()
            .name("drawables".into())
            .spawn(move || {
                for () in asked {
                    if answer.send(asking()).is_err() {
                        break;
                    }
                }
            });
        // Without it, the main thread asks, as gpui did.
        if let Err(error) = started {
            log::error!("failed to start asking for drawables: {error}");
        }
        Self {
            ask,
            asks,
            answers,
            asked: false,
        }
    }

    /// A drawable for this frame, or none, the layer failing to make one;
    /// or `Late`, the screen letting none go in `DRAWABLE_WAIT`, or since
    /// an earlier frame asked.
    pub(crate) fn next(&mut self) -> Result<Option<D>, Late> {
        if self.asked {
            // That frame's answer is let go: it may be for another size.
            match self.answers.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return Err(Late),
                _ => self.asked = false,
            }
        }
        if self.asks.send(()).is_err() {
            return Ok((self.ask)());
        }
        match self.answers.recv_timeout(DRAWABLE_WAIT) {
            Ok(drawable) => Ok(drawable),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.asked = true;
                Err(Late)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok((self.ask)()),
        }
    }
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
        let visualizers_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "visualizers",
            "visualizer_vertex",
            "visualizer_fragment",
            DRAWABLE_FORMAT,
        );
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
        let raw_develop_pipeline_state = device
            .new_compute_pipeline_state_with_function(
                &library
                    .get_function("raw_develop", None)
                    .expect("error locating raw_develop"),
            )
            .expect("could not create raw_develop's pipeline state");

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

    /// Plays: leave holes for the videos with `keys`, which layers of
    /// their own draw (`video_layers`), from the next frame on.
    pub(crate) fn set_layered_videos(&mut self, keys: Vec<usize>) {
        self.layered_videos = keys;
    }

    /// Plays: whether `surface` is a frame of a video a layer of its own
    /// draws.
    fn layered(&self, surface: &PaintSurface) -> bool {
        (surface.video.as_ref()).is_some_and(|video| self.layered_videos.contains(&video.key()))
    }

    /// Plays: how bright the screen can go now, relative to SDR white, as
    /// last read.
    pub(crate) fn edr_headroom(&self) -> f32 {
        self.edr_headroom
    }

    /// Plays: one drawing videos into their own layers' drawables
    /// (`video_layers`), with `device`.
    pub(crate) fn for_videos(device: metal::Device) -> Self {
        Self::with_device(
            Arc::new(Mutex::new(InstanceBufferPool::default())),
            device,
            None,
        )
    }

    /// Plays: the device it draws with.
    pub(crate) fn device(&self) -> &metal::Device {
        &self.device
    }

    /// Plays: draw HDR surfaces for a screen that can go `headroom` times
    /// as bright as SDR white, where it draws into a layer that isn't its
    /// own, whose screen it can't read.
    pub(crate) fn set_edr_headroom(&mut self, headroom: f32) {
        self.edr_headroom = headroom;
    }

    /// Plays: whether it presents in step with Core Animation's
    /// transaction, as while the window is resized.
    pub(crate) fn presents_with_transaction(&self) -> bool {
        self.presents_with_transaction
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
        self.edr_headroom = self.read_edr_headroom();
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

    /// The current EDR headroom of the screen the window is on: how many
    /// times brighter than SDR white it can show right now, or 1.
    fn read_edr_headroom(&self) -> f32 {
        unsafe {
            // A layer-backed view is its layer's delegate.
            let view: cocoa::base::id = msg_send![self.layer(), delegate];
            if view.is_null() {
                return 1.0;
            }
            let responds: cocoa::base::BOOL = msg_send![view, respondsToSelector: sel!(window)];
            if responds != YES {
                return 1.0;
            }
            let window: cocoa::base::id = msg_send![view, window];
            if window.is_null() {
                return 1.0;
            }
            let screen: cocoa::base::id = msg_send![window, screen];
            if screen.is_null() {
                return 1.0;
            }
            let headroom: f64 = msg_send![screen, maximumExtendedDynamicRangeColorComponentValue];
            (headroom as f32).max(1.0)
        }
    }

    /// Ask for EDR while HDR video is on screen, and a little after. macOS
    /// only raises the headroom for layers that want it, and doing so costs
    /// power, so it's off otherwise.
    fn update_edr(&mut self, has_hdr: bool) {
        let wants = match (has_hdr, self.frames_without_hdr) {
            (true, _) => {
                self.frames_without_hdr = Some(0);
                true
            }
            (false, Some(frames)) if frames < EDR_LINGER_FRAMES => {
                self.frames_without_hdr = Some(frames + 1);
                true
            }
            (false, _) => {
                self.frames_without_hdr = None;
                false
            }
        };
        let layer = self.window_layer();
        if layer.wants_extended_dynamic_range_content() != wants {
            layer.set_wants_extended_dynamic_range_content(wants);
        }
    }

    fn draw_primitives(
        &mut self,
        scene: &Scene,
        instance_buffer: &mut InstanceBuffer,
        target: &metal::TextureRef,
        viewport_size: Size<DevicePixels>,
    ) -> Result<metal::CommandBuffer> {
        self.develop_mosaics(scene);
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
        let clip_shapes = shapes.zip(edges).zip(bands).zip(projections).map(
            |(((shapes, edges), bands), projections)| ClipShapesAt {
                shapes,
                edges,
                bands,
                projections,
            },
        );
        let Some(clip_shapes) = clip_shapes else {
            command_encoder.end_encoding();
            anyhow::bail!(
                "scene too large: {} clip shapes, {} clip edges, {} in their bands, {} projections",
                scene.clip_shapes.len(),
                scene.clip_edges.len(),
                scene.clip_bands.len(),
                scene.projections.len(),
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

    /// Plays: see `Visualizer`.
    fn draw_visualizers(
        &self,
        visualizers: &[Visualizer],
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        if visualizers.is_empty() {
            return true;
        }
        align_offset(instance_offset);

        command_encoder.set_render_pipeline_state(&self.visualizers_pipeline_state);
        command_encoder.set_vertex_buffer(
            VisualizerInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_buffer(
            VisualizerInputIndex::Visualizers as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_fragment_buffer(
            VisualizerInputIndex::Visualizers as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_vertex_bytes(
            VisualizerInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );

        let visualizer_bytes_len = mem::size_of_val(visualizers);
        let next_offset = *instance_offset + visualizer_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }
        let buffer_contents =
            unsafe { (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset) };
        unsafe {
            ptr::copy_nonoverlapping(
                visualizers.as_ptr() as *const u8,
                buffer_contents,
                visualizer_bytes_len,
            );
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            visualizers.len() as u64,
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

    /// Plays: develop the ProRes RAW frames `scene` draws that aren't yet,
    /// each into a texture, in a command buffer of their own ahead of the
    /// frame's, and forget those it doesn't, their textures used again.
    fn develop_mosaics(&mut self, scene: &Scene) {
        for developed in &mut self.developed {
            developed.drawn = false;
        }
        let mut developing: Vec<(u64, (u32, u32), CFData, &CVPixelBuffer)> = Vec::new();
        // Plays: a video a layer of its own draws is drawn here only under
        // backdrops.
        let backdrops = !scene.backdrops.is_empty();
        for surface in &scene.surfaces {
            if self.layered(surface) && !backdrops {
                continue;
            }
            let Some(raw) = raw_params(&surface.image_buffer) else {
                continue;
            };
            let (id, size) = crate::yuv_frame::raw_frame(raw.bytes());
            if let Some(developed) = self.developed.iter_mut().find(|d| d.id == id) {
                developed.drawn = true;
            } else if size.0 > 0 && size.1 > 0 && !developing.iter().any(|(other, ..)| *other == id)
            {
                developing.push((id, size, raw, &surface.image_buffer));
            }
        }
        if !developing.is_empty() {
            let command_buffer = self.command_queue.new_command_buffer();
            let encoder = command_buffer.new_compute_command_encoder();
            encoder.set_compute_pipeline_state(&self.raw_develop_pipeline_state);
            let mut mosaics = Vec::new();
            for (id, size, raw, buffer) in developing {
                // The texture of a frame no longer drawn, or a new one.
                let index = match (self.developed.iter())
                    .position(|developed| !developed.drawn && developed.size == size)
                {
                    Some(index) => index,
                    None => {
                        let texture = developed_texture(&self.device, size);
                        self.developed.push(Developed {
                            id,
                            size,
                            texture,
                            drawn: true,
                        });
                        self.developed.len() - 1
                    }
                };
                let developed = &mut self.developed[index];
                developed.id = id;
                developed.drawn = true;
                let mosaic = self
                    .core_video_texture_cache
                    .create_texture_from_image(
                        buffer.as_concrete_TypeRef(),
                        None,
                        MTLPixelFormat::R16Unorm,
                        buffer.get_width(),
                        buffer.get_height(),
                        0,
                    )
                    .unwrap();
                encoder.set_texture(0, unsafe {
                    let texture = CVMetalTextureGetTexture(mosaic.as_concrete_TypeRef());
                    Some(metal::TextureRef::from_ptr(texture as *mut _))
                });
                encoder.set_texture(1, Some(&developed.texture));
                let bytes = raw.bytes();
                encoder.set_bytes(0, bytes.len() as u64, bytes.as_ptr() as *const _);
                let each = metal::MTLSize::new(16, 16, 1);
                let groups = metal::MTLSize::new(
                    u64::from(size.0.div_ceil(16)),
                    u64::from(size.1.div_ceil(16)),
                    1,
                );
                encoder.dispatch_thread_groups(groups, each);
                mosaics.push(mosaic);
                self.mosaics_developed += 1;
            }
            encoder.end_encoding();
            command_buffer.commit();
        }
        self.developed.retain(|developed| developed.drawn);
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

            // Plays: 10-bit surfaces are HDR video (see PLAYS.md), as is
            // ProRes RAW's mosaic, drawn as `develop_mosaics` developed it.
            let raw = raw_params(&surface.image_buffer);
            let developed = match &raw {
                Some(raw) => {
                    let (id, _) = crate::yuv_frame::raw_frame(raw.bytes());
                    match self.developed.iter().find(|developed| developed.id == id) {
                        Some(developed) => Some(developed.texture.clone()),
                        None => continue,
                    }
                }
                None => None,
            };
            let hdr = is_hdr(&surface.image_buffer);
            if !hdr {
                assert_eq!(
                    surface.image_buffer.get_pixel_format(),
                    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
                );
            }
            let (y_format, cb_cr_format) = if hdr {
                (MTLPixelFormat::R16Unorm, MTLPixelFormat::RG16Unorm)
            } else {
                (MTLPixelFormat::R8Unorm, MTLPixelFormat::RG8Unorm)
            };
            if hdr {
                let dovi = dolby_vision_params(&surface.image_buffer);
                command_encoder.set_render_pipeline_state(if raw.is_some() {
                    &self.raw_surfaces_pipeline_state
                } else if dovi.is_some() {
                    &self.dovi_surfaces_pipeline_state
                } else {
                    &self.hdr_surfaces_pipeline_state
                });
                let params = HdrSurfaceParams::new(&surface.image_buffer, self.edr_headroom);
                command_encoder.set_fragment_bytes(
                    SurfaceInputIndex::HdrParams as u64,
                    mem::size_of_val(&params) as u64,
                    &params as *const HdrSurfaceParams as *const _,
                );
                if let Some(dovi) = dovi {
                    let bytes = dovi.bytes();
                    command_encoder.set_fragment_bytes(
                        SurfaceInputIndex::DoviParams as u64,
                        bytes.len() as u64,
                        bytes.as_ptr() as *const _,
                    );
                }
            } else {
                command_encoder.set_render_pipeline_state(&self.surfaces_pipeline_state);
            }
            let gamma = surface_gamma(&surface.image_buffer);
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

            // Plays: the mosaic's picture is drawn as it was developed.
            let buffer = &surface.image_buffer;
            let planes = if developed.is_some() {
                Vec::new()
            } else {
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
                        content: surface.content,
                    },
                );
            }

            command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
            *instance_offset = next_offset;
        }
        true
    }

    /// Plays: what's drawn in a blur, and room to blur it, made for the
    /// viewport.
    fn blur_textures(&mut self, viewport_size: Size<DevicePixels>) -> Option<[metal::Texture; 2]> {
        if viewport_size.width.0 <= 0 || viewport_size.height.0 <= 0 {
            return None;
        }
        if let Some((made_for, textures)) = &self.blur_textures
            && *made_for == viewport_size
        {
            return Some(textures.clone());
        }
        let texture = || {
            let descriptor = metal::TextureDescriptor::new();
            descriptor.set_width(viewport_size.width.0 as u64);
            descriptor.set_height(viewport_size.height.0 as u64);
            descriptor.set_pixel_format(DRAWABLE_FORMAT);
            descriptor.set_storage_mode(metal::MTLStorageMode::Private);
            descriptor.set_usage(
                metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead,
            );
            self.device.new_texture(&descriptor)
        };
        let textures = [texture(), texture()];
        self.blur_textures = Some((viewport_size, textures.clone()));
        Some(textures)
    }

    /// Plays: grow the shape drawn in the first of `textures` as `layer`
    /// says, a pass at a time from one into the other, over its region;
    /// hand back which has it. What isn't a shape is left as it is.
    fn grow(
        &self,
        layer: &BlurLayer,
        textures: &[metal::Texture; 2],
        viewport_size: Size<DevicePixels>,
        command_buffer: &metal::CommandBufferRef,
    ) -> usize {
        let viewport = size(viewport_size.width.0 as f32, viewport_size.height.0 as f32);
        let (Some(grown), Some(region)) = (layer.grown, layer.region(viewport)) else {
            return 0;
        };
        let (passes, each) = grown.passes();
        let params = GrowPassParams {
            region,
            grown: each,
            pad: [0.; 2],
        };
        let mut at = 0;
        for _ in 0..passes {
            let render_pass_descriptor = metal::RenderPassDescriptor::new();
            let color_attachment = render_pass_descriptor
                .color_attachments()
                .object_at(0)
                .unwrap();
            color_attachment.set_texture(Some(&textures[1 - at]));
            color_attachment.set_load_action(metal::MTLLoadAction::DontCare);
            color_attachment.set_store_action(metal::MTLStoreAction::Store);
            let command_encoder = command_buffer.new_render_command_encoder(render_pass_descriptor);
            command_encoder.set_render_pipeline_state(&self.shape_pipeline_states.grow);
            command_encoder.set_vertex_buffer(
                BlurPassInputIndex::Vertices as u64,
                Some(&self.unit_vertices),
                0,
            );
            for set_bytes in [
                metal::RenderCommandEncoderRef::set_vertex_bytes,
                metal::RenderCommandEncoderRef::set_fragment_bytes,
            ] {
                set_bytes(
                    command_encoder,
                    BlurPassInputIndex::Params as u64,
                    mem::size_of_val(&params) as u64,
                    &params as *const GrowPassParams as *const _,
                );
            }
            command_encoder.set_vertex_bytes(
                BlurPassInputIndex::ViewportSize as u64,
                mem::size_of_val(&viewport_size) as u64,
                &viewport_size as *const Size<DevicePixels> as *const _,
            );
            command_encoder
                .set_fragment_texture(BlurPassInputIndex::Source as u64, Some(&textures[at]));
            command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
            command_encoder.end_encoding();
            at = 1 - at;
        }
        at
    }

    /// Plays: `over`, the pipeline quads (`kind` 0), glyphs (1) or images
    /// (2) are drawn over what's drawn by, or a shape's own for them as
    /// they're being drawn.
    fn blended<'a>(
        &'a self,
        over: &'a metal::RenderPipelineState,
        kind: usize,
    ) -> &'a metal::RenderPipelineStateRef {
        match self.blending {
            Blending::Over => over,
            Blending::Most => &self.shape_pipeline_states.most[kind],
            Blending::Cut => &self.shape_pipeline_states.cut[kind],
        }
    }

    /// Plays: blur what's drawn in `textures[at]` as `layer` says, a kernel
    /// at a time from one into the other, across then down, over its
    /// region; hand back which has it.
    fn blur(
        &self,
        layer: &BlurLayer,
        textures: &[metal::Texture; 2],
        at: usize,
        viewport_size: Size<DevicePixels>,
        command_buffer: &metal::CommandBufferRef,
    ) -> usize {
        let viewport = size(viewport_size.width.0 as f32, viewport_size.height.0 as f32);
        let Some(region) = layer.region(viewport) else {
            return at;
        };
        let mut at = at;
        for (axis, sigma) in layer.blur.sigma.into_iter().enumerate() {
            layer.blur.kernels(sigma, |kernel| {
                let mut params = BlurPassParams {
                    region,
                    step: [0.; 2],
                    taps: kernel.taps,
                    pad: 0,
                    weights: [0.; BLUR_PASS_WEIGHTS],
                };
                params.step[axis] = kernel.spacing as f32;
                params.weights[..kernel.weights.len()].copy_from_slice(&kernel.weights);
                let render_pass_descriptor = metal::RenderPassDescriptor::new();
                let color_attachment = render_pass_descriptor
                    .color_attachments()
                    .object_at(0)
                    .unwrap();
                color_attachment.set_texture(Some(&textures[1 - at]));
                color_attachment.set_load_action(metal::MTLLoadAction::DontCare);
                color_attachment.set_store_action(metal::MTLStoreAction::Store);
                let command_encoder =
                    command_buffer.new_render_command_encoder(render_pass_descriptor);
                command_encoder.set_render_pipeline_state(&self.blur_pass_pipeline_state);
                command_encoder.set_vertex_buffer(
                    BlurPassInputIndex::Vertices as u64,
                    Some(&self.unit_vertices),
                    0,
                );
                for set_bytes in [
                    metal::RenderCommandEncoderRef::set_vertex_bytes,
                    metal::RenderCommandEncoderRef::set_fragment_bytes,
                ] {
                    set_bytes(
                        command_encoder,
                        BlurPassInputIndex::Params as u64,
                        mem::size_of_val(&params) as u64,
                        &params as *const BlurPassParams as *const _,
                    );
                }
                command_encoder.set_vertex_bytes(
                    BlurPassInputIndex::ViewportSize as u64,
                    mem::size_of_val(&viewport_size) as u64,
                    &viewport_size as *const Size<DevicePixels> as *const _,
                );
                command_encoder
                    .set_fragment_texture(BlurPassInputIndex::Source as u64, Some(&textures[at]));
                command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
                command_encoder.end_encoding();
                at = 1 - at;
            });
        }
        at
    }

    /// Plays: lay what's `blurred` for `layer` over what's under it, where
    /// it's laid, within its clip shape.
    fn lay_blurred(
        &self,
        layer: &BlurLayer,
        blurred: &metal::TextureRef,
        clip_shapes: ClipShapesAt,
        instance_buffer: &InstanceBuffer,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        let viewport = size(viewport_size.width.0 as f32, viewport_size.height.0 as f32);
        let Some(region) = layer.laid(viewport) else {
            return true;
        };
        let params = BlurLayParams {
            region,
            clip_shape: layer.clip_shape,
            pad: [0; 3],
        };
        command_encoder.set_render_pipeline_state(&self.blur_lay_pipeline_state);
        command_encoder.set_vertex_buffer(
            BlurLayInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        for set_bytes in [
            metal::RenderCommandEncoderRef::set_vertex_bytes,
            metal::RenderCommandEncoderRef::set_fragment_bytes,
        ] {
            set_bytes(
                command_encoder,
                BlurLayInputIndex::Params as u64,
                mem::size_of_val(&params) as u64,
                &params as *const BlurLayParams as *const _,
            );
        }
        command_encoder.set_vertex_bytes(
            BlurLayInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );
        command_encoder.set_fragment_texture(BlurLayInputIndex::Source as u64, Some(blurred));
        bind_clip_shapes(
            command_encoder,
            instance_buffer,
            clip_shapes,
            (
                BlurLayInputIndex::ClipShapes as u64,
                BlurLayInputIndex::ClipEdges as u64,
                BlurLayInputIndex::ClipBands as u64,
            ),
        );
        command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
        true
    }

    /// Plays: what backdrops see over `videos`, which layers of their own
    /// draw in holes in `target`: each one's frame, over what it's drawn
    /// over, under what `target` has drawn, in a texture of the viewport's
    /// size; none where there's no room for one.
    #[allow(clippy::too_many_arguments)]
    fn see_videos_under(
        &mut self,
        videos: &[&PaintSurface],
        target: &metal::TextureRef,
        clip_shapes: ClipShapesAt,
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_buffer: &metal::CommandBufferRef,
    ) -> Option<metal::Texture> {
        if viewport_size.width.0 <= 0 || viewport_size.height.0 <= 0 {
            return None;
        }
        let seen = match &self.seen {
            Some((made_for, seen)) if *made_for == viewport_size => seen.clone(),
            _ => {
                let descriptor = metal::TextureDescriptor::new();
                descriptor.set_width(viewport_size.width.0 as u64);
                descriptor.set_height(viewport_size.height.0 as u64);
                descriptor.set_pixel_format(DRAWABLE_FORMAT);
                descriptor.set_storage_mode(metal::MTLStorageMode::Private);
                descriptor.set_usage(
                    metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead,
                );
                let seen = self.device.new_texture(&descriptor);
                self.seen = Some((viewport_size, seen.clone()));
                seen
            }
        };
        let encoder = new_command_encoder(command_buffer, &seen, viewport_size, |attachment| {
            attachment.set_load_action(metal::MTLLoadAction::Clear);
            attachment.set_clear_color(metal::MTLClearColor::new(0., 0., 0., 0.));
        });
        let unders: Vec<Quad> = videos
            .iter()
            .filter_map(|video| video_under(video))
            .collect();
        let blending = mem::replace(&mut self.blending, Blending::Over);
        let surfaces: Vec<PaintSurface> = videos.iter().map(|&video| video.clone()).collect();
        let drawn = self.draw_quads(
            &unders,
            clip_shapes,
            instance_buffer,
            instance_offset,
            viewport_size,
            encoder,
        ) && self.draw_surfaces(
            &surfaces,
            instance_buffer,
            instance_offset,
            viewport_size,
            encoder,
        );
        self.blending = blending;
        let viewport = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(0.)),
            size(
                ScaledPixels(viewport_size.width.0 as f32),
                ScaledPixels(viewport_size.height.0 as f32),
            ),
        );
        let all = BlurLayer {
            order: 0,
            blur: Default::default(),
            grown: None,
            bounds: viewport,
            content_mask: ContentMask { bounds: viewport },
            clip_shape: 0,
        };
        let laid = self.lay_blurred(
            &all,
            target,
            clip_shapes,
            instance_buffer,
            viewport_size,
            encoder,
        );
        encoder.end_encoding();
        (drawn && laid).then_some(seen)
    }

    /// Plays: draw `scene` into `target`, `size` big, cleared first, in a
    /// command buffer handed back uncommitted; its instance buffer goes
    /// back to the pool once the GPU is done with it.
    pub(crate) fn draw_into(
        &mut self,
        scene: &Scene,
        target: &metal::TextureRef,
        size: Size<DevicePixels>,
    ) -> Result<metal::CommandBuffer> {
        loop {
            let pool = self.instance_buffer_pool.clone();
            let mut instance_buffer = pool.lock().acquire(&self.device);
            match self.draw_primitives(scene, &mut instance_buffer, target, size) {
                Ok(command_buffer) => {
                    let instance_buffer = Cell::new(Some(instance_buffer));
                    let block = ConcreteBlock::new(move |_| {
                        if let Some(instance_buffer) = instance_buffer.take() {
                            pool.lock().release(instance_buffer);
                        }
                    });
                    command_buffer.add_completed_handler(&block.copy());
                    return Ok(command_buffer);
                }
                Err(err) => {
                    let mut pool = pool.lock();
                    let buffer_size = pool.buffer_size;
                    anyhow::ensure!(
                        buffer_size < 256 * 1024 * 1024,
                        "instance buffer size grew too large: {buffer_size} ({err})"
                    );
                    pool.reset(buffer_size * 2);
                }
            }
        }
    }

    /// Plays: the levels of what's under backdrops, then the frame's copy,
    /// made for the viewport.
    fn backdrop_levels(
        &mut self,
        viewport_size: Size<DevicePixels>,
    ) -> Option<Vec<metal::Texture>> {
        if viewport_size.width.0 <= 0 || viewport_size.height.0 <= 0 {
            return None;
        }
        if let Some((made_for, levels)) = &self.backdrop_levels
            && *made_for == viewport_size
        {
            return Some(levels.clone());
        }
        let texture = |width: u32, height: u32, format, usage| {
            let descriptor = metal::TextureDescriptor::new();
            descriptor.set_width(width as u64);
            descriptor.set_height(height as u64);
            descriptor.set_pixel_format(format);
            descriptor.set_storage_mode(metal::MTLStorageMode::Private);
            descriptor.set_usage(usage);
            self.device.new_texture(&descriptor)
        };
        let mut levels: Vec<metal::Texture> = (0..BACKDROP_LEVELS)
            .map(|level| {
                let (width, height) = backdrop_level_size(
                    viewport_size.width.0 as u32,
                    viewport_size.height.0 as u32,
                    level,
                );
                texture(
                    width,
                    height,
                    BACKDROP_LEVEL_FORMAT,
                    metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead,
                )
            })
            .collect();
        levels.push(texture(
            viewport_size.width.0 as u32,
            viewport_size.height.0 as u32,
            DRAWABLE_FORMAT,
            metal::MTLTextureUsage::ShaderRead,
        ));
        self.backdrop_levels = Some((viewport_size, levels.clone()));
        Some(levels)
    }

    /// Plays: copy what `target` has under `backdrops`, and halve it into
    /// the levels, each from the one before; hand them back, the copy last.
    fn halve_under_backdrops(
        &mut self,
        backdrops: &[Backdrop],
        target: &metal::TextureRef,
        viewport_size: Size<DevicePixels>,
        command_buffer: &metal::CommandBufferRef,
    ) -> Option<Vec<metal::Texture>> {
        let (width, height) = (viewport_size.width.0 as f32, viewport_size.height.0 as f32);
        let region = Backdrop::region(backdrops)?;
        let levels = self.backdrop_levels(viewport_size)?;

        // Backdrops read the copy where they draw, between its pixels.
        let copied = region.dilate(ScaledPixels(1.));
        let (left, top) = (
            copied.left().0.max(0.).floor(),
            copied.top().0.max(0.).floor(),
        );
        let (right, bottom) = (
            copied.right().0.min(width).ceil(),
            copied.bottom().0.min(height).ceil(),
        );
        if right > left && bottom > top {
            let origin = metal::MTLOrigin {
                x: left as u64,
                y: top as u64,
                z: 0,
            };
            let blit = command_buffer.new_blit_command_encoder();
            blit.copy_from_texture(
                target,
                0,
                0,
                origin,
                metal::MTLSize {
                    width: (right - left) as u64,
                    height: (bottom - top) as u64,
                    depth: 1,
                },
                &levels[BACKDROP_LEVELS],
                0,
                0,
                origin,
            );
            blit.end_encoding();
        }

        for (level, texture) in levels[..BACKDROP_LEVELS].iter().enumerate() {
            let region = backdrop_level_region(region, level, width, height);
            let (source, source_texel): (&metal::TextureRef, f32) = match level {
                0 => (target, 1.),
                _ => (&levels[level - 1], (1u32 << level) as f32),
            };
            let params = BackdropPassParams {
                region,
                texels: [
                    source_texel,
                    (2u32 << level) as f32,
                    texture.width() as f32,
                    texture.height() as f32,
                ],
            };

            let render_pass_descriptor = metal::RenderPassDescriptor::new();
            let color_attachment = render_pass_descriptor
                .color_attachments()
                .object_at(0)
                .unwrap();
            color_attachment.set_texture(Some(texture));
            color_attachment.set_load_action(metal::MTLLoadAction::Load);
            color_attachment.set_store_action(metal::MTLStoreAction::Store);
            let command_encoder = command_buffer.new_render_command_encoder(render_pass_descriptor);
            command_encoder.set_render_pipeline_state(&self.backdrop_pass_pipeline_state);
            command_encoder.set_vertex_buffer(
                BackdropPassInputIndex::Vertices as u64,
                Some(&self.unit_vertices),
                0,
            );
            command_encoder.set_vertex_bytes(
                BackdropPassInputIndex::Params as u64,
                mem::size_of_val(&params) as u64,
                &params as *const BackdropPassParams as *const _,
            );
            command_encoder.set_fragment_bytes(
                BackdropPassInputIndex::Params as u64,
                mem::size_of_val(&params) as u64,
                &params as *const BackdropPassParams as *const _,
            );
            command_encoder
                .set_fragment_texture(BackdropPassInputIndex::Source as u64, Some(source));
            command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
            command_encoder.end_encoding();
        }
        Some(levels)
    }

    /// Plays: draw `backdrops` from the levels of what's under them, and
    /// its copy.
    fn draw_backdrops(
        &self,
        backdrops: &[Backdrop],
        levels: &[metal::Texture],
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        if backdrops.is_empty() {
            return true;
        }
        align_offset(instance_offset);

        command_encoder.set_render_pipeline_state(&self.backdrops_pipeline_state);
        command_encoder.set_vertex_buffer(
            BackdropInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_buffer(
            BackdropInputIndex::Backdrops as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_fragment_buffer(
            BackdropInputIndex::Backdrops as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_vertex_bytes(
            BackdropInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );
        for (index, level) in levels.iter().enumerate() {
            command_encoder.set_fragment_texture(index as u64, Some(level));
        }

        let backdrop_bytes_len = mem::size_of_val(backdrops);
        let next_offset = *instance_offset + backdrop_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }
        unsafe {
            let buffer_contents =
                (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset);
            ptr::copy_nonoverlapping(
                backdrops.as_ptr() as *const u8,
                buffer_contents,
                backdrop_bytes_len,
            );
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            backdrops.len() as u64,
        );
        *instance_offset = next_offset;
        true
    }
}

/// Plays: the hole a video a layer of its own draws leaves where it shows.
fn video_hole(surface: &PaintSurface) -> Quad {
    Quad {
        order: surface.order,
        bounds: surface.bounds,
        content_mask: surface.content_mask.clone(),
        background: crate::black().into(),
        border_color: crate::Hsla::transparent_black(),
        corner_radii: Default::default(),
        border_widths: Default::default(),
        border_style: Default::default(),
        corner_smoothing: 0.,
        clip_shape: 0,
    }
}

/// Plays: what a video a layer of its own draws is drawn over where it
/// shows, if anything.
fn video_under(surface: &PaintSurface) -> Option<Quad> {
    let under = surface.video.as_ref()?.under?;
    Some(Quad {
        background: under,
        ..video_hole(surface)
    })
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
fn default_device() -> Option<metal::Device> {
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

/// Plays: the pipeline that halves what's under backdrops into a level,
/// replacing what was there.
fn build_backdrop_pass_pipeline_state(
    device: &metal::DeviceRef,
    library: &metal::LibraryRef,
) -> metal::RenderPipelineState {
    let vertex_fn = library
        .get_function("backdrop_pass_vertex", None)
        .expect("error locating vertex function");
    let fragment_fn = library
        .get_function("backdrop_pass_fragment", None)
        .expect("error locating fragment function");

    let descriptor = metal::RenderPipelineDescriptor::new();
    descriptor.set_label("backdrop_pass");
    descriptor.set_vertex_function(Some(vertex_fn.as_ref()));
    descriptor.set_fragment_function(Some(fragment_fn.as_ref()));
    let color_attachment = descriptor.color_attachments().object_at(0).unwrap();
    color_attachment.set_pixel_format(BACKDROP_LEVEL_FORMAT);
    color_attachment.set_blending_enabled(false);

    device
        .new_render_pipeline_state(&descriptor)
        .expect("could not create render pipeline state")
}

/// Plays: the pipeline that blurs what's drawn in a blur by a kernel,
/// replacing what was there.
fn build_blur_pass_pipeline_state(
    device: &metal::DeviceRef,
    library: &metal::LibraryRef,
) -> metal::RenderPipelineState {
    let vertex_fn = library
        .get_function("blur_pass_vertex", None)
        .expect("error locating vertex function");
    let fragment_fn = library
        .get_function("blur_pass_fragment", None)
        .expect("error locating fragment function");

    let descriptor = metal::RenderPipelineDescriptor::new();
    descriptor.set_label("blur_pass");
    descriptor.set_vertex_function(Some(vertex_fn.as_ref()));
    descriptor.set_fragment_function(Some(fragment_fn.as_ref()));
    let color_attachment = descriptor.color_attachments().object_at(0).unwrap();
    color_attachment.set_pixel_format(DRAWABLE_FORMAT);
    color_attachment.set_blending_enabled(false);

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
/// projections its sprites are drawn through.
#[derive(Clone, Copy)]
struct ClipShapesAt {
    shapes: u64,
    edges: u64,
    bands: u64,
    projections: u64,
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

/// Plays: see `Visualizer`.
#[repr(C)]
enum VisualizerInputIndex {
    Vertices = 0,
    Visualizers = 1,
    ViewportSize = 2,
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
}

#[repr(C)]
enum BackdropInputIndex {
    Vertices = 0,
    Backdrops = 1,
    ViewportSize = 2,
}

#[repr(C)]
enum BackdropPassInputIndex {
    Vertices = 0,
    Params = 1,
    Source = 2,
}

/// Plays: what a pass halving what's under backdrops makes, in the
/// viewport's pixels: `region` (origin and size), and `texels`, a texel of
/// the source and of the level it makes, then that level's size in texels.
#[repr(C)]
struct BackdropPassParams {
    region: [f32; 4],
    texels: [f32; 4],
}

/// Plays: see `BlurLayer`.
#[repr(C)]
enum BlurPassInputIndex {
    Vertices = 0,
    Params = 1,
    ViewportSize = 2,
    Source = 3,
}

#[repr(C)]
enum BlurLayInputIndex {
    Vertices = 0,
    Params = 1,
    ViewportSize = 2,
    Source = 3,
    ClipShapes = 4,
    ClipEdges = 5,
    ClipBands = 6,
}

/// Plays: a blur's kernel's weights, `BLUR_TAPS` and its middle, padded to
/// a multiple of four.
const BLUR_PASS_WEIGHTS: usize = 68;

/// Plays: what a blur's pass makes, in the viewport's pixels: its `region`
/// (left, top, right and bottom), nothing past which is read; how far
/// apart its taps are, across and down; how many each way of the middle;
/// and their weights from the middle out.
#[repr(C)]
struct BlurPassParams {
    region: [f32; 4],
    step: [f32; 2],
    taps: u32,
    pad: u32,
    weights: [f32; BLUR_PASS_WEIGHTS],
}

/// Plays: where a blur's laid, in the viewport's pixels (left, top, right
/// and bottom), and the clip shape it's laid within.
#[repr(C)]
struct BlurLayParams {
    region: [f32; 4],
    clip_shape: u32,
    pad: [u32; 3],
}

/// Plays: what a shape's pass grows, in the viewport's pixels: its
/// `region` (left, top, right and bottom), nothing past which is read, and
/// how far it grows it across and down.
#[repr(C)]
struct GrowPassParams {
    region: [f32; 4],
    grown: [f32; 2],
    pad: [f32; 2],
}

/// Plays: how quads and sprites are drawn: over what's drawn, as one
/// shape, the most of them and it kept, or cutting one out, taking away as
/// much of it as they cover.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Blending {
    Over,
    Most,
    Cut,
}

/// Plays: the pipelines that draw quads, glyphs and images as one shape,
/// and cutting one out, and the one that grows it, replacing what was
/// there.
struct ShapePipelineStates {
    most: [metal::RenderPipelineState; 3],
    cut: [metal::RenderPipelineState; 3],
    grow: metal::RenderPipelineState,
}

impl ShapePipelineStates {
    fn new(device: &metal::DeviceRef, library: &metal::LibraryRef) -> Self {
        const KINDS: [(&str, &str); 3] = [
            ("quad_vertex", "quad"),
            ("monochrome_sprite_vertex", "monochrome_sprite"),
            ("polychrome_sprite_vertex", "polychrome_sprite"),
        ];
        let pipeline = |label: &str, vertex: &str, fragment: &str, blending| {
            let vertex_fn = library
                .get_function(vertex, None)
                .expect("error locating vertex function");
            let fragment_fn = library
                .get_function(fragment, None)
                .expect("error locating fragment function");
            let descriptor = metal::RenderPipelineDescriptor::new();
            descriptor.set_label(label);
            descriptor.set_vertex_function(Some(vertex_fn.as_ref()));
            descriptor.set_fragment_function(Some(fragment_fn.as_ref()));
            let color_attachment = descriptor.color_attachments().object_at(0).unwrap();
            color_attachment.set_pixel_format(DRAWABLE_FORMAT);
            match blending {
                Blending::Over => color_attachment.set_blending_enabled(false),
                Blending::Most => {
                    color_attachment.set_blending_enabled(true);
                    color_attachment.set_rgb_blend_operation(metal::MTLBlendOperation::Max);
                    color_attachment.set_alpha_blend_operation(metal::MTLBlendOperation::Max);
                    color_attachment.set_source_rgb_blend_factor(metal::MTLBlendFactor::One);
                    color_attachment.set_source_alpha_blend_factor(metal::MTLBlendFactor::One);
                    color_attachment.set_destination_rgb_blend_factor(metal::MTLBlendFactor::One);
                    color_attachment.set_destination_alpha_blend_factor(metal::MTLBlendFactor::One);
                }
                Blending::Cut => {
                    color_attachment.set_blending_enabled(true);
                    color_attachment.set_rgb_blend_operation(metal::MTLBlendOperation::Add);
                    color_attachment.set_alpha_blend_operation(metal::MTLBlendOperation::Add);
                    color_attachment.set_source_rgb_blend_factor(metal::MTLBlendFactor::Zero);
                    color_attachment.set_source_alpha_blend_factor(metal::MTLBlendFactor::Zero);
                    color_attachment.set_destination_rgb_blend_factor(
                        metal::MTLBlendFactor::OneMinusSourceAlpha,
                    );
                    color_attachment.set_destination_alpha_blend_factor(
                        metal::MTLBlendFactor::OneMinusSourceAlpha,
                    );
                }
            }
            device
                .new_render_pipeline_state(&descriptor)
                .expect("could not create render pipeline state")
        };
        Self {
            most: KINDS.map(|(vertex, kind)| {
                let fragment = format!("{kind}_most_fragment");
                pipeline(&format!("{kind}_most"), vertex, &fragment, Blending::Most)
            }),
            cut: KINDS.map(|(vertex, kind)| {
                let fragment = format!("{kind}_fragment");
                pipeline(&format!("{kind}_cut"), vertex, &fragment, Blending::Cut)
            }),
            grow: pipeline(
                "grow_pass",
                "grow_pass_vertex",
                "grow_pass_fragment",
                Blending::Over,
            ),
        }
    }
}

/// Plays: a ProRes RAW frame, developed into a texture of its picture's
/// linear light, relative to SDR white.
struct Developed {
    /// The frame's, as its parameters say.
    id: u64,
    size: (u32, u32),
    texture: metal::Texture,
    /// Whether the frame being drawn draws it.
    drawn: bool,
}

/// Plays: a texture for a ProRes RAW picture of `size` to develop into.
fn developed_texture(device: &metal::Device, size: (u32, u32)) -> metal::Texture {
    let descriptor = metal::TextureDescriptor::new();
    descriptor.set_width(u64::from(size.0));
    descriptor.set_height(u64::from(size.1));
    descriptor.set_pixel_format(MTLPixelFormat::RGBA16Float);
    descriptor.set_storage_mode(metal::MTLStorageMode::Private);
    descriptor.set_usage(metal::MTLTextureUsage::ShaderRead | metal::MTLTextureUsage::ShaderWrite);
    device.new_texture(&descriptor)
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
}

/// Plays: whether a surface is HDR video, which comes as 10-bit YCbCr, or
/// as ProRes RAW's mosaic.
pub(crate) fn is_hdr(buffer: &CVPixelBuffer) -> bool {
    let format = buffer.get_pixel_format();
    format == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
        || format == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
        || raw_params(buffer).is_some()
}

/// Plays: how to develop a surface that's ProRes RAW's mosaic, which
/// `raw_develop` takes as it is: one plane of 16-bit samples, and
/// parameters of `RawParams`' size, the things that can be checked here.
fn raw_params(buffer: &CVPixelBuffer) -> Option<CFData> {
    if buffer.get_pixel_format() != kCVPixelFormatType_OneComponent16 || buffer.is_planar() {
        return None;
    }
    attached_data(buffer, RAW_ATTACHMENT)
        .filter(|data| data.len() == crate::RAW_PARAMS_SIZE as isize)
}

/// Plays: a Dolby Vision surface's reshaping, which `surface_dovi_fragment`
/// takes as it is. Checked against the size of `DoviParams`, the one thing
/// that can be checked here.
fn dolby_vision_params(buffer: &CVPixelBuffer) -> Option<CFData> {
    attached_data(buffer, DOLBY_VISION_ATTACHMENT)
        .filter(|data| data.len() == DOVI_PARAMS_SIZE as isize)
}

/// Plays: the bytes Plays attached to a surface as `key`.
fn attached_data(buffer: &CVPixelBuffer, key: &'static str) -> Option<CFData> {
    let key = CFString::from_static_string(key);
    let value = unsafe {
        CVBufferGetAttachment(
            buffer.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            ptr::null_mut(),
        )
    };
    if value.is_null() {
        return None;
    }
    Some(unsafe { CFData::wrap_under_get_rule(value as CFDataRef) })
}

/// Plays: the gamma a surface is drawn with, which Plays attaches to it.
fn surface_gamma(buffer: &CVPixelBuffer) -> f32 {
    attached_number(buffer, GAMMA_ATTACHMENT).unwrap_or(1.)
}

/// Plays: a positive number Plays attached to a surface as `key`.
fn attached_number(buffer: &CVPixelBuffer, key: &'static str) -> Option<f32> {
    let key = CFString::from_static_string(key);
    let value = unsafe {
        CVBufferGetAttachment(
            buffer.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            ptr::null_mut(),
        )
    };
    if value.is_null() {
        return None;
    }
    let number = unsafe { CFNumber::wrap_under_get_rule(value as CFNumberRef) };
    number
        .to_f32()
        .filter(|number| number.is_finite() && *number > 0.)
}

/// Plays: the size of `DoviParams` in shaders.metal: six rows of matrices,
/// then three curves of three `float4`s and eight pieces of seven.
const DOVI_PARAMS_SIZE: usize = 16 * (6 + 3 * (3 + 8 * 7));

/// Plays: how `surface_hdr_fragment` turns an HDR surface into light, read
/// from the color tags on its pixel buffer. Matches `HdrSurfaceParams` in
/// shaders.metal.
#[repr(C)]
struct HdrSurfaceParams {
    /// Columns of a matrix from 16-bit texture samples (y, cb, cr, 1) to
    /// nonlinear R'G'B' in 0..1.
    ycbcr_to_rgb: [[f32; 4]; 4],
    /// Columns of a matrix from the video's linear RGB to BT.709/sRGB's.
    to_srgb_primaries: [[f32; 4]; 4],
    /// 1 for PQ, 2 for HLG, 0 for anything else (taken as BT.1886 SDR).
    transfer: u32,
    /// The screen's EDR headroom, bent by the surface's gamma: what tone
    /// mapping fits light under, which gamma then takes to the screen's.
    edr_headroom: f32,
    /// The brightest the video gets, in nits; 0 when it isn't known.
    peak_nits: f32,
    /// HDR10+'s curve for the scene fitted under the headroom, its degree 0
    /// without one (`SceneCurve::shader_params`).
    scene_curve: [f32; SCENE_CURVE_FLOATS],
    /// Dolby Vision's curve for the shot fitted under the headroom, its
    /// first float 0 without one (`ShotCurve::shader_params`).
    shot_curve: [f32; SHOT_CURVE_PARAMS],
    /// Plays' curve fitted under the headroom, which tone maps by neither
    /// (`ToneCurve::shader_params`).
    tone_curve: [f32; TONE_CURVE_PARAMS],
    _padding: f32,
}

impl HdrSurfaceParams {
    fn new(buffer: &CVPixelBuffer, edr_headroom: f32) -> Self {
        // ITU-T H.273 code points.
        let matrix = code_point(buffer, unsafe { kCVImageBufferYCbCrMatrixKey }, |s| unsafe {
            CVYCbCrMatrixGetIntegerCodePointForString(s)
        });
        let primaries =
            code_point(buffer, unsafe { kCVImageBufferColorPrimariesKey }, |s| unsafe {
                CVColorPrimariesGetIntegerCodePointForString(s)
            });
        let transfer =
            code_point(buffer, unsafe { kCVImageBufferTransferFunctionKey }, |s| unsafe {
                CVTransferFunctionGetIntegerCodePointForString(s)
            });
        let (kr, kb) = match matrix {
            Some(1) => (0.2126, 0.0722),
            Some(5) | Some(6) => (0.299, 0.114),
            _ => (0.2627, 0.0593),
        };
        let full_range =
            buffer.get_pixel_format() == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
        let headroom = bent_headroom(edr_headroom, surface_gamma(buffer));
        let scene_curve = attached_data(buffer, SCENE_CURVE_ATTACHMENT)
            .and_then(|data| SceneCurve::from_bytes(&data))
            .map_or([0.; SCENE_CURVE_FLOATS], |curve| {
                curve.shader_params(headroom * REFERENCE_WHITE_NITS)
            });
        // Dolby's trims are graded with SDR white at 100 nits.
        let shot_curve = attached_data(buffer, SHOT_CURVE_ATTACHMENT)
            .and_then(|data| ShotCurve::from_bytes(&data))
            .map_or([0.; SHOT_CURVE_PARAMS], |curve| {
                curve.shader_params(headroom * GRADED_WHITE_NITS)
            });
        let peak_nits = attached_number(buffer, PEAK_ATTACHMENT);
        let tone_curve = attached_number(buffer, TONE_CURVE_ATTACHMENT)
            .and_then(|number| ToneCurve::from_number(number as u8))
            .unwrap_or_default()
            .shader_params(headroom, peak_nits);
        let identity = [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ];
        Self {
            ycbcr_to_rgb: ycbcr_to_rgb(kr, kb, full_range),
            to_srgb_primaries: match primaries {
                Some(1) => identity,
                Some(12) => P3_TO_SRGB,
                _ => BT2020_TO_SRGB,
            },
            transfer: match transfer {
                Some(16) => 1,
                Some(18) => 2,
                _ => 0,
            },
            edr_headroom: headroom,
            peak_nits: peak_nits.unwrap_or(0.),
            scene_curve,
            shot_curve,
            tone_curve,
            _padding: 0.,
        }
    }
}

/// Plays: HDR reference white (BT.2408), in nits, shown as SDR white.
const REFERENCE_WHITE_NITS: f32 = 203.;

/// Plays: the headroom HDR is tone mapped under, for `gamma`, which bends
/// the encoded signal (`signal^(1/gamma)`), to take it to the screen's
/// `headroom`: that headroom encoded as extended sRGB, to the power of
/// gamma, and decoded again.
fn bent_headroom(headroom: f32, gamma: f32) -> f32 {
    if gamma == 1. {
        return headroom;
    }
    let encoded = (1.055 * headroom.powf(1. / 2.4) - 0.055).powf(gamma);
    ((encoded + 0.055) / 1.055).powf(2.4)
}

/// Plays: linear BT.2020 RGB to linear sRGB RGB, as matrix columns.
const BT2020_TO_SRGB: [[f32; 4]; 4] = [
    [1.660_491, -0.124_550, -0.018_151, 0.],
    [-0.587_641, 1.132_900, -0.100_579, 0.],
    [-0.072_850, -0.008_349, 1.118_730, 0.],
    [0., 0., 0., 1.],
];

/// Plays: linear Display P3 RGB to linear sRGB RGB, as matrix columns.
const P3_TO_SRGB: [[f32; 4]; 4] = [
    [1.224_940, -0.042_057, -0.019_638, 0.],
    [-0.224_940, 1.042_057, -0.078_636, 0.],
    [0., 0., 1.098_274, 0.],
    [0., 0., 0., 1.],
];

/// Plays: a pixel buffer's color tag as an ITU-T H.273 code point.
fn code_point(
    buffer: &CVPixelBuffer,
    key: CFStringRef,
    to_code_point: impl Fn(CFStringRef) -> i32,
) -> Option<i32> {
    let value = unsafe {
        CVBufferGetAttachment(buffer.as_concrete_TypeRef(), key, ptr::null_mut())
    };
    (!value.is_null()).then(|| to_code_point(value as CFStringRef))
}

/// Plays: the matrix from 10-bit YCbCr, read as 16-bit unorm samples (the 10
/// bits are the top ones), to nonlinear R'G'B', for the given luma weights.
fn ycbcr_to_rgb(kr: f32, kb: f32, full_range: bool) -> [[f32; 4]; 4] {
    let kg = 1. - kr - kb;
    // A 16-bit sample of 10-bit code c reads as c * 64 / 65535.
    let to_code = 65535. / 64.;
    let (y_scale, y_offset, c_scale, c_offset) = if full_range {
        (to_code / 1023., 0., to_code / 1023., -512. / 1023.)
    } else {
        (to_code / 876., -64. / 876., to_code / 896., -512. / 896.)
    };
    let cb = [0., -2. * kb * (1. - kb) / kg, 2. * (1. - kb)];
    let cr = [2. * (1. - kr), -2. * kr * (1. - kr) / kg, 0.];
    let offset = |i: usize| y_offset + c_offset * (cb[i] + cr[i]);
    [
        [y_scale, y_scale, y_scale, 0.],
        [cb[0] * c_scale, cb[1] * c_scale, cb[2] * c_scale, 0.],
        [cr[0] * c_scale, cr[1] * c_scale, cr[2] * c_scale, 0.],
        [offset(0), offset(1), offset(2), 1.],
    ]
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

/// Plays: draws scenes into a texture, with no window: what an
/// `OffscreenRenderer` draws with on macOS.
pub(crate) struct MetalOffscreen {
    renderer: MetalRenderer,
    /// What it draws into, made again for each size.
    target: Option<metal::Texture>,
}

// SAFETY: the renderer's Metal objects are Send; its CoreVideo texture
// cache, the one part that isn't, is a CoreFoundation object, which may be
// released on any thread, and which it uses only to draw surfaces, which a
// `ScenePainter` doesn't paint.
unsafe impl Send for MetalOffscreen {}

impl MetalOffscreen {
    pub(crate) fn new() -> Result<Self> {
        let device = default_device().ok_or_else(|| anyhow::anyhow!("no graphics device"))?;
        let pool = Arc::new(Mutex::new(InstanceBufferPool::default()));
        Ok(Self {
            renderer: MetalRenderer::with_device(pool, device, None),
            target: None,
        })
    }

    pub(crate) fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.renderer.sprite_atlas.clone()
    }

    pub(crate) fn device(&self) -> &metal::DeviceRef {
        &self.renderer.device
    }

    /// What it last drew into, if it has.
    pub(crate) fn target(&self) -> Option<&metal::TextureRef> {
        self.target.as_deref()
    }

    /// Draw `scene` into a texture `size` big, cleared first.
    pub(crate) fn render(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<()> {
        let (width, height) = (size.width.0, size.height.0);
        anyhow::ensure!(width > 0 && height > 0, "nothing to draw into");
        let target = match &self.target {
            Some(target) if (target.width(), target.height()) == (width as u64, height as u64) => {
                target.clone()
            }
            _ => {
                let descriptor = metal::TextureDescriptor::new();
                descriptor.set_width(width as u64);
                descriptor.set_height(height as u64);
                descriptor.set_pixel_format(DRAWABLE_FORMAT);
                descriptor.set_storage_mode(metal::MTLStorageMode::Managed);
                descriptor.set_usage(
                    metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead,
                );
                let target = self.renderer.device.new_texture(&descriptor);
                self.renderer.update_path_intermediate_textures(size);
                self.target = Some(target.clone());
                target
            }
        };
        let pool = self.renderer.instance_buffer_pool.clone();
        loop {
            let mut instance_buffer = pool.lock().acquire(&self.renderer.device);
            match self
                .renderer
                .draw_primitives(scene, &mut instance_buffer, &target, size)
            {
                Ok(command_buffer) => {
                    let blit = command_buffer.new_blit_command_encoder();
                    blit.synchronize_resource(&target);
                    blit.end_encoding();
                    command_buffer.commit();
                    command_buffer.wait_until_completed();
                    pool.lock().release(instance_buffer);
                    return Ok(());
                }
                Err(err) => {
                    let mut pool = pool.lock();
                    let buffer_size = pool.buffer_size;
                    anyhow::ensure!(
                        buffer_size < 256 * 1024 * 1024,
                        "instance buffer size grew too large: {buffer_size} ({err})"
                    );
                    pool.reset(buffer_size * 2);
                }
            }
        }
    }

    /// What it last drew, row by row, each pixel's channels as half floats.
    pub(crate) fn read(&self, halves: &mut Vec<u16>) {
        halves.clear();
        let Some(target) = &self.target else {
            return;
        };
        let (width, height) = (target.width() as usize, target.height() as usize);
        halves.resize(width * height * 4, 0);
        target.get_bytes(
            halves.as_mut_ptr() as *mut c_void,
            (width * 8) as u64,
            metal::MTLRegion::new_2d(0, 0, width as u64, height as u64),
            0,
        );
    }
}

/// Plays: draws `quads` (each its bounds and color), then `visualizers`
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
#[cfg(any(test, feature = "test-support"))]
pub fn render_offscreen(
    size: Size<DevicePixels>,
    quads: &[(Bounds<crate::Pixels>, crate::Background)],
    visualizers: &[(
        Bounds<crate::Pixels>,
        crate::VisualizerShader,
        crate::Hsla,
    )],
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
                projection_pad: 0,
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
        let (kind, params) = shader.encode(1.);
        scene.insert_primitive(Visualizer {
            order: 0,
            kind,
            bounds: bounds.scale(1.),
            content_mask: content_mask.scale(1.),
            color: *color,
            params,
        });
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

/// Plays: draws surfaces as windows draw video, with the renderer windows
/// use but off screen, on a screen of a given EDR headroom, at a scale of
/// 1, frame after frame, and reads back the pixels each made as
/// `render_offscreen` does.
#[cfg(any(test, feature = "test-support"))]
pub struct OffscreenSurfaces {
    renderer: MetalRenderer,
    size: Size<DevicePixels>,
}

#[cfg(any(test, feature = "test-support"))]
impl OffscreenSurfaces {
    /// To draw `size` pixels on a screen whose EDR headroom is
    /// `edr_headroom`.
    pub fn new(size: Size<DevicePixels>, edr_headroom: f32) -> Self {
        let mut renderer = MetalRenderer::new(Arc::new(Mutex::new(InstanceBufferPool::default())));
        renderer.edr_headroom = edr_headroom;
        Self { renderer, size }
    }

    /// `surfaces` (each its bounds and pixel buffer) drawn, the pixels read
    /// back.
    pub fn draw(&mut self, surfaces: &[(Bounds<crate::Pixels>, CVPixelBuffer)]) -> Vec<[f32; 4]> {
        self.draw_upscaled(surfaces, crate::Upscaling::Smooth)
    }

    /// `draw`, each surface scaled up as `upscaling` says.
    pub fn draw_upscaled(
        &mut self,
        surfaces: &[(Bounds<crate::Pixels>, CVPixelBuffer)],
        upscaling: crate::Upscaling,
    ) -> Vec<[f32; 4]> {
        let viewport = Bounds::new(
            point(crate::px(0.), crate::px(0.)),
            self.size.map(|v| crate::px(v.0 as f32)),
        );
        let content_mask = ContentMask { bounds: viewport };
        let mut scene = Scene::default();
        for (bounds, image_buffer) in surfaces {
            scene.insert_primitive(PaintSurface {
                order: 0,
                bounds: bounds.scale(1.),
                content_mask: content_mask.scale(1.),
                image_buffer: image_buffer.clone(),
                content: ContentTransform::IDENTITY,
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

/// Plays: draws `surfaces` as `OffscreenSurfaces` does, once.
#[cfg(any(test, feature = "test-support"))]
pub fn render_offscreen_surfaces(
    size: Size<DevicePixels>,
    surfaces: &[(Bounds<crate::Pixels>, CVPixelBuffer)],
    edr_headroom: f32,
) -> Vec<[f32; 4]> {
    OffscreenSurfaces::new(size, edr_headroom).draw(surfaces)
}

/// Plays: `scene` drawn by `renderer` off screen, its `size` pixels read
/// back row by row as the drawable has them, unmultiplied.
#[cfg(any(test, feature = "test-support"))]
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

/// Plays: a tile of `renderer`'s atlas `size` big, all white: an image's,
/// or a glyph's mask; the `at`th of its kind. A `ramp` fades in from none
/// at its left texels to all at its right ones.
#[cfg(any(test, feature = "test-support"))]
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Plays: a screen letting the drawables `free` names go, one an ask,
    /// holding asks until then.
    fn screen() -> (mpsc::Sender<u32>, DrawableAsker<u32>) {
        let (free, freed) = mpsc::channel();
        let freed = Mutex::new(freed);
        (free, DrawableAsker::new(move || freed.lock().recv().ok()))
    }

    /// Plays: the next drawable, waiting out frames that are late.
    fn answered(drawables: &mut DrawableAsker<u32>) -> Option<u32> {
        let given_up = Instant::now() + Duration::from_secs(1);
        loop {
            if let Ok(drawable) = drawables.next() {
                return drawable;
            }
            assert!(Instant::now() < given_up, "no drawable");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Plays: while the screen takes no frames, a frame waits for a
    /// drawable no longer than `DRAWABLE_WAIT`, and those after it not at
    /// all, until one comes.
    #[test]
    fn frames_are_late_rather_than_wait_for_the_screen() {
        let (free, mut drawables) = screen();
        free.send(1).unwrap();
        assert_eq!(drawables.next().ok(), Some(Some(1)));

        let asked = Instant::now();
        assert!(drawables.next().is_err());
        let waited = asked.elapsed();
        assert!(waited >= DRAWABLE_WAIT && waited < DRAWABLE_WAIT * 4);
        let asked = Instant::now();
        assert!(drawables.next().is_err());
        assert!(asked.elapsed() < DRAWABLE_WAIT / 2);
    }

    /// Plays: a drawable that comes after its frame was left out is let
    /// go, and the next frame gets one of its own.
    #[test]
    fn a_drawable_for_a_frame_left_out_is_let_go() {
        let (free, mut drawables) = screen();
        assert!(drawables.next().is_err());
        free.send(1).unwrap();
        free.send(2).unwrap();
        assert_eq!(answered(&mut drawables), Some(2));
    }

    /// Plays: the thread asking ends with the renderer.
    #[test]
    fn asking_ends_with_the_renderer() {
        let (free, drawables) = screen();
        drop(drawables);
        let given_up = Instant::now() + Duration::from_secs(1);
        while free.send(0).is_ok() {
            assert!(Instant::now() < given_up, "still asking");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
