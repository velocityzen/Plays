//! Plays: blurs and shapes drawn on Metal (see `BlurLayer`): what's in one
//! drawn alone into a texture the size of the viewport, a shape grown
//! there, blurred kernel by kernel between it and another, then laid over
//! the frame within its clip shape; and the pipelines that draw them.

use std::mem;

use super::{ClipShapesAt, DRAWABLE_FORMAT, InstanceBuffer, MetalRenderer, bind_clip_shapes};
use crate::{BlurLayer, DevicePixels, Size, size};

impl MetalRenderer {
    /// What's drawn in a blur, and room to blur it, made for the
    /// viewport.
    pub(super) fn blur_textures(
        &mut self,
        viewport_size: Size<DevicePixels>,
    ) -> Option<[metal::Texture; 2]> {
        if viewport_size.width.0 <= 0 || viewport_size.height.0 <= 0 {
            return None;
        }
        if let Some((made_for, textures)) = &self.blur_textures
            && *made_for == viewport_size
        {
            return Some(textures.clone());
        }
        let texture = || {
            let descriptor = metal::TextureDescriptor::new();
            descriptor.set_width(viewport_size.width.0 as u64);
            descriptor.set_height(viewport_size.height.0 as u64);
            descriptor.set_pixel_format(DRAWABLE_FORMAT);
            descriptor.set_storage_mode(metal::MTLStorageMode::Private);
            descriptor.set_usage(
                metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead,
            );
            self.device.new_texture(&descriptor)
        };
        let textures = [texture(), texture()];
        self.blur_textures = Some((viewport_size, textures.clone()));
        Some(textures)
    }

    /// Grow the shape drawn in the first of `textures` as `layer`
    /// says, a pass at a time from one into the other, over its region;
    /// hand back which has it. What isn't a shape is left as it is.
    pub(super) fn grow(
        &self,
        layer: &BlurLayer,
        textures: &[metal::Texture; 2],
        viewport_size: Size<DevicePixels>,
        command_buffer: &metal::CommandBufferRef,
    ) -> usize {
        let viewport = size(viewport_size.width.0 as f32, viewport_size.height.0 as f32);
        let (Some(grown), Some(region)) = (layer.grown, layer.region(viewport)) else {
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
            let render_pass_descriptor = metal::RenderPassDescriptor::new();
            let color_attachment = render_pass_descriptor
                .color_attachments()
                .object_at(0)
                .unwrap();
            color_attachment.set_texture(Some(&textures[1 - at]));
            color_attachment.set_load_action(metal::MTLLoadAction::DontCare);
            color_attachment.set_store_action(metal::MTLStoreAction::Store);
            let command_encoder = command_buffer.new_render_command_encoder(render_pass_descriptor);
            command_encoder.set_render_pipeline_state(&self.shape_pipeline_states.grow);
            command_encoder.set_vertex_buffer(
                BlurPassInputIndex::Vertices as u64,
                Some(&self.unit_vertices),
                0,
            );
            for set_bytes in [
                metal::RenderCommandEncoderRef::set_vertex_bytes,
                metal::RenderCommandEncoderRef::set_fragment_bytes,
            ] {
                set_bytes(
                    command_encoder,
                    BlurPassInputIndex::Params as u64,
                    mem::size_of_val(&params) as u64,
                    &params as *const GrowPassParams as *const _,
                );
            }
            command_encoder.set_vertex_bytes(
                BlurPassInputIndex::ViewportSize as u64,
                mem::size_of_val(&viewport_size) as u64,
                &viewport_size as *const Size<DevicePixels> as *const _,
            );
            command_encoder
                .set_fragment_texture(BlurPassInputIndex::Source as u64, Some(&textures[at]));
            command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
            command_encoder.end_encoding();
            at = 1 - at;
        }
        at
    }

    /// `over`, the pipeline quads (`kind` 0), glyphs (1) or images
    /// (2) are drawn over what's drawn by, or a shape's own for them as
    /// they're being drawn.
    pub(super) fn blended<'a>(
        &'a self,
        over: &'a metal::RenderPipelineState,
        kind: usize,
    ) -> &'a metal::RenderPipelineStateRef {
        match self.blending {
            Blending::Over => over,
            Blending::Most => &self.shape_pipeline_states.most[kind],
            Blending::Cut => &self.shape_pipeline_states.cut[kind],
        }
    }

    /// Blur what's drawn in `textures[at]` as `layer` says, a kernel
    /// at a time from one into the other, across then down, over its
    /// region; hand back which has it.
    pub(super) fn blur(
        &self,
        layer: &BlurLayer,
        textures: &[metal::Texture; 2],
        at: usize,
        viewport_size: Size<DevicePixels>,
        command_buffer: &metal::CommandBufferRef,
    ) -> usize {
        let viewport = size(viewport_size.width.0 as f32, viewport_size.height.0 as f32);
        let Some(region) = layer.region(viewport) else {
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
                    weights: [0.; BLUR_PASS_WEIGHTS],
                };
                params.step[axis] = kernel.spacing as f32;
                params.weights[..kernel.weights.len()].copy_from_slice(&kernel.weights);
                let render_pass_descriptor = metal::RenderPassDescriptor::new();
                let color_attachment = render_pass_descriptor
                    .color_attachments()
                    .object_at(0)
                    .unwrap();
                color_attachment.set_texture(Some(&textures[1 - at]));
                color_attachment.set_load_action(metal::MTLLoadAction::DontCare);
                color_attachment.set_store_action(metal::MTLStoreAction::Store);
                let command_encoder =
                    command_buffer.new_render_command_encoder(render_pass_descriptor);
                command_encoder.set_render_pipeline_state(&self.blur_pass_pipeline_state);
                command_encoder.set_vertex_buffer(
                    BlurPassInputIndex::Vertices as u64,
                    Some(&self.unit_vertices),
                    0,
                );
                for set_bytes in [
                    metal::RenderCommandEncoderRef::set_vertex_bytes,
                    metal::RenderCommandEncoderRef::set_fragment_bytes,
                ] {
                    set_bytes(
                        command_encoder,
                        BlurPassInputIndex::Params as u64,
                        mem::size_of_val(&params) as u64,
                        &params as *const BlurPassParams as *const _,
                    );
                }
                command_encoder.set_vertex_bytes(
                    BlurPassInputIndex::ViewportSize as u64,
                    mem::size_of_val(&viewport_size) as u64,
                    &viewport_size as *const Size<DevicePixels> as *const _,
                );
                command_encoder
                    .set_fragment_texture(BlurPassInputIndex::Source as u64, Some(&textures[at]));
                command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
                command_encoder.end_encoding();
                at = 1 - at;
            });
        }
        at
    }

    /// Lay what's `blurred` for `layer` over what's under it, where
    /// it's laid, within its clip shape.
    pub(super) fn lay_blurred(
        &self,
        layer: &BlurLayer,
        blurred: &metal::TextureRef,
        clip_shapes: ClipShapesAt,
        instance_buffer: &InstanceBuffer,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        let viewport = size(viewport_size.width.0 as f32, viewport_size.height.0 as f32);
        let Some(region) = layer.laid(viewport) else {
            return true;
        };
        let params = BlurLayParams {
            region,
            clip_shape: layer.clip_shape,
            pad: [0; 3],
        };
        command_encoder.set_render_pipeline_state(&self.blur_lay_pipeline_state);
        command_encoder.set_vertex_buffer(
            BlurLayInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        for set_bytes in [
            metal::RenderCommandEncoderRef::set_vertex_bytes,
            metal::RenderCommandEncoderRef::set_fragment_bytes,
        ] {
            set_bytes(
                command_encoder,
                BlurLayInputIndex::Params as u64,
                mem::size_of_val(&params) as u64,
                &params as *const BlurLayParams as *const _,
            );
        }
        command_encoder.set_vertex_bytes(
            BlurLayInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );
        command_encoder.set_fragment_texture(BlurLayInputIndex::Source as u64, Some(blurred));
        bind_clip_shapes(
            command_encoder,
            instance_buffer,
            clip_shapes,
            (
                BlurLayInputIndex::ClipShapes as u64,
                BlurLayInputIndex::ClipEdges as u64,
                BlurLayInputIndex::ClipBands as u64,
            ),
        );
        command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
        true
    }
}

/// The pipeline that blurs what's drawn in a blur by a kernel,
/// replacing what was there.
pub(super) fn build_blur_pass_pipeline_state(
    device: &metal::DeviceRef,
    library: &metal::LibraryRef,
) -> metal::RenderPipelineState {
    let vertex_fn = library
        .get_function("blur_pass_vertex", None)
        .expect("error locating vertex function");
    let fragment_fn = library
        .get_function("blur_pass_fragment", None)
        .expect("error locating fragment function");

    let descriptor = metal::RenderPipelineDescriptor::new();
    descriptor.set_label("blur_pass");
    descriptor.set_vertex_function(Some(vertex_fn.as_ref()));
    descriptor.set_fragment_function(Some(fragment_fn.as_ref()));
    let color_attachment = descriptor.color_attachments().object_at(0).unwrap();
    color_attachment.set_pixel_format(DRAWABLE_FORMAT);
    color_attachment.set_blending_enabled(false);

    device
        .new_render_pipeline_state(&descriptor)
        .expect("could not create render pipeline state")
}

/// See `BlurLayer`.
#[repr(C)]
enum BlurPassInputIndex {
    Vertices = 0,
    Params = 1,
    ViewportSize = 2,
    Source = 3,
}

#[repr(C)]
enum BlurLayInputIndex {
    Vertices = 0,
    Params = 1,
    ViewportSize = 2,
    Source = 3,
    ClipShapes = 4,
    ClipEdges = 5,
    ClipBands = 6,
}

/// A blur's kernel's weights, `BLUR_TAPS` and its middle, padded to
/// a multiple of four.
const BLUR_PASS_WEIGHTS: usize = 68;

/// What a blur's pass makes, in the viewport's pixels: its `region`
/// (left, top, right and bottom), nothing past which is read; how far
/// apart its taps are, across and down; how many each way of the middle;
/// and their weights from the middle out.
#[repr(C)]
struct BlurPassParams {
    region: [f32; 4],
    step: [f32; 2],
    taps: u32,
    pad: u32,
    weights: [f32; BLUR_PASS_WEIGHTS],
}

/// Where a blur's laid, in the viewport's pixels (left, top, right
/// and bottom), and the clip shape it's laid within.
#[repr(C)]
struct BlurLayParams {
    region: [f32; 4],
    clip_shape: u32,
    pad: [u32; 3],
}

/// What a shape's pass grows, in the viewport's pixels: its
/// `region` (left, top, right and bottom), nothing past which is read, and
/// how far it grows it across and down.
#[repr(C)]
struct GrowPassParams {
    region: [f32; 4],
    grown: [f32; 2],
    pad: [f32; 2],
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

/// The pipelines that draw quads, glyphs and images as one shape,
/// and cutting one out, and the one that grows it, replacing what was
/// there.
pub(super) struct ShapePipelineStates {
    most: [metal::RenderPipelineState; 3],
    cut: [metal::RenderPipelineState; 3],
    grow: metal::RenderPipelineState,
}

impl ShapePipelineStates {
    pub(super) fn new(device: &metal::DeviceRef, library: &metal::LibraryRef) -> Self {
        const KINDS: [(&str, &str); 3] = [
            ("quad_vertex", "quad"),
            ("monochrome_sprite_vertex", "monochrome_sprite"),
            ("polychrome_sprite_vertex", "polychrome_sprite"),
        ];
        let pipeline = |label: &str, vertex: &str, fragment: &str, blending| {
            let vertex_fn = library
                .get_function(vertex, None)
                .expect("error locating vertex function");
            let fragment_fn = library
                .get_function(fragment, None)
                .expect("error locating fragment function");
            let descriptor = metal::RenderPipelineDescriptor::new();
            descriptor.set_label(label);
            descriptor.set_vertex_function(Some(vertex_fn.as_ref()));
            descriptor.set_fragment_function(Some(fragment_fn.as_ref()));
            let color_attachment = descriptor.color_attachments().object_at(0).unwrap();
            color_attachment.set_pixel_format(DRAWABLE_FORMAT);
            match blending {
                Blending::Over => color_attachment.set_blending_enabled(false),
                Blending::Most => {
                    color_attachment.set_blending_enabled(true);
                    color_attachment.set_rgb_blend_operation(metal::MTLBlendOperation::Max);
                    color_attachment.set_alpha_blend_operation(metal::MTLBlendOperation::Max);
                    color_attachment.set_source_rgb_blend_factor(metal::MTLBlendFactor::One);
                    color_attachment.set_source_alpha_blend_factor(metal::MTLBlendFactor::One);
                    color_attachment.set_destination_rgb_blend_factor(metal::MTLBlendFactor::One);
                    color_attachment.set_destination_alpha_blend_factor(metal::MTLBlendFactor::One);
                }
                Blending::Cut => {
                    color_attachment.set_blending_enabled(true);
                    color_attachment.set_rgb_blend_operation(metal::MTLBlendOperation::Add);
                    color_attachment.set_alpha_blend_operation(metal::MTLBlendOperation::Add);
                    color_attachment.set_source_rgb_blend_factor(metal::MTLBlendFactor::Zero);
                    color_attachment.set_source_alpha_blend_factor(metal::MTLBlendFactor::Zero);
                    color_attachment.set_destination_rgb_blend_factor(
                        metal::MTLBlendFactor::OneMinusSourceAlpha,
                    );
                    color_attachment.set_destination_alpha_blend_factor(
                        metal::MTLBlendFactor::OneMinusSourceAlpha,
                    );
                }
            }
            device
                .new_render_pipeline_state(&descriptor)
                .expect("could not create render pipeline state")
        };
        Self {
            most: KINDS.map(|(vertex, kind)| {
                let fragment = format!("{kind}_most_fragment");
                pipeline(&format!("{kind}_most"), vertex, &fragment, Blending::Most)
            }),
            cut: KINDS.map(|(vertex, kind)| {
                let fragment = format!("{kind}_fragment");
                pipeline(&format!("{kind}_cut"), vertex, &fragment, Blending::Cut)
            }),
            grow: pipeline(
                "grow_pass",
                "grow_pass_vertex",
                "grow_pass_fragment",
                Blending::Over,
            ),
        }
    }
}

#[cfg(test)]
#[path = "tests/blur.rs"]
mod tests;
