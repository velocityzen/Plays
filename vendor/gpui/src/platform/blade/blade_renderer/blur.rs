//! Plays: blurs and shapes drawn with blade (see `BlurLayer`): what's in
//! one is drawn alone into a texture of its own, a shape's grown, then
//! blurred a kernel at a time, across then down, and laid over what's
//! under it within its clip shape.

use blade_graphics::{self as gpu, ShaderData as _};
use bytemuck::{Pod, Zeroable};

use super::{
    BladePipelines, BladeRenderer, GlobalParams, ShaderMonoSpritesData, ShaderPolySpritesData,
    ShaderQuadsData,
};
use crate::{BlurLayer, Size};

/// What a blur's pass makes, as in `shaders/blur.wgsl`: its region of the
/// viewport (left, top, right and bottom), how far apart its taps are
/// across and down, how many each way of the middle, and their weights
/// from the middle out, four to a vector.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct BlurPassParams {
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

/// Where a blur's laid, as in `shaders/blur.wgsl`, and the clip shape
/// it's laid within.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct BlurLayParams {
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

/// What a shape's pass grows, as in `shaders/blur.wgsl`: its region of
/// the viewport (left, top, right and bottom), and how far it grows it
/// across and down.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct GrowPassParams {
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

/// How quads and sprites are drawn: over what's drawn, as one
/// shape, the most of them and it kept, or cutting one out, taking away as
/// much of it as they cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Blending {
    Over,
    Most,
    Cut,
}

/// What's drawn in a blur, and room to blur it, for a size.
pub(super) struct BlurTextures {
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

    pub(super) fn destroy(&self, gpu: &gpu::Context) {
        for (texture, view) in self.textures {
            gpu.destroy_texture_view(view);
            gpu.destroy_texture(texture);
        }
    }
}

/// The pipeline a blur's passes are drawn with, into `format`, replacing
/// what was there.
pub(super) fn pass_pipeline(
    gpu: &gpu::Context,
    shader: &gpu::Shader,
    format: gpu::TextureFormat,
) -> gpu::RenderPipeline {
    gpu.create_render_pipeline(gpu::RenderPipelineDesc {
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
            format,
            blend: None,
            write_mask: gpu::ColorWrites::default(),
        }],
        multisample_state: gpu::MultisampleState::default(),
    })
}

/// The pipeline a blur's laid with over what's under it, in `format`.
pub(super) fn lay_pipeline(
    gpu: &gpu::Context,
    shader: &gpu::Shader,
    format: gpu::TextureFormat,
) -> gpu::RenderPipeline {
    gpu.create_render_pipeline(gpu::RenderPipelineDesc {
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
            format,
            blend: Some(gpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: gpu::ColorWrites::default(),
        }],
        multisample_state: gpu::MultisampleState::default(),
    })
}

/// The pipeline a shape's passes are grown with, into `format`, replacing
/// what was there.
pub(super) fn grow_pipeline(
    gpu: &gpu::Context,
    shader: &gpu::Shader,
    format: gpu::TextureFormat,
) -> gpu::RenderPipeline {
    gpu.create_render_pipeline(gpu::RenderPipelineDesc {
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
            format,
            blend: None,
            write_mask: gpu::ColorWrites::default(),
        }],
        multisample_state: gpu::MultisampleState::default(),
    })
}

/// The pipelines quads, glyphs and images are drawn with as one shape, the
/// most of them and it kept, and as cutting one out (see `Blending`), into
/// `format`.
pub(super) fn shape_pipelines(
    gpu: &gpu::Context,
    shader: &gpu::Shader,
    format: gpu::TextureFormat,
) -> ([gpu::RenderPipeline; 3], [gpu::RenderPipeline; 3]) {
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
            format,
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
    (
        shaped("shape-most", gpu::BlendOperation::Max, one, one),
        shaped("shape-cut", gpu::BlendOperation::Add, zero, unseen),
    )
}

impl BladePipelines {
    /// The pipeline quads (`kind` 0), glyphs (1) or images (2) are
    /// drawn with, `over` what's drawn or as a shape's.
    pub(super) fn blended<'a>(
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
}

impl BladeRenderer {
    /// What's drawn in a blur, and room to blur it, made for the
    /// frame's size.
    pub(super) fn blur_textures(&mut self) -> Option<[(gpu::Texture, gpu::TextureView); 2]> {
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

    /// Grow the shape drawn in the first of `textures` as `layer`
    /// says, a pass at a time from one into the other, over its region;
    /// hand back which has it. What isn't a shape is left as it is.
    pub(super) fn grow(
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

    /// Blur what's drawn in `textures[at]` as `layer` says, a kernel
    /// at a time from one into the other, across then down, over its
    /// region; hand back which has it.
    pub(super) fn blur(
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
}

/// Lay what `layer` blurred, in `blurred`, over what's drawn in `pass`
/// with `pipeline`, within its clip shape, one of `clip_shapes`.
pub(super) fn lay(
    pass: &mut gpu::RenderCommandEncoder,
    pipeline: &gpu::RenderPipeline,
    layer: &BlurLayer,
    blurred: gpu::TextureView,
    globals: GlobalParams,
    clip_shapes: [gpu::BufferPiece; 3],
) {
    let [width, height] = globals.viewport_size;
    let Some(region) = layer.laid(Size { width, height }) else {
        return;
    };
    let [b_clip_shapes, b_clip_edges, b_clip_bands] = clip_shapes;
    let mut encoder = pass.with(pipeline);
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

#[cfg(test)]
#[path = "tests/blur.rs"]
mod tests;
