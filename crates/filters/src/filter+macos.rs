//! Runs the filters with Metal.
//!
//! The shaders are in `filter.metal`. Frames of VideoToolbox stay in GPU
//! memory. Their results go into pixel buffers of the same format, which come
//! from a pool. Frames in main memory are copied to textures and back.

use std::ffi::c_void;
use std::ptr;

use core_foundation::base::{CFRelease, CFRetain, CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_video::metal_texture::{CVMetalTexture, CVMetalTextureGetTexture, CVMetalTextureKeys};
use core_video::metal_texture_cache::CVMetalTextureCache;
use core_video::pixel_buffer::{CVPixelBuffer, CVPixelBufferKeys, CVPixelBufferRef};
use core_video::pixel_buffer_pool::CVPixelBufferPool;
use ffmpeg_next::{ffi, frame};
use metal::foreign_types::ForeignTypeRef;
use metal::{
    CommandQueue, CompileOptions, ComputeCommandEncoderRef, ComputePipelineState, Device,
    MTLCommandBufferStatus, MTLPixelFormat, MTLRegion, MTLSize, MTLStorageMode, MTLTextureUsage,
    Texture, TextureDescriptor, TextureRef,
};

use crate::layout::{self, Layout, Plane};
use crate::{Bands, Deband, Deblock, Edges};

/// Threads a group, each way.
const GROUP: u64 = 16;

/// The pixel buffers taken as they are: two planes, luma and both chroma
/// interleaved, 4:2:0, 4:2:2 or 4:4:4, in either range; each code with the
/// bits its values have, and how far up two bytes they sit (none for a
/// byte's).
const FORMATS: [(&[u8; 4], u32, u32); 14] = [
    (b"420v", 8, 0),
    (b"420f", 8, 0),
    (b"422v", 8, 0),
    (b"422f", 8, 0),
    (b"444v", 8, 0),
    (b"444f", 8, 0),
    (b"x420", 10, 6),
    (b"xf20", 10, 6),
    (b"x422", 10, 6),
    (b"xf22", 10, 6),
    (b"x444", 10, 6),
    (b"xf44", 10, 6),
    (b"sv22", 16, 0),
    (b"sv44", 16, 0),
];

/// A plane's size, as the shaders take it.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Size {
    width: i32,
    height: i32,
    shift: u32,
}

impl Size {
    fn of(plane: &Plane) -> Self {
        Self {
            width: plane.width as i32,
            height: plane.height as i32,
            shift: plane.shift,
        }
    }
}

/// The field a frame's made of, as `deinterlace` takes it.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Field {
    keep: i32,
    second: i32,
}

/// Whether `frame`'s planes are taken where they are, on the GPU: those
/// VideoToolbox decoded into a pixel buffer of a format in `FORMATS`.
pub(crate) fn takes(frame: &frame::Video) -> bool {
    pixel_buffer(frame).is_some_and(|buffer| buffer_layout(&buffer).is_some())
}

/// Returns the pixel buffer of a frame that VideoToolbox decoded, or `None`
/// for all other frames.
///
/// The result keeps the pixel buffer alive, even after the frame is dropped.
pub fn pixel_buffer(frame: &frame::Video) -> Option<CVPixelBuffer> {
    // SAFETY: reading fields of a valid frame, the format as the number it
    // is. A VideoToolbox frame's fourth data pointer is its pixel buffer,
    // which the frame keeps alive: retained for the wrapper.
    unsafe {
        let raw = frame.as_ptr();
        let buffer = (*raw).data[3] as CVPixelBufferRef;
        ((*raw).format == ffi::AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX as i32 && !buffer.is_null())
            .then(|| CVPixelBuffer::wrap_under_get_rule(buffer))
    }
}

/// Returns the layout of a pixel buffer, or `None` if the filters do not
/// support its format.
///
/// The supported formats have one plane for luma and one for chroma, with 8,
/// 10 or 16 bits per sample. The chroma can be 4:2:0, 4:2:2 or 4:4:4.
pub fn buffer_layout(buffer: &CVPixelBuffer) -> Option<Layout> {
    let code = buffer.get_pixel_format();
    let &(_, bits, shift) = FORMATS
        .iter()
        .find(|(fourcc, ..)| u32::from_be_bytes(**fourcc) == code)?;
    if buffer.get_plane_count() != 2 {
        return None;
    }
    let bytes = if bits > 8 { 2 } else { 1 };
    let planes = (0..2)
        .map(|index| Plane {
            width: buffer.get_width_of_plane(index) as u32,
            height: buffer.get_height_of_plane(index) as u32,
            channels: index as u32 + 1,
            bytes,
            bits,
            shift,
            chroma: index == 1,
        })
        .collect();
    Some(Layout { planes })
}

/// The textures a plane's samples go in.
fn texture_format(plane: &Plane) -> MTLPixelFormat {
    match (plane.channels, plane.bytes) {
        (1, 1) => MTLPixelFormat::R8Uint,
        (2, 1) => MTLPixelFormat::RG8Uint,
        (1, _) => MTLPixelFormat::R16Uint,
        _ => MTLPixelFormat::RG16Uint,
    }
}

/// A frame's planes on the GPU, as textures.
pub(crate) struct Planes {
    textures: Vec<Texture>,
    layout: Layout,
    /// The pixel buffer they're of, held with the cache's textures of it,
    /// or none, for textures of their own.
    buffer: Option<(CVPixelBuffer, Vec<CVMetalTexture>)>,
}

impl Planes {
    /// Returns the layout of the planes.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }
}

/// Pixel buffers like those a stream's frames come in, for the frames
/// made of them.
struct Pool {
    pool: CVPixelBufferPool,
    key: (u32, usize, usize),
}

/// The pipelines, made once, and what they work in.
pub(crate) struct Gpu {
    queue: CommandQueue,
    deinterlace: ComputePipelineState,
    columns: ComputePipelineState,
    rows: ComputePipelineState,
    deband: ComputePipelineState,
    cache: CVMetalTextureCache,
    /// Textures of pixel buffers read and written.
    usage: CFDictionary<CFString, CFType>,
    pool: Option<Pool>,
    /// What a plane's columns are deblocked into, before its rows are.
    scratch: Vec<Texture>,
    device: Device,
}

impl Gpu {
    /// Prepares the shaders. Returns an error if there is no GPU or if it
    /// cannot run them.
    pub fn new() -> Result<Self, String> {
        let device = default_device().ok_or("there's no GPU")?;
        let options = CompileOptions::new();
        options.set_fast_math_enabled(false);
        let library = device
            .new_library_with_source(include_str!("filter.metal"), &options)
            .map_err(|err| format!("the filters' shader didn't compile: {err}"))?;
        let pipeline = |name: &str| {
            let function = library
                .get_function(name, None)
                .map_err(|err| format!("the filters' shader has no {name}: {err}"))?;
            device
                .new_compute_pipeline_state_with_function(&function)
                .map_err(|err| format!("{name} can't run: {err}"))
        };
        let cache = CVMetalTextureCache::new(None, device.clone(), None)
            .map_err(|status| format!("no texture cache (error {status})"))?;
        let usage = (MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite).bits();
        let usage = CFDictionary::from_CFType_pairs(&[(
            CFString::from(CVMetalTextureKeys::Usage),
            CFNumber::from(usage as i64).as_CFType(),
        )]);
        Ok(Self {
            queue: device.new_command_queue(),
            deinterlace: pipeline("deinterlace")?,
            columns: pipeline("deblock_columns")?,
            rows: pipeline("deblock_rows")?,
            deband: pipeline("deband")?,
            cache,
            usage,
            pool: None,
            scratch: Vec::new(),
            device,
        })
    }

    /// Makes the planes of a frame available to the GPU, and deblocks them if
    /// `deblock` is not `Off`.
    pub fn planes(&mut self, frame: &frame::Video, deblock: Deblock) -> Result<Planes, String> {
        let planes = match pixel_buffer(frame) {
            Some(buffer) => self.of_buffer(buffer)?,
            None => self.uploaded(frame)?,
        };
        if deblock == Deblock::Off {
            return Ok(planes);
        }
        self.deblocked(&planes, deblock)
    }

    /// Returns the two deinterlaced fields of a frame, in the order in which
    /// they are shown.
    ///
    /// `around` contains the previous frame, the frame itself and the next
    /// frame. `top_first` is whether the top field is shown first.
    pub fn fields(&mut self, around: [&Planes; 3], top_first: bool) -> Result<[Planes; 2], String> {
        let [before, now, after] = around;
        let made = [self.like(now)?, self.like(now)?];
        self.run(|encoder| {
            encoder.set_compute_pipeline_state(&self.deinterlace);
            for (index, field) in made.iter().enumerate() {
                let second = index == 1;
                let field_of = Field {
                    keep: i32::from(top_first == second),
                    second: i32::from(second),
                };
                for (at, plane) in now.layout.planes.iter().enumerate() {
                    encoder.set_texture(0, Some(&before.textures[at]));
                    encoder.set_texture(1, Some(&now.textures[at]));
                    encoder.set_texture(2, Some(&after.textures[at]));
                    encoder.set_texture(3, Some(&field.textures[at]));
                    set_bytes(encoder, 0, &Size::of(plane));
                    set_bytes(encoder, 1, &field_of);
                    dispatch(encoder, plane);
                }
            }
        })?;
        Ok(made)
    }

    /// Returns the planes debanded with the strength `deband`.
    pub fn debanded(&mut self, planes: &Planes, deband: Deband) -> Result<Planes, String> {
        let made = self.like(planes)?;
        self.run(|encoder| {
            encoder.set_compute_pipeline_state(&self.deband);
            for (at, plane) in planes.layout.planes.iter().enumerate() {
                let Some(bands) = Bands::of(deband, plane.bits) else {
                    continue;
                };
                encoder.set_texture(0, Some(&planes.textures[at]));
                encoder.set_texture(1, Some(&made.textures[at]));
                set_bytes(encoder, 0, &Size::of(plane));
                set_bytes(encoder, 1, &bands);
                dispatch(encoder, plane);
            }
        })?;
        Ok(made)
    }

    /// Converts the planes to a frame with the format, the size and the
    /// properties of `like`.
    pub fn frame(&mut self, planes: &Planes, like: &frame::Video) -> Result<frame::Video, String> {
        if let Some((buffer, _)) = &planes.buffer {
            return wrapped(like, buffer);
        }
        let mut made = layout::like(like).ok_or("no frame to copy a filtered one into")?;
        for (index, (texture, plane)) in planes
            .textures
            .iter()
            .zip(&planes.layout.planes)
            .enumerate()
        {
            let (data, stride) = ffmpeg_safe::plane_mut(&mut made, index)
                .ok_or("a frame's plane couldn't be had")?;
            if data.len() < (plane.height as usize - 1) * stride + plane.row_bytes() {
                return Err("a frame's plane is smaller than its picture".into());
            }
            texture.get_bytes(
                data.as_mut_ptr().cast::<c_void>(),
                stride as u64,
                region(plane),
                0,
            );
        }
        Ok(made)
    }

    /// The planes of `buffer`, a VideoToolbox frame's, as they are.
    fn of_buffer(&self, buffer: CVPixelBuffer) -> Result<Planes, String> {
        let layout = buffer_layout(&buffer).ok_or("a pixel buffer of a format not filtered")?;
        let mut held = Vec::new();
        let mut textures = Vec::new();
        for (index, plane) in layout.planes.iter().enumerate() {
            let texture = self
                .cache
                .create_texture_from_image(
                    buffer.as_concrete_TypeRef(),
                    Some(&self.usage),
                    texture_format(plane),
                    plane.width as usize,
                    plane.height as usize,
                    index,
                )
                .map_err(|status| format!("no texture of a pixel buffer (error {status})"))?;
            // SAFETY: the texture of the cache's texture, retained for the
            // planes, which hold that too while they're used.
            let metal = unsafe {
                TextureRef::from_ptr(CVMetalTextureGetTexture(texture.as_concrete_TypeRef()).cast())
            };
            textures.push(metal.to_owned());
            held.push(texture);
        }
        Ok(Planes {
            textures,
            layout,
            buffer: Some((buffer, held)),
        })
    }

    /// The planes of `frame`, in memory, copied into textures.
    fn uploaded(&self, frame: &frame::Video) -> Result<Planes, String> {
        let layout = Layout::of(frame)
            .ok_or_else(|| format!("frames of {:?} aren't filtered", frame.format()))?;
        let mut textures = Vec::new();
        for (index, plane) in layout.planes.iter().enumerate() {
            let (data, stride) =
                ffmpeg_safe::plane(frame, index).ok_or("a frame's plane couldn't be read")?;
            if data.len() < (plane.height as usize - 1) * stride + plane.row_bytes() {
                return Err("a frame's plane is smaller than its picture".into());
            }
            let texture = self.texture(plane, MTLStorageMode::Shared);
            texture.replace_region(
                region(plane),
                0,
                data.as_ptr().cast::<c_void>(),
                stride as u64,
            );
            textures.push(texture);
        }
        Ok(Planes {
            textures,
            layout,
            buffer: None,
        })
    }

    /// A texture for `plane`'s samples, stored as `storage` says.
    fn texture(&self, plane: &Plane, storage: MTLStorageMode) -> Texture {
        let descriptor = TextureDescriptor::new();
        descriptor.set_pixel_format(texture_format(plane));
        descriptor.set_width(plane.width.into());
        descriptor.set_height(plane.height.into());
        descriptor.set_storage_mode(storage);
        descriptor.set_usage(MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite);
        self.device.new_texture(&descriptor)
    }

    /// Planes like `planes`, to write: of a pixel buffer like theirs, or
    /// textures of their own.
    fn like(&mut self, planes: &Planes) -> Result<Planes, String> {
        let Some((buffer, _)) = &planes.buffer else {
            let textures = (planes.layout.planes.iter())
                .map(|plane| self.texture(plane, MTLStorageMode::Shared))
                .collect();
            return Ok(Planes {
                textures,
                layout: planes.layout.clone(),
                buffer: None,
            });
        };
        let key = (
            buffer.get_pixel_format(),
            buffer.get_width(),
            buffer.get_height(),
        );
        if self.pool.as_ref().is_none_or(|pool| pool.key != key) {
            self.pool = Some(Pool {
                pool: pixel_buffer_pool(key)?,
                key,
            });
        }
        let pool = self.pool.as_ref().expect("made above");
        let made = pool
            .pool
            .create_pixel_buffer()
            .map_err(|status| format!("no pixel buffer (error {status})"))?;
        self.of_buffer(made)
    }

    /// `planes` deblocked as `deblock` says, into planes like them.
    fn deblocked(&mut self, planes: &Planes, deblock: Deblock) -> Result<Planes, String> {
        let made = self.like(planes)?;
        let scratch: Vec<_> = (planes.layout.planes.iter().enumerate())
            .map(|(index, plane)| self.scratch(index, plane))
            .collect();
        self.run(|encoder| {
            for (at, plane) in planes.layout.planes.iter().enumerate() {
                let Some(edges) = Edges::of(deblock, plane.bits, plane.chroma) else {
                    continue;
                };
                for (pipeline, from, into) in [
                    (&self.columns, &planes.textures[at], &scratch[at]),
                    (&self.rows, &scratch[at], &made.textures[at]),
                ] {
                    encoder.set_compute_pipeline_state(pipeline);
                    encoder.set_texture(0, Some(from));
                    encoder.set_texture(1, Some(into));
                    set_bytes(encoder, 0, &Size::of(plane));
                    set_bytes(encoder, 1, &edges);
                    dispatch(encoder, plane);
                }
            }
        })?;
        Ok(made)
    }

    /// The texture plane `index`'s columns are deblocked into, made again
    /// where a plane of another size or format comes.
    fn scratch(&mut self, index: usize, plane: &Plane) -> Texture {
        let fits = |texture: &Texture| {
            texture.width() == u64::from(plane.width)
                && texture.height() == u64::from(plane.height)
                && texture.pixel_format() == texture_format(plane)
        };
        match self.scratch.get(index) {
            Some(texture) if fits(texture) => texture.clone(),
            _ => {
                let texture = self.texture(plane, MTLStorageMode::Private);
                if index < self.scratch.len() {
                    self.scratch[index] = texture.clone();
                } else {
                    self.scratch.push(texture.clone());
                }
                texture
            }
        }
    }

    /// Run the passes `encode` encodes, in order, and wait for them.
    fn run(&self, encode: impl FnOnce(&ComputeCommandEncoderRef)) -> Result<(), String> {
        let commands = self.queue.new_command_buffer();
        let encoder = commands.new_compute_command_encoder();
        encode(encoder);
        encoder.end_encoding();
        commands.commit();
        commands.wait_until_completed();
        let status = commands.status();
        self.cache.flush(0);
        if status == MTLCommandBufferStatus::Completed {
            Ok(())
        } else {
            Err(format!(
                "the GPU's filter passes didn't finish ({status:?})"
            ))
        }
    }
}

/// The GPU gpui draws with: a low-power integrated one on an Intel Mac.
fn default_device() -> Option<Device> {
    let mut devices = Device::all();
    devices.sort_by_key(|device| (device.is_removable(), device.is_low_power()));
    devices.pop()
}

/// The whole of `plane`.
fn region(plane: &Plane) -> MTLRegion {
    MTLRegion::new_2d(0, 0, plane.width.into(), plane.height.into())
}

/// Run `encoder`'s pipeline for each of `plane`'s pixels.
fn dispatch(encoder: &ComputeCommandEncoderRef, plane: &Plane) {
    let threads = MTLSize::new(plane.width.into(), plane.height.into(), 1);
    encoder.dispatch_threads(threads, MTLSize::new(GROUP, GROUP, 1));
}

/// Hand the pass `value`'s bytes at buffer `index`.
fn set_bytes<T: bytemuck::Pod>(encoder: &ComputeCommandEncoderRef, index: u64, value: &T) {
    let bytes = bytemuck::bytes_of(value);
    encoder.set_bytes(index, bytes.len() as u64, bytes.as_ptr().cast());
}

/// Creates a pool of pixel buffers that Metal can read and write.
///
/// The argument contains the format, the width and the height. The format is a
/// four-character code as a number, for example from
/// `CVPixelBuffer::get_pixel_format`.
///
/// # Errors
///
/// Returns an error if Core Video cannot create the pool.
pub fn pixel_buffer_pool(
    (format, width, height): (u32, usize, usize),
) -> Result<CVPixelBufferPool, String> {
    let number = |n: i64| CFNumber::from(n).as_CFType();
    let no_properties = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[]);
    let attributes = CFDictionary::from_CFType_pairs(&[
        (
            CFString::from(CVPixelBufferKeys::PixelFormatType),
            number(format.into()),
        ),
        (
            CFString::from(CVPixelBufferKeys::Width),
            number(width as i64),
        ),
        (
            CFString::from(CVPixelBufferKeys::Height),
            number(height as i64),
        ),
        (
            CFString::from(CVPixelBufferKeys::IOSurfaceProperties),
            no_properties.as_CFType(),
        ),
        (
            CFString::from(CVPixelBufferKeys::MetalCompatibility),
            CFBoolean::true_value().as_CFType(),
        ),
    ]);
    CVPixelBufferPool::new(None, Some(&attributes))
        .map_err(|status| format!("no pixel buffer pool (error {status})"))
}

/// `buffer` as a VideoToolbox frame like `like`: its properties, and the
/// hardware frames it's of, as decoders' frames are.
fn wrapped(like: &frame::Video, buffer: &CVPixelBuffer) -> Result<frame::Video, String> {
    let mut wrapped = frame::Video::empty();
    // SAFETY: both frames are valid. The wrapped frame holds a reference
    // to the pixel buffer of its own, let go of when FFmpeg frees it, and
    // one to `like`'s hardware frames, if it has any.
    unsafe {
        let raw = wrapped.as_mut_ptr();
        if ffi::av_frame_copy_props(raw, like.as_ptr()) < 0 {
            return Err("a frame's properties weren't copied".into());
        }
        (*raw).format = ffi::AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX as i32;
        (*raw).width = like.width() as i32;
        (*raw).height = like.height() as i32;
        let pixels = buffer.as_concrete_TypeRef();
        CFRetain(pixels.cast());
        (*raw).buf[0] = ffi::av_buffer_create(pixels.cast(), 1, Some(release), ptr::null_mut(), 0);
        if (*raw).buf[0].is_null() {
            CFRelease(pixels.cast());
            return Err("a pixel buffer couldn't be wrapped".into());
        }
        (*raw).data[3] = pixels.cast();
        let frames = (*like.as_ptr()).hw_frames_ctx;
        if !frames.is_null() {
            (*raw).hw_frames_ctx = ffi::av_buffer_ref(frames);
        }
    }
    Ok(wrapped)
}

/// Let go of a wrapped frame's pixel buffer.
unsafe extern "C" fn release(_: *mut c_void, pixels: *mut u8) {
    // SAFETY: `wrapped` retained it for the frame, now freed.
    unsafe { CFRelease(pixels.cast_const().cast()) };
}

#[cfg(test)]
#[path = "tests/filter+macos.rs"]
mod tests;
