//! Plays: video frames' planes drawn with blade (see PLAYS.md), in
//! textures of their own, uploaded once for each frame while it is on
//! screen, the parameters `fs_yuv` converts them with as it draws them,
//! and ProRes RAW's mosaics, developed once for each frame as they are
//! uploaded. A Dolby Vision shot's tone detail is readied at the frame's
//! size, its differences drawn then blurred across and down, once for each
//! frame and shot, and the table its colors are squeezed into BT.709's
//! gamut by uploaded once for each squeeze.

use crate::{PaintSurface, RAW_PARAMS_SIZE, Scene, YuvFrame, YuvLayout, YuvTransfer};
use blade_graphics::{self as gpu, ShaderData as _};
use blade_util::{BufferBelt, BufferBeltDescriptor};
use bytemuck::{Pod, Zeroable};
use collections::FxHashMap;
use hdr::{
    GRADED_WHITE_NITS, GamutSqueeze, HUES, INTENSITIES, Primaries, REFERENCE_WHITE_NITS,
    Squeezes,
    SCENE_PARAMS, SHOT_DETAIL_PARAM, SHOT_PARAMS, TONE_PARAMS, WHOLE_PICTURE,
};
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
    /// SDR white in nits where the shot's colors are squeezed into BT.709's
    /// gamut, by the table `t_yuv_gamut` holds; 0 where they aren't.
    gamut_white: f32,
    /// The step between two values of what's drawn into, where the video's
    /// colors are spread over them; 0 where it's fine enough.
    step: f32,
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
    /// The part of its frames the shot's picture fills, which tone detail
    /// is held within (`ShotFit::picture`).
    picture: [f32; 4],
    /// `Content`: the view into the sphere the frames cover, if it's one,
    /// its directions, what they cover and its mapping, then the part shown.
    sphere: [[f32; 4]; 4],
    sphere_mapping: [u32; 4],
    part: [f32; 8],
}

impl YuvParams {
    /// For `surface`, its shot's colors `squeezed` into BT.709's gamut, or not.
    pub(super) fn new(surface: &PaintSurface, squeezed: bool) -> Self {
        let frame = &surface.frame;
        let color = frame.color();
        let content = surface.content.corners();
        let (sphere, part) = (surface.content.sphere, surface.content.part);
        // The swapchain's top is SDR white, Dolby's 100 nits, and its
        // primaries BT.709's.
        let shot_fit =
            (surface.shot_curve).map(|curve| curve.fitted(GRADED_WHITE_NITS, Primaries::Bt709));
        let gamut_white = shot_fit.filter(|_| squeezed).map_or(0., |fit| fit.white);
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
            gamut_white,
            step: 0.,
            scene_curve: bytemuck::cast(surface.scene_curve.map_or(
                [0.; SCENE_PARAMS],
                |curve| {
                    // Reference white is SDR white, the swapchain's top.
                    curve.params(REFERENCE_WHITE_NITS)
                },
            )),
            shot_curve: bytemuck::cast(shot_fit.map_or([0.; SHOT_PARAMS], |fit| fit.params())),
            // Under the swapchain's top, SDR white.
            tone_curve: bytemuck::cast(surface.tone_curve.params(1., color.peak_nits)),
            raw: frame.raw().map_or([[0; 4]; RAW_PARAMS_SIZE / 16], |raw| {
                bytemuck::cast::<[u8; RAW_PARAMS_SIZE], _>(*raw)
            }),
            picture: shot_fit.map_or(WHOLE_PICTURE, |fit| fit.picture),
            sphere: [sphere.forward, sphere.across, sphere.down, sphere.covers],
            sphere_mapping: [sphere.mapping as u32, 0, 0, 0],
            part: bytemuck::cast([part.origin, part.across, part.down, [0.; 2]]),
        }
    }

    /// Whether the shot keeps tone detail, which only HDR has.
    fn keeps_tone_detail(&self) -> bool {
        self.transfer != 0 && self.shot_curve[SHOT_DETAIL_PARAM / 4][SHOT_DETAIL_PARAM % 4] > 0.
    }

    /// The fitted shot, as bits: what tone detail is readied for.
    fn shot(&self) -> [u32; SHOT_PARAMS] {
        bytemuck::cast(self.shot_curve)
    }

    /// Keep none of the shot's tone detail, where it wasn't readied.
    fn without_tone_detail(&mut self) {
        self.shot_curve[SHOT_DETAIL_PARAM / 4][SHOT_DETAIL_PARAM % 4] = 0.;
    }
}

/// The step between two values of a target of `format`, where video's colors
/// fall between them. A window's is 8 bits; half floats are fine enough.
fn step_of(format: gpu::TextureFormat) -> f32 {
    match format {
        gpu::TextureFormat::Rgba16Float => 0.,
        _ => 1. / 255.,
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
    /// Its shot's tone detail, where it was readied.
    detail: Option<Detail>,
    drawn: bool,
}

/// A squeeze's table on the GPU, and whether a frame drawn this frame is
/// squeezed by it.
struct GamutTexture {
    squeeze: Arc<GamutSqueeze>,
    texture: PlaneTexture,
    drawn: bool,
}

/// A frame's tone detail, readied for a shot: its blur, then its blur
/// across, at the frame's size.
struct Detail {
    shot: [u32; SHOT_PARAMS],
    textures: [PlaneTexture; 2],
}

/// The frames on screen, uploaded, and textures to upload others into.
pub(super) struct YuvTextures {
    gpu: Arc<gpu::Context>,
    upload_belt: BufferBelt,
    frames: FxHashMap<u64, Uploaded>,
    /// This renderer's own squeezes, found by their gamuts.
    squeezes: Squeezes,
    /// The tables of the squeezes of the frames on screen.
    gamuts: Vec<GamutTexture>,
    /// Textures no frame on screen uses any more, to use again.
    spare: Vec<PlaneTexture>,
}

/// What a mosaic's picture is developed into: its light, relative to SDR
/// white.
const DEVELOPED_FORMAT: gpu::TextureFormat = gpu::TextureFormat::Rgba16Float;

/// What tone detail's differences and their blur are drawn into.
const DETAIL_FORMAT: gpu::TextureFormat = gpu::TextureFormat::R16Float;

/// What a squeeze's table is uploaded into: the screen's edge and how hard
/// it squeezes, at each of its intensities and hues.
const GAMUT_FORMAT: gpu::TextureFormat = gpu::TextureFormat::Rg32Float;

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
            squeezes: Squeezes::default(),
            gamuts: Vec::new(),
            spare: Vec::new(),
        }
    }

    /// Upload the frames in `surfaces` that aren't yet, and the tables of
    /// their squeezes, with copies on `encoder` before the frame's render
    /// pass; hand back the ProRes RAW frames among them, to develop before
    /// it.
    fn prepare(
        &mut self,
        surfaces: &[PaintSurface],
        encoder: &mut gpu::CommandEncoder,
    ) -> Vec<u64> {
        for uploaded in self.frames.values_mut() {
            uploaded.drawn = false;
        }
        for gamut in &mut self.gamuts {
            gamut.drawn = false;
        }
        let mut created = Vec::new();
        let mut copies = Vec::new();
        let mut developing = Vec::new();
        for surface in surfaces {
            if let Some(squeeze) = self.squeeze(surface) {
                self.upload_gamut(squeeze, &mut created, &mut copies);
            }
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
                    detail: None,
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

    /// A texture holding `squeeze`'s table, once the `copies` are made,
    /// drawn this frame.
    fn upload_gamut(
        &mut self,
        squeeze: Arc<GamutSqueeze>,
        created: &mut Vec<gpu::Texture>,
        copies: &mut Vec<(gpu::BufferPiece, u32, gpu::Texture, (u32, u32))>,
    ) {
        if let Some(gamut) = (self.gamuts.iter_mut()).find(|g| Arc::ptr_eq(&g.squeeze, &squeeze)) {
            gamut.drawn = true;
            return;
        }
        let size = (HUES as u32, INTENSITIES as u32);
        let texture = self.texture(GAMUT_FORMAT, size, created);
        let bytes: &[u8] = bytemuck::cast_slice(squeeze.table());
        let data = self.upload_belt.alloc_bytes(bytes, &self.gpu);
        copies.push((data, size.0 * 8, texture.texture, size));
        self.gamuts.push(GamutTexture {
            squeeze,
            texture,
            drawn: true,
        });
    }

    /// How `surface`'s Dolby Vision shot squeezes its colors from the gamut
    /// of the display it was mastered on into BT.709's, the swapchain's, if
    /// it does.
    fn squeeze(&mut self, surface: &PaintSurface) -> Option<Arc<GamutSqueeze>> {
        surface
            .shot_curve?
            .squeeze(Primaries::Bt709, &mut self.squeezes)
    }

    /// The view of the table of `surface`'s squeeze, if it has one and it's
    /// uploaded.
    fn gamut(&mut self, surface: &PaintSurface) -> Option<gpu::TextureView> {
        let squeeze = self.squeeze(surface)?;
        (self.gamuts.iter())
            .find(|gamut| Arc::ptr_eq(&gamut.squeeze, &squeeze))
            .map(|gamut| gamut.texture.view)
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
            usage: if format == DEVELOPED_FORMAT || format == DETAIL_FORMAT {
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

    /// Frame `id`'s tone detail, as readied for `shot`.
    fn detail(&self, id: u64, shot: [u32; SHOT_PARAMS]) -> Option<gpu::TextureView> {
        let detail = self.frames.get(&id)?.detail.as_ref()?;
        (detail.shot == shot).then_some(detail.textures[0].view)
    }

    /// Textures for frame `id`'s tone detail for `shot`, its blur then its
    /// blur across, to ready with draws on `encoder`; none where it's
    /// readied for it already, or the frame isn't uploaded.
    fn detail_to_ready(
        &mut self,
        id: u64,
        shot: [u32; SHOT_PARAMS],
        encoder: &mut gpu::CommandEncoder,
    ) -> Option<[gpu::TextureView; 2]> {
        let uploaded = self.frames.get_mut(&id)?;
        if let Some(detail) = &mut uploaded.detail {
            if detail.shot == shot {
                return None;
            }
            detail.shot = shot;
            return Some(detail.textures.each_ref().map(|texture| texture.view));
        }
        let size = (uploaded.planes.first()?).size;
        let mut created = Vec::new();
        let textures = [(); 2].map(|_| self.texture(DETAIL_FORMAT, size, &mut created));
        for texture in created {
            encoder.init_texture(texture);
        }
        let views = textures.each_ref().map(|texture| texture.view);
        self.frames.get_mut(&id)?.detail = Some(Detail { shot, textures });
        Some(views)
    }

    /// Once the frame is submitted and the one before it is done: frames
    /// not drawn in it, and squeezes none of its frames is squeezed by,
    /// give their textures back, as nothing uses them now.
    pub(super) fn after_frame(&mut self, sync_point: &gpu::SyncPoint) {
        self.upload_belt.flush(sync_point);
        let (drawn, gone) = std::mem::take(&mut self.gamuts)
            .into_iter()
            .partition(|gamut| gamut.drawn);
        self.gamuts = drawn;
        self.spare
            .extend(gone.into_iter().map(|gamut: GamutTexture| gamut.texture));
        let gone: Vec<u64> = self
            .frames
            .iter()
            .filter(|(_, uploaded)| !uploaded.drawn)
            .map(|(&id, _)| id)
            .collect();
        for id in gone {
            if let Some(uploaded) = self.frames.remove(&id) {
                self.spare.extend(uploaded.planes);
                self.spare.extend(
                    uploaded
                        .detail
                        .into_iter()
                        .flat_map(|detail| detail.textures),
                );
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
            .flat_map(|(_, uploaded)| {
                let detail = uploaded
                    .detail
                    .into_iter()
                    .flat_map(|detail| detail.textures);
                uploaded.planes.into_iter().chain(detail)
            })
            .chain(self.gamuts.drain(..).map(|gamut| gamut.texture))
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
    t_yuv_detail: gpu::TextureView,
    t_yuv_gamut: gpu::TextureView,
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
    /// Draws tone detail's differences, then blurs them across, then down.
    detail: [gpu::RenderPipeline; 3],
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
        // A triangle over all of a target of `format`.
        let covering = |name, fragment, format| {
            gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name,
                data_layouts: &[&ShaderYuvData::layout()],
                vertex: shader.at("vs_raw_develop"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at(fragment)),
                color_targets: &[gpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: gpu::ColorWrites::default(),
                }],
                multisample_state: gpu::MultisampleState::default(),
            })
        };
        Self {
            planes: drawing("yuv", "fs_yuv"),
            raw: drawing("yuv-raw", "fs_yuv_raw"),
            develop: covering("yuv-raw-develop", "fs_raw_develop", DEVELOPED_FORMAT),
            detail: [
                covering("yuv-differences", "fs_yuv_differences", DETAIL_FORMAT),
                covering("yuv-detail-across", "fs_yuv_detail_across", DETAIL_FORMAT),
                covering("yuv-detail-down", "fs_yuv_detail_down", DETAIL_FORMAT),
            ],
        }
    }

    pub(super) fn destroy(&mut self, gpu: &gpu::Context) {
        gpu.destroy_render_pipeline(&mut self.planes);
        gpu.destroy_render_pipeline(&mut self.raw);
        gpu.destroy_render_pipeline(&mut self.develop);
        for pipeline in &mut self.detail {
            gpu.destroy_render_pipeline(pipeline);
        }
    }
}

impl BladeRenderer {
    /// Upload the frames `scene` draws that aren't yet, before its render
    /// pass, develop the ProRes RAW frames among them, and ready the tone
    /// detail of the shots that keep some.
    pub(super) fn upload_frames(&mut self, scene: &Scene) {
        let developing = self.yuv.prepare(&scene.surfaces, &mut self.command_encoder);
        self.develop_mosaics(scene, &developing);
        self.ready_tone_detail(scene);
    }

    /// Ready the tone detail of each HDR frame `scene` draws whose shot
    /// keeps some, once for each frame and shot: its differences drawn at
    /// its size, then blurred across, then down.
    fn ready_tone_detail(&mut self, scene: &Scene) {
        for surface in &scene.surfaces {
            let frame = &surface.frame;
            // Read before its colors are squeezed.
            let yuv_params = YuvParams::new(surface, false);
            if frame.raw().is_some() || !yuv_params.keeps_tone_detail() {
                continue;
            }
            let Some([y, cb, cr]) = self.yuv.views(frame.id()) else {
                continue;
            };
            let Some([blurred, across]) = (self.yuv).detail_to_ready(
                frame.id(),
                yuv_params.shot(),
                &mut self.command_encoder,
            ) else {
                continue;
            };
            // What each draw reads, and what it draws into: none of its
            // own while it draws the differences.
            for (pipeline, from, to) in
                [(0, y, blurred), (1, blurred, across), (2, across, blurred)]
            {
                if let mut pass = self.command_encoder.render(
                    "tone detail",
                    gpu::RenderTargetSet {
                        colors: &[gpu::RenderTarget {
                            view: to,
                            init_op: gpu::InitOp::DontCare,
                            finish_op: gpu::FinishOp::Store,
                        }],
                        depth_stencil: None,
                    },
                ) {
                    let mut encoder = pass.with(&self.pipelines.yuv.detail[pipeline]);
                    encoder.bind(
                        0,
                        &ShaderYuvData {
                            globals: GlobalParams::zeroed(),
                            yuv_params,
                            t_yuv_y: y,
                            t_yuv_cb: cb,
                            t_yuv_cr: cr,
                            s_yuv: self.atlas_sampler,
                            t_yuv_detail: from,
                            t_yuv_gamut: y,
                        },
                    );
                    encoder.draw(0, 3, 0, 1);
                }
            }
        }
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
                        yuv_params: YuvParams::new(surface, false),
                        t_yuv_y: mosaic,
                        t_yuv_cb: mosaic,
                        t_yuv_cr: mosaic,
                        s_yuv: self.atlas_sampler,
                        t_yuv_detail: mosaic,
                        t_yuv_gamut: mosaic,
                    },
                );
                encoder.draw(0, 3, 0, 1);
            }
        }
    }
}

/// Draw the frames of `surfaces` uploaded to `textures` in `pass`, a
/// ProRes RAW frame's developed picture by its pipeline of `pipelines`,
/// and another's planes by theirs, converted as they are drawn. `pass` draws
/// into a texture in `format`.
pub(super) fn draw(
    surfaces: &[PaintSurface],
    pass: &mut gpu::RenderCommandEncoder,
    pipelines: &YuvPipelines,
    textures: &mut YuvTextures,
    globals: GlobalParams,
    sampler: gpu::Sampler,
    format: gpu::TextureFormat,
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
        // The table of its squeeze into BT.709's gamut, or none.
        let gamut = textures.gamut(surface);
        // Its tone detail, as readied for its shot, or none.
        let mut yuv_params = YuvParams::new(surface, gamut.is_some());
        yuv_params.step = step_of(format);
        let detail = textures.detail(surface.frame.id(), yuv_params.shot());
        if detail.is_none() {
            yuv_params.without_tone_detail();
        }
        encoder.bind(
            0,
            &ShaderYuvData {
                globals,
                yuv_params,
                t_yuv_y,
                t_yuv_cb,
                t_yuv_cr,
                s_yuv: sampler,
                t_yuv_detail: detail.unwrap_or(t_yuv_y),
                t_yuv_gamut: gamut.unwrap_or(t_yuv_y),
            },
        );
        encoder.draw(0, 4, 0, 1);
    }
}

#[cfg(test)]
#[path = "tests/yuv.rs"]
mod tests;
