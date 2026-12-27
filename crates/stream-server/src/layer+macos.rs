//! The subtitle layer on the GPU, with Metal.
//!
//! A typesetter renders text, and a pass converts it to the colors of the
//! frames. Another pass draws the images of bitmap subtitles, and scales them
//! as the CPU does. The layer is then blended into the pixel buffer that goes
//! to VideoToolbox.
//!
//! A draw waits until the GPU is done. A blend only starts, and the caller
//! waits for it later (`Blend`). The conversion pass can also blend the layer
//! itself (`Over`).

use std::sync::Arc;

use core_foundation::base::TCFType;
use core_video::metal_texture::{CVMetalTexture, CVMetalTextureGetTexture};
use core_video::pixel_buffer::{
    CVPixelBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
};
use core_video::pixel_buffer_pool::CVPixelBufferPool;
use ffmpeg::format::Pixel;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use metal::foreign_types::ForeignTypeRef;
use metal::{
    Buffer, CommandBuffer, CommandBufferRef, CommandQueue, CommandQueueRef, CompileOptions,
    ComputeCommandEncoderRef, ComputePipelineState, Device, DeviceRef, MTLCommandBufferStatus,
    MTLPixelFormat, MTLRegion, MTLResourceOptions, MTLSize, MTLStorageMode, MTLTextureUsage,
    Texture, TextureDescriptor, TextureRef,
};

use super::{Drawn, Text};
use crate::overlay::{Coding, Image, Placed, Taps, Transfer, placed};
use crate::{Error, Textures};

/// Threads a group, each way.
const GROUP: u64 = 16;

/// Frames in IOSurface pixel buffers, as VideoToolbox takes them and Metal
/// reads and writes them: from a pool, of one format and size, each back
/// in it once it's let go of.
pub(crate) struct Frames {
    pool: CVPixelBufferPool,
    ten_bit: bool,
}

impl Frames {
    /// Creates a pool for NV12 or P010 frames of a size in pixels, in limited
    /// range.
    ///
    /// # Errors
    ///
    /// Returns an error for another format, or if the pool cannot be created.
    pub fn new(format: Pixel, (width, height): (u32, u32)) -> Result<Self, Error> {
        let (code, ten_bit) = match format {
            Pixel::NV12 => (kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, false),
            Pixel::P010LE => (kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange, true),
            _ => return Err(Error::Encode(format!("no pixel buffers of {format:?}"))),
        };
        let pool = filters::pixel_buffer_pool((code, width as usize, height as usize))
            .map_err(Error::Encode)?;
        Ok(Self { pool, ten_bit })
    }

    /// Returns `true` if the frames are P010, and `false` if they are NV12.
    pub fn ten_bit(&self) -> bool {
        self.ten_bit
    }

    /// Returns a free pixel buffer from the pool.
    ///
    /// # Errors
    ///
    /// Returns an error if Core Video cannot supply a buffer.
    pub fn get(&self) -> Result<CVPixelBuffer, Error> {
        self.pool
            .create_pixel_buffer()
            .map_err(|status| Error::Encode(format!("no pixel buffer (error {status})")))
    }

    /// Copies a pixel buffer of the pool into a frame of the same format and
    /// size.
    ///
    /// # Errors
    ///
    /// Returns an error if the buffer cannot be read, or if the frame does not
    /// match it.
    #[cfg(test)]
    pub fn read(&self, buffer: &CVPixelBuffer, frame: &mut frame::Video) -> Result<(), Error> {
        copy(buffer, self.ten_bit, |plane, row, bytes| {
            let (data, stride) = ffmpeg_safe::plane_mut(frame, plane)?;
            let to = data.get_mut(row * stride..)?.get_mut(..bytes.len())?;
            to.copy_from_slice(bytes);
            Some(())
        })
    }

    /// Copies a frame into a pixel buffer from the pool.
    ///
    /// The frame must have the format and the size of the pool.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no buffer, or if the frame does not match
    /// it.
    pub fn copied(&self, frame: &frame::Video) -> Result<CVPixelBuffer, Error> {
        let buffer = self.get()?;
        copy(&buffer, self.ten_bit, |plane, row, bytes| {
            let (data, stride) = ffmpeg_safe::plane(frame, plane)?;
            let from = data.get(row * stride..)?.get(..bytes.len())?;
            bytes.copy_from_slice(from);
            Some(())
        })?;
        Ok(buffer)
    }
}

/// Each row of `buffer`'s two planes, as many of its bytes as hold samples,
/// handed to `row` with its plane and index, `buffer` locked meanwhile;
/// an error if `row` gives `None`.
fn copy(
    buffer: &CVPixelBuffer,
    ten_bit: bool,
    mut row: impl FnMut(usize, usize, &mut [u8]) -> Option<()>,
) -> Result<(), Error> {
    if buffer.lock_base_address(0) != 0 {
        return Err(Error::Encode("a pixel buffer couldn't be locked".into()));
    }
    let mut copied = Some(());
    'planes: for plane in 0..2 {
        // Luma's a sample a pixel, chroma's two; P010's two bytes each.
        let bytes = buffer.get_width_of_plane(plane) * (plane + 1) * (usize::from(ten_bit) + 1);
        let stride = buffer.get_bytes_per_row_of_plane(plane);
        // SAFETY: the buffer is locked, and its plane holds its rows,
        // `stride` bytes apart, each `bytes` long at least.
        let base = unsafe { buffer.get_base_address_of_plane(plane) }.cast::<u8>();
        if base.is_null() || bytes > stride {
            copied = None;
            break;
        }
        for at in 0..buffer.get_height_of_plane(plane) {
            // SAFETY: as above, row `at` of the plane, borrowed while the
            // buffer is locked and nothing else holds it.
            let line = unsafe { std::slice::from_raw_parts_mut(base.add(at * stride), bytes) };
            copied = row(plane, at, line);
            if copied.is_none() {
                break 'planes;
            }
        }
    }
    buffer.unlock_base_address(0);
    copied.ok_or_else(|| Error::Encode("a frame and its pixel buffer don't match".into()))
}

/// A cast's subtitles drawn on the GPU into a layer of its frames, to blend
/// into each.
pub(crate) struct Layer {
    size: (u32, u32),
    /// Where it goes in the frames: their top left corner, or the picture's
    /// where it's fitted in them, bars around it.
    at: (u32, u32),
    /// Made when first drawn into.
    gpu: Option<Gpu>,
    /// Whether the GPU couldn't be had, so nothing's drawn.
    no_gpu: bool,
    drawn: Option<Drawn>,
    /// Whether what's drawn shows over the next frame.
    shows: bool,
    /// How many times it's been drawn into.
    #[cfg(test)]
    pub draws: usize,
}

impl Layer {
    /// Creates an empty layer for frames of a size in pixels.
    pub fn new(size: (u32, u32)) -> Self {
        Self::over([0, 0, size.0, size.1])
    }

    /// Creates an empty layer over a part of the frames.
    ///
    /// The values are the left, top, width and height of the part in pixels.
    /// The left and the top must be even.
    pub fn over([left, top, width, height]: [u32; 4]) -> Self {
        Self {
            size: (width, height),
            at: (left, top),
            gpu: None,
            no_gpu: false,
            drawn: None,
            shows: false,
            #[cfg(test)]
            draws: 0,
        }
    }

    /// Returns the width and height of the layer in pixels.
    pub fn size(&self) -> (usize, usize) {
        (self.size.0 as usize, self.size.1 as usize)
    }

    /// Hides the layer in the next frame.
    pub fn clear(&mut self) {
        self.shows = false;
    }

    /// Shows the layer in the next frame if it holds `drawn`, and hides it
    /// otherwise.
    ///
    /// Returns `true` if the layer shows. If it returns `false`, draw the new
    /// content.
    pub fn show(&mut self, drawn: &Drawn) -> bool {
        self.shows = self.drawn.as_ref().is_some_and(|held| held.is(drawn));
        self.shows
    }

    /// Returns `true` if the layer shows in the next frame.
    pub fn shows(&self) -> bool {
        self.shows
    }

    /// Draws the images of a bitmap subtitle, and shows the layer in the next
    /// frame.
    ///
    /// `placement` has the size of the canvas of the images. It also has the
    /// left and the width of the canvas, as fractions of the layer width. If
    /// the GPU cannot draw them, the layer stays hidden.
    pub fn draw_images(
        &mut self,
        drawn: Drawn,
        images: &[Image],
        placement: ((u32, u32), [f64; 2]),
        coding: &Coding,
    ) {
        let size = self.size();
        self.drawing(drawn, |gpu| gpu.images(images, placement, size, coding));
    }

    /// Draws text, and shows the layer in the next frame.
    ///
    /// If the GPU cannot draw the text, the layer stays hidden.
    pub fn draw_text(&mut self, text: Text, coding: &Coding) {
        let size = self.size;
        let drawn = Drawn::Text(Arc::clone(&text.showing));
        self.drawing(drawn, |gpu| gpu.text(text, size, coding));
    }

    /// Draw `drawn` with `draw`, after which it shows, if it was drawn.
    fn drawing(&mut self, drawn: Drawn, draw: impl FnOnce(&mut Gpu) -> Result<(), String>) {
        self.drawn = None;
        self.shows = false;
        #[cfg(test)]
        {
            self.draws += 1;
        }
        if self.gpu.is_none() && !self.no_gpu {
            match Gpu::new(self.size) {
                Ok(gpu) => self.gpu = Some(gpu),
                Err(err) => {
                    log::warn!("a cast's subtitles can't be drawn: {err}");
                    self.no_gpu = true;
                }
            }
        }
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        match draw(gpu) {
            Ok(()) => {
                self.drawn = Some(drawn);
                self.shows = true;
            }
            Err(err) => log::warn!("a cast's subtitles weren't drawn: {err}"),
        }
    }

    /// Returns the layer for a pass that blends it itself.
    ///
    /// Returns `None` if the layer does not show, or if it is empty.
    pub fn shown(&self) -> Option<Over<'_>> {
        let gpu = self.gpu.as_ref().filter(|_| self.shows)?;
        let [left, top, right, bottom] = gpu.drawn?;
        let (x, y) = self.at;
        Some(Over {
            texture: &gpu.layer,
            queue: &gpu.queue,
            device: &gpu.device,
            at: self.at,
            drawn: [left + x, top + y, right + x, bottom + y],
        })
    }

    /// Starts to blend the layer into a pixel buffer.
    ///
    /// `ten_bit` tells if the buffer is P010, and not NV12. Returns `None` if
    /// the layer is empty.
    ///
    /// # Errors
    ///
    /// Returns an error if nothing was drawn before, or if a texture cannot be
    /// created.
    pub fn blend(&self, frame: &CVPixelBuffer, ten_bit: bool) -> Result<Option<Blend>, String> {
        let gpu = self.gpu.as_ref().ok_or("nothing's drawn")?;
        gpu.blend(frame, ten_bit, (self.size, self.at))
    }

    /// Blends the layer into a frame through a pixel buffer, for tests.
    ///
    /// # Errors
    ///
    /// Returns an error if a copy or the blend fails.
    #[cfg(test)]
    pub fn blend_into(&self, frame: &mut frame::Video) -> Result<(), Error> {
        if !self.shows {
            return Ok(());
        }
        let frames = Frames::new(frame.format(), (frame.width(), frame.height()))?;
        let buffer = frames.copied(frame)?;
        if let Some(blend) = self
            .blend(&buffer, frames.ten_bit())
            .map_err(Error::Encode)?
        {
            blend.done().map_err(Error::Encode)?;
        }
        frames.read(&buffer, frame)
    }
}

/// What shows over a frame, for a pass of its own to blend in: the layer
/// (`Gpu`'s), on its device, and the queue its draws run on, which the
/// pass runs on so the next draw waits for it.
pub(crate) struct Over<'a> {
    pub texture: &'a TextureRef,
    pub queue: &'a CommandQueueRef,
    pub device: &'a DeviceRef,
    /// Its top left in the frame, even.
    pub at: (u32, u32),
    /// The bounds of what's drawn in the frame: its left, top, right and
    /// bottom.
    pub drawn: [u32; 4],
}

/// The layer being blended into a frame's pixel buffer on the GPU, which
/// holds the textures of its planes.
#[must_use = "a blend is waited for with `done`"]
pub(crate) struct Blend {
    commands: CommandBuffer,
    planes: [CVMetalTexture; 2],
    textures: Textures,
}

impl Blend {
    /// Waits until the blend is complete.
    ///
    /// # Errors
    ///
    /// Returns an error if the GPU reports that the blend failed.
    pub fn done(self) -> Result<(), String> {
        let done = finished(&self.commands);
        drop(self.planes);
        self.textures.flush();
        done
    }
}

/// How the frames code color, as `layer.metal`'s `Coding` takes it.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Colors {
    kr: f32,
    kb: f32,
    transfer: u32,
}

impl Colors {
    fn of(coding: &Coding) -> Self {
        Self {
            kr: coding.kr,
            kb: coding.kb,
            transfer: match coding.transfer {
                Transfer::Sdr => 0,
                Transfer::Pq => 1,
                Transfer::Hlg => 2,
            },
        }
    }
}

/// One of an image's pixels a frame's pixel takes, and its weight.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Tap {
    source: u32,
    weight: f32,
}

/// Where an image goes, as `layer.metal`'s `Placed` takes it.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Place {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    across: u32,
    down: u32,
}

/// A frame's limited-range levels, as `layer.metal`'s `Levels` takes them:
/// `blend`'s, for 8 bits or 10; the layer's size, the first of its chroma
/// samples blended, and where it goes in the frame.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Levels {
    black: f32,
    luma: f32,
    middle: f32,
    chroma: f32,
    most: f32,
    shift: u32,
    width: u32,
    height: u32,
    left: u32,
    top: u32,
    across: u32,
    down: u32,
}

impl Levels {
    fn of(
        ten_bit: bool,
        ((width, height), (across, down)): ((u32, u32), (u32, u32)),
        (left, top): (u32, u32),
    ) -> Self {
        let unit = if ten_bit { 4.0 } else { 1.0 };
        Self {
            black: 16.0 * unit,
            luma: 219.0 * unit,
            middle: 128.0 * unit,
            chroma: 224.0 * unit,
            most: if ten_bit { 1023.0 } else { 255.0 },
            shift: if ten_bit { 6 } else { 0 },
            width,
            height,
            left,
            top,
            across,
            down,
        }
    }
}

/// The bounds of nothing drawn: the least x and y drawn, and one past the
/// most, as `layer.metal`'s `widen` widens them.
const NOTHING: [u32; 4] = [u32::MAX, u32::MAX, 0, 0];

/// An image's indices, colors and taps, and where it goes, on the GPU.
struct Uploaded {
    indices: Texture,
    colors: Buffer,
    columns: Buffer,
    rows: Buffer,
    place: Place,
}

/// The GPU: the passes' pipelines, made once, and the layer.
struct Gpu {
    device: Device,
    queue: CommandQueue,
    clear: ComputePipelineState,
    text: ComputePipelineState,
    image: ComputePipelineState,
    blend: ComputePipelineState,
    textures: Textures,
    /// What's drawn: each pixel's luma, blue and red differences,
    /// premultiplied, and opacity.
    layer: Texture,
    /// The bounds of what a pass draws, as it finds them.
    bounds: Buffer,
    /// Those of what's drawn, if anything is.
    drawn: Option<[u32; 4]>,
}

impl Gpu {
    /// For frames `size` big.
    fn new((width, height): (u32, u32)) -> Result<Self, String> {
        let device = default_device().ok_or("there's no GPU")?;
        let options = CompileOptions::new();
        // As the CPU's math does it.
        options.set_fast_math_enabled(false);
        let library = device
            .new_library_with_source(
                &::hdr::shaders::metal(include_str!("layer.metal")),
                &options,
            )
            .map_err(|err| format!("the layer's shader didn't compile: {err}"))?;
        let pipeline = |name: &str| {
            let function = library
                .get_function(name, None)
                .map_err(|err| format!("the layer's shader has no {name}: {err}"))?;
            device
                .new_compute_pipeline_state_with_function(&function)
                .map_err(|err| format!("{name} can't run: {err}"))
        };
        let textures = Textures::new(&device)
            .map_err(|status| format!("no texture cache (error {status})"))?;
        let descriptor = TextureDescriptor::new();
        descriptor.set_pixel_format(MTLPixelFormat::RGBA32Float);
        descriptor.set_width(width.into());
        descriptor.set_height(height.into());
        descriptor.set_storage_mode(MTLStorageMode::Private);
        descriptor.set_usage(MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite);
        let layer = device.new_texture(&descriptor);
        let bounds = device.new_buffer_with_data(
            NOTHING.as_ptr().cast(),
            size_of_val(&NOTHING) as u64,
            MTLResourceOptions::StorageModeShared,
        );
        Ok(Self {
            queue: device.new_command_queue(),
            clear: pipeline("clear")?,
            text: pipeline("text")?,
            image: pipeline("image")?,
            blend: pipeline("blend")?,
            textures,
            layer,
            bounds,
            drawn: None,
            device,
        })
    }

    /// Run a pass drawing into the layer with `encode`, which hands it
    /// `bounds` where it says: the bounds of what it drew, if anything.
    fn draw(
        &self,
        encode: impl FnOnce(&ComputeCommandEncoderRef),
    ) -> Result<Option<[u32; 4]>, String> {
        let bounds = self.bounds.contents().cast::<[u32; 4]>();
        // SAFETY: the buffer holds bounds, shared with the GPU, which isn't
        // running a pass.
        unsafe { bounds.write(NOTHING) };
        self.run(encode)?;
        // SAFETY: as above, the pass done.
        let [left, top, right, bottom] = unsafe { bounds.read() };
        Ok((left < right && top < bottom).then_some([left, top, right, bottom]))
    }

    /// Draw `images` into the layer, cleared first, in frames of `size`.
    fn images(
        &mut self,
        images: &[Image],
        placement: ((u32, u32), [f64; 2]),
        size: (usize, usize),
        coding: &Coding,
    ) -> Result<(), String> {
        self.drawn = None;
        let uploaded: Vec<_> = images
            .iter()
            .filter_map(|image| Some(self.upload(image, placed(image, placement, size)?, coding)))
            .collect();
        self.drawn = self.draw(|encoder| {
            encoder.set_texture(0, Some(&self.layer));
            dispatch(
                encoder,
                &self.clear,
                (self.layer.width(), self.layer.height()),
            );
            for image in &uploaded {
                encoder.set_texture(0, Some(&image.indices));
                encoder.set_texture(1, Some(&self.layer));
                encoder.set_buffer(0, Some(&image.colors), 0);
                encoder.set_buffer(1, Some(&image.columns), 0);
                encoder.set_buffer(2, Some(&image.rows), 0);
                set_bytes(encoder, 3, &image.place);
                encoder.set_buffer(4, Some(&self.bounds), 0);
                let threads = (image.place.width.into(), image.place.height.into());
                dispatch(encoder, &self.image, threads);
            }
        })?;
        Ok(())
    }

    /// `image`, as `placed` puts it, on the GPU: its indices, its colors
    /// in the frames', `coding`, and its taps.
    fn upload(&self, image: &Image, placed: Placed, coding: &Coding) -> Uploaded {
        let descriptor = TextureDescriptor::new();
        descriptor.set_pixel_format(MTLPixelFormat::R8Uint);
        descriptor.set_width(image.width as u64);
        descriptor.set_height(image.height as u64);
        descriptor.set_storage_mode(MTLStorageMode::Shared);
        descriptor.set_usage(MTLTextureUsage::ShaderRead);
        let indices = self.device.new_texture(&descriptor);
        let region = MTLRegion::new_2d(0, 0, image.width as u64, image.height as u64);
        indices.replace_region(region, 0, image.indices.as_ptr().cast(), image.width as u64);
        let buffer = |bytes: &[u8]| {
            self.device.new_buffer_with_data(
                bytes.as_ptr().cast(),
                bytes.len() as u64,
                MTLResourceOptions::StorageModeShared,
            )
        };
        let taps = |taps: &Taps| -> Vec<Tap> {
            taps.taps
                .iter()
                .map(|&(source, weight)| Tap {
                    source: source as u32,
                    weight,
                })
                .collect()
        };
        let place = Place {
            left: placed.left as u32,
            top: placed.top as u32,
            width: placed.columns.len() as u32,
            height: placed.rows.len() as u32,
            across: placed.columns.count as u32,
            down: placed.rows.count as u32,
        };
        Uploaded {
            indices,
            colors: buffer(bytemuck::cast_slice(&image.colors(coding))),
            columns: buffer(bytemuck::cast_slice(&taps(&placed.columns))),
            rows: buffer(bytemuck::cast_slice(&taps(&placed.rows))),
            place,
        }
    }

    /// Draw `text` into the layer, rendered by its typesetter, in frames
    /// of `size`.
    fn text(&mut self, text: Text, size: (u32, u32), coding: &Coding) -> Result<(), String> {
        self.drawn = None;
        let drawn = text.typeset.render(&text.showing, size)?;
        if drawn.device().registry_id() != self.device.registry_id() {
            return Err("the text was rendered on another GPU".to_owned());
        }
        let colors = Colors::of(coding);
        let bounds = self.draw(|encoder| {
            encoder.set_texture(0, Some(drawn));
            encoder.set_texture(1, Some(&self.layer));
            set_bytes(encoder, 0, &colors);
            encoder.set_buffer(1, Some(&self.bounds), 0);
            dispatch(
                encoder,
                &self.text,
                (self.layer.width(), self.layer.height()),
            );
        })?;
        self.drawn = bounds;
        Ok(())
    }

    /// Start blending the layer into `frame`'s pixels, in place, where
    /// something's drawn: a layer `size` big, `at` its left and top, even,
    /// in the frame, P010 if `ten_bit`, else NV12.
    fn blend(
        &self,
        frame: &CVPixelBuffer,
        ten_bit: bool,
        (size, at): ((u32, u32), (u32, u32)),
    ) -> Result<Option<Blend>, String> {
        let Some([left, top, right, bottom]) = self.drawn else {
            return Ok(None);
        };
        let formats = if ten_bit {
            [MTLPixelFormat::R16Uint, MTLPixelFormat::RG16Uint]
        } else {
            [MTLPixelFormat::R8Uint, MTLPixelFormat::RG8Uint]
        };
        let planes = [
            self.textures.of(frame, Some(0), formats[0])?,
            self.textures.of(frame, Some(1), formats[1])?,
        ];
        // The chroma samples covering what's drawn.
        let first = (left / 2, top / 2);
        let levels = Levels::of(ten_bit, (size, at), first);
        let commands = self.start(|encoder| {
            for (plane, texture) in planes.iter().enumerate() {
                // SAFETY: the texture lives while the blend does, past the
                // pass.
                let texture = unsafe {
                    TextureRef::from_ptr(
                        CVMetalTextureGetTexture(texture.as_concrete_TypeRef()).cast(),
                    )
                };
                // Read through one binding, written through another.
                encoder.set_texture(plane as u64, Some(texture));
                encoder.set_texture(plane as u64 + 2, Some(texture));
            }
            encoder.set_texture(4, Some(&self.layer));
            set_bytes(encoder, 0, &levels);
            let threads = (
                (right.div_ceil(2) - first.0).into(),
                (bottom.div_ceil(2) - first.1).into(),
            );
            dispatch(encoder, &self.blend, threads);
        });
        Ok(Some(Blend {
            commands,
            planes,
            textures: self.textures.clone(),
        }))
    }

    /// Encode a pass with `encode`, run it, and wait for it.
    fn run(&self, encode: impl FnOnce(&ComputeCommandEncoderRef)) -> Result<(), String> {
        finished(&self.start(encode))
    }

    /// Encode a pass with `encode`, and start it.
    fn start(&self, encode: impl FnOnce(&ComputeCommandEncoderRef)) -> CommandBuffer {
        let commands = self.queue.new_command_buffer().to_owned();
        let encoder = commands.new_compute_command_encoder();
        encode(encoder);
        encoder.end_encoding();
        commands.commit();
        commands
    }
}

/// The GPU windows draw with, which the app's typesetter renders text
/// with: on an Intel Mac, a low-power integrated one, and on Apple
/// silicon the one there is.
fn default_device() -> Option<Device> {
    let mut devices = Device::all();
    devices.sort_by_key(|device| (device.is_removable(), device.is_low_power()));
    devices.pop()
}

/// Wait for `commands`' pass, and whether it went through.
fn finished(commands: &CommandBufferRef) -> Result<(), String> {
    commands.wait_until_completed();
    match commands.status() {
        MTLCommandBufferStatus::Completed => Ok(()),
        status => Err(format!("the GPU's pass failed ({status:?})")),
    }
}

/// Run `pipeline` over `threads` across and down, just those: the last
/// groups cut short, as every Apple GPU runs them.
fn dispatch(
    encoder: &ComputeCommandEncoderRef,
    pipeline: &ComputePipelineState,
    (across, down): (u64, u64),
) {
    encoder.set_compute_pipeline_state(pipeline);
    let threads = MTLSize::new(across, down, 1);
    encoder.dispatch_threads(threads, MTLSize::new(GROUP, GROUP, 1));
}

/// Hand the pass `value`'s bytes at buffer `index`.
fn set_bytes<T: bytemuck::Pod>(encoder: &ComputeCommandEncoderRef, index: u64, value: &T) {
    let bytes = bytemuck::bytes_of(value);
    encoder.set_bytes(index, bytes.len() as u64, bytes.as_ptr().cast());
}

#[cfg(test)]
#[path = "tests/layer+macos.rs"]
mod tests;
