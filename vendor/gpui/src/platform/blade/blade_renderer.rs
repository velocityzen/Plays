// Doing `if let` gives you nice scoping with passes/encoders
#![allow(irrefutable_let_patterns)]

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
use super::blade_yuv::{DEVELOPED_FORMAT, YuvParams, YuvTextures};
use super::{BladeAtlas, BladeContext};
use crate::{
    BACKDROP_LEVELS, Backdrop, Background, BlurLayer, Bounds, ClipEdge, ClipShape, Corners,
    DevicePixels, GpuSpecs, MonochromeSprite, Path, PlatformAtlas, Point, PolychromeSprite,
    PrimitiveBatch, ProjectionMatrix, Quad, ScaledPixels, Scene, Shadow, Size, Underline,
    Visualizer, backdrop_level_region, backdrop_level_size,
};
use blade_graphics as gpu;
use blade_util::{BufferBelt, BufferBeltDescriptor};
use bytemuck::{Pod, Zeroable};
#[cfg(target_os = "macos")]
use media::core_video::CVMetalTextureCache;
use std::sync::Arc;

const MAX_FRAME_TIME_MS: u32 = 10000;
/// Plays: what's under backdrops is halved into half floats.
const BACKDROP_LEVEL_FORMAT: gpu::TextureFormat = gpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlobalParams {
    viewport_size: [f32; 2],
    premultiplied_alpha: u32,
    pad: u32,
    /// Plays: see `BladeRenderer::set_window_shape`.
    window_shape: [f32; 4],
    window_radii: [f32; 4],
}

//Note: we can't use `Bounds` directly here because
// it doesn't implement Pod + Zeroable
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct PodBounds {
    origin: [f32; 2],
    size: [f32; 2],
}

impl From<Bounds<ScaledPixels>> for PodBounds {
    fn from(bounds: Bounds<ScaledPixels>) -> Self {
        Self {
            origin: [bounds.origin.x.0, bounds.origin.y.0],
            size: [bounds.size.width.0, bounds.size.height.0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SurfaceParams {
    bounds: PodBounds,
    content_mask: PodBounds,
}

#[derive(blade_macros::ShaderData)]
struct ShaderQuadsData {
    globals: GlobalParams,
    b_quads: gpu::BufferPiece,
    // Plays: see `ClipShape`.
    b_clip_shapes: gpu::BufferPiece,
    b_clip_edges: gpu::BufferPiece,
    b_clip_bands: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct ShaderShadowsData {
    globals: GlobalParams,
    b_shadows: gpu::BufferPiece,
}

/// Plays: see `Visualizer`.
#[derive(blade_macros::ShaderData)]
struct ShaderVisualizersData {
    globals: GlobalParams,
    b_visualizers: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct ShaderPathRasterizationData {
    globals: GlobalParams,
    b_path_vertices: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct ShaderPathsData {
    globals: GlobalParams,
    t_sprite: gpu::TextureView,
    s_sprite: gpu::Sampler,
    b_path_sprites: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct ShaderUnderlinesData {
    globals: GlobalParams,
    b_underlines: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct ShaderMonoSpritesData {
    globals: GlobalParams,
    gamma_ratios: [f32; 4],
    grayscale_enhanced_contrast: f32,
    t_sprite: gpu::TextureView,
    s_sprite: gpu::Sampler,
    b_mono_sprites: gpu::BufferPiece,
    // Plays: see `ClipShape` and `Projection`.
    b_clip_shapes: gpu::BufferPiece,
    b_clip_edges: gpu::BufferPiece,
    b_clip_bands: gpu::BufferPiece,
    b_projections: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct ShaderPolySpritesData {
    globals: GlobalParams,
    t_sprite: gpu::TextureView,
    s_sprite: gpu::Sampler,
    b_poly_sprites: gpu::BufferPiece,
    // Plays: see `ClipShape` and `Projection`.
    b_clip_shapes: gpu::BufferPiece,
    b_clip_edges: gpu::BufferPiece,
    b_clip_bands: gpu::BufferPiece,
    b_projections: gpu::BufferPiece,
}

#[derive(blade_macros::ShaderData)]
struct ShaderSurfacesData {
    globals: GlobalParams,
    surface_locals: SurfaceParams,
    t_y: gpu::TextureView,
    t_cb_cr: gpu::TextureView,
    s_surface: gpu::Sampler,
}

/// Plays: a video frame's planes and how to convert them.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[derive(blade_macros::ShaderData)]
struct ShaderYuvData {
    globals: GlobalParams,
    yuv_params: YuvParams,
    t_yuv_y: gpu::TextureView,
    t_yuv_cb: gpu::TextureView,
    t_yuv_cr: gpu::TextureView,
    s_yuv: gpu::Sampler,
}

/// Plays: what a pass halving what's under backdrops makes, as in
/// shaders.wgsl: its region of the viewport, and a texel of its source, a
/// texel of its own, and its size in texels.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BackdropPassParams {
    region: [f32; 4],
    texels: [f32; 4],
}

#[derive(blade_macros::ShaderData)]
struct ShaderBackdropPassData {
    backdrop_pass: BackdropPassParams,
    t_backdrop_source: gpu::TextureView,
    s_backdrop: gpu::Sampler,
}

#[derive(blade_macros::ShaderData)]
struct ShaderBackdropsData {
    globals: GlobalParams,
    t_backdrop0: gpu::TextureView,
    t_backdrop1: gpu::TextureView,
    t_backdrop2: gpu::TextureView,
    t_backdrop3: gpu::TextureView,
    t_backdrop4: gpu::TextureView,
    t_backdrop5: gpu::TextureView,
    t_backdrop_frame: gpu::TextureView,
    s_backdrop: gpu::Sampler,
    b_backdrops: gpu::BufferPiece,
}

/// Plays: what a blur's pass makes, as in shaders.wgsl: its region of the
/// viewport (left, top, right and bottom), how far apart its taps are
/// across and down, how many each way of the middle, and their weights
/// from the middle out, four to a vector.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurPassParams {
    region: [f32; 4],
    step: [f32; 2],
    taps: u32,
    pad: u32,
    weights: [[f32; 4]; 17],
}

#[derive(blade_macros::ShaderData)]
struct ShaderBlurPassData {
    globals: GlobalParams,
    blur_pass: BlurPassParams,
    t_blur_source: gpu::TextureView,
}

/// Plays: where a blur's laid, as in shaders.wgsl, and the clip shape it's
/// laid within.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurLayParams {
    region: [f32; 4],
    clip_shape: u32,
    pad: [u32; 3],
}

#[derive(blade_macros::ShaderData)]
struct ShaderBlurLayData {
    globals: GlobalParams,
    blur_lay: BlurLayParams,
    t_blur_source: gpu::TextureView,
    b_clip_shapes: gpu::BufferPiece,
    b_clip_edges: gpu::BufferPiece,
    b_clip_bands: gpu::BufferPiece,
}

/// Plays: what a shape's pass grows, as in shaders.wgsl: its region of the
/// viewport (left, top, right and bottom), and how far it grows it across
/// and down.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GrowPassParams {
    region: [f32; 4],
    grown: [f32; 2],
    pad: [f32; 2],
}

#[derive(blade_macros::ShaderData)]
struct ShaderGrowPassData {
    globals: GlobalParams,
    grow_pass: GrowPassParams,
    t_blur_source: gpu::TextureView,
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

/// Plays: what's drawn in a blur, and room to blur it, for a size.
struct BlurTextures {
    size: gpu::Extent,
    textures: [(gpu::Texture, gpu::TextureView); 2],
}

impl BlurTextures {
    fn new(gpu: &gpu::Context, format: gpu::TextureFormat, size: gpu::Extent) -> Self {
        let texture = || {
            let texture = gpu.create_texture(gpu::TextureDesc {
                name: "blur",
                format,
                size,
                array_layer_count: 1,
                mip_level_count: 1,
                sample_count: 1,
                dimension: gpu::TextureDimension::D2,
                usage: gpu::TextureUsage::RESOURCE | gpu::TextureUsage::TARGET,
                external: None,
            });
            let view = gpu.create_texture_view(
                texture,
                gpu::TextureViewDesc {
                    name: "blur",
                    format,
                    dimension: gpu::ViewDimension::D2,
                    subresources: &Default::default(),
                },
            );
            (texture, view)
        };
        Self {
            size,
            textures: [texture(), texture()],
        }
    }

    fn destroy(&self, gpu: &gpu::Context) {
        for (texture, view) in self.textures {
            gpu.destroy_texture_view(view);
            gpu.destroy_texture(texture);
        }
    }
}

/// Plays: what's under backdrops: a copy of what the frame had (as the frame
/// can't be read while it's drawn to), and the levels halved from it.
struct BackdropTextures {
    size: gpu::Extent,
    snapshot: gpu::Texture,
    snapshot_view: gpu::TextureView,
    levels: Vec<(gpu::Texture, gpu::TextureView)>,
}

impl BackdropTextures {
    fn new(gpu: &gpu::Context, format: gpu::TextureFormat, size: gpu::Extent) -> Self {
        let texture = |name: &str, format, width, height, usage| {
            let texture = gpu.create_texture(gpu::TextureDesc {
                name,
                format,
                size: gpu::Extent {
                    width,
                    height,
                    depth: 1,
                },
                array_layer_count: 1,
                mip_level_count: 1,
                sample_count: 1,
                dimension: gpu::TextureDimension::D2,
                usage,
                external: None,
            });
            let view = gpu.create_texture_view(
                texture,
                gpu::TextureViewDesc {
                    name,
                    format,
                    dimension: gpu::ViewDimension::D2,
                    subresources: &Default::default(),
                },
            );
            (texture, view)
        };
        let (snapshot, snapshot_view) = texture(
            "backdrop snapshot",
            format,
            size.width,
            size.height,
            gpu::TextureUsage::COPY | gpu::TextureUsage::RESOURCE,
        );
        let levels = (0..BACKDROP_LEVELS)
            .map(|level| {
                let (width, height) = backdrop_level_size(size.width, size.height, level);
                texture(
                    "backdrop level",
                    BACKDROP_LEVEL_FORMAT,
                    width,
                    height,
                    gpu::TextureUsage::RESOURCE | gpu::TextureUsage::TARGET,
                )
            })
            .collect();
        Self {
            size,
            snapshot,
            snapshot_view,
            levels,
        }
    }

    fn destroy(&self, gpu: &gpu::Context) {
        gpu.destroy_texture_view(self.snapshot_view);
        gpu.destroy_texture(self.snapshot);
        for &(texture, view) in &self.levels {
            gpu.destroy_texture_view(view);
            gpu.destroy_texture(texture);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(C)]
struct PathSprite {
    bounds: Bounds<ScaledPixels>,
}

#[derive(Clone, Debug)]
#[repr(C)]
struct PathRasterizationVertex {
    xy_position: Point<ScaledPixels>,
    st_position: Point<f32>,
    color: Background,
    bounds: Bounds<ScaledPixels>,
}

struct BladePipelines {
    quads: gpu::RenderPipeline,
    shadows: gpu::RenderPipeline,
    path_rasterization: gpu::RenderPipeline,
    paths: gpu::RenderPipeline,
    underlines: gpu::RenderPipeline,
    mono_sprites: gpu::RenderPipeline,
    poly_sprites: gpu::RenderPipeline,
    surfaces: gpu::RenderPipeline,
    /// Plays: video frames' planes.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    yuv: gpu::RenderPipeline,
    /// Plays: ProRes RAW's mosaics, developed as they're drawn.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    yuv_raw: gpu::RenderPipeline,
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    yuv_raw_develop: gpu::RenderPipeline,
    /// Plays: halves what's under backdrops, a level at a time.
    backdrop_pass: gpu::RenderPipeline,
    /// Plays: draws backdrops from those levels.
    backdrops: gpu::RenderPipeline,
    /// Plays: draws visualizers, each by its own shader.
    visualizers: gpu::RenderPipeline,
    /// Plays: blurs what's drawn in a blur by a kernel along an axis, and
    /// lays it over what's under it.
    blur_pass: gpu::RenderPipeline,
    blur_lay: gpu::RenderPipeline,
    /// Plays: draw quads, glyphs and images as one shape, and as cutting
    /// one out (see `Blending`), and grow one, replacing what was there.
    shape_most: [gpu::RenderPipeline; 3],
    shape_cut: [gpu::RenderPipeline; 3],
    grow_pass: gpu::RenderPipeline,
}

impl BladePipelines {
    fn new(gpu: &gpu::Context, surface_info: gpu::SurfaceInfo, path_sample_count: u32) -> Self {
        use gpu::ShaderData as _;

        log::info!(
            "Initializing Blade pipelines for surface {:?}",
            surface_info
        );
        // Plays: after the prelude of HDR's light and curves.
        let source = hdr::shaders::wgsl(include_str!("shaders.wgsl"));
        let shader = gpu.create_shader(gpu::ShaderDesc { source: &source });
        shader.check_struct_size::<GlobalParams>();
        shader.check_struct_size::<SurfaceParams>();
        shader.check_struct_size::<Quad>();
        shader.check_struct_size::<Shadow>();
        shader.check_struct_size::<PathRasterizationVertex>();
        shader.check_struct_size::<PathSprite>();
        shader.check_struct_size::<Underline>();
        shader.check_struct_size::<MonochromeSprite>();
        shader.check_struct_size::<PolychromeSprite>();
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        shader.check_struct_size::<YuvParams>();
        shader.check_struct_size::<BackdropPassParams>();
        shader.check_struct_size::<BlurPassParams>();
        shader.check_struct_size::<BlurLayParams>();
        shader.check_struct_size::<GrowPassParams>();
        shader.check_struct_size::<Backdrop>();
        shader.check_struct_size::<Visualizer>();

        // See https://apoorvaj.io/alpha-compositing-opengl-blending-and-premultiplied-alpha/
        let blend_mode = match surface_info.alpha {
            gpu::AlphaMode::Ignored => gpu::BlendState::ALPHA_BLENDING,
            gpu::AlphaMode::PreMultiplied => gpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
            gpu::AlphaMode::PostMultiplied => gpu::BlendState::ALPHA_BLENDING,
        };
        let color_targets = &[gpu::ColorTargetState {
            format: surface_info.format,
            blend: Some(blend_mode),
            write_mask: gpu::ColorWrites::default(),
        }];
        // Plays: quads and sprites as one shape, or cutting one out.
        let shaped_kinds = [
            (ShaderQuadsData::layout(), "vs_quad", "fs_quad"),
            (
                ShaderMonoSpritesData::layout(),
                "vs_mono_sprite",
                "fs_mono_sprite",
            ),
            (
                ShaderPolySpritesData::layout(),
                "vs_poly_sprite",
                "fs_poly_sprite",
            ),
        ];
        let shaped = |name, operation, src_factor, dst_factor| {
            let component = gpu::BlendComponent {
                src_factor,
                dst_factor,
                operation,
            };
            let color_targets = &[gpu::ColorTargetState {
                format: surface_info.format,
                blend: Some(gpu::BlendState {
                    color: component,
                    alpha: component,
                }),
                write_mask: gpu::ColorWrites::default(),
            }];
            shaped_kinds.each_ref().map(|(layout, vertex, fragment)| {
                gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                    name,
                    data_layouts: &[layout],
                    vertex: shader.at(vertex),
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
            })
        };
        let (one, zero, unseen) = (
            gpu::BlendFactor::One,
            gpu::BlendFactor::Zero,
            gpu::BlendFactor::OneMinusSrcAlpha,
        );
        let shape_most = shaped("shape-most", gpu::BlendOperation::Max, one, one);
        let shape_cut = shaped("shape-cut", gpu::BlendOperation::Add, zero, unseen);

        Self {
            quads: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "quads",
                data_layouts: &[&ShaderQuadsData::layout()],
                vertex: shader.at("vs_quad"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_quad")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            visualizers: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "visualizers",
                data_layouts: &[&ShaderVisualizersData::layout()],
                vertex: shader.at("vs_visualizer"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_visualizer")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            shadows: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "shadows",
                data_layouts: &[&ShaderShadowsData::layout()],
                vertex: shader.at("vs_shadow"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_shadow")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            path_rasterization: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "path_rasterization",
                data_layouts: &[&ShaderPathRasterizationData::layout()],
                vertex: shader.at("vs_path_rasterization"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_path_rasterization")),
                // The original implementation was using ADDITIVE blende mode,
                // I don't know why
                // color_targets: &[gpu::ColorTargetState {
                //     format: PATH_TEXTURE_FORMAT,
                //     blend: Some(gpu::BlendState::ADDITIVE),
                //     write_mask: gpu::ColorWrites::default(),
                // }],
                color_targets: &[gpu::ColorTargetState {
                    format: surface_info.format,
                    blend: Some(gpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: gpu::ColorWrites::default(),
                }],
                multisample_state: gpu::MultisampleState {
                    sample_count: path_sample_count,
                    ..Default::default()
                },
            }),
            paths: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "paths",
                data_layouts: &[&ShaderPathsData::layout()],
                vertex: shader.at("vs_path"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_path")),
                color_targets: &[gpu::ColorTargetState {
                    format: surface_info.format,
                    blend: Some(gpu::BlendState {
                        color: gpu::BlendComponent::OVER,
                        alpha: gpu::BlendComponent::ADDITIVE,
                    }),
                    write_mask: gpu::ColorWrites::default(),
                }],
                multisample_state: gpu::MultisampleState::default(),
            }),
            underlines: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "underlines",
                data_layouts: &[&ShaderUnderlinesData::layout()],
                vertex: shader.at("vs_underline"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_underline")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            mono_sprites: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "mono-sprites",
                data_layouts: &[&ShaderMonoSpritesData::layout()],
                vertex: shader.at("vs_mono_sprite"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_mono_sprite")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            poly_sprites: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "poly-sprites",
                data_layouts: &[&ShaderPolySpritesData::layout()],
                vertex: shader.at("vs_poly_sprite"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_poly_sprite")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            surfaces: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "surfaces",
                data_layouts: &[&ShaderSurfacesData::layout()],
                vertex: shader.at("vs_surface"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_surface")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            yuv: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "yuv",
                data_layouts: &[&ShaderYuvData::layout()],
                vertex: shader.at("vs_yuv"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_yuv")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            yuv_raw: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "yuv-raw",
                data_layouts: &[&ShaderYuvData::layout()],
                vertex: shader.at("vs_yuv"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_yuv_raw")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            yuv_raw_develop: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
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
            backdrop_pass: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "backdrop-pass",
                data_layouts: &[&ShaderBackdropPassData::layout()],
                vertex: shader.at("vs_backdrop_pass"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_backdrop_pass")),
                color_targets: &[gpu::ColorTargetState {
                    format: BACKDROP_LEVEL_FORMAT,
                    blend: None,
                    write_mask: gpu::ColorWrites::default(),
                }],
                multisample_state: gpu::MultisampleState::default(),
            }),
            backdrops: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "backdrops",
                data_layouts: &[&ShaderBackdropsData::layout()],
                vertex: shader.at("vs_backdrop"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_backdrop")),
                color_targets,
                multisample_state: gpu::MultisampleState::default(),
            }),
            blur_pass: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "blur-pass",
                data_layouts: &[&ShaderBlurPassData::layout()],
                vertex: shader.at("vs_blur_pass"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_blur_pass")),
                color_targets: &[gpu::ColorTargetState {
                    format: surface_info.format,
                    blend: None,
                    write_mask: gpu::ColorWrites::default(),
                }],
                multisample_state: gpu::MultisampleState::default(),
            }),
            blur_lay: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "blur-lay",
                data_layouts: &[&ShaderBlurLayData::layout()],
                vertex: shader.at("vs_blur_lay"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_blur_lay")),
                color_targets: &[gpu::ColorTargetState {
                    format: surface_info.format,
                    blend: Some(gpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: gpu::ColorWrites::default(),
                }],
                multisample_state: gpu::MultisampleState::default(),
            }),
            shape_most,
            shape_cut,
            grow_pass: gpu.create_render_pipeline(gpu::RenderPipelineDesc {
                name: "grow-pass",
                data_layouts: &[&ShaderGrowPassData::layout()],
                vertex: shader.at("vs_grow_pass"),
                vertex_fetches: &[],
                primitive: gpu::PrimitiveState {
                    topology: gpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                fragment: Some(shader.at("fs_grow_pass")),
                color_targets: &[gpu::ColorTargetState {
                    format: surface_info.format,
                    blend: None,
                    write_mask: gpu::ColorWrites::default(),
                }],
                multisample_state: gpu::MultisampleState::default(),
            }),
        }
    }

    /// Plays: the pipeline quads (`kind` 0), glyphs (1) or images (2) are
    /// drawn with, `over` what's drawn or as a shape's.
    fn blended<'a>(
        &'a self,
        over: &'a gpu::RenderPipeline,
        kind: usize,
        blending: Blending,
    ) -> &'a gpu::RenderPipeline {
        match blending {
            Blending::Over => over,
            Blending::Most => &self.shape_most[kind],
            Blending::Cut => &self.shape_cut[kind],
        }
    }

    fn destroy(&mut self, gpu: &gpu::Context) {
        gpu.destroy_render_pipeline(&mut self.quads);
        gpu.destroy_render_pipeline(&mut self.shadows);
        gpu.destroy_render_pipeline(&mut self.path_rasterization);
        gpu.destroy_render_pipeline(&mut self.paths);
        gpu.destroy_render_pipeline(&mut self.underlines);
        gpu.destroy_render_pipeline(&mut self.mono_sprites);
        gpu.destroy_render_pipeline(&mut self.poly_sprites);
        gpu.destroy_render_pipeline(&mut self.surfaces);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        gpu.destroy_render_pipeline(&mut self.yuv);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        gpu.destroy_render_pipeline(&mut self.yuv_raw);
        gpu.destroy_render_pipeline(&mut self.yuv_raw_develop);
        gpu.destroy_render_pipeline(&mut self.backdrop_pass);
        gpu.destroy_render_pipeline(&mut self.backdrops);
        gpu.destroy_render_pipeline(&mut self.visualizers);
        gpu.destroy_render_pipeline(&mut self.blur_pass);
        gpu.destroy_render_pipeline(&mut self.blur_lay);
        for pipeline in self.shape_most.iter_mut().chain(&mut self.shape_cut) {
            gpu.destroy_render_pipeline(pipeline);
        }
        gpu.destroy_render_pipeline(&mut self.grow_pass);
    }
}

pub struct BladeSurfaceConfig {
    pub size: gpu::Extent,
    pub transparent: bool,
}

//Note: we could see some of these fields moved into `BladeContext`
// so that they are shared between windows. E.g. `pipelines`.
// But that is complicated by the fact that pipelines depend on
// the format and alpha mode.
pub struct BladeRenderer {
    gpu: Arc<gpu::Context>,
    /// Plays: a window's, or none where it draws into a texture.
    surface: Option<gpu::Surface>,
    surface_config: gpu::SurfaceConfig,
    /// Plays: what it draws into, its format and alpha.
    target_info: gpu::SurfaceInfo,
    command_encoder: gpu::CommandEncoder,
    last_sync_point: Option<gpu::SyncPoint>,
    pipelines: BladePipelines,
    instance_belt: BufferBelt,
    atlas: Arc<BladeAtlas>,
    atlas_sampler: gpu::Sampler,
    #[cfg(target_os = "macos")]
    core_video_texture_cache: CVMetalTextureCache,
    /// Plays: video frames' planes on the GPU.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    yuv: YuvTextures,
    path_intermediate_texture: gpu::Texture,
    path_intermediate_texture_view: gpu::TextureView,
    path_intermediate_msaa_texture: Option<gpu::Texture>,
    path_intermediate_msaa_texture_view: Option<gpu::TextureView>,
    rendering_parameters: RenderingParameters,
    /// Plays: made when a frame first has backdrops, for its size.
    backdrop_textures: Option<BackdropTextures>,
    /// Plays: made when a frame first has a blur, for its size.
    blur_textures: Option<BlurTextures>,
    /// Plays: the window's rounded rectangle, and its corners' radii, what's
    /// drawn on it is clipped to; see `set_window_shape`.
    window_shape: [f32; 4],
    window_radii: [f32; 4],
}

impl BladeRenderer {
    pub fn new<I: raw_window_handle::HasWindowHandle + raw_window_handle::HasDisplayHandle>(
        context: &BladeContext,
        window: &I,
        config: BladeSurfaceConfig,
    ) -> anyhow::Result<Self> {
        let surface_config = gpu::SurfaceConfig {
            size: config.size,
            // Plays: backdrops copy what's drawn under them.
            usage: gpu::TextureUsage::TARGET | gpu::TextureUsage::COPY,
            display_sync: gpu::DisplaySync::Recent,
            color_space: gpu::ColorSpace::Srgb,
            allow_exclusive_full_screen: false,
            transparent: config.transparent,
        };
        let surface = context
            .gpu
            .create_surface_configured(window, surface_config)
            .map_err(|err| anyhow::anyhow!("Failed to create surface: {err:?}"))?;
        let target_info = surface.info();
        Ok(Self::with_target(
            context,
            Some(surface),
            surface_config,
            target_info,
        ))
    }

    /// Plays: a renderer drawing into what's `target_info`, a window's
    /// `surface` or, with none, a texture.
    fn with_target(
        context: &BladeContext,
        surface: Option<gpu::Surface>,
        surface_config: gpu::SurfaceConfig,
        target_info: gpu::SurfaceInfo,
    ) -> Self {
        let command_encoder = context.gpu.create_command_encoder(gpu::CommandEncoderDesc {
            name: "main",
            buffer_count: 2,
        });
        let rendering_parameters = RenderingParameters::from_env(context);
        let pipelines = BladePipelines::new(
            &context.gpu,
            target_info,
            rendering_parameters.path_sample_count,
        );
        let instance_belt = BufferBelt::new(BufferBeltDescriptor {
            memory: gpu::Memory::Shared,
            min_chunk_size: 0x1000,
            alignment: 0x40, // Vulkan `minStorageBufferOffsetAlignment` on Intel Xe
        });
        let atlas = Arc::new(BladeAtlas::new(&context.gpu));
        let atlas_sampler = context.gpu.create_sampler(gpu::SamplerDesc {
            name: "path rasterization sampler",
            mag_filter: gpu::FilterMode::Linear,
            min_filter: gpu::FilterMode::Linear,
            ..Default::default()
        });

        let (path_intermediate_texture, path_intermediate_texture_view) =
            create_path_intermediate_texture(
                &context.gpu,
                target_info.format,
                surface_config.size.width,
                surface_config.size.height,
            );
        let (path_intermediate_msaa_texture, path_intermediate_msaa_texture_view) =
            create_msaa_texture_if_needed(
                &context.gpu,
                target_info.format,
                surface_config.size.width,
                surface_config.size.height,
                rendering_parameters.path_sample_count,
            )
            .unzip();

        #[cfg(target_os = "macos")]
        let core_video_texture_cache = unsafe {
            CVMetalTextureCache::new(
                objc2::rc::Retained::as_ptr(&context.gpu.metal_device()) as *mut _
            )
            .unwrap()
        };

        Self {
            gpu: Arc::clone(&context.gpu),
            surface,
            surface_config,
            target_info,
            command_encoder,
            last_sync_point: None,
            pipelines,
            instance_belt,
            atlas,
            atlas_sampler,
            #[cfg(target_os = "macos")]
            core_video_texture_cache,
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            yuv: YuvTextures::new(&context.gpu),
            path_intermediate_texture,
            path_intermediate_texture_view,
            path_intermediate_msaa_texture,
            path_intermediate_msaa_texture_view,
            rendering_parameters,
            backdrop_textures: None,
            blur_textures: None,
            window_shape: [0.; 4],
            window_radii: [0.; 4],
        }
    }

    fn wait_for_gpu(&mut self) {
        if let Some(last_sp) = self.last_sync_point.take()
            && !self.gpu.wait_for(&last_sp, MAX_FRAME_TIME_MS)
        {
            log::error!("GPU hung");
            #[cfg(target_os = "linux")]
            if self.gpu.device_information().driver_name == "radv" {
                log::error!(
                    "there's a known bug with amdgpu/radv, try setting ZED_PATH_SAMPLE_COUNT=0 as a workaround"
                );
                log::error!(
                    "if that helps you're running into https://github.com/zed-industries/zed/issues/26143"
                );
            }
            log::error!(
                "your device information is: {:?}",
                self.gpu.device_information()
            );
            while !self.gpu.wait_for(&last_sp, MAX_FRAME_TIME_MS) {}
        }
    }

    pub fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        self.update_drawable_size_impl(size, false);
    }

    /// Like `update_drawable_size` but skips the check that the size has changed. This is useful in
    /// cases like restoring a window from minimization where the size is the same but the
    /// renderer's swap chain needs to be recreated.
    #[cfg_attr(
        any(target_os = "macos", target_os = "linux", target_os = "freebsd"),
        allow(dead_code)
    )]
    pub fn update_drawable_size_even_if_unchanged(&mut self, size: Size<DevicePixels>) {
        self.update_drawable_size_impl(size, true);
    }

    fn update_drawable_size_impl(&mut self, size: Size<DevicePixels>, always_resize: bool) {
        let gpu_size = gpu::Extent {
            width: size.width.0 as u32,
            height: size.height.0 as u32,
            depth: 1,
        };

        if always_resize || gpu_size != self.surface_config.size {
            self.wait_for_gpu();
            self.surface_config.size = gpu_size;
            if let Some(surface) = &mut self.surface {
                self.gpu.reconfigure_surface(surface, self.surface_config);
                self.target_info = surface.info();
            }
            self.gpu.destroy_texture(self.path_intermediate_texture);
            self.gpu
                .destroy_texture_view(self.path_intermediate_texture_view);
            if let Some(msaa_texture) = self.path_intermediate_msaa_texture {
                self.gpu.destroy_texture(msaa_texture);
            }
            if let Some(msaa_view) = self.path_intermediate_msaa_texture_view {
                self.gpu.destroy_texture_view(msaa_view);
            }
            let (path_intermediate_texture, path_intermediate_texture_view) =
                create_path_intermediate_texture(
                    &self.gpu,
                    self.target_info.format,
                    gpu_size.width,
                    gpu_size.height,
                );
            self.path_intermediate_texture = path_intermediate_texture;
            self.path_intermediate_texture_view = path_intermediate_texture_view;
            let (path_intermediate_msaa_texture, path_intermediate_msaa_texture_view) =
                create_msaa_texture_if_needed(
                    &self.gpu,
                    self.target_info.format,
                    gpu_size.width,
                    gpu_size.height,
                    self.rendering_parameters.path_sample_count,
                )
                .unzip();
            self.path_intermediate_msaa_texture = path_intermediate_msaa_texture;
            self.path_intermediate_msaa_texture_view = path_intermediate_msaa_texture_view;
            if let Some(textures) = self.backdrop_textures.take() {
                textures.destroy(&self.gpu);
            }
            if let Some(textures) = self.blur_textures.take() {
                textures.destroy(&self.gpu);
            }
        }
    }

    /// Plays: clip what's drawn on the window to `shape` with `radii`, in
    /// device pixels, where the app draws its own decorations with rounded
    /// corners; zero radii clip nothing. Shadows aren't clipped, so the
    /// window's own shows under its corners.
    pub fn set_window_shape(&mut self, shape: Bounds<ScaledPixels>, radii: Corners<ScaledPixels>) {
        self.window_shape = [
            shape.origin.x.0,
            shape.origin.y.0,
            shape.size.width.0,
            shape.size.height.0,
        ];
        self.window_radii = [
            radii.top_left.0,
            radii.top_right.0,
            radii.bottom_right.0,
            radii.bottom_left.0,
        ];
    }

    pub fn update_transparency(&mut self, transparent: bool) {
        if transparent != self.surface_config.transparent {
            self.wait_for_gpu();
            self.surface_config.transparent = transparent;
            if let Some(surface) = &mut self.surface {
                self.gpu.reconfigure_surface(surface, self.surface_config);
                self.target_info = surface.info();
            }
            self.pipelines.destroy(&self.gpu);
            self.pipelines = BladePipelines::new(
                &self.gpu,
                self.target_info,
                self.rendering_parameters.path_sample_count,
            );
        }
    }

    #[cfg_attr(
        any(target_os = "macos", feature = "wayland", target_os = "windows"),
        allow(dead_code)
    )]
    pub fn viewport_size(&self) -> gpu::Extent {
        self.surface_config.size
    }

    pub fn sprite_atlas(&self) -> &Arc<BladeAtlas> {
        &self.atlas
    }

    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn gpu_specs(&self) -> GpuSpecs {
        let info = self.gpu.device_information();

        GpuSpecs {
            is_software_emulated: info.is_software_emulated,
            device_name: info.device_name.clone(),
            driver_name: info.driver_name.clone(),
            driver_info: info.driver_info.clone(),
        }
    }

    #[cfg(target_os = "macos")]
    pub fn layer(&self) -> metal::MetalLayer {
        unsafe { foreign_types::ForeignType::from_ptr(self.layer_ptr()) }
    }

    #[cfg(target_os = "macos")]
    pub fn layer_ptr(&self) -> *mut metal::CAMetalLayer {
        let surface = (self.surface.as_ref()).expect("a window's renderer has a surface");
        objc2::rc::Retained::as_ptr(&surface.metal_layer()) as *mut _
    }

    #[profiling::function]
    fn draw_paths_to_intermediate(
        &mut self,
        paths: &[Path<ScaledPixels>],
        width: f32,
        height: f32,
    ) {
        self.command_encoder
            .init_texture(self.path_intermediate_texture);
        if let Some(msaa_texture) = self.path_intermediate_msaa_texture {
            self.command_encoder.init_texture(msaa_texture);
        }

        let target = if let Some(msaa_view) = self.path_intermediate_msaa_texture_view {
            gpu::RenderTarget {
                view: msaa_view,
                init_op: gpu::InitOp::Clear(gpu::TextureColor::TransparentBlack),
                finish_op: gpu::FinishOp::ResolveTo(self.path_intermediate_texture_view),
            }
        } else {
            gpu::RenderTarget {
                view: self.path_intermediate_texture_view,
                init_op: gpu::InitOp::Clear(gpu::TextureColor::TransparentBlack),
                finish_op: gpu::FinishOp::Store,
            }
        };
        if let mut pass = self.command_encoder.render(
            "rasterize paths",
            gpu::RenderTargetSet {
                colors: &[target],
                depth_stencil: None,
            },
        ) {
            // Plays: paths are clipped to the window as they're drawn on it.
            let globals = GlobalParams {
                viewport_size: [width, height],
                premultiplied_alpha: 0,
                pad: 0,
                window_shape: [0.; 4],
                window_radii: [0.; 4],
            };
            let mut encoder = pass.with(&self.pipelines.path_rasterization);

            let mut vertices = Vec::new();
            for path in paths {
                vertices.extend(path.vertices.iter().map(|v| PathRasterizationVertex {
                    xy_position: v.xy_position,
                    st_position: v.st_position,
                    color: path.color,
                    bounds: path.clipped_bounds(),
                }));
            }
            let vertex_buf = unsafe { self.instance_belt.alloc_typed(&vertices, &self.gpu) };
            encoder.bind(
                0,
                &ShaderPathRasterizationData {
                    globals,
                    b_path_vertices: vertex_buf,
                },
            );
            encoder.draw(0, vertices.len() as u32, 0, 1);
        }
    }

    pub fn destroy(&mut self) {
        self.wait_for_gpu();
        self.atlas.destroy();
        self.gpu.destroy_sampler(self.atlas_sampler);
        self.instance_belt.destroy(&self.gpu);
        self.gpu.destroy_command_encoder(&mut self.command_encoder);
        self.pipelines.destroy(&self.gpu);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        self.yuv.destroy();
        if let Some(surface) = &mut self.surface {
            self.gpu.destroy_surface(surface);
        }
        self.gpu.destroy_texture(self.path_intermediate_texture);
        self.gpu
            .destroy_texture_view(self.path_intermediate_texture_view);
        if let Some(msaa_texture) = self.path_intermediate_msaa_texture {
            self.gpu.destroy_texture(msaa_texture);
        }
        if let Some(msaa_view) = self.path_intermediate_msaa_texture_view {
            self.gpu.destroy_texture_view(msaa_view);
        }
        if let Some(textures) = self.backdrop_textures.take() {
            textures.destroy(&self.gpu);
        }
        if let Some(textures) = self.blur_textures.take() {
            textures.destroy(&self.gpu);
        }
    }

    /// Plays: what's drawn in a blur, and room to blur it, made for the
    /// frame's size.
    fn blur_textures(&mut self) -> Option<[(gpu::Texture, gpu::TextureView); 2]> {
        let size = self.surface_config.size;
        if size.width == 0 || size.height == 0 {
            return None;
        }
        if self
            .blur_textures
            .as_ref()
            .is_some_and(|textures| textures.size != size)
            && let Some(textures) = self.blur_textures.take()
        {
            textures.destroy(&self.gpu);
        }
        if self.blur_textures.is_none() {
            let textures = BlurTextures::new(&self.gpu, self.target_info.format, size);
            for (texture, _) in textures.textures {
                self.command_encoder.init_texture(texture);
            }
            self.blur_textures = Some(textures);
        }
        self.blur_textures
            .as_ref()
            .map(|textures| textures.textures)
    }

    /// Plays: grow the shape drawn in the first of `textures` as `layer`
    /// says, a pass at a time from one into the other, over its region;
    /// hand back which has it. What isn't a shape is left as it is.
    fn grow(
        &mut self,
        layer: &BlurLayer,
        textures: &[(gpu::Texture, gpu::TextureView); 2],
        globals: GlobalParams,
    ) -> usize {
        let [width, height] = globals.viewport_size;
        let (Some(grown), Some(region)) = (layer.grown, layer.region(Size { width, height }))
        else {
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
            if let mut pass = self.command_encoder.render(
                "grow pass",
                gpu::RenderTargetSet {
                    colors: &[gpu::RenderTarget {
                        view: textures[1 - at].1,
                        init_op: gpu::InitOp::Load,
                        finish_op: gpu::FinishOp::Store,
                    }],
                    depth_stencil: None,
                },
            ) {
                let mut encoder = pass.with(&self.pipelines.grow_pass);
                encoder.bind(
                    0,
                    &ShaderGrowPassData {
                        globals,
                        grow_pass: params,
                        t_blur_source: textures[at].1,
                    },
                );
                encoder.draw(0, 4, 0, 1);
            }
            at = 1 - at;
        }
        at
    }

    /// Plays: blur what's drawn in `textures[at]` as `layer` says, a kernel
    /// at a time from one into the other, across then down, over its
    /// region; hand back which has it.
    fn blur(
        &mut self,
        layer: &BlurLayer,
        textures: &[(gpu::Texture, gpu::TextureView); 2],
        at: usize,
        globals: GlobalParams,
    ) -> usize {
        let [width, height] = globals.viewport_size;
        let Some(region) = layer.region(Size { width, height }) else {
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
                    weights: [[0.; 4]; 17],
                };
                params.step[axis] = kernel.spacing as f32;
                for (tap, weight) in kernel.weights.iter().enumerate() {
                    params.weights[tap / 4][tap % 4] = *weight;
                }
                if let mut pass = self.command_encoder.render(
                    "blur pass",
                    gpu::RenderTargetSet {
                        colors: &[gpu::RenderTarget {
                            view: textures[1 - at].1,
                            init_op: gpu::InitOp::Load,
                            finish_op: gpu::FinishOp::Store,
                        }],
                        depth_stencil: None,
                    },
                ) {
                    let mut encoder = pass.with(&self.pipelines.blur_pass);
                    encoder.bind(
                        0,
                        &ShaderBlurPassData {
                            globals,
                            blur_pass: params,
                            t_blur_source: textures[at].1,
                        },
                    );
                    encoder.draw(0, 4, 0, 1);
                }
                at = 1 - at;
            });
        }
        at
    }

    /// Plays: copy what `frame` has under `region` (see
    /// `Backdrop::region`), and halve it into the levels, each from the one
    /// before; hand them back, and the copy.
    #[profiling::function]
    fn halve_under_backdrops(
        &mut self,
        region: Bounds<ScaledPixels>,
        frame: gpu::Texture,
    ) -> Option<([gpu::TextureView; BACKDROP_LEVELS], gpu::TextureView)> {
        let size = self.surface_config.size;
        if size.width == 0 || size.height == 0 {
            return None;
        }
        if self
            .backdrop_textures
            .as_ref()
            .is_some_and(|textures| textures.size != size)
            && let Some(textures) = self.backdrop_textures.take()
        {
            textures.destroy(&self.gpu);
        }
        if self.backdrop_textures.is_none() {
            let textures = BackdropTextures::new(&self.gpu, self.target_info.format, size);
            self.command_encoder.init_texture(textures.snapshot);
            for &(texture, _) in &textures.levels {
                self.command_encoder.init_texture(texture);
            }
            self.backdrop_textures = Some(textures);
        }
        let textures = self.backdrop_textures.as_ref()?;
        let snapshot = textures.snapshot;
        let snapshot_view = textures.snapshot_view;
        let levels: [(gpu::Texture, gpu::TextureView); BACKDROP_LEVELS] =
            textures.levels.clone().try_into().ok()?;
        let (width, height) = (size.width as f32, size.height as f32);

        // The first level reads the frame up to two of its texels around
        // what it makes, and a pixel more where it samples between them;
        // backdrops read the copy only where they draw.
        let [left, top, region_width, region_height] =
            backdrop_level_region(region, 0, width, height);
        let read = 4.;
        let (x0, y0) = ((left - read).max(0.) as u32, (top - read).max(0.) as u32);
        let (x1, y1) = (
            ((left + region_width + read).ceil() as u32).min(size.width),
            ((top + region_height + read).ceil() as u32).min(size.height),
        );
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        {
            let mut transfer = self.command_encoder.transfer("backdrop snapshot");
            transfer.copy_texture_to_texture(
                gpu::TexturePiece {
                    texture: frame,
                    mip_level: 0,
                    array_layer: 0,
                    origin: [x0, y0, 0],
                },
                gpu::TexturePiece {
                    texture: snapshot,
                    mip_level: 0,
                    array_layer: 0,
                    origin: [x0, y0, 0],
                },
                gpu::Extent {
                    width: x1 - x0,
                    height: y1 - y0,
                    depth: 1,
                },
            );
        }

        for level in 0..BACKDROP_LEVELS {
            let (source, source_texel) = match level {
                0 => (snapshot_view, 1.),
                _ => (levels[level - 1].1, (1u32 << level) as f32),
            };
            let (level_width, level_height) = backdrop_level_size(size.width, size.height, level);
            let params = BackdropPassParams {
                region: backdrop_level_region(region, level, width, height),
                texels: [
                    source_texel,
                    (2u32 << level) as f32,
                    level_width as f32,
                    level_height as f32,
                ],
            };
            if let mut pass = self.command_encoder.render(
                "backdrop level",
                gpu::RenderTargetSet {
                    colors: &[gpu::RenderTarget {
                        view: levels[level].1,
                        init_op: gpu::InitOp::Load,
                        finish_op: gpu::FinishOp::Store,
                    }],
                    depth_stencil: None,
                },
            ) {
                let mut encoder = pass.with(&self.pipelines.backdrop_pass);
                encoder.bind(
                    0,
                    &ShaderBackdropPassData {
                        backdrop_pass: params,
                        t_backdrop_source: source,
                        s_backdrop: self.atlas_sampler,
                    },
                );
                encoder.draw(0, 4, 0, 1);
            }
        }
        Some((levels.map(|(_, view)| view), snapshot_view))
    }

    pub fn draw(&mut self, scene: &Scene) {
        self.start_frame(scene);
        let frame = {
            profiling::scope!("acquire frame");
            (self.surface.as_mut())
                .expect("a window's renderer has a surface")
                .acquire_frame()
        };
        self.command_encoder.init_texture(frame.texture());
        self.encode(scene, frame.texture(), frame.texture_view());
        self.command_encoder.present(frame);
        self.finish_frame();
    }

    /// Plays: start a frame's commands, uploading what it draws from.
    fn start_frame(&mut self, scene: &Scene) {
        self.command_encoder.start();
        self.atlas.before_frame(&mut self.command_encoder);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            let developing = self.yuv.prepare(&scene.surfaces, &mut self.command_encoder);
            self.develop_mosaics(scene, &developing);
        }
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        let _ = scene;
    }

    /// Plays: develop the ProRes RAW frames `developing`, just uploaded,
    /// each into its picture's texture, once, however often it's drawn.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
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
                let mut encoder = pass.with(&self.pipelines.yuv_raw_develop);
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

    /// Plays: draw `scene` into `target`, a window's frame or a texture.
    fn encode(&mut self, scene: &Scene, target: gpu::Texture, target_view: gpu::TextureView) {
        let globals = GlobalParams {
            viewport_size: [
                self.surface_config.size.width as f32,
                self.surface_config.size.height as f32,
            ],
            premultiplied_alpha: match self.target_info.alpha {
                gpu::AlphaMode::Ignored | gpu::AlphaMode::PostMultiplied => 0,
                gpu::AlphaMode::PreMultiplied => 1,
            },
            pad: 0,
            window_shape: self.window_shape,
            window_radii: self.window_radii,
        };

        let mut pass = self.command_encoder.render(
            "main",
            gpu::RenderTargetSet {
                colors: &[gpu::RenderTarget {
                    view: target_view,
                    init_op: gpu::InitOp::Clear(gpu::TextureColor::TransparentBlack),
                    finish_op: gpu::FinishOp::Store,
                }],
                depth_stencil: None,
            },
        );

        // Plays: the shapes quads and sprites are clipped to, for the whole
        // frame; a default one of each where there are none, so there's
        // something to bind.
        let (one_shape, one_edge) = ([ClipShape::default()], [ClipEdge::default()]);
        let clip_shapes = match scene.clip_shapes.as_slice() {
            [] => &one_shape[..],
            shapes => shapes,
        };
        let clip_edges = match scene.clip_edges.as_slice() {
            [] => &one_edge[..],
            edges => edges,
        };
        let one_band = [0u32];
        let clip_bands = match scene.clip_bands.as_slice() {
            [] => &one_band[..],
            bands => bands,
        };
        let b_clip_shapes = unsafe { self.instance_belt.alloc_typed(clip_shapes, &self.gpu) };
        let b_clip_edges = unsafe { self.instance_belt.alloc_typed(clip_edges, &self.gpu) };
        let b_clip_bands = unsafe { self.instance_belt.alloc_typed(clip_bands, &self.gpu) };
        // And the projections sprites are drawn through.
        let one_projection = [ProjectionMatrix::default()];
        let projections = match scene.projections.as_slice() {
            [] => &one_projection[..],
            projections => projections,
        };
        let b_projections = unsafe { self.instance_belt.alloc_typed(projections, &self.gpu) };

        // Plays: what's in a blur is drawn into the first of these, then
        // blurred and laid over the frame; a shape's is grown into either,
        // the one it's in once it's grown. Quads and sprites in a shape are
        // drawn premultiplied, the most of them kept.
        let mut blurring: Option<[(gpu::Texture, gpu::TextureView); 2]> = None;
        let mut grown: Option<usize> = None;
        let mut blending = Blending::Over;
        let shaped_globals = GlobalParams {
            premultiplied_alpha: 1,
            ..globals
        };

        profiling::scope!("render pass");
        for batch in scene.batches() {
            let (drawing_into, drawing_into_view) = match blurring {
                Some(textures) => textures[grown.unwrap_or(0)],
                None => (target, target_view),
            };
            let blended_globals = match blending {
                Blending::Most => shaped_globals,
                Blending::Over | Blending::Cut => globals,
            };
            match batch {
                PrimitiveBatch::Quads(quads) => {
                    let instance_buf = unsafe { self.instance_belt.alloc_typed(quads, &self.gpu) };
                    let pipeline = self.pipelines.blended(&self.pipelines.quads, 0, blending);
                    let mut encoder = pass.with(pipeline);
                    encoder.bind(
                        0,
                        &ShaderQuadsData {
                            globals: blended_globals,
                            b_quads: instance_buf,
                            b_clip_shapes,
                            b_clip_edges,
                            b_clip_bands,
                        },
                    );
                    encoder.draw(0, 4, 0, quads.len() as u32);
                }
                // Plays: quads that take away what's under them, as much as
                // they cover it.
                PrimitiveBatch::Holes(holes) => {
                    let instance_buf = unsafe { self.instance_belt.alloc_typed(holes, &self.gpu) };
                    let mut encoder = pass.with(&self.pipelines.shape_cut[0]);
                    encoder.bind(
                        0,
                        &ShaderQuadsData {
                            globals,
                            b_quads: instance_buf,
                            b_clip_shapes,
                            b_clip_edges,
                            b_clip_bands,
                        },
                    );
                    encoder.draw(0, 4, 0, holes.len() as u32);
                }
                PrimitiveBatch::Visualizers(visualizers) => {
                    let instance_buf =
                        unsafe { self.instance_belt.alloc_typed(visualizers, &self.gpu) };
                    let mut encoder = pass.with(&self.pipelines.visualizers);
                    encoder.bind(
                        0,
                        &ShaderVisualizersData {
                            globals,
                            b_visualizers: instance_buf,
                        },
                    );
                    encoder.draw(0, 4, 0, visualizers.len() as u32);
                }
                PrimitiveBatch::Shadows(shadows) => {
                    let instance_buf =
                        unsafe { self.instance_belt.alloc_typed(shadows, &self.gpu) };
                    let mut encoder = pass.with(&self.pipelines.shadows);
                    encoder.bind(
                        0,
                        &ShaderShadowsData {
                            globals,
                            b_shadows: instance_buf,
                        },
                    );
                    encoder.draw(0, 4, 0, shadows.len() as u32);
                }
                PrimitiveBatch::Paths(paths) => {
                    let Some(first_path) = paths.first() else {
                        continue;
                    };
                    drop(pass);
                    self.draw_paths_to_intermediate(
                        paths,
                        self.surface_config.size.width as f32,
                        self.surface_config.size.height as f32,
                    );
                    pass = self.command_encoder.render(
                        "main",
                        gpu::RenderTargetSet {
                            colors: &[gpu::RenderTarget {
                                view: drawing_into_view,
                                init_op: gpu::InitOp::Load,
                                finish_op: gpu::FinishOp::Store,
                            }],
                            depth_stencil: None,
                        },
                    );
                    let mut encoder = pass.with(&self.pipelines.paths);
                    // When copying paths from the intermediate texture to the drawable,
                    // each pixel must only be copied once, in case of transparent paths.
                    //
                    // If all paths have the same draw order, then their bounds are all
                    // disjoint, so we can copy each path's bounds individually. If this
                    // batch combines different draw orders, we perform a single copy
                    // for a minimal spanning rect.
                    let sprites = if paths.last().unwrap().order == first_path.order {
                        paths
                            .iter()
                            .map(|path| PathSprite {
                                bounds: path.clipped_bounds(),
                            })
                            .collect()
                    } else {
                        let mut bounds = first_path.clipped_bounds();
                        for path in paths.iter().skip(1) {
                            bounds = bounds.union(&path.clipped_bounds());
                        }
                        vec![PathSprite { bounds }]
                    };
                    let instance_buf =
                        unsafe { self.instance_belt.alloc_typed(&sprites, &self.gpu) };
                    encoder.bind(
                        0,
                        &ShaderPathsData {
                            globals,
                            t_sprite: self.path_intermediate_texture_view,
                            s_sprite: self.atlas_sampler,
                            b_path_sprites: instance_buf,
                        },
                    );
                    encoder.draw(0, 4, 0, sprites.len() as u32);
                }
                PrimitiveBatch::Underlines(underlines) => {
                    let instance_buf =
                        unsafe { self.instance_belt.alloc_typed(underlines, &self.gpu) };
                    let mut encoder = pass.with(&self.pipelines.underlines);
                    encoder.bind(
                        0,
                        &ShaderUnderlinesData {
                            globals,
                            b_underlines: instance_buf,
                        },
                    );
                    encoder.draw(0, 4, 0, underlines.len() as u32);
                }
                PrimitiveBatch::MonochromeSprites {
                    texture_id,
                    sprites,
                } => {
                    let tex_info = self.atlas.get_texture_info(texture_id);
                    let instance_buf =
                        unsafe { self.instance_belt.alloc_typed(sprites, &self.gpu) };
                    let pipeline =
                        (self.pipelines).blended(&self.pipelines.mono_sprites, 1, blending);
                    let mut encoder = pass.with(pipeline);
                    encoder.bind(
                        0,
                        &ShaderMonoSpritesData {
                            globals: blended_globals,
                            gamma_ratios: self.rendering_parameters.gamma_ratios,
                            grayscale_enhanced_contrast: self
                                .rendering_parameters
                                .grayscale_enhanced_contrast,
                            t_sprite: tex_info.raw_view,
                            s_sprite: self.atlas_sampler,
                            b_mono_sprites: instance_buf,
                            b_clip_shapes,
                            b_clip_edges,
                            b_clip_bands,
                            b_projections,
                        },
                    );
                    encoder.draw(0, 4, 0, sprites.len() as u32);
                }
                PrimitiveBatch::PolychromeSprites {
                    texture_id,
                    sprites,
                } => {
                    let tex_info = self.atlas.get_texture_info(texture_id);
                    let instance_buf =
                        unsafe { self.instance_belt.alloc_typed(sprites, &self.gpu) };
                    let pipeline =
                        (self.pipelines).blended(&self.pipelines.poly_sprites, 2, blending);
                    let mut encoder = pass.with(pipeline);
                    encoder.bind(
                        0,
                        &ShaderPolySpritesData {
                            globals: blended_globals,
                            t_sprite: tex_info.raw_view,
                            s_sprite: self.atlas_sampler,
                            b_poly_sprites: instance_buf,
                            b_clip_shapes,
                            b_clip_edges,
                            b_clip_bands,
                            b_projections,
                        },
                    );
                    encoder.draw(0, 4, 0, sprites.len() as u32);
                }
                // Plays: video frames' planes, converted as they are drawn,
                // and ProRes RAW's pictures, developed as they're uploaded.
                #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                PrimitiveBatch::Surfaces(surfaces) => {
                    for surface in surfaces {
                        let Some([t_yuv_y, t_yuv_cb, t_yuv_cr]) =
                            self.yuv.views(surface.frame.id())
                        else {
                            continue;
                        };
                        let mut encoder = pass.with(if surface.frame.raw().is_some() {
                            &self.pipelines.yuv_raw
                        } else {
                            &self.pipelines.yuv
                        });
                        encoder.bind(
                            0,
                            &ShaderYuvData {
                                globals,
                                yuv_params: YuvParams::new(surface),
                                t_yuv_y,
                                t_yuv_cb,
                                t_yuv_cr,
                                s_yuv: self.atlas_sampler,
                            },
                        );
                        encoder.draw(0, 4, 0, 1);
                    }
                }
                // Plays: what's drawn so far is copied and halved, then the
                // backdrops drawn from it.
                PrimitiveBatch::Backdrops(backdrops) => {
                    let Some(region) = Backdrop::region(backdrops) else {
                        continue;
                    };
                    drop(pass);
                    let levels = self.halve_under_backdrops(region, drawing_into);
                    pass = self.command_encoder.render(
                        "main",
                        gpu::RenderTargetSet {
                            colors: &[gpu::RenderTarget {
                                view: drawing_into_view,
                                init_op: gpu::InitOp::Load,
                                finish_op: gpu::FinishOp::Store,
                            }],
                            depth_stencil: None,
                        },
                    );
                    let Some((
                        [
                            t_backdrop0,
                            t_backdrop1,
                            t_backdrop2,
                            t_backdrop3,
                            t_backdrop4,
                            t_backdrop5,
                        ],
                        t_backdrop_frame,
                    )) = levels
                    else {
                        continue;
                    };
                    let instance_buf =
                        unsafe { self.instance_belt.alloc_typed(backdrops, &self.gpu) };
                    let mut encoder = pass.with(&self.pipelines.backdrops);
                    encoder.bind(
                        0,
                        &ShaderBackdropsData {
                            globals,
                            t_backdrop0,
                            t_backdrop1,
                            t_backdrop2,
                            t_backdrop3,
                            t_backdrop4,
                            t_backdrop5,
                            t_backdrop_frame,
                            s_backdrop: self.atlas_sampler,
                            b_backdrops: instance_buf,
                        },
                    );
                    encoder.draw(0, 4, 0, backdrops.len() as u32);
                }
                // Plays: what's in a blur is drawn alone, cleared first, then
                // blurred and laid over what's under it.
                PrimitiveBatch::BlurStart(layer) => {
                    drop(pass);
                    if layer.grown.is_some() {
                        blending = Blending::Most;
                    }
                    blurring = self.blur_textures();
                    let (view, init_op) = match blurring {
                        Some([(_, view), _]) => (
                            view,
                            gpu::InitOp::Clear(gpu::TextureColor::TransparentBlack),
                        ),
                        None => (target_view, gpu::InitOp::Load),
                    };
                    pass = self.command_encoder.render(
                        "blur",
                        gpu::RenderTargetSet {
                            colors: &[gpu::RenderTarget {
                                view,
                                init_op,
                                finish_op: gpu::FinishOp::Store,
                            }],
                            depth_stencil: None,
                        },
                    );
                }
                // Plays: a shape's grown, then cut out by what's drawn over
                // it.
                PrimitiveBatch::BlurCut(layer) => {
                    drop(pass);
                    blending = Blending::Cut;
                    grown = blurring.map(|textures| self.grow(layer, &textures, globals));
                    let view = match (blurring, grown) {
                        (Some(textures), Some(at)) => textures[at].1,
                        _ => target_view,
                    };
                    pass = self.command_encoder.render(
                        "cut",
                        gpu::RenderTargetSet {
                            colors: &[gpu::RenderTarget {
                                view,
                                init_op: gpu::InitOp::Load,
                                finish_op: gpu::FinishOp::Store,
                            }],
                            depth_stencil: None,
                        },
                    );
                }
                PrimitiveBatch::BlurEnd(layer) => {
                    drop(pass);
                    blending = Blending::Over;
                    let blurred = blurring.take().map(|textures| {
                        let at =
                            (grown.take()).unwrap_or_else(|| self.grow(layer, &textures, globals));
                        textures[self.blur(layer, &textures, at, globals)].1
                    });
                    pass = self.command_encoder.render(
                        "main",
                        gpu::RenderTargetSet {
                            colors: &[gpu::RenderTarget {
                                view: target_view,
                                init_op: gpu::InitOp::Load,
                                finish_op: gpu::FinishOp::Store,
                            }],
                            depth_stencil: None,
                        },
                    );
                    let [width, height] = globals.viewport_size;
                    let laid = layer.laid(Size { width, height });
                    if let (Some(blurred), Some(region)) = (blurred, laid) {
                        let mut encoder = pass.with(&self.pipelines.blur_lay);
                        encoder.bind(
                            0,
                            &ShaderBlurLayData {
                                globals,
                                blur_lay: BlurLayParams {
                                    region,
                                    clip_shape: layer.clip_shape,
                                    pad: [0; 3],
                                },
                                t_blur_source: blurred,
                                b_clip_shapes,
                                b_clip_edges,
                                b_clip_bands,
                            },
                        );
                        encoder.draw(0, 4, 0, 1);
                    }
                }
                #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
                PrimitiveBatch::Surfaces(surfaces) => {
                    let mut _encoder = pass.with(&self.pipelines.surfaces);

                    for surface in surfaces {
                        #[cfg(not(target_os = "macos"))]
                        {
                            let _ = surface;
                            continue;
                        };

                        #[cfg(target_os = "macos")]
                        {
                            let (t_y, t_cb_cr) = unsafe {
                                use core_foundation::base::TCFType as _;
                                use std::ptr;

                                assert_eq!(
                                        surface.image_buffer.get_pixel_format(),
                                        core_video::pixel_buffer::kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
                                    );

                                let y_texture = self
                                    .core_video_texture_cache
                                    .create_texture_from_image(
                                        surface.image_buffer.as_concrete_TypeRef(),
                                        ptr::null(),
                                        metal::MTLPixelFormat::R8Unorm,
                                        surface.image_buffer.get_width_of_plane(0),
                                        surface.image_buffer.get_height_of_plane(0),
                                        0,
                                    )
                                    .unwrap();
                                let cb_cr_texture = self
                                    .core_video_texture_cache
                                    .create_texture_from_image(
                                        surface.image_buffer.as_concrete_TypeRef(),
                                        ptr::null(),
                                        metal::MTLPixelFormat::RG8Unorm,
                                        surface.image_buffer.get_width_of_plane(1),
                                        surface.image_buffer.get_height_of_plane(1),
                                        1,
                                    )
                                    .unwrap();
                                (
                                    gpu::TextureView::from_metal_texture(
                                        &objc2::rc::Retained::retain(
                                            foreign_types::ForeignTypeRef::as_ptr(
                                                y_texture.as_texture_ref(),
                                            )
                                                as *mut objc2::runtime::ProtocolObject<
                                                    dyn objc2_metal::MTLTexture,
                                                >,
                                        )
                                        .unwrap(),
                                        gpu::TexelAspects::COLOR,
                                    ),
                                    gpu::TextureView::from_metal_texture(
                                        &objc2::rc::Retained::retain(
                                            foreign_types::ForeignTypeRef::as_ptr(
                                                cb_cr_texture.as_texture_ref(),
                                            )
                                                as *mut objc2::runtime::ProtocolObject<
                                                    dyn objc2_metal::MTLTexture,
                                                >,
                                        )
                                        .unwrap(),
                                        gpu::TexelAspects::COLOR,
                                    ),
                                )
                            };

                            _encoder.bind(
                                0,
                                &ShaderSurfacesData {
                                    globals,
                                    surface_locals: SurfaceParams {
                                        bounds: surface.bounds.into(),
                                        content_mask: surface.content_mask.bounds.into(),
                                    },
                                    t_y,
                                    t_cb_cr,
                                    s_surface: self.atlas_sampler,
                                },
                            );

                            _encoder.draw(0, 4, 0, 1);
                        }
                    }
                }
            }
        }
        drop(pass);
    }

    /// Plays: send a frame's commands to the GPU, once the frame before's
    /// are done.
    fn finish_frame(&mut self) {
        let sync_point = self.gpu.submit(&mut self.command_encoder);

        profiling::scope!("finish");
        self.instance_belt.flush(&sync_point);
        self.atlas.after_frame(&sync_point);

        self.wait_for_gpu();
        // Plays: after the frame before is done, so frames only it drew are.
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        self.yuv.after_frame(&sync_point);
        self.last_sync_point = Some(sync_point);
    }
}

/// Plays: draws scenes into a texture of its own, with no window, and
/// reads them back, for `OffscreenRenderer`.
pub(crate) struct BladeOffscreen {
    renderer: BladeRenderer,
    target: Option<OffscreenTarget>,
}

/// Plays: what a `BladeOffscreen` draws into, and where it's read back to.
struct OffscreenTarget {
    texture: gpu::Texture,
    view: gpu::TextureView,
    readback: gpu::Buffer,
    size: gpu::Extent,
}

impl BladeOffscreen {
    const FORMAT: gpu::TextureFormat = gpu::TextureFormat::Rgba16Float;
    const PIXEL_BYTES: u32 = 8;

    pub(crate) fn new() -> anyhow::Result<Self> {
        let context = BladeContext::offscreen()?;
        let surface_config = gpu::SurfaceConfig {
            size: gpu::Extent {
                width: 1,
                height: 1,
                depth: 1,
            },
            usage: gpu::TextureUsage::TARGET | gpu::TextureUsage::COPY,
            display_sync: gpu::DisplaySync::Recent,
            color_space: gpu::ColorSpace::Srgb,
            allow_exclusive_full_screen: false,
            transparent: true,
        };
        let target_info = gpu::SurfaceInfo {
            format: Self::FORMAT,
            alpha: gpu::AlphaMode::PreMultiplied,
        };
        let mut renderer = BladeRenderer::with_target(&context, None, surface_config, target_info);
        // Plays: glyphs as they're rasterized, not corrected for gamma and
        // contrast as a window's text is for the screen: what's drawn off
        // screen is laid over video, as the CPU's raster lays text.
        renderer.rendering_parameters.gamma_ratios = RenderingParameters::get_gamma_ratios(1.0);
        renderer.rendering_parameters.grayscale_enhanced_contrast = 0.0;
        Ok(Self {
            renderer,
            target: None,
        })
    }

    pub(crate) fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.renderer.atlas.clone()
    }

    /// Draw `scene` into a texture `size` big, cleared first, and copy it
    /// back, waiting till it's done.
    pub(crate) fn render(&mut self, scene: &Scene, size: Size<DevicePixels>) -> anyhow::Result<()> {
        anyhow::ensure!(
            size.width.0 > 0 && size.height.0 > 0,
            "nothing to draw into at {size:?}"
        );
        let extent = gpu::Extent {
            width: size.width.0 as u32,
            height: size.height.0 as u32,
            depth: 1,
        };
        if self
            .target
            .as_ref()
            .is_none_or(|target| target.size != extent)
        {
            self.renderer.update_drawable_size(size);
            self.renderer.wait_for_gpu();
            self.destroy_target();
            self.target = Some(self.create_target(extent));
        }
        let Some(target) = self.target.as_ref() else {
            return Ok(());
        };
        let (texture, view, readback) = (target.texture, target.view, target.readback);

        let renderer = &mut self.renderer;
        renderer.start_frame(scene);
        renderer.command_encoder.init_texture(texture);
        renderer.encode(scene, texture, view);
        {
            let mut transfer = renderer.command_encoder.transfer("offscreen readback");
            transfer.copy_texture_to_buffer(
                gpu::TexturePiece {
                    texture,
                    mip_level: 0,
                    array_layer: 0,
                    origin: [0; 3],
                },
                readback.into(),
                extent.width * Self::PIXEL_BYTES,
                extent,
            );
        }
        renderer.finish_frame();
        renderer.wait_for_gpu();
        Ok(())
    }

    /// The pixels it last drew, row by row, as half floats: red, green,
    /// blue and alpha.
    pub(crate) fn read(&self, halves: &mut Vec<u16>) {
        halves.clear();
        let Some(target) = &self.target else {
            return;
        };
        let count = (target.size.width * target.size.height * 4) as usize;
        // SAFETY: the readback buffer is mapped, holds `count` halves, and
        // the GPU is done writing it: `render` waits for it.
        let drawn =
            unsafe { std::slice::from_raw_parts(target.readback.data() as *const u16, count) };
        halves.extend_from_slice(drawn);
    }

    /// Plays: the context it draws with.
    pub(crate) fn context(&self) -> &Arc<gpu::Context> {
        &self.renderer.gpu
    }

    /// Plays: what it last drew, if it has.
    pub(crate) fn target(&self) -> Option<gpu::TextureView> {
        self.target.as_ref().map(|target| target.view)
    }

    fn create_target(&self, size: gpu::Extent) -> OffscreenTarget {
        let gpu = &self.renderer.gpu;
        let texture = gpu.create_texture(gpu::TextureDesc {
            name: "offscreen",
            format: Self::FORMAT,
            size,
            array_layer_count: 1,
            mip_level_count: 1,
            sample_count: 1,
            dimension: gpu::TextureDimension::D2,
            // Plays: read by passes of one's own too (`target`).
            usage: gpu::TextureUsage::TARGET
                | gpu::TextureUsage::COPY
                | gpu::TextureUsage::RESOURCE,
            external: None,
        });
        let view = gpu.create_texture_view(
            texture,
            gpu::TextureViewDesc {
                name: "offscreen view",
                format: Self::FORMAT,
                dimension: gpu::ViewDimension::D2,
                subresources: &Default::default(),
            },
        );
        let readback = gpu.create_buffer(gpu::BufferDesc {
            name: "offscreen readback",
            size: u64::from(size.width * size.height * Self::PIXEL_BYTES),
            memory: gpu::Memory::Shared,
        });
        OffscreenTarget {
            texture,
            view,
            readback,
            size,
        }
    }

    fn destroy_target(&mut self) {
        if let Some(target) = self.target.take() {
            let gpu = &self.renderer.gpu;
            gpu.destroy_texture_view(target.view);
            gpu.destroy_texture(target.texture);
            gpu.destroy_buffer(target.readback);
        }
    }
}

impl Drop for BladeOffscreen {
    fn drop(&mut self) {
        self.renderer.destroy();
        self.destroy_target();
    }
}

fn create_path_intermediate_texture(
    gpu: &gpu::Context,
    format: gpu::TextureFormat,
    width: u32,
    height: u32,
) -> (gpu::Texture, gpu::TextureView) {
    let texture = gpu.create_texture(gpu::TextureDesc {
        name: "path intermediate",
        format,
        size: gpu::Extent {
            width,
            height,
            depth: 1,
        },
        array_layer_count: 1,
        mip_level_count: 1,
        sample_count: 1,
        dimension: gpu::TextureDimension::D2,
        usage: gpu::TextureUsage::COPY | gpu::TextureUsage::RESOURCE | gpu::TextureUsage::TARGET,
        external: None,
    });
    let texture_view = gpu.create_texture_view(
        texture,
        gpu::TextureViewDesc {
            name: "path intermediate view",
            format,
            dimension: gpu::ViewDimension::D2,
            subresources: &Default::default(),
        },
    );
    (texture, texture_view)
}

fn create_msaa_texture_if_needed(
    gpu: &gpu::Context,
    format: gpu::TextureFormat,
    width: u32,
    height: u32,
    sample_count: u32,
) -> Option<(gpu::Texture, gpu::TextureView)> {
    if sample_count <= 1 {
        return None;
    }
    let texture_msaa = gpu.create_texture(gpu::TextureDesc {
        name: "path intermediate msaa",
        format,
        size: gpu::Extent {
            width,
            height,
            depth: 1,
        },
        array_layer_count: 1,
        mip_level_count: 1,
        sample_count,
        dimension: gpu::TextureDimension::D2,
        usage: gpu::TextureUsage::TARGET,
        external: None,
    });
    let texture_view_msaa = gpu.create_texture_view(
        texture_msaa,
        gpu::TextureViewDesc {
            name: "path intermediate msaa view",
            format,
            dimension: gpu::ViewDimension::D2,
            subresources: &Default::default(),
        },
    );

    Some((texture_msaa, texture_view_msaa))
}

/// A set of parameters that can be set using a corresponding environment variable.
struct RenderingParameters {
    // Env var: ZED_PATH_SAMPLE_COUNT
    // workaround for https://github.com/zed-industries/zed/issues/26143
    path_sample_count: u32,

    // Env var: ZED_FONTS_GAMMA
    // Allowed range [1.0, 2.2], other values are clipped
    // Default: 1.8
    gamma_ratios: [f32; 4],
    // Env var: ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST
    // Allowed range: [0.0, ..), other values are clipped
    // Default: 1.0
    grayscale_enhanced_contrast: f32,
}

impl RenderingParameters {
    fn from_env(context: &BladeContext) -> Self {
        use std::env;

        let path_sample_count = env::var("ZED_PATH_SAMPLE_COUNT")
            .ok()
            .and_then(|v| v.parse().ok())
            .or_else(|| {
                [4, 2, 1]
                    .into_iter()
                    .find(|&n| (context.gpu.capabilities().sample_count_mask & n) != 0)
            })
            .unwrap_or(1);
        let gamma = env::var("ZED_FONTS_GAMMA")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.8_f32)
            .clamp(1.0, 2.2);
        let gamma_ratios = Self::get_gamma_ratios(gamma);
        let grayscale_enhanced_contrast = env::var("ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0_f32)
            .max(0.0);

        Self {
            path_sample_count,
            gamma_ratios,
            grayscale_enhanced_contrast,
        }
    }

    // Gamma ratios for brightening/darkening edges for better contrast
    // https://github.com/microsoft/terminal/blob/1283c0f5b99a2961673249fa77c6b986efb5086c/src/renderer/atlas/dwrite.cpp#L50
    fn get_gamma_ratios(gamma: f32) -> [f32; 4] {
        const GAMMA_INCORRECT_TARGET_RATIOS: [[f32; 4]; 13] = [
            [0.0000 / 4.0, 0.0000 / 4.0, 0.0000 / 4.0, 0.0000 / 4.0], // gamma = 1.0
            [0.0166 / 4.0, -0.0807 / 4.0, 0.2227 / 4.0, -0.0751 / 4.0], // gamma = 1.1
            [0.0350 / 4.0, -0.1760 / 4.0, 0.4325 / 4.0, -0.1370 / 4.0], // gamma = 1.2
            [0.0543 / 4.0, -0.2821 / 4.0, 0.6302 / 4.0, -0.1876 / 4.0], // gamma = 1.3
            [0.0739 / 4.0, -0.3963 / 4.0, 0.8167 / 4.0, -0.2287 / 4.0], // gamma = 1.4
            [0.0933 / 4.0, -0.5161 / 4.0, 0.9926 / 4.0, -0.2616 / 4.0], // gamma = 1.5
            [0.1121 / 4.0, -0.6395 / 4.0, 1.1588 / 4.0, -0.2877 / 4.0], // gamma = 1.6
            [0.1300 / 4.0, -0.7649 / 4.0, 1.3159 / 4.0, -0.3080 / 4.0], // gamma = 1.7
            [0.1469 / 4.0, -0.8911 / 4.0, 1.4644 / 4.0, -0.3234 / 4.0], // gamma = 1.8
            [0.1627 / 4.0, -1.0170 / 4.0, 1.6051 / 4.0, -0.3347 / 4.0], // gamma = 1.9
            [0.1773 / 4.0, -1.1420 / 4.0, 1.7385 / 4.0, -0.3426 / 4.0], // gamma = 2.0
            [0.1908 / 4.0, -1.2652 / 4.0, 1.8650 / 4.0, -0.3476 / 4.0], // gamma = 2.1
            [0.2031 / 4.0, -1.3864 / 4.0, 1.9851 / 4.0, -0.3501 / 4.0], // gamma = 2.2
        ];

        const NORM13: f32 = ((0x10000 as f64) / (255.0 * 255.0) * 4.0) as f32;
        const NORM24: f32 = ((0x100 as f64) / (255.0) * 4.0) as f32;

        let index = ((gamma * 10.0).round() as usize).clamp(10, 22) - 10;
        let ratios = GAMMA_INCORRECT_TARGET_RATIOS[index];

        [
            ratios[0] * NORM13,
            ratios[1] * NORM24,
            ratios[2] * NORM13,
            ratios[3] * NORM24,
        ]
    }
}
