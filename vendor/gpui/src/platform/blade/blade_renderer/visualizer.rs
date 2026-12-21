//! Plays: drawing visualizers (see `Visualizer`) with blade, each by its
//! own fragment shader.

use blade_graphics::{self as gpu, ShaderData as _};
use blade_util::BufferBelt;

use super::GlobalParams;
use crate::Visualizer;

#[derive(blade_macros::ShaderData)]
struct ShaderVisualizersData {
    globals: GlobalParams,
    b_visualizers: gpu::BufferPiece,
}

/// What draws visualizers, from `shader`, into `color_targets`.
pub(super) fn pipeline(
    gpu: &gpu::Context,
    shader: &gpu::Shader,
    color_targets: &[gpu::ColorTargetState],
) -> gpu::RenderPipeline {
    gpu.create_render_pipeline(gpu::RenderPipelineDesc {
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
    })
}

/// Draw `visualizers` in `pass` with `pipeline`, put in `belt` for the GPU.
pub(super) fn draw(
    visualizers: &[Visualizer],
    pass: &mut gpu::RenderCommandEncoder,
    pipeline: &gpu::RenderPipeline,
    belt: &mut BufferBelt,
    gpu: &gpu::Context,
    globals: GlobalParams,
) {
    let instance_buf = unsafe { belt.alloc_typed(visualizers, gpu) };
    let mut encoder = pass.with(pipeline);
    encoder.bind(
        0,
        &ShaderVisualizersData {
            globals,
            b_visualizers: instance_buf,
        },
    );
    encoder.draw(0, 4, 0, visualizers.len() as u32);
}
