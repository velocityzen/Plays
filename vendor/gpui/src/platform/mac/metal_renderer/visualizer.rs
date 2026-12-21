//! Plays: drawing visualizers (see `Visualizer`) with Metal, each by its
//! own fragment shader.

use std::{mem, ptr};

use super::{DRAWABLE_FORMAT, InstanceBuffer, MetalRenderer, align_offset, build_pipeline_state};
use crate::{DevicePixels, Size, Visualizer};

/// What draws visualizers, from the shaders in `library`.
pub(super) fn pipeline_state(
    device: &metal::DeviceRef,
    library: &metal::LibraryRef,
) -> metal::RenderPipelineState {
    build_pipeline_state(
        device,
        library,
        "visualizers",
        "visualizer_vertex",
        "visualizer_fragment",
        DRAWABLE_FORMAT,
    )
}

impl MetalRenderer {
    /// Draw `visualizers`, from `instance_offset` in `instance_buffer` on:
    /// false if they don't fit.
    pub(super) fn draw_visualizers(
        &self,
        visualizers: &[Visualizer],
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        if visualizers.is_empty() {
            return true;
        }
        align_offset(instance_offset);

        command_encoder.set_render_pipeline_state(&self.visualizers_pipeline_state);
        command_encoder.set_vertex_buffer(
            VisualizerInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_buffer(
            VisualizerInputIndex::Visualizers as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_fragment_buffer(
            VisualizerInputIndex::Visualizers as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_vertex_bytes(
            VisualizerInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );

        let visualizer_bytes_len = mem::size_of_val(visualizers);
        let next_offset = *instance_offset + visualizer_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }
        let buffer_contents =
            unsafe { (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset) };
        unsafe {
            ptr::copy_nonoverlapping(
                visualizers.as_ptr() as *const u8,
                buffer_contents,
                visualizer_bytes_len,
            );
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            visualizers.len() as u64,
        );
        *instance_offset = next_offset;
        true
    }
}

/// Plays: see `Visualizer`.
#[repr(C)]
enum VisualizerInputIndex {
    Vertices = 0,
    Visualizers = 1,
    ViewportSize = 2,
}
