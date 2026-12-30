//! Runs the filters with Vulkan, through the library Blade.
//!
//! The shaders are in `filter.wgsl`. Each plane is copied to a buffer that the
//! GPU and the CPU can use, filtered into a second buffer, and copied back.
//! All filters in the process share one connection to the GPU.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};

use blade_graphics::{self as gpu, ShaderData as _};
use ffmpeg_next::frame;

use crate::layout::{self, Layout, Plane};
use crate::{Bands, Deband, Deblock, Edges};

/// Threads a workgroup, each way, as `filter.wgsl` has them.
const GROUP: u32 = 16;

/// Buffers kept to be used again, at most.
const MAX_SPARE: usize = 16;

/// A plane's size and how its samples lie, as `filter.wgsl` takes it.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Shape {
    width: u32,
    height: u32,
    stride: u32,
    bytes: u32,
    channels: u32,
    shift: u32,
}

impl Shape {
    fn of(plane: &Plane) -> Self {
        Self {
            width: plane.width,
            height: plane.height,
            stride: stride(plane) / 4,
            bytes: plane.bytes,
            channels: plane.channels,
            shift: plane.shift,
        }
    }
}

/// The field a frame's made of, as `deinterlace` takes it.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Field {
    keep: u32,
    second: u32,
}

#[derive(blade_macros::ShaderData)]
struct FieldData {
    plane: Shape,
    field: Field,
    before: gpu::BufferPiece,
    now: gpu::BufferPiece,
    after: gpu::BufferPiece,
    made: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct EdgeData {
    plane: Shape,
    edges: Edges,
    source: gpu::BufferPiece,
    made: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct BandData {
    plane: Shape,
    bands: Bands,
    source: gpu::BufferPiece,
    made: gpu::BufferPiece,
}

/// The bytes from one of `plane`'s rows to the next in its buffer: its
/// row's, rounded up to a word.
fn stride(plane: &Plane) -> u32 {
    (plane.row_bytes() as u32).div_ceil(4) * 4
}

/// The bytes `plane` takes in its buffer.
fn size(plane: &Plane) -> u64 {
    u64::from(stride(plane)) * u64::from(plane.height)
}

/// Whether `frame`'s planes are taken where they are, on a hardware
/// surface: none are, here.
pub(crate) fn takes(_: &frame::Video) -> bool {
    false
}

/// The context every filter's GPU works in, made once.
fn context() -> Result<Arc<gpu::Context>, String> {
    static CONTEXT: OnceLock<Result<Arc<gpu::Context>, String>> = OnceLock::new();
    CONTEXT.get_or_init(new_context).clone()
}

fn new_context() -> Result<Arc<gpu::Context>, String> {
    // SAFETY: a context of its own, with no window to present to.
    unsafe {
        gpu::Context::init(gpu::ContextDesc {
            presentation: false,
            validation: false,
            ..Default::default()
        })
    }
    .map(Arc::new)
    .map_err(|err| format!("there's no GPU: {err:?}"))
}

/// A plane's buffer, destroyed as it's dropped.
struct Buffer {
    context: Arc<gpu::Context>,
    buffer: gpu::Buffer,
    size: u64,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // Every pass that used it was waited for.
        self.context.destroy_buffer(self.buffer);
    }
}

/// Buffers let go of, kept to be used again.
struct Spare {
    context: Arc<gpu::Context>,
    /// The sizes that planes were last taken in: a buffer of another is a
    /// stream's that has changed its size, or was let go of late.
    sizes: Vec<u64>,
    buffers: Vec<Buffer>,
    /// Those that planes gave back since any were last taken.
    back: Receiver<Buffer>,
    /// Where planes give theirs back.
    give: Sender<Buffer>,
}

impl Spare {
    fn new(context: Arc<gpu::Context>) -> Self {
        let (give, back) = mpsc::channel();
        Self {
            context,
            sizes: Vec::new(),
            buffers: Vec::new(),
            back,
            give,
        }
    }

    /// Keep those given back to use again, but for any of no size in use,
    /// and any more than enough.
    fn gather(&mut self) {
        for buffer in self.back.try_iter() {
            if self.sizes.contains(&buffer.size) && self.buffers.len() < MAX_SPARE {
                self.buffers.push(buffer);
            }
        }
    }

    /// Buffers of `sizes` bytes, a frame's planes', each a spare one or a
    /// new one; spare ones of other sizes are destroyed.
    fn take(&mut self, sizes: Vec<u64>) -> Vec<Buffer> {
        self.buffers.retain(|buffer| sizes.contains(&buffer.size));
        self.sizes = sizes;
        self.gather();
        (self.sizes.iter())
            .map(|&size| {
                let spare = self.buffers.iter().position(|each| each.size == size);
                match spare {
                    Some(at) => self.buffers.swap_remove(at),
                    None => made(&self.context, size),
                }
            })
            .collect()
    }
}

/// A new buffer of `size` bytes.
fn made(context: &Arc<gpu::Context>, size: u64) -> Buffer {
    Buffer {
        context: Arc::clone(context),
        buffer: context.create_buffer(gpu::BufferDesc {
            name: "plane",
            size: size.max(4),
            memory: gpu::Memory::Shared,
        }),
        size,
    }
}

/// A frame's planes on the GPU, a buffer each, given back as they're
/// dropped.
pub(crate) struct Planes {
    buffers: Vec<Buffer>,
    layout: Layout,
    give: Sender<Buffer>,
}

impl Planes {
    /// Returns the layout of the planes.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }
}

impl Drop for Planes {
    fn drop(&mut self) {
        for buffer in self.buffers.drain(..) {
            // Destroyed where what took it is gone.
            let _ = self.give.send(buffer);
        }
    }
}

/// The filters' pipelines.
struct Pipelines {
    deinterlace: gpu::ComputePipeline,
    columns: gpu::ComputePipeline,
    rows: gpu::ComputePipeline,
    deband: gpu::ComputePipeline,
}

/// The pipelines, made once, and the encoder their passes go in.
pub(crate) struct Gpu {
    context: Arc<gpu::Context>,
    encoder: gpu::CommandEncoder,
    pipelines: Pipelines,
    spare: Spare,
}

impl Gpu {
    /// Prepares the shaders. Returns an error if there is no GPU or if it
    /// cannot run them.
    pub fn new() -> Result<Self, String> {
        let context = context()?;
        let shader = context
            .try_create_shader(gpu::ShaderDesc {
                source: include_str!("filter.wgsl"),
            })
            .map_err(|err| format!("the filters' shader didn't compile: {err}"))?;
        let pipeline = |name, layout| {
            context.create_compute_pipeline(gpu::ComputePipelineDesc {
                name,
                data_layouts: &[layout],
                compute: shader.at(name),
            })
        };
        let (fields, edges) = (FieldData::layout(), EdgeData::layout());
        let bands = BandData::layout();
        let deinterlace = pipeline("deinterlace", &fields);
        let columns = pipeline("deblock_columns", &edges);
        let rows = pipeline("deblock_rows", &edges);
        let deband = pipeline("deband", &bands);
        let encoder = context.create_command_encoder(gpu::CommandEncoderDesc {
            name: "filters",
            buffer_count: 1,
        });
        Ok(Self {
            spare: Spare::new(Arc::clone(&context)),
            context,
            encoder,
            pipelines: Pipelines {
                deinterlace,
                columns,
                rows,
                deband,
            },
        })
    }

    /// Copies the planes of a frame to the GPU, and deblocks them if `deblock`
    /// is not `Off`.
    pub fn planes(&mut self, frame: &frame::Video, deblock: Deblock) -> Result<Planes, String> {
        let planes = self.uploaded(frame)?;
        if deblock == Deblock::Off {
            return Ok(planes);
        }
        let between = self.like(&planes);
        let made = self.like(&planes);
        self.run(|encoder, pipelines| {
            for (pipeline, from, into) in [
                (&pipelines.columns, &planes, &between),
                (&pipelines.rows, &between, &made),
            ] {
                let mut pass = encoder.compute("deblock");
                let mut pipeline = pass.with(pipeline);
                for (at, plane) in planes.layout.planes.iter().enumerate() {
                    let Some(edges) = Edges::of(deblock, plane.bits, plane.chroma) else {
                        continue;
                    };
                    pipeline.bind(
                        0,
                        &EdgeData {
                            plane: Shape::of(plane),
                            edges,
                            source: from.buffers[at].buffer.into(),
                            made: into.buffers[at].buffer.into(),
                        },
                    );
                    pipeline.dispatch(groups(plane));
                }
            }
        })?;
        Ok(made)
    }

    /// Returns the two deinterlaced fields of a frame, in the order in which
    /// they are shown.
    ///
    /// `around` contains the previous frame, the frame itself and the next
    /// frame. `top_first` is whether the top field is shown first.
    pub fn fields(&mut self, around: [&Planes; 3], top_first: bool) -> Result<[Planes; 2], String> {
        let [before, now, after] = around;
        let made = [self.like(now), self.like(now)];
        self.run(|encoder, pipelines| {
            let mut pass = encoder.compute("deinterlace");
            let mut pipeline = pass.with(&pipelines.deinterlace);
            for (index, field) in made.iter().enumerate() {
                let second = index == 1;
                let field_of = Field {
                    keep: u32::from(top_first == second),
                    second: u32::from(second),
                };
                for (at, plane) in now.layout.planes.iter().enumerate() {
                    pipeline.bind(
                        0,
                        &FieldData {
                            plane: Shape::of(plane),
                            field: field_of,
                            before: before.buffers[at].buffer.into(),
                            now: now.buffers[at].buffer.into(),
                            after: after.buffers[at].buffer.into(),
                            made: field.buffers[at].buffer.into(),
                        },
                    );
                    pipeline.dispatch(groups(plane));
                }
            }
        })?;
        Ok(made)
    }

    /// Returns the planes debanded with the strength `deband`.
    pub fn debanded(&mut self, planes: &Planes, deband: Deband) -> Result<Planes, String> {
        let made = self.like(planes);
        self.run(|encoder, pipelines| {
            let mut pass = encoder.compute("deband");
            let mut pipeline = pass.with(&pipelines.deband);
            for (at, plane) in planes.layout.planes.iter().enumerate() {
                let Some(bands) = Bands::of(deband, plane.bits) else {
                    continue;
                };
                pipeline.bind(
                    0,
                    &BandData {
                        plane: Shape::of(plane),
                        bands,
                        source: planes.buffers[at].buffer.into(),
                        made: made.buffers[at].buffer.into(),
                    },
                );
                pipeline.dispatch(groups(plane));
            }
        })?;
        Ok(made)
    }

    /// Converts the planes to a frame with the format, the size and the
    /// properties of `like`.
    pub fn frame(&mut self, planes: &Planes, like: &frame::Video) -> Result<frame::Video, String> {
        let mut made = layout::like(like).ok_or("no frame to copy a filtered one into")?;
        for (index, (buffer, plane)) in planes.buffers.iter().zip(&planes.layout.planes).enumerate()
        {
            let (data, stride_to) = ffmpeg_safe::plane_mut(&mut made, index)
                .ok_or("a frame's plane couldn't be had")?;
            let from = stride(plane) as usize;
            let row = plane.row_bytes();
            for y in 0..plane.height as usize {
                let into = data
                    .get_mut(y * stride_to..)
                    .and_then(|rest| rest.get_mut(..row))
                    .ok_or("a frame's plane is smaller than its picture")?;
                // SAFETY: the buffer is mapped, `size(plane)` long, which
                // holds the row; every pass writing it was waited for.
                let bytes =
                    unsafe { std::slice::from_raw_parts(buffer.buffer.data().add(y * from), row) };
                into.copy_from_slice(bytes);
            }
        }
        Ok(made)
    }

    /// The planes of `frame`, in memory, copied into buffers.
    fn uploaded(&mut self, frame: &frame::Video) -> Result<Planes, String> {
        let layout = Layout::of(frame)
            .ok_or_else(|| format!("frames of {:?} aren't filtered", frame.format()))?;
        let planes = self.of_layout(layout);
        for (index, (buffer, plane)) in planes.buffers.iter().zip(&planes.layout.planes).enumerate()
        {
            let (data, stride_from) =
                ffmpeg_safe::plane(frame, index).ok_or("a frame's plane couldn't be read")?;
            let into = stride(plane) as usize;
            let row = plane.row_bytes();
            for y in 0..plane.height as usize {
                let bytes = data
                    .get(y * stride_from..)
                    .and_then(|rest| rest.get(..row))
                    .ok_or("a frame's plane is smaller than its picture")?;
                // SAFETY: the buffer is mapped, `size(plane)` long, which
                // holds the row, and no pass is using it.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        bytes.as_ptr(),
                        buffer.buffer.data().add(y * into),
                        row,
                    );
                }
            }
        }
        Ok(planes)
    }

    /// Buffers for the planes `layout` says.
    fn of_layout(&mut self, layout: Layout) -> Planes {
        let buffers = self.spare.take(layout.planes.iter().map(size).collect());
        Planes {
            buffers,
            layout,
            give: self.spare.give.clone(),
        }
    }

    /// Planes like `planes`, to write.
    fn like(&mut self, planes: &Planes) -> Planes {
        self.of_layout(planes.layout.clone())
    }

    /// Run the passes `encode` encodes, in order, and wait for them.
    fn run(
        &mut self,
        encode: impl FnOnce(&mut gpu::CommandEncoder, &Pipelines),
    ) -> Result<(), String> {
        self.encoder.start();
        encode(&mut self.encoder, &self.pipelines);
        let ran = self.context.submit(&mut self.encoder);
        if self.context.wait_for(&ran, !0) {
            Ok(())
        } else {
            Err("the GPU's filter passes didn't finish".into())
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let pipelines = &mut self.pipelines;
        for pipeline in [
            &mut pipelines.deinterlace,
            &mut pipelines.columns,
            &mut pipelines.rows,
            &mut pipelines.deband,
        ] {
            self.context.destroy_compute_pipeline(pipeline);
        }
        self.context.destroy_command_encoder(&mut self.encoder);
    }
}

/// Workgroups enough for a thread for each word of `plane`.
fn groups(plane: &Plane) -> [u32; 3] {
    let words = (plane.row_bytes() as u32).div_ceil(4);
    [words.div_ceil(GROUP), plane.height.div_ceil(GROUP), 1]
}

#[cfg(test)]
#[path = "tests/filter+linux.rs"]
mod tests;
