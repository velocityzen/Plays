//! The last step for frames that go to Picture in Picture. It runs on the GPU
//! after the frames are scaled to the window.
//!
//! One compute pass (`compose.metal`) does this work:
//!
//! - It changes Dolby Vision into plain HDR10, as the shader of the block
//!   does. AVKit needs this, because it shows a frame only by its color tags.
//! - It applies the gamma, as the shader of the block does.
//! - It draws the subtitles over the frame. The renderer of gpui drew them
//!   before, off screen and on the same GPU.
//! - It rotates the frame, if VideoToolbox cannot.
//!
//! The planes of a frame are Metal textures of its IOSurface, so the CPU never
//! copies a frame. An IOSurface is memory that the CPU and the GPU share. The
//! pass writes the brightness for each pixel. For the color, it uses the
//! average of the pixels that each sample covers.

use std::ffi::c_void;

use anyhow::{Result, anyhow, ensure};
use core_foundation::base::TCFType;
use core_video::metal_texture::CVMetalTextureGetTexture;
use core_video::pixel_buffer::CVPixelBuffer;
use metal::foreign_types::ForeignTypeRef;
use metal::{
    CommandQueue, CompileOptions, ComputePipelineState, DeviceRef, MTLCommandBufferStatus,
    MTLPixelFormat, MTLSize, MTLStorageMode, MTLTextureUsage, Texture, TextureDescriptor,
    TextureRef,
};
use stream_server::Textures;

use media::Orientation;
use media::dovi::Reshaping;
use media::hdr::Transfer;

/// Threads a group, each way.
const GROUP: u64 = 16;

/// The layout of the samples of a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    Bgra,
    /// 4:2:0 in two planes, with one byte for each sample.
    Planes8(Ycc),
    /// 4:2:0 in two planes, with two bytes for each sample. The value is in
    /// the high bits.
    Planes16(Ycc),
}

/// How RGB values become the Y'CbCr samples of a frame.
///
/// Y'CbCr stores the brightness (luma) and two color differences (chroma).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ycc {
    /// The weight of red in the matrix. `kb` is the weight of blue.
    pub kr: f32,
    pub kb: f32,
    pub bits: u32,
    pub full_range: bool,
    /// How many bits the samples are shifted up in their container. It is 6
    /// for 10 bits in 16.
    pub shift: u32,
}

impl Ycc {
    /// The weights of red and blue in the BT.601 matrix.
    pub const BT601: (f32, f32) = (0.299, 0.114);
    /// The weights of red and blue in the BT.709 matrix.
    pub const BT709: (f32, f32) = (0.2126, 0.0722);
    /// The weights of red and blue in the BT.2020 matrix.
    pub const BT2020: (f32, f32) = (0.2627, 0.0593);

    /// Returns the largest value of a sample.
    pub fn max(&self) -> u32 {
        (1 << self.bits) - 1
    }

    /// Returns the luma value of black, and the distance from black to white.
    pub fn luma_range(&self) -> (f32, f32) {
        let unit = (1u32 << (self.bits - 8)) as f32;
        if self.full_range {
            (0.0, self.max() as f32)
        } else {
            (16.0 * unit, 219.0 * unit)
        }
    }

    /// Returns the chroma value without color, and the distance between the
    /// extreme values.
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

/// The changes to make to a frame.
#[derive(Clone, Copy)]
pub struct Work<'a> {
    /// The Dolby Vision reshaping of the frame, or `None` for a frame without
    /// Dolby Vision. The result is Y'CbCr with the PQ curve.
    pub reshaping: Option<&'a Reshaping>,
    /// The gamma to apply. 1 changes nothing.
    pub gamma: f32,
    /// The HDR signal of the frame. `None` means SDR, which is treated as
    /// sRGB.
    pub transfer: Option<Transfer>,
    /// The subtitles as a texture of the size of the result, or `None`.
    ///
    /// The texture must come from the device of the composer. Its colors are
    /// extended sRGB, multiplied by their alpha.
    pub subtitles: Option<&'a TextureRef>,
    /// The rotation and mirroring that the frame still needs.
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

/// Prepares frames for Picture in Picture on one GPU.
///
/// It keeps its pipelines and the textures of the frames, so use one composer
/// for many frames.
pub struct Composer {
    queue: CommandQueue,
    ycbcr: ComputePipelineState,
    bgra: ComputePipelineState,
    textures: Textures,
    /// Laid over frames with no subtitles: one clear pixel.
    clear: Texture,
    /// Dolby Vision's parameters for frames that aren't, which the pass
    /// takes but doesn't read.
    no_reshaping: Vec<u8>,
}

impl Composer {
    /// Creates a composer on `device`. This must be the device that draws the
    /// subtitles.
    ///
    /// # Errors
    ///
    /// Returns an error if the shader does not compile, or if Metal cannot
    /// create a pipeline or the texture cache.
    pub fn new(device: &DeviceRef) -> Result<Self> {
        let options = CompileOptions::new();
        // As the CPU's math does it.
        options.set_fast_math_enabled(false);
        let library = device
            .new_library_with_source(
                &::hdr::shaders::metal(include_str!("compose.metal")),
                &options,
            )
            .map_err(|err| anyhow!("couldn't compile the frames' shader: {err}"))?;
        let pipeline = |name: &str| {
            let function = library
                .get_function(name, None)
                .map_err(|err| anyhow!("no {name}: {err}"))?;
            device
                .new_compute_pipeline_state_with_function(&function)
                .map_err(|err| anyhow!("couldn't make {name}'s pipeline: {err}"))
        };
        let textures = Textures::new(device)
            .map_err(|status| anyhow!("couldn't make a texture cache (error {status})"))?;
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
            clear,
            no_reshaping: vec![0; size_of::<::hdr::ShaderParams>()],
        })
    }

    /// Writes the frame `from` into `into`, with the changes of `work`, and
    /// waits until the GPU is done.
    ///
    /// Both buffers must have the layout `layout`. The size of `into` must be
    /// the size of `from` after the rotation of `work.orientation`.
    ///
    /// # Errors
    ///
    /// Returns an error if the sizes do not match, if a BGRA frame has a Dolby
    /// Vision reshaping, or if a buffer has no IOSurface. It also returns an
    /// error if the GPU fails.
    pub fn compose(
        &self,
        from: &CVPixelBuffer,
        into: &CVPixelBuffer,
        layout: Layout,
        work: &Work,
    ) -> Result<()> {
        let (width, height) = (into.get_width(), into.get_height());
        let turned = if work.orientation.is_sideways() {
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
                let texture = self.textures.of(buffer, plane, format);
                let texture = texture
                    .map_err(|err| anyhow!("Picture in Picture's frames need IOSurfaces: {err}"))?;
                held.push((first + index, texture));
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
        self.textures.flush();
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
}

#[cfg(test)]
#[path = "tests/compose+macos.rs"]
pub(super) mod tests;
