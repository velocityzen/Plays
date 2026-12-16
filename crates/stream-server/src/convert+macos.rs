//! The pass on Metal: a frame's planes read as textures, from the pixel
//! buffer VideoToolbox decoded it into, or copied from memory; the
//! frame made written into a pixel buffer VideoToolbox encodes from. Its
//! device is the one gpui draws with, which the subtitles' layer is drawn
//! on too, so the pass reads the layer as it is. A pass blending the
//! layer in runs on the layer's queue, so the layer's next draw waits for
//! it.

use core_foundation::base::TCFType;
use core_video::metal_texture::{CVMetalTexture, CVMetalTextureGetTexture};
use core_video::pixel_buffer::CVPixelBuffer;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use filters::{Layout, Plane};
use metal::foreign_types::ForeignTypeRef;
use metal::{
    CommandBuffer, CommandQueue, CompileOptions, ComputePipelineState, Device,
    MTLCommandBufferStatus, MTLPixelFormat, MTLRegion, MTLSize, MTLStorageMode, MTLTextureUsage,
    Texture, TextureDescriptor, TextureRef,
};

use super::{Convert, Source, Tone};
use crate::Textures;
use crate::layer::Over;

/// Threads a group, each way.
const GROUP: u64 = 16;

/// A frame's planes, as the pass reads them: where a frame from
/// VideoToolbox is, or a frame in memory and how its planes lie.
pub(crate) enum Planes<'a> {
    Buffer(&'a CVPixelBuffer),
    Memory(&'a frame::Video, &'a Layout),
}

/// The GPU's pass, made once for a cast.
pub(crate) struct Gpu {
    device: Device,
    queue: CommandQueue,
    pipeline: ComputePipelineState,
    textures: Textures,
    /// A frame in memory's planes, copied: kept for the next, of the same
    /// layout.
    uploads: Vec<(Plane, Texture)>,
    /// Bound for a plane or a layer there isn't.
    none: Texture,
    no_layer: Texture,
    /// Passes from now on fail as they start (`start`), or once they're
    /// done (`done`).
    #[cfg(test)]
    pub fails: Option<Failing>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failing {
    Start,
    Done,
}

impl Gpu {
    /// On the GPU gpui draws with, if there is one and the pass compiles
    /// for it.
    pub fn new() -> Result<Self, String> {
        let mut devices = Device::all();
        // gpui's: a low-power integrated one on an Intel Mac.
        devices.sort_by_key(|device| (device.is_removable(), device.is_low_power()));
        let device = devices.pop().ok_or("there's no GPU")?;
        let options = CompileOptions::new();
        // As the CPU's math does it.
        options.set_fast_math_enabled(false);
        let library = device
            .new_library_with_source(
                &::hdr::shaders::metal(include_str!("convert.metal")),
                &options,
            )
            .map_err(|err| format!("the conversion's shader didn't compile: {err}"))?;
        let function = library
            .get_function("convert", None)
            .map_err(|err| format!("the conversion's shader has no convert: {err}"))?;
        let pipeline = device
            .new_compute_pipeline_state_with_function(&function)
            .map_err(|err| format!("the conversion can't run: {err}"))?;
        let textures = Textures::new(&device)
            .map_err(|status| format!("no texture cache (error {status})"))?;
        let blank = |format| {
            let descriptor = TextureDescriptor::new();
            descriptor.set_pixel_format(format);
            descriptor.set_width(1);
            descriptor.set_height(1);
            descriptor.set_storage_mode(MTLStorageMode::Private);
            descriptor.set_usage(MTLTextureUsage::ShaderRead);
            device.new_texture(&descriptor)
        };
        Ok(Self {
            queue: device.new_command_queue(),
            pipeline,
            textures,
            uploads: Vec::new(),
            none: blank(MTLPixelFormat::R8Unorm),
            no_layer: blank(MTLPixelFormat::RGBA32Float),
            device,
            #[cfg(test)]
            fails: None,
        })
    }

    /// Whether `layer` is drawn on its device, so the pass can blend it.
    pub fn reads(&self, layer: &Over) -> bool {
        layer.device.registry_id() == self.device.registry_id()
    }

    /// Start converting `planes`, `source`'s, into `out`, a pixel buffer of
    /// P010 if `ten_bit`, else NV12, as `convert` and `tone` say, with
    /// Dolby Vision's reshaping, `dovi`; `layer` blended in, if it shows
    /// and the pass reads it. A frame in memory must not be converted
    /// while the last is.
    pub fn start(
        &mut self,
        planes: Planes,
        source: &Source,
        (convert, tone, dovi): (&Convert, &Tone, &[u8]),
        out: &CVPixelBuffer,
        ten_bit: bool,
        layer: Option<&Over>,
    ) -> Result<Running, String> {
        #[cfg(test)]
        if self.fails == Some(Failing::Start) {
            return Err("the pass was made to fail".into());
        }
        let mut held = Vec::new();
        let inputs: Vec<Texture> = match planes {
            Planes::Buffer(buffer) => {
                let formats = formats(source);
                let mut textures = Vec::new();
                for (plane, format) in formats.into_iter().enumerate() {
                    let texture = self.buffer_texture(buffer, plane, format)?;
                    textures.push(texture_of(&texture).to_owned());
                    held.push(texture);
                }
                textures
            }
            Planes::Memory(frame, layout) => self.uploaded(frame, layout)?,
        };
        let outputs = if ten_bit {
            [MTLPixelFormat::R16Uint, MTLPixelFormat::RG16Uint]
        } else {
            [MTLPixelFormat::R8Uint, MTLPixelFormat::RG8Uint]
        };
        for (plane, format) in outputs.into_iter().enumerate() {
            held.push(self.buffer_texture(out, plane, format)?);
        }
        let mut convert = *convert;
        let layer = layer.filter(|layer| self.reads(layer));
        if let Some(layer) = layer {
            convert.blending(layer.at, layer.drawn);
        }
        let queue = layer.map_or(&*self.queue, |layer| layer.queue);
        let commands = queue.new_command_buffer().to_owned();
        let encoder = commands.new_compute_command_encoder();
        encoder.set_compute_pipeline_state(&self.pipeline);
        for index in 0..3 {
            let texture = inputs.get(index).map_or(&*self.none, |texture| texture);
            encoder.set_texture(index as u64, Some(texture));
        }
        let layer_texture = layer.map_or(&*self.no_layer, |layer| layer.texture);
        encoder.set_texture(3, Some(layer_texture));
        let first_output = held.len() - 2;
        for (index, texture) in held[first_output..].iter().enumerate() {
            encoder.set_texture(4 + index as u64, Some(texture_of(texture)));
        }
        for (index, bytes) in [bytemuck::bytes_of(&convert), bytemuck::bytes_of(tone), dovi]
            .into_iter()
            .enumerate()
        {
            encoder.set_bytes(index as u64, bytes.len() as u64, bytes.as_ptr().cast());
        }
        let (width, height) = (out.get_width() as u64, out.get_height() as u64);
        let threads = MTLSize::new(width.div_ceil(2), height.div_ceil(2), 1);
        encoder.dispatch_threads(threads, MTLSize::new(GROUP, GROUP, 1));
        encoder.end_encoding();
        commands.commit();
        Ok(Running {
            commands,
            held,
            textures: self.textures.clone(),
            #[cfg(test)]
            fails: self.fails == Some(Failing::Done),
        })
    }

    /// `buffer`'s `plane`, as a texture of `format`.
    fn buffer_texture(
        &self,
        buffer: &CVPixelBuffer,
        plane: usize,
        format: MTLPixelFormat,
    ) -> Result<CVMetalTexture, String> {
        self.textures
            .of(buffer, Some(plane), format)
            .map_err(|status| format!("a frame's plane has no texture (error {status})"))
    }

    /// `frame`'s planes, which lie as `layout` says, copied into textures:
    /// those of the last frame, where it's laid out alike.
    fn uploaded(&mut self, frame: &frame::Video, layout: &Layout) -> Result<Vec<Texture>, String> {
        if self.uploads.len() != layout.planes.len()
            || (self.uploads.iter().zip(&layout.planes)).any(|((held, _), plane)| held != plane)
        {
            self.uploads = (layout.planes.iter())
                .map(|plane| (*plane, self.texture(plane)))
                .collect();
        }
        for (index, (plane, texture)) in self.uploads.iter().enumerate() {
            let (data, stride) =
                ffmpeg_safe::plane(frame, index).ok_or("a frame's plane couldn't be read")?;
            if data.len() < (plane.height as usize - 1) * stride + plane.row_bytes() {
                return Err("a frame's plane is smaller than its picture".into());
            }
            let region = MTLRegion::new_2d(0, 0, plane.width.into(), plane.height.into());
            texture.replace_region(region, 0, data.as_ptr().cast(), stride as u64);
        }
        Ok(self
            .uploads
            .iter()
            .map(|(_, texture)| texture.clone())
            .collect())
    }

    /// A texture for `plane`'s samples, which the pass samples.
    fn texture(&self, plane: &Plane) -> Texture {
        let descriptor = TextureDescriptor::new();
        descriptor.set_pixel_format(format(plane.channels, plane.bytes));
        descriptor.set_width(plane.width.into());
        descriptor.set_height(plane.height.into());
        descriptor.set_storage_mode(MTLStorageMode::Shared);
        descriptor.set_usage(MTLTextureUsage::ShaderRead);
        self.device.new_texture(&descriptor)
    }
}

/// The formats a pixel buffer's planes are sampled as: luma, then both
/// chroma in one.
fn formats(source: &Source) -> [MTLPixelFormat; 2] {
    [format(1, source.bytes), format(2, source.bytes)]
}

/// Samples of `bytes` each, `channels` a pixel, read as parts of their
/// most.
fn format(channels: u32, bytes: u32) -> MTLPixelFormat {
    match (channels, bytes) {
        (1, 1) => MTLPixelFormat::R8Unorm,
        (_, 1) => MTLPixelFormat::RG8Unorm,
        (1, _) => MTLPixelFormat::R16Unorm,
        _ => MTLPixelFormat::RG16Unorm,
    }
}

/// The Metal texture of a pixel buffer's plane.
fn texture_of(texture: &CVMetalTexture) -> &TextureRef {
    // SAFETY: the cache's texture holds its Metal texture, which lives as
    // long as it does.
    unsafe { TextureRef::from_ptr(CVMetalTextureGetTexture(texture.as_concrete_TypeRef()).cast()) }
}

/// A pass running, which holds the textures of the planes it reads and
/// writes.
#[must_use = "a pass is waited for with `done`"]
pub(crate) struct Running {
    commands: CommandBuffer,
    held: Vec<CVMetalTexture>,
    textures: Textures,
    #[cfg(test)]
    fails: bool,
}

impl Running {
    /// Wait for it to be done, and whether it went through.
    pub fn done(self) -> Result<(), String> {
        self.commands.wait_until_completed();
        let status = self.commands.status();
        drop(self.held);
        self.textures.flush();
        #[cfg(test)]
        if self.fails {
            return Err("the pass was made to fail".into());
        }
        match status {
            MTLCommandBufferStatus::Completed => Ok(()),
            status => Err(format!("the GPU's pass failed ({status:?})")),
        }
    }
}
