//! Plays: video frames' planes drawn with blade (see PLAYS.md), in
//! textures of their own, uploaded once for each frame while it is on
//! screen, the parameters `fs_yuv` converts them with as it draws them,
//! and ProRes RAW's mosaics, developed once for each frame as they are
//! uploaded.

use crate::{PaintSurface, RAW_PARAMS_SIZE, Scene, YuvFrame, YuvLayout, YuvTransfer};
use blade_graphics::{self as gpu, ShaderData as _};
use blade_util::{BufferBelt, BufferBeltDescriptor};
use bytemuck::{Pod, Zeroable};
use collections::FxHashMap;
use hdr::{GRADED_WHITE_NITS, REFERENCE_WHITE_NITS, SCENE_PARAMS, SHOT_PARAMS, TONE_PARAMS};
use std::sync::Arc;

use super::{BladeRenderer, GlobalParams, PodBounds};

/// Matches `YuvParams` in `shaders/yuv.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct YuvParams {
    bounds: PodBounds,
    content_mask: PodBounds,
    content_origin_across: [f32; 4],
    content_down: [f32; 4],
    ycbcr_to_rgb: [[f32; 4]; 4],
    to_srgb_primaries: [[f32; 4]; 4],
    transfer: u32,
    gamma: f32,
    planar: u32,
    wide: u32,
    chroma_siting: [f32; 4],
    /// 0 when it isn't known.
    peak_nits: f32,
    /// How it's scaled up, as `Upscaling` numbers it.
    upscaling: u32,
    _padding: [f32; 2],
    /// HDR10+'s curve for the scene fitted under SDR white, its degree 0
    /// without one (`SceneCurve::params`).
    scene_curve: [[f32; 4]; SCENE_PARAMS / 4],
    /// Dolby Vision's curve for the shot fitted to an SDR screen, its
    /// first float 0 without one (`ShotFit::params`).
    shot_curve: [[f32; 4]; SHOT_PARAMS / 4],
    /// Plays' curve fitted to an SDR screen, which tone maps by neither
    /// (`ToneCurve::params`).
    tone_curve: [[f32; 4]; TONE_PARAMS / 4],
    /// How a mosaic develops (`YuvFrame::raw`); none for other frames.
    raw: [[u32; 4]; RAW_PARAMS_SIZE / 16],
}

impl YuvParams {
    pub(super) fn new(surface: &PaintSurface) -> Self {
        let frame = &surface.frame;
        let color = frame.color();
        let content = surface.content;
        Self {
            bounds: surface.bounds.into(),
            content_mask: surface.content_mask.bounds.into(),
            content_origin_across: [
                content.origin[0],
                content.origin[1],
                content.across[0],
                content.across[1],
            ],
            content_down: [content.down[0], content.down[1], 0., 0.],
            ycbcr_to_rgb: color.ycbcr_to_rgb,
            to_srgb_primaries: color.to_srgb_primaries,
            transfer: match color.transfer {
                YuvTransfer::Sdr => 0,
                YuvTransfer::Pq => 1,
                YuvTransfer::Hlg => 2,
            },
            gamma: surface.gamma,
            planar: (frame.layout() == YuvLayout::Planar) as u32,
            wide: frame.is_wide() as u32,
            chroma_siting: [color.chroma_siting[0], color.chroma_siting[1], 0., 0.],
            peak_nits: color.peak_nits.unwrap_or(0.),
            upscaling: surface.upscaling as u32,
            _padding: [0.; 2],
            scene_curve: bytemuck::cast(surface.scene_curve.map_or(
                [0.; SCENE_PARAMS],
                |curve| {
                    // Reference white is SDR white, the swapchain's top.
                    curve.params(REFERENCE_WHITE_NITS)
                },
            )),
            shot_curve: bytemuck::cast(surface.shot_curve.map_or([0.; SHOT_PARAMS], |curve| {
                // The swapchain's top is SDR white, Dolby's 100 nits.
                curve.fitted(GRADED_WHITE_NITS).params()
            })),
            // Under the swapchain's top, SDR white.
            tone_curve: bytemuck::cast(surface.tone_curve.params(1., color.peak_nits)),
            raw: frame.raw().map_or([[0; 4]; RAW_PARAMS_SIZE / 16], |raw| {
                bytemuck::cast::<[u8; RAW_PARAMS_SIZE], _>(*raw)
            }),
        }
    }
}

/// A texture for one plane.
struct PlaneTexture {
    texture: gpu::Texture,
    view: gpu::TextureView,
    format: gpu::TextureFormat,
    size: (u32, u32),
}

/// A frame's planes on the GPU, and whether it was drawn this frame. A
/// mosaic's are its samples and the picture they develop into.
struct Uploaded {
    planes: Vec<PlaneTexture>,
    drawn: bool,
}

/// The frames on screen, uploaded, and textures to upload others into.
pub(super) struct YuvTextures {
    gpu: Arc<gpu::Context>,
    upload_belt: BufferBelt,
    frames: FxHashMap<u64, Uploaded>,
    /// Textures no frame on screen uses any more, to use again.
    spare: Vec<PlaneTexture>,
}

/// What a mosaic's picture is developed into: its light, relative to SDR
/// white.
const DEVELOPED_FORMAT: gpu::TextureFormat = gpu::TextureFormat::Rgba16Float;

/// How a plane's samples go in a texture: 8-bit ones as they are, 16-bit
/// ones as their two bytes in two channels (blade has no 16-bit unorm
/// formats), which `fs_yuv` puts back together.
fn plane_format(wide: bool, channels: u32) -> (gpu::TextureFormat, u32) {
    match (wide, channels) {
        (false, 1) => (gpu::TextureFormat::R8Unorm, 1),
        (false, _) => (gpu::TextureFormat::Rg8Unorm, 2),
        (true, 1) => (gpu::TextureFormat::Rg8Unorm, 2),
        (true, _) => (gpu::TextureFormat::Rgba8Unorm, 4),
    }
}

impl YuvTextures {
    pub(super) fn new(gpu: &Arc<gpu::Context>) -> Self {
        Self {
            gpu: Arc::clone(gpu),
            upload_belt: BufferBelt::new(BufferBeltDescriptor {
                memory: gpu::Memory::Upload,
                min_chunk_size: 0x100000,
                alignment: 64,
            }),
            frames: FxHashMap::default(),
            spare: Vec::new(),
        }
    }

    /// Upload the frames in `surfaces` that aren't yet, with copies on
    /// `encoder` before the frame's render pass; hand back the ProRes RAW
    /// frames among them, to develop before it.
    fn prepare(
        &mut self,
        surfaces: &[PaintSurface],
        encoder: &mut gpu::CommandEncoder,
    ) -> Vec<u64> {
        for uploaded in self.frames.values_mut() {
            uploaded.drawn = false;
        }
        let mut created = Vec::new();
        let mut copies = Vec::new();
        let mut developing = Vec::new();
        for surface in surfaces {
            let frame = &surface.frame;
            if let Some(uploaded) = self.frames.get_mut(&frame.id()) {
                uploaded.drawn = true;
                continue;
            }
            let mut planes = self.upload(frame, &mut created, &mut copies);
            if let Some(raw) = frame.raw() {
                let (_, size) = crate::yuv_frame::raw_frame(raw);
                planes.push(self.texture(DEVELOPED_FORMAT, size, &mut created));
                developing.push(frame.id());
            }
            self.frames.insert(
                frame.id(),
                Uploaded {
                    planes,
                    drawn: true,
                },
            );
        }
        for texture in created {
            encoder.init_texture(texture);
        }
        if copies.is_empty() {
            return developing;
        }
        let mut transfers = encoder.transfer("video frames");
        for (data, bytes_per_row, texture, (width, height)) in copies {
            transfers.copy_buffer_to_texture(
                data,
                bytes_per_row,
                gpu::TexturePiece {
                    texture,
                    mip_level: 0,
                    array_layer: 0,
                    origin: [0, 0, 0],
                },
                gpu::Extent {
                    width,
                    height,
                    depth: 1,
                },
            );
        }
        developing
    }

    /// Textures holding `frame`'s planes, once the `copies` are made.
    fn upload(
        &mut self,
        frame: &YuvFrame,
        created: &mut Vec<gpu::Texture>,
        copies: &mut Vec<(gpu::BufferPiece, u32, gpu::Texture, (u32, u32))>,
    ) -> Vec<PlaneTexture> {
        frame
            .plane_sizes()
            .into_iter()
            .zip(frame.planes())
            .map(|((width, height, channels), bytes)| {
                let (format, texel_bytes) = plane_format(frame.is_wide(), channels);
                let plane = self.texture(format, (width, height), created);
                let data = self.upload_belt.alloc_bytes(bytes, &self.gpu);
                copies.push((data, width * texel_bytes, plane.texture, (width, height)));
                plane
            })
            .collect()
    }

    /// A spare texture of this format and size, or a new one.
    fn texture(
        &mut self,
        format: gpu::TextureFormat,
        size: (u32, u32),
        created: &mut Vec<gpu::Texture>,
    ) -> PlaneTexture {
        if let Some(index) = self
            .spare
            .iter()
            .position(|t| t.format == format && t.size == size)
        {
            return self.spare.swap_remove(index);
        }
        let texture = self.gpu.create_texture(gpu::TextureDesc {
            name: "video plane",
            format,
            size: gpu::Extent {
                width: size.0,
                height: size.1,
                depth: 1,
            },
            array_layer_count: 1,
            mip_level_count: 1,
            sample_count: 1,
            dimension: gpu::TextureDimension::D2,
            usage: if format == DEVELOPED_FORMAT {
                gpu::TextureUsage::TARGET | gpu::TextureUsage::RESOURCE
            } else {
                gpu::TextureUsage::COPY | gpu::TextureUsage::RESOURCE
            },
            external: None,
        });
        let view = self.gpu.create_texture_view(
            texture,
            gpu::TextureViewDesc {
                name: "video plane",
                format,
                dimension: gpu::ViewDimension::D2,
                subresources: &Default::default(),
            },
        );
        created.push(texture);
        PlaneTexture {
            texture,
            view,
            format,
            size,
        }
    }

    /// The views of frame `id`'s Y, Cb and Cr planes; Cb and Cr are the same
    /// when they are interleaved in one, and a mosaic's picture.
    fn views(&self, id: u64) -> Option<[gpu::TextureView; 3]> {
        let planes = &self.frames.get(&id)?.planes;
        let view = |index: usize| planes[index.min(planes.len() - 1)].view;
        Some([view(0), view(1), view(2)])
    }

    /// Once the frame is submitted and the one before it is done: frames
    /// not drawn in it give their textures back, as nothing uses them now.
    pub(super) fn after_frame(&mut self, sync_point: &gpu::SyncPoint) {
        self.upload_belt.flush(sync_point);
        let gone: Vec<u64> = self
            .frames
            .iter()
            .filter(|(_, uploaded)| !uploaded.drawn)
            .map(|(&id, _)| id)
            .collect();
        for id in gone {
            if let Some(uploaded) = self.frames.remove(&id) {
                self.spare.extend(uploaded.planes);
            }
        }
        // Keep enough to reuse for the next frames of the videos on screen,
        // which each replace theirs.
        const SPARE: usize = 12;
        let in_use: usize = self.frames.values().map(|u| u.planes.len()).sum();
        while self.spare.len() > SPARE.max(in_use) {
            let plane = self.spare.remove(0);
            self.destroy_plane(plane);
        }
    }

    fn destroy_plane(&self, plane: PlaneTexture) {
        self.gpu.destroy_texture_view(plane.view);
        self.gpu.destroy_texture(plane.texture);
    }

    pub(super) fn destroy(&mut self) {
        let planes: Vec<PlaneTexture> = self
            .frames
            .drain()
            .flat_map(|(_, uploaded)| uploaded.planes)
            .chain(self.spare.drain(..))
            .collect();
        for plane in planes {
            self.destroy_plane(plane);
        }
        self.upload_belt.destroy(&self.gpu);
    }
}

/// A video frame's planes and how to convert them.
#[derive(blade_macros::ShaderData)]
struct ShaderYuvData {
    globals: GlobalParams,
    yuv_params: YuvParams,
    t_yuv_y: gpu::TextureView,
    t_yuv_cb: gpu::TextureView,
    t_yuv_cr: gpu::TextureView,
    s_yuv: gpu::Sampler,
}

/// What draws video frames' planes and ProRes RAW's pictures, and what
/// develops those from their mosaics.
pub(super) struct YuvPipelines {
    /// Converts a frame's planes as it draws them.
    planes: gpu::RenderPipeline,
    /// Draws a ProRes RAW frame's picture, developed from its mosaic.
    raw: gpu::RenderPipeline,
    /// Develops a mosaic into its picture.
    develop: gpu::RenderPipeline,
}

impl YuvPipelines {
    /// The pipelines, from `shader`, drawing into `color_targets`.
    pub(super) fn new(
        gpu: &gpu::Context,
        shader: &gpu::Shader,
        color_targets: &[gpu::ColorTargetState],
    ) -> Self {
        let drawing = |name, fragment| {
            gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name,
                data_layouts: &[&ShaderYuvData::layout()],
                vertex: shader.at("vs_yuv"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at(fragment)),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            })
        };
        Self {
            planes: drawing("yuv", "fs_yuv"),
            raw: drawing("yuv-raw", "fs_yuv_raw"),
            develop: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "yuv-raw-develop",
                data_layouts: &[&ShaderYuvData::layout()],
                vertex: shader.at("vs_raw_develop"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_raw_develop")),
                color_targets: &[gpu::ColorTargetState {
                    format: DEVELOPED_FORMAT,
                    blend: None,
                    write_mask: gpu::ColorWrites::default(),
                }],
                multisample_state: gpu::MultisampleState::default(),
            }),
        }
    }

    pub(super) fn destroy(&mut self, gpu: &gpu::Context) {
        gpu.destroy_render_pipeline(&mut self.planes);
        gpu.destroy_render_pipeline(&mut self.raw);
        gpu.destroy_render_pipeline(&mut self.develop);
    }
}

impl BladeRenderer {
    /// Upload the frames `scene` draws that aren't yet, before its render
    /// pass, and develop the ProRes RAW frames among them.
    pub(super) fn upload_frames(&mut self, scene: &Scene) {
        let developing = self.yuv.prepare(&scene.surfaces, &mut self.command_encoder);
        self.develop_mosaics(scene, &developing);
    }

    /// Develop the ProRes RAW frames `developing`, just uploaded, each into
    /// its picture's texture, once, however often it's drawn.
    fn develop_mosaics(&mut self, scene: &Scene, developing: &[u64]) {
        for &id in developing {
            let Some(surface) = scene.surfaces.iter().find(|s| s.frame.id() == id) else {
                continue;
            };
            let Some([mosaic, developed, _]) = self.yuv.views(id) else {
                continue;
            };
            if let mut pass = self.command_encoder.render(
                "develop mosaic",
                gpu::RenderTargetSet {
                    colors: &[gpu::RenderTarget {
                        view: developed,
                        init_op: gpu::InitOp::DontCare,
                        finish_op: gpu::FinishOp::Store,
                    }],
                    depth_stencil: None,
                },
            ) {
                let mut encoder = pass.with(&self.pipelines.yuv.develop);
                encoder.bind(
                    0,
                    &ShaderYuvData {
                        globals: GlobalParams::zeroed(),
                        yuv_params: YuvParams::new(surface),
                        t_yuv_y: mosaic,
                        t_yuv_cb: mosaic,
                        t_yuv_cr: mosaic,
                        s_yuv: self.atlas_sampler,
                    },
                );
                encoder.draw(0, 3, 0, 1);
            }
        }
    }
}

/// Draw the frames of `surfaces` uploaded to `textures` in `pass`, a
/// ProRes RAW frame's developed picture by its pipeline of `pipelines`,
/// and another's planes by theirs, converted as they are drawn.
pub(super) fn draw(
    surfaces: &[PaintSurface],
    pass: &mut gpu::RenderCommandEncoder,
    pipelines: &YuvPipelines,
    textures: &YuvTextures,
    globals: GlobalParams,
    sampler: gpu::Sampler,
) {
    for surface in surfaces {
        let Some([t_yuv_y, t_yuv_cb, t_yuv_cr]) = textures.views(surface.frame.id()) else {
            continue;
        };
        let mut encoder = pass.with(if surface.frame.raw().is_some() {
            &pipelines.raw
        } else {
            &pipelines.planes
        });
        encoder.bind(
            0,
            &ShaderYuvData {
                globals,
                yuv_params: YuvParams::new(surface),
                t_yuv_y,
                t_yuv_cb,
                t_yuv_cr,
                s_yuv: sampler,
            },
        );
        encoder.draw(0, 4, 0, 1);
    }
}

#[cfg(test)]
#[path = "tests/yuv.rs"]
mod tests;
