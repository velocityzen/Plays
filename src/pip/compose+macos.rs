//! Frames made ready for Picture in Picture on the GPU, once they're scaled
//! to its window, in one compute pass (`compose.metal`): Dolby Vision
//! reshaped into plain HDR10, as the block's shader reshapes it (AVKit shows
//! a frame by its tags), its gamma bent, as the block's shader bends it, the
//! subtitles showing laid over, which gpui's renderer drew off screen on the
//! same GPU (its window shows the frames' own pixels and nothing drawn over
//! them), and, before macOS 13, where VideoToolbox can't, turned. Each
//! frame's planes go in and out as Metal textures of their IOSurfaces, so
//! the CPU never touches a frame: luma by pixel, chroma by the average of
//! the pixels each sample covers.

use std::ffi::c_void;

use anyhow::{Context as _, Result, anyhow, ensure};
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_video::metal_texture::{CVMetalTexture, CVMetalTextureGetTexture, CVMetalTextureKeys};
use core_video::metal_texture_cache::CVMetalTextureCache;
use core_video::pixel_buffer::CVPixelBuffer;
use metal::foreign_types::ForeignTypeRef;
use metal::{
    CommandQueue, CompileOptions, ComputePipelineState, DeviceRef, MTLCommandBufferStatus,
    MTLPixelFormat, MTLSize, MTLStorageMode, MTLTextureUsage, Texture, TextureDescriptor,
    TextureRef,
};

use crate::media::Orientation;
use crate::media::dovi::Reshaping;
use crate::media::hdr::Transfer;

/// Threads a group, each way.
const GROUP: u64 = 16;

/// How a frame's samples lie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    Bgra,
    /// 4:2:0 in two planes, a byte a sample.
    Planes8(Ycc),
    /// 4:2:0 in two planes, ten bits high in two bytes a sample.
    Planes16(Ycc),
}

/// How R'G'B' goes to Y'CbCr samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ycc {
    /// The matrix's red and blue weights.
    pub kr: f32,
    pub kb: f32,
    pub bits: u32,
    pub full_range: bool,
    /// How far up their containers the samples sit: 6 for 10 bits in 16.
    pub shift: u32,
}

impl Ycc {
    pub const BT601: (f32, f32) = (0.299, 0.114);
    pub const BT709: (f32, f32) = (0.2126, 0.0722);
    pub const BT2020: (f32, f32) = (0.2627, 0.0593);

    /// The largest code.
    pub fn max(&self) -> u32 {
        (1 << self.bits) - 1
    }

    /// Black's code and how far white is from it.
    pub fn luma_range(&self) -> (f32, f32) {
        let unit = (1u32 << (self.bits - 8)) as f32;
        if self.full_range {
            (0.0, self.max() as f32)
        } else {
            (16.0 * unit, 219.0 * unit)
        }
    }

    /// No color's code and how far the extremes are apart.
    pub fn chroma_range(&self) -> (f32, f32) {
        let unit = (1u32 << (self.bits - 8)) as f32;
        let scale = if self.full_range {
            self.max() as f32
        } else {
            224.0 * unit
        };
        (128.0 * unit, scale)
    }
}

/// What's done to a frame.
#[derive(Clone, Copy)]
pub struct Work<'a> {
    /// Its Dolby Vision reshaping, into PQ Y'CbCr.
    pub reshaping: Option<&'a Reshaping>,
    /// Gamma to bend in; 1 for none.
    pub gamma: f32,
    /// Its HDR signal, or `None` for SDR (sRGB as it is).
    pub transfer: Option<Transfer>,
    /// The subtitles showing, drawn at its size with the composer's device:
    /// premultiplied extended sRGB.
    pub subtitles: Option<&'a TextureRef>,
    /// How it's still to be turned.
    pub orientation: Orientation,
}

/// What `compose.metal` takes; matches its `Params`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Params {
    kr: f32,
    kb: f32,
    luma_offset: f32,
    luma_scale: f32,
    chroma_offset: f32,
    chroma_scale: f32,
    max_code: u32,
    shift: u32,
    unit: f32,
    gamma: f32,
    transfer: u32,
    steps: u32,
    mirrored: u32,
    turns: u32,
    width: u32,
    height: u32,
}

/// A frame's planes, by index (or its one plane), and the format each is
/// read and written as.
type Planes = Vec<(Option<usize>, MTLPixelFormat)>;

const RESHAPE: u32 = 1;
const BEND: u32 = 2;
const LAY_OVER: u32 = 4;

/// Makes frames for Picture in Picture on one GPU: its pipelines, made
/// once, and the textures of the frames' surfaces.
pub struct Composer {
    queue: CommandQueue,
    ycbcr: ComputePipelineState,
    bgra: ComputePipelineState,
    textures: CVMetalTextureCache,
    /// Read and written by the pass.
    usage: CFDictionary<CFString, CFType>,
    /// Laid over frames with no subtitles: one clear pixel.
    clear: Texture,
    /// Dolby Vision's parameters for frames that aren't, which the pass
    /// takes but doesn't read.
    no_reshaping: Vec<u8>,
}

impl Composer {
    /// A composer on `device`, the one gpui's renderer draws the subtitles
    /// with.
    pub fn new(device: &DeviceRef) -> Result<Self> {
        let options = CompileOptions::new();
        // As the CPU's math does it.
        options.set_fast_math_enabled(false);
        let library = device
            .new_library_with_source(include_str!("compose.metal"), &options)
            .map_err(|err| anyhow!("couldn't compile the frames' shader: {err}"))?;
        let pipeline = |name: &str| {
            let function = library
                .get_function(name, None)
                .map_err(|err| anyhow!("no {name}: {err}"))?;
            device
                .new_compute_pipeline_state_with_function(&function)
                .map_err(|err| anyhow!("couldn't make {name}'s pipeline: {err}"))
        };
        let textures = CVMetalTextureCache::new(None, device.to_owned(), None)
            .map_err(|status| anyhow!("couldn't make a texture cache (error {status})"))?;
        let usage = (MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite).bits();
        let usage = CFDictionary::from_CFType_pairs(&[(
            CFString::from(CVMetalTextureKeys::Usage),
            CFNumber::from(usage as i64).as_CFType(),
        )]);
        let descriptor = TextureDescriptor::new();
        descriptor.set_pixel_format(MTLPixelFormat::RGBA16Float);
        descriptor.set_width(1);
        descriptor.set_height(1);
        descriptor.set_storage_mode(MTLStorageMode::Shared);
        descriptor.set_usage(MTLTextureUsage::ShaderRead);
        let clear = device.new_texture(&descriptor);
        clear.replace_region(
            metal::MTLRegion::new_2d(0, 0, 1, 1),
            0,
            [0u16; 4].as_ptr().cast(),
            8,
        );
        Ok(Self {
            queue: device.new_command_queue(),
            ycbcr: pipeline("compose_ycbcr")?,
            bgra: pipeline("compose_bgra")?,
            textures,
            usage,
            clear,
            no_reshaping: vec![0; size_of::<::hdr::ShaderParams>()],
        })
    }

    /// Make `into` from `from`, both laid out so, by `work`: `into` is as
    /// big as `from` turned by `work.orientation`.
    pub fn compose(
        &self,
        from: &CVPixelBuffer,
        into: &CVPixelBuffer,
        layout: Layout,
        work: &Work,
    ) -> Result<()> {
        let (width, height) = (into.get_width(), into.get_height());
        let turned = if work.orientation.sideways() {
            (from.get_height(), from.get_width())
        } else {
            (from.get_width(), from.get_height())
        };
        ensure!(
            turned == (width, height),
            "a {} × {} frame can't be made from a {} × {} one",
            width,
            height,
            from.get_width(),
            from.get_height()
        );
        ensure!(
            work.reshaping.is_none() || layout != Layout::Bgra,
            "Dolby Vision frames in BGRA"
        );
        let (params, planes, pipeline, grid) = self.plan(layout, work, (width, height));
        // Held until the pass is done with them.
        let mut held = Vec::new();
        for (buffer, first) in [(from, 0), (into, 2)] {
            for (index, &(plane, format)) in planes.iter().enumerate() {
                held.push((first + index, self.texture(buffer, plane, format)?));
            }
        }
        let reshaping = work.reshaping.map(Reshaping::shader_params);
        let reshaping = reshaping
            .as_ref()
            .map_or(&self.no_reshaping[..], |params| params.as_bytes());

        let commands = self.queue.new_command_buffer();
        let encoder = commands.new_compute_command_encoder();
        encoder.set_compute_pipeline_state(pipeline);
        for (index, texture) in &held {
            // SAFETY: the texture lives while `held` does, past the pass.
            let texture = unsafe {
                TextureRef::from_ptr(CVMetalTextureGetTexture(texture.as_concrete_TypeRef()).cast())
            };
            encoder.set_texture(*index as u64, Some(texture));
        }
        encoder.set_texture(4, Some(work.subtitles.unwrap_or(&self.clear)));
        encoder.set_bytes(
            0,
            size_of::<Params>() as u64,
            (&params as *const Params).cast::<c_void>(),
        );
        encoder.set_bytes(1, reshaping.len() as u64, reshaping.as_ptr().cast());
        let groups = MTLSize::new(
            (grid.0 as u64).div_ceil(GROUP),
            (grid.1 as u64).div_ceil(GROUP),
            1,
        );
        encoder.dispatch_thread_groups(groups, MTLSize::new(GROUP, GROUP, 1));
        encoder.end_encoding();
        commands.commit();
        commands.wait_until_completed();
        let status = commands.status();
        drop(held);
        self.textures.flush(0);
        ensure!(
            status == MTLCommandBufferStatus::Completed,
            "making a frame failed ({status:?})"
        );
        Ok(())
    }

    /// What the pass takes for frames laid out so, `size` big, its planes
    /// and their textures' formats, which kernel, and its threads.
    fn plan(
        &self,
        layout: Layout,
        work: &Work,
        (width, height): (usize, usize),
    ) -> (Params, Planes, &ComputePipelineState, (usize, usize)) {
        let params = Params {
            gamma: work.gamma,
            transfer: match work.transfer {
                None => 0,
                Some(Transfer::Pq) => 1,
                Some(Transfer::Hlg) => 2,
            },
            steps: [
                (work.reshaping.is_some(), RESHAPE),
                (work.gamma != 1.0, BEND),
                (work.subtitles.is_some(), LAY_OVER),
            ]
            .iter()
            .filter(|(done, _)| *done)
            .map(|(_, step)| step)
            .sum(),
            mirrored: work.orientation.is_mirrored().into(),
            turns: work.orientation.clockwise_turns().into(),
            width: width as u32,
            height: height as u32,
            ..Params::default()
        };
        let (Layout::Planes8(ycc) | Layout::Planes16(ycc)) = layout else {
            let planes = vec![(None, MTLPixelFormat::BGRA8Unorm)];
            return (params, planes, &self.bgra, (width, height));
        };
        let wide = matches!(layout, Layout::Planes16(_));
        let (luma_offset, luma_scale) = ycc.luma_range();
        let (chroma_offset, chroma_scale) = ycc.chroma_range();
        let params = Params {
            kr: ycc.kr,
            kb: ycc.kb,
            luma_offset,
            luma_scale,
            chroma_offset,
            chroma_scale,
            max_code: ycc.max(),
            shift: ycc.shift,
            unit: if wide { 1.0 / 65536.0 } else { 1.0 / 256.0 },
            ..params
        };
        let planes = if wide {
            [MTLPixelFormat::R16Uint, MTLPixelFormat::RG16Uint]
        } else {
            [MTLPixelFormat::R8Uint, MTLPixelFormat::RG8Uint]
        };
        let planes = vec![(Some(0), planes[0]), (Some(1), planes[1])];
        let grid = (width.div_ceil(2), height.div_ceil(2));
        (params, planes, &self.ycbcr, grid)
    }

    /// `buffer`'s `plane` (or its one plane, if `None`), as a texture of
    /// `format` the pass reads and writes.
    fn texture(
        &self,
        buffer: &CVPixelBuffer,
        plane: Option<usize>,
        format: MTLPixelFormat,
    ) -> Result<CVMetalTexture> {
        let (width, height, index) = match plane {
            Some(index) => (
                buffer.get_width_of_plane(index),
                buffer.get_height_of_plane(index),
                index,
            ),
            None => (buffer.get_width(), buffer.get_height(), 0),
        };
        self.textures
            .create_texture_from_image(
                buffer.as_concrete_TypeRef(),
                Some(&self.usage),
                format,
                width,
                height,
                index,
            )
            .map_err(|status| anyhow!("a frame's surface has no texture (error {status})"))
            .context("Picture in Picture's frames need IOSurfaces")
    }
}

#[cfg(test)]
#[path = "tests/compose+macos.rs"]
pub(super) mod tests;
