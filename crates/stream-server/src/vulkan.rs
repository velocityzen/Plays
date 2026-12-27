//! The subtitle layer on the GPU on Linux, with Vulkan.
//!
//! The CPU draws text into tiles, and the GPU copies them into the layer. The
//! GPU draws the images of bitmap subtitles, and scales them as the CPU does.
//! It then blends the layer directly into the planes of a frame, which a
//! decoder or an encoder shares as DMA-BUFs (`Planes`).
//!
//! A draw waits until the GPU is done. A blend only starts, and the caller
//! waits for it later (`Blend`).
//!
//! No cast uses this module yet, because casts on Linux blend on the CPU. Only
//! tests and the `vulkan` feature compile it.
#![cfg_attr(not(test), allow(dead_code, reason = "no cast hands it frames yet"))]

use std::marker::PhantomData;
use std::os::fd::BorrowedFd;
use std::sync::Arc;

use blade_graphics::{self as gpu, ShaderData as _};

use crate::blend::{Patch, Tiles};
use crate::layer::Text;
use crate::overlay::{Coding, Image, Placed, Taps, placed};

/// Threads a workgroup, each way, as `layer.wgsl` has them.
const GROUP: u32 = 16;

/// The bounds of nothing drawn: the least x and y drawn, and one past the
/// most, as `layer.wgsl`'s `widen` widens them.
const NOTHING: [u32; 4] = [u32::MAX, u32::MAX, 0, 0];

/// One of a frame's planes in a DMA-BUF: the buffer, and where in it the
/// plane's samples are.
#[derive(Clone, Copy)]
pub(crate) struct Plane<'a> {
    pub fd: BorrowedFd<'a>,
    pub layout: gpu::DmaBufPlane,
}

/// A frame's two planes, as `av_hwframe_map` lays out an NV12 or P010
/// frame (`ten_bit`): luma, then blue and red differences interleaved.
pub(crate) struct Planes<'a> {
    pub size: (u32, u32),
    pub ten_bit: bool,
    pub planes: [Plane<'a>; 2],
}

/// One of an image's pixels a frame's pixel takes, and its weight.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Tap {
    source: u32,
    weight: f32,
}

/// Where an image goes, as `layer.wgsl`'s `Placed` takes it.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Place {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    across: u32,
    down: u32,
    stride: u32,
}

/// A frame's limited-range levels, as `layer.wgsl`'s `Levels` takes them:
/// `blend`'s, for 8 bits or 10; its size, and the first chroma sample
/// blended.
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
}

impl Levels {
    fn of(ten_bit: bool, (width, height): (u32, u32), (left, top): (u32, u32)) -> Self {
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
        }
    }
}

#[derive(blade_macros::ShaderData)]
struct ClearData {
    layer: gpu::TextureView,
}

#[derive(blade_macros::ShaderData)]
struct ImageData {
    indices: gpu::BufferPiece,
    colors: gpu::BufferPiece,
    columns: gpu::BufferPiece,
    rows: gpu::BufferPiece,
    place: Place,
    layer: gpu::TextureView,
    bounds: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct Blend8Data {
    levels: Levels,
    layer: gpu::TextureView,
    luma8: gpu::TextureView,
    chroma8: gpu::TextureView,
}

#[derive(blade_macros::ShaderData)]
struct Blend16Data {
    levels: Levels,
    layer: gpu::TextureView,
    luma16: gpu::TextureView,
    chroma16: gpu::TextureView,
}

/// What the passes run with, made once: their pipelines, the layer, and
/// where a pass finds the bounds of what it draws.
struct Kept {
    clear: gpu::ComputePipeline,
    image: gpu::ComputePipeline,
    blend8: gpu::ComputePipeline,
    blend16: gpu::ComputePipeline,
    /// What's drawn: each pixel's luma, blue and red differences,
    /// premultiplied, and opacity.
    layer: gpu::Texture,
    layer_view: gpu::TextureView,
    bounds: gpu::Buffer,
    size: (u32, u32),
}

/// The GPU: the context it draws with, the passes' pipelines, made once,
/// and the layer.
pub(crate) struct Gpu {
    context: Arc<gpu::Context>,
    /// Two command buffers, one encoded while the other may run.
    encoder: gpu::CommandEncoder,
    /// The last two submitted, the earlier first.
    submitted: [Option<gpu::SyncPoint>; 2],
    kept: Kept,
    /// The bounds of what's drawn, if anything is.
    drawn: Option<[u32; 4]>,
}

impl Gpu {
    /// Creates an empty layer for frames of a size in pixels.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no GPU, or if the shader does not compile.
    pub fn new(size: (u32, u32)) -> Result<Self, String> {
        // SAFETY: a context of its own, presenting nothing.
        let context = unsafe {
            gpu::Context::init(gpu::ContextDesc {
                presentation: false,
                validation: false,
                ..Default::default()
            })
        }
        .map_err(|err| format!("there's no GPU: {err:?}"))?;
        let context = Arc::new(context);
        let kept = Kept::new(&context, size)?;
        let mut encoder = context.create_command_encoder(gpu::CommandEncoderDesc {
            name: "subtitles layer",
            buffer_count: 2,
        });
        encoder.start();
        encoder.init_texture(kept.layer);
        let ready = context.submit(&mut encoder);
        let mut gpu = Self {
            context,
            encoder,
            submitted: [None, Some(ready)],
            kept,
            drawn: None,
        };
        gpu.run("clear", |encoder, kept| kept.clear_layer(encoder))?;
        Ok(gpu)
    }

    /// Returns `true` if the GPU can import the planes of a frame as linear
    /// DMA-BUFs.
    pub fn imports_planes(&self) -> bool {
        [
            gpu::TextureFormat::R8Uint,
            gpu::TextureFormat::Rg8Uint,
            gpu::TextureFormat::R16Uint,
            gpu::TextureFormat::Rg16Uint,
        ]
        .into_iter()
        .all(|format| {
            let plane = gpu::DmaBufTextureDesc {
                name: "plane",
                format,
                size: gpu::Extent {
                    width: 1,
                    height: 1,
                    depth: 1,
                },
                usage: gpu::TextureUsage::STORAGE,
            };
            self.context
                .supports_dma_buf_format(&plane, gpu::DRM_FORMAT_MOD_LINEAR, true)
        })
    }

    /// Returns the graphics context of the layer, for tests.
    #[cfg(test)]
    pub fn context(&self) -> &Arc<gpu::Context> {
        &self.context
    }

    /// Start the encoder's next command buffer, once what it last ran is
    /// done.
    fn start(&mut self) {
        if let Some(ran) = self.submitted[0].take() {
            self.context.wait_for(&ran, !0);
        }
        self.encoder.start();
    }

    /// Submit what's encoded.
    fn submit(&mut self) -> gpu::SyncPoint {
        let submitted = self.context.submit(&mut self.encoder);
        self.submitted = [self.submitted[1].take(), Some(submitted.clone())];
        submitted
    }

    /// Run the passes `encode` draws into the layer with, each done before
    /// the next starts, wait for them, and the bounds of what they drew, if
    /// anything, as they found them.
    fn run(
        &mut self,
        label: &str,
        encode: impl FnOnce(&mut gpu::CommandEncoder, &Kept),
    ) -> Result<Option<[u32; 4]>, String> {
        let bounds = self.kept.bounds.data().cast::<[u32; 4]>();
        // SAFETY: the buffer holds bounds, mapped, which no pass running
        // uses: the last that drew was waited for.
        unsafe { bounds.write(NOTHING) };
        self.start();
        encode(&mut self.encoder, &self.kept);
        let ran = self.submit();
        if !self.context.wait_for(&ran, !0) {
            return Err(format!("the GPU's {label} passes didn't finish"));
        }
        // SAFETY: as above, the passes done.
        let found = unsafe { bounds.read() };
        // Something's drawn where they widened the bounds.
        Ok((found != NOTHING).then_some(found))
    }

    /// Draws the images of a bitmap subtitle, in place of the previous
    /// content.
    ///
    /// `placement` has the size of the canvas of the images. It also has the
    /// left and the width of the canvas, as fractions of the layer width.
    ///
    /// # Errors
    ///
    /// Returns an error if the GPU does not finish.
    pub fn images(
        &mut self,
        images: &[Image],
        placement: ((u32, u32), [f64; 2]),
        coding: &Coding,
    ) -> Result<(), String> {
        self.drawn = None;
        let size = (self.kept.size.0 as usize, self.kept.size.1 as usize);
        let uploaded: Vec<_> = images
            .iter()
            .filter_map(|image| Some(self.upload(image, placed(image, placement, size)?, coding)))
            .collect();
        let drawn = self.run("images", |encoder, kept| {
            kept.clear_layer(encoder);
            // Each over those before it, once they're drawn.
            for image in &uploaded {
                let mut pass = encoder.compute("image");
                let mut pipeline = pass.with(&kept.image);
                pipeline.bind(
                    0,
                    &ImageData {
                        indices: image.indices.into(),
                        colors: image.colors.into(),
                        columns: image.columns.into(),
                        rows: image.rows.into(),
                        place: image.place,
                        layer: kept.layer_view,
                        bounds: kept.bounds.into(),
                    },
                );
                pipeline.dispatch(groups((image.place.width, image.place.height)));
            }
        });
        for image in uploaded {
            image.destroy(&self.context);
        }
        self.drawn = drawn?;
        Ok(())
    }

    /// `image`, as `placed` puts it, on the GPU: its indices, four to a
    /// word, its colors in the frames', `coding`, and its taps.
    fn upload(&self, image: &Image, placed: Placed, coding: &Coding) -> Uploaded {
        let words: Vec<u32> = image.indices[..image.width * image.height]
            .chunks(4)
            .map(|indices| {
                let mut word = [0; 4];
                word[..indices.len()].copy_from_slice(indices);
                u32::from_le_bytes(word)
            })
            .collect();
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
            stride: image.width as u32,
        };
        Uploaded {
            indices: self.buffer("indices", bytemuck::cast_slice(&words)),
            colors: self.buffer("colors", bytemuck::cast_slice(&image.colors(coding))),
            columns: self.buffer("columns", bytemuck::cast_slice(&taps(&placed.columns))),
            rows: self.buffer("rows", bytemuck::cast_slice(&taps(&placed.rows))),
            place,
        }
    }

    /// A buffer the GPU reads, holding `bytes`.
    fn buffer(&self, name: &str, bytes: &[u8]) -> gpu::Buffer {
        let buffer = self.context.create_buffer(gpu::BufferDesc {
            name,
            size: bytes.len().max(4) as u64,
            memory: gpu::Memory::Shared,
        });
        // SAFETY: the buffer is mapped, as long as `bytes`, and new.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.data(), bytes.len()) };
        buffer
    }

    /// Draws text, in place of the previous content.
    ///
    /// # Errors
    ///
    /// Returns an error if the GPU does not finish.
    pub fn text(&mut self, text: Text, coding: &Coding) -> Result<(), String> {
        self.drawn = None;
        let (width, height) = self.kept.size;
        let mut tiles = Tiles::new((width as usize, height as usize), *coding);
        text.typeset.draw(&text.showing, &mut tiles);
        let patches = tiles.patches();
        let pixels: Vec<[f32; 4]> = (patches.iter())
            .flat_map(|patch| patch.pixels.iter().copied())
            .collect();
        let buffer = self.buffer("text", bytemuck::cast_slice(&pixels));
        let ran = self.run("text", |encoder, kept| {
            kept.clear_layer(encoder);
            let mut transfer = encoder.transfer("text");
            let mut offset = 0;
            for patch in &patches {
                let row = (patch.width * size_of::<[f32; 4]>()) as u32;
                transfer.copy_buffer_to_texture(
                    buffer.at(offset),
                    row,
                    gpu::TexturePiece {
                        texture: kept.layer,
                        mip_level: 0,
                        array_layer: 0,
                        origin: [patch.x as u32, patch.y as u32, 0],
                    },
                    gpu::Extent {
                        width: patch.width as u32,
                        height: patch.height as u32,
                        depth: 1,
                    },
                );
                offset += u64::from(row) * patch.height as u64;
            }
        });
        self.context.destroy_buffer(buffer);
        ran?;
        self.drawn = drawn(&patches);
        Ok(())
    }

    /// Starts to blend the layer into the planes of a frame.
    ///
    /// The result borrows the buffers of the planes, because the GPU writes to
    /// them. Returns `None` if the layer is empty.
    ///
    /// # Errors
    ///
    /// Returns an error if the frame has another size than the layer, or if a
    /// plane cannot be imported.
    pub fn blend<'a>(&mut self, frame: &Planes<'a>) -> Result<Option<Blend<'a>>, String> {
        let Some([left, top, right, bottom]) = self.drawn else {
            return Ok(None);
        };
        if frame.size != self.kept.size {
            return Err(format!(
                "a frame {:?} big, not the layer's {:?}",
                frame.size, self.kept.size
            ));
        }
        let mut blend = Blend {
            context: Arc::clone(&self.context),
            running: None,
            planes: Vec::with_capacity(2),
            frame: PhantomData,
        };
        for (nth, plane) in frame.planes.iter().enumerate() {
            blend.planes.push(self.import(frame, nth, plane)?);
        }
        let [(luma, _), (chroma, _)] = [blend.planes[0], blend.planes[1]];
        // The chroma samples covering what's drawn.
        let first = (left / 2, top / 2);
        let threads = (right.div_ceil(2) - first.0, bottom.div_ceil(2) - first.1);
        let levels = Levels::of(frame.ten_bit, frame.size, first);
        self.start();
        for &(_, texture) in &blend.planes {
            self.encoder.acquire_dma_buf(texture);
        }
        {
            let mut pass = self.encoder.compute("blend");
            let kept = &self.kept;
            if frame.ten_bit {
                let mut pipeline = pass.with(&kept.blend16);
                pipeline.bind(
                    0,
                    &Blend16Data {
                        levels,
                        layer: kept.layer_view,
                        luma16: luma,
                        chroma16: chroma,
                    },
                );
                pipeline.dispatch(groups(threads));
            } else {
                let mut pipeline = pass.with(&kept.blend8);
                pipeline.bind(
                    0,
                    &Blend8Data {
                        levels,
                        layer: kept.layer_view,
                        luma8: luma,
                        chroma8: chroma,
                    },
                );
                pipeline.dispatch(groups(threads));
            }
        }
        for &(_, texture) in &blend.planes {
            self.encoder.release_dma_buf(texture);
        }
        blend.running = Some(self.submit());
        Ok(Some(blend))
    }

    /// `frame`'s `nth` plane, imported as a texture the blend reads and
    /// writes, and its view.
    fn import(
        &self,
        frame: &Planes,
        nth: usize,
        plane: &Plane,
    ) -> Result<(gpu::TextureView, gpu::Texture), String> {
        let (width, height) = frame.size;
        let (format, size) = match (nth, frame.ten_bit) {
            (0, false) => (gpu::TextureFormat::R8Uint, (width, height)),
            (0, true) => (gpu::TextureFormat::R16Uint, (width, height)),
            (_, false) => (gpu::TextureFormat::Rg8Uint, chroma_size(frame.size)),
            (_, true) => (gpu::TextureFormat::Rg16Uint, chroma_size(frame.size)),
        };
        let texture = self
            .context
            .import_dma_buf(&gpu::DmaBufImport {
                texture: gpu::DmaBufTextureDesc {
                    name: "frame's plane",
                    format,
                    size: gpu::Extent {
                        width: size.0,
                        height: size.1,
                        depth: 1,
                    },
                    usage: gpu::TextureUsage::STORAGE,
                },
                fd: plane.fd,
                plane: plane.layout,
            })
            .map_err(|err| format!("a frame's plane wasn't imported: {err}"))?;
        let view = self.context.create_texture_view(
            texture,
            gpu::TextureViewDesc {
                name: "plane",
                format,
                dimension: gpu::ViewDimension::D2,
                subresources: &Default::default(),
            },
        );
        Ok((view, texture))
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // Every pass done, the last submitted the last to finish.
        if let Some(last) = &self.submitted[1] {
            self.context.wait_for(last, !0);
        }
        self.context.destroy_command_encoder(&mut self.encoder);
        self.kept.destroy(&self.context);
    }
}

impl Kept {
    fn new(context: &gpu::Context, (width, height): (u32, u32)) -> Result<Self, String> {
        let shader = context
            .try_create_shader(gpu::ShaderDesc {
                source: include_str!("layer.wgsl"),
            })
            .map_err(|err| format!("the layer's shader didn't compile: {err}"))?;
        let pipeline = |name, layout| {
            context.create_compute_pipeline(gpu::ComputePipelineDesc {
                name,
                data_layouts: &[layout],
                compute: shader.at(name),
            })
        };
        let layer = context.create_texture(gpu::TextureDesc {
            name: "subtitles layer",
            format: gpu::TextureFormat::Rgba32Float,
            size: gpu::Extent {
                width,
                height,
                depth: 1,
            },
            array_layer_count: 1,
            mip_level_count: 1,
            sample_count: 1,
            dimension: gpu::TextureDimension::D2,
            usage: gpu::TextureUsage::STORAGE | gpu::TextureUsage::COPY,
            external: None,
        });
        let layer_view = context.create_texture_view(
            layer,
            gpu::TextureViewDesc {
                name: "subtitles layer",
                format: gpu::TextureFormat::Rgba32Float,
                dimension: gpu::ViewDimension::D2,
                subresources: &Default::default(),
            },
        );
        let bounds = context.create_buffer(gpu::BufferDesc {
            name: "bounds",
            size: size_of_val(&NOTHING) as u64,
            memory: gpu::Memory::Shared,
        });
        Ok(Self {
            clear: pipeline("clear", &ClearData::layout()),
            image: pipeline("image", &ImageData::layout()),
            blend8: pipeline("blend8", &Blend8Data::layout()),
            blend16: pipeline("blend16", &Blend16Data::layout()),
            layer,
            layer_view,
            bounds,
            size: (width, height),
        })
    }

    /// Clear the layer, in a pass of its own.
    fn clear_layer(&self, encoder: &mut gpu::CommandEncoder) {
        let mut pass = encoder.compute("clear");
        let mut pipeline = pass.with(&self.clear);
        pipeline.bind(
            0,
            &ClearData {
                layer: self.layer_view,
            },
        );
        pipeline.dispatch(groups(self.size));
    }

    fn destroy(&mut self, context: &gpu::Context) {
        for pipeline in [
            &mut self.clear,
            &mut self.image,
            &mut self.blend8,
            &mut self.blend16,
        ] {
            context.destroy_compute_pipeline(pipeline);
        }
        context.destroy_texture_view(self.layer_view);
        context.destroy_texture(self.layer);
        context.destroy_buffer(self.bounds);
    }
}

/// An image's indices, colors and taps, and where it goes, on the GPU.
struct Uploaded {
    indices: gpu::Buffer,
    colors: gpu::Buffer,
    columns: gpu::Buffer,
    rows: gpu::Buffer,
    place: Place,
}

impl Uploaded {
    fn destroy(self, context: &gpu::Context) {
        for buffer in [self.indices, self.colors, self.columns, self.rows] {
            context.destroy_buffer(buffer);
        }
    }
}

/// The layer being blended into a frame's planes on the GPU, which holds
/// the textures they're imported as. It borrows the planes' buffers as
/// long as it's running, so their frame isn't let go of, nor its buffers
/// given to another, while the GPU writes them: the textures hold the
/// buffers, not the frame.
#[must_use = "a blend is waited for with `done`"]
pub(crate) struct Blend<'a> {
    context: Arc<gpu::Context>,
    running: Option<gpu::SyncPoint>,
    planes: Vec<(gpu::TextureView, gpu::Texture)>,
    frame: PhantomData<BorrowedFd<'a>>,
}

impl Blend<'_> {
    /// Waits until the blend is complete, and releases the planes.
    ///
    /// # Errors
    ///
    /// Returns an error if the GPU does not finish.
    pub fn done(mut self) -> Result<(), String> {
        self.wait()
    }

    fn wait(&mut self) -> Result<(), String> {
        match self.running.take() {
            Some(running) if !self.context.wait_for(&running, !0) => {
                // Still running, its textures are let leak, not destroyed.
                self.planes.clear();
                Err("the GPU's blend didn't finish".into())
            }
            _ => Ok(()),
        }
    }
}

impl Drop for Blend<'_> {
    fn drop(&mut self) {
        let _ = self.wait();
        for (view, texture) in self.planes.drain(..) {
            self.context.destroy_texture_view(view);
            self.context.destroy_texture(texture);
        }
    }
}

/// How big a frame's chroma plane is: a sample each two pixels across and
/// down, the last covering one where it's odd.
fn chroma_size((width, height): (u32, u32)) -> (u32, u32) {
    (width.div_ceil(2), height.div_ceil(2))
}

/// The workgroups to run `threads` across and down, as many as cover them.
fn groups((across, down): (u32, u32)) -> [u32; 3] {
    [across.div_ceil(GROUP), down.div_ceil(GROUP), 1]
}

/// The bounds of what `patches` draw, if anything: the least x and y of
/// a pixel that isn't clear, and one past the most.
fn drawn(patches: &[Patch]) -> Option<[u32; 4]> {
    let mut bounds = NOTHING;
    for patch in patches {
        for (at, pixel) in patch.pixels.iter().enumerate() {
            if pixel[3] > 0.0 {
                let x = (patch.x + at % patch.width) as u32;
                let y = (patch.y + at / patch.width) as u32;
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x + 1),
                    bounds[3].max(y + 1),
                ];
            }
        }
    }
    (bounds[2] > 0).then_some(bounds)
}

#[cfg(test)]
#[path = "tests/vulkan_hardware.rs"]
mod hardware;
