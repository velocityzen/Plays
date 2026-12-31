//! Plays: painting into a scene, by a window as its elements paint, or by
//! a `ScenePainter` with no window, for an `OffscreenRenderer` to draw on
//! whichever thread has it. Both put primitives into their scene through
//! a `Brush`, so code painting through `Painter` paints the same into
//! either.

use std::{borrow::Cow, sync::Arc};

use anyhow::Result;

use crate::{
    Blur, Bounds, Content, ContentMask, ContentTransform, Corners, DevicePixels, FontId, GlyphId,
    Hsla, IsZero, MonochromeSprite, PaintQuad, Pixels, PlatformAtlas, Point, PolychromeSprite,
    Projection, Quad, RenderGlyphParams, RenderImage, RenderImageParams, SUBPIXEL_VARIANTS_X,
    SUBPIXEL_VARIANTS_Y, ScaledPixels, Scene, Size, StrikethroughStyle, TextSystem,
    TransformationMatrix, Underline, UnderlineStyle, Window, point, px, size,
};

/// What paints into a scene: a window, as its elements paint, or a
/// `ScenePainter`, with no window. Each method does as the `Window` method
/// of its name does.
pub trait Painter: Sized {
    /// How many device pixels a pixel is.
    fn scale_factor(&self) -> f32;
    /// How big what's painted is, in pixels.
    fn viewport_size(&self) -> Size<Pixels>;
    /// What's painted now is clipped to.
    fn content_mask(&self) -> ContentMask<Pixels>;
    /// Whether glyphs and images painted now are drawn through a
    /// `Projection`.
    fn projected(&self) -> bool;
    /// Whether `with_shape` grows and cuts out what's in it, and
    /// `with_blur` blurs it.
    fn draws_shapes(&self) -> bool;
    /// What lays out and rasterizes glyphs.
    fn text_system(&self) -> &TextSystem;
    /// See `Window::with_content_mask`.
    fn with_content_mask<R>(
        &mut self,
        mask: Option<ContentMask<Pixels>>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R;
    /// See `Window::with_clip_shape`.
    fn with_clip_shape<R>(
        &mut self,
        edges: impl IntoIterator<Item = [Point<Pixels>; 2]>,
        inverse: bool,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R;
    /// See `Window::with_projection`.
    fn with_projection<R>(&mut self, projection: Projection, f: impl FnOnce(&mut Self) -> R) -> R;
    /// See `Window::with_blur`.
    fn with_blur<R>(&mut self, blur: Blur, f: impl FnOnce(&mut Self) -> R) -> R;
    /// See `Window::with_shape`.
    fn with_shape(&mut self, grown: [Pixels; 2], blur: Blur, paint: impl FnMut(&mut Self, bool));
    /// See `Window::paint_layer`.
    fn paint_layer<R>(&mut self, bounds: Bounds<Pixels>, f: impl FnOnce(&mut Self) -> R) -> R;
    /// See `Window::paint_quad`.
    fn paint_quad(&mut self, quad: PaintQuad);
    /// See `Window::paint_underline`.
    fn paint_underline(&mut self, origin: Point<Pixels>, width: Pixels, style: &UnderlineStyle);
    /// See `Window::paint_strikethrough`.
    fn paint_strikethrough(
        &mut self,
        origin: Point<Pixels>,
        width: Pixels,
        style: &StrikethroughStyle,
    );
    /// See `Window::paint_glyph`.
    fn paint_glyph(
        &mut self,
        origin: Point<Pixels>,
        font_id: FontId,
        glyph_id: GlyphId,
        font_size: Pixels,
        color: Hsla,
    ) -> Result<()>;
    /// See `Window::paint_emoji`.
    fn paint_emoji(
        &mut self,
        origin: Point<Pixels>,
        font_id: FontId,
        glyph_id: GlyphId,
        font_size: Pixels,
    ) -> Result<()>;
    /// See `Window::paint_image_with_content`.
    #[allow(clippy::too_many_arguments)]
    fn paint_image_with_content(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        data: Arc<RenderImage>,
        frame_index: usize,
        grayscale: bool,
        content: ContentTransform,
    ) -> Result<()>;
}

/// Paints into a scene with no window: `size` device pixels at a scale
/// factor, its glyphs and images in an `OffscreenRenderer`'s atlas, for it
/// to draw (`OffscreenRenderer::render`).
pub struct ScenePainter {
    pub(crate) scene: Scene,
    atlas: Arc<dyn PlatformAtlas>,
    text_system: Arc<TextSystem>,
    scale_factor: f32,
    pub(crate) size: Size<DevicePixels>,
    viewport_size: Size<Pixels>,
    content_mask_stack: Vec<ContentMask<Pixels>>,
    clip_shape: u32,
    projection: (u32, Projection),
}

impl ScenePainter {
    /// Paint into a scene `size` device pixels big, each pixel
    /// `scale_factor` of them, its glyphs rasterized by `text_system` into
    /// `atlas`, as its images are.
    pub(crate) fn new(
        atlas: Arc<dyn PlatformAtlas>,
        text_system: Arc<TextSystem>,
        size: Size<DevicePixels>,
        scale_factor: f32,
    ) -> Self {
        let viewport_size = Size {
            width: px(size.width.0 as f32 / scale_factor),
            height: px(size.height.0 as f32 / scale_factor),
        };
        Self {
            scene: Scene::default(),
            atlas,
            text_system,
            scale_factor,
            size,
            viewport_size,
            content_mask_stack: Vec::new(),
            clip_shape: 0,
            projection: (0, Projection::IDENTITY),
        }
    }

    /// How big what's painted is, in device pixels.
    pub fn size(&self) -> Size<DevicePixels> {
        self.size
    }

    fn brush(&mut self) -> Brush<'_> {
        let content_mask = Painter::content_mask(self);
        Brush {
            scene: &mut self.scene,
            atlas: &*self.atlas,
            text_system: &self.text_system,
            scale_factor: self.scale_factor,
            content_mask,
            opacity: 1.,
            clip_shape: self.clip_shape,
            projection: self.projection,
        }
    }
}

impl Painter for ScenePainter {
    fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    fn viewport_size(&self) -> Size<Pixels> {
        self.viewport_size
    }

    fn content_mask(&self) -> ContentMask<Pixels> {
        self.content_mask_stack
            .last()
            .cloned()
            .unwrap_or_else(|| ContentMask {
                bounds: Bounds {
                    origin: Point::default(),
                    size: self.viewport_size,
                },
            })
    }

    fn projected(&self) -> bool {
        self.projection.0 != 0
    }

    fn draws_shapes(&self) -> bool {
        true
    }

    fn text_system(&self) -> &TextSystem {
        &self.text_system
    }

    fn with_content_mask<R>(
        &mut self,
        mask: Option<ContentMask<Pixels>>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let Some(mask) = mask else {
            return f(self);
        };
        let mask = mask.intersect(&Painter::content_mask(self));
        self.content_mask_stack.push(mask);
        let result = f(self);
        self.content_mask_stack.pop();
        result
    }

    fn with_clip_shape<R>(
        &mut self,
        edges: impl IntoIterator<Item = [Point<Pixels>; 2]>,
        inverse: bool,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let shape = push_clip_shape(
            &mut self.scene,
            edges,
            inverse,
            self.clip_shape,
            self.scale_factor,
        );
        let outer = std::mem::replace(&mut self.clip_shape, shape);
        let result = f(self);
        self.clip_shape = outer;
        result
    }

    fn with_projection<R>(&mut self, projection: Projection, f: impl FnOnce(&mut Self) -> R) -> R {
        let within = push_projection(
            &mut self.scene,
            self.projection,
            projection,
            self.scale_factor,
        );
        let outer = std::mem::replace(&mut self.projection, within);
        let result = f(self);
        self.projection = outer;
        result
    }

    fn with_blur<R>(&mut self, blur: Blur, f: impl FnOnce(&mut Self) -> R) -> R {
        self.with_effect(blur, None, f)
    }

    fn with_shape(
        &mut self,
        grown: [Pixels; 2],
        blur: Blur,
        mut paint: impl FnMut(&mut Self, bool),
    ) {
        self.with_effect(blur, Some(grown), |painter| {
            paint(painter, false);
            painter.scene.cut_shape();
            paint(painter, true);
        });
    }

    fn paint_layer<R>(&mut self, bounds: Bounds<Pixels>, f: impl FnOnce(&mut Self) -> R) -> R {
        let content_mask = Painter::content_mask(self);
        let clipped = layer_bounds(
            &self.scene,
            self.projection.0,
            bounds,
            &content_mask,
            self.scale_factor,
        );
        if !clipped.is_empty() {
            self.scene.push_layer(clipped);
        }
        let result = f(self);
        if !clipped.is_empty() {
            self.scene.pop_layer();
        }
        result
    }

    fn paint_quad(&mut self, quad: PaintQuad) {
        self.brush().quad(quad);
    }

    fn paint_underline(&mut self, origin: Point<Pixels>, width: Pixels, style: &UnderlineStyle) {
        self.brush().underline(origin, width, style);
    }

    fn paint_strikethrough(
        &mut self,
        origin: Point<Pixels>,
        width: Pixels,
        style: &StrikethroughStyle,
    ) {
        self.brush().strikethrough(origin, width, style);
    }

    fn paint_glyph(
        &mut self,
        origin: Point<Pixels>,
        font_id: FontId,
        glyph_id: GlyphId,
        font_size: Pixels,
        color: Hsla,
    ) -> Result<()> {
        self.brush()
            .glyph(origin, font_id, glyph_id, font_size, color)
    }

    fn paint_emoji(
        &mut self,
        origin: Point<Pixels>,
        font_id: FontId,
        glyph_id: GlyphId,
        font_size: Pixels,
    ) -> Result<()> {
        self.brush().emoji(origin, font_id, glyph_id, font_size)
    }

    fn paint_image_with_content(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        data: Arc<RenderImage>,
        frame_index: usize,
        grayscale: bool,
        content: ContentTransform,
    ) -> Result<()> {
        self.paint_image_upscaled(
            bounds,
            corner_radii,
            corner_smoothing,
            data,
            frame_index,
            grayscale,
            content,
            crate::Upscaling::Smooth,
        )
    }
}

impl ScenePainter {
    /// Plays: like `paint_image_with_content`, scaled up as `upscaling`
    /// says where `bounds` are bigger than the image, as a window paints
    /// it with `Window::paint_image_upscaled`.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_image_upscaled(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        data: Arc<RenderImage>,
        frame_index: usize,
        grayscale: bool,
        content: impl Into<Content>,
        upscaling: crate::Upscaling,
    ) -> Result<()> {
        self.brush().image(
            bounds,
            corner_radii,
            corner_smoothing,
            data,
            frame_index,
            grayscale,
            content.into(),
            upscaling,
        )
    }

    /// `with_blur`, or `with_shape` if it's `grown`.
    fn with_effect<R>(
        &mut self,
        blur: Blur,
        grown: Option<[Pixels; 2]>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let content_mask = Painter::content_mask(self);
        push_effect(
            &mut self.scene,
            blur,
            grown,
            &content_mask,
            self.clip_shape,
            self.scale_factor,
        );
        let all = ContentMask {
            bounds: Bounds::new(Point::default(), self.viewport_size),
        };
        self.content_mask_stack.push(all);
        let clip_shape = std::mem::replace(&mut self.clip_shape, 0);
        let result = f(self);
        self.clip_shape = clip_shape;
        self.content_mask_stack.pop();
        self.scene.pop_blur();
        result
    }
}

/// What putting a primitive into a scene takes: a window's, or a
/// `ScenePainter`'s.
pub(crate) struct Brush<'a> {
    pub(crate) scene: &'a mut Scene,
    pub(crate) atlas: &'a dyn PlatformAtlas,
    pub(crate) text_system: &'a TextSystem,
    pub(crate) scale_factor: f32,
    pub(crate) content_mask: ContentMask<Pixels>,
    pub(crate) opacity: f32,
    pub(crate) clip_shape: u32,
    pub(crate) projection: (u32, Projection),
}

impl Brush<'_> {
    /// Plays: see `Window::paint_hole`.
    pub(crate) fn hole(self, bounds: Bounds<Pixels>, corner_radii: Corners<Pixels>) {
        let scale_factor = self.scale_factor;
        self.scene
            .insert_primitive(crate::scene::Primitive::Hole(Quad {
                order: 0,
                bounds: bounds.scale(scale_factor),
                content_mask: self.content_mask.scale(scale_factor),
                background: crate::black().opacity(self.opacity).into(),
                border_color: Hsla::transparent_black(),
                corner_radii: corner_radii.scale(scale_factor),
                border_widths: Default::default(),
                border_style: Default::default(),
                corner_smoothing: 0.,
                clip_shape: self.clip_shape,
            }));
    }

    pub(crate) fn quad(self, quad: PaintQuad) {
        let scale_factor = self.scale_factor;
        self.scene.insert_primitive(Quad {
            order: 0,
            bounds: quad.bounds.scale(scale_factor),
            content_mask: self.content_mask.scale(scale_factor),
            background: quad.background.opacity(self.opacity).scale(scale_factor),
            border_color: quad.border_color.opacity(self.opacity),
            corner_radii: quad.corner_radii.scale(scale_factor),
            border_widths: quad.border_widths.scale(scale_factor),
            border_style: quad.border_style,
            corner_smoothing: quad.corner_smoothing,
            clip_shape: self.clip_shape,
        });
    }

    pub(crate) fn underline(self, origin: Point<Pixels>, width: Pixels, style: &UnderlineStyle) {
        let scale_factor = self.scale_factor;
        let height = if style.wavy {
            style.thickness * 3.
        } else {
            style.thickness
        };
        let bounds = Bounds {
            origin,
            size: size(width, height),
        };
        self.scene.insert_primitive(Underline {
            order: 0,
            pad: 0,
            bounds: bounds.scale(scale_factor),
            content_mask: self.content_mask.scale(scale_factor),
            color: style.color.unwrap_or_default().opacity(self.opacity),
            thickness: style.thickness.scale(scale_factor),
            wavy: if style.wavy { 1 } else { 0 },
        });
    }

    pub(crate) fn strikethrough(
        self,
        origin: Point<Pixels>,
        width: Pixels,
        style: &StrikethroughStyle,
    ) {
        let scale_factor = self.scale_factor;
        let bounds = Bounds {
            origin,
            size: size(width, style.thickness),
        };
        self.scene.insert_primitive(Underline {
            order: 0,
            pad: 0,
            bounds: bounds.scale(scale_factor),
            content_mask: self.content_mask.scale(scale_factor),
            thickness: style.thickness.scale(scale_factor),
            color: style.color.unwrap_or_default().opacity(self.opacity),
            wavy: 0,
        });
    }

    pub(crate) fn glyph(
        self,
        origin: Point<Pixels>,
        font_id: FontId,
        glyph_id: GlyphId,
        font_size: Pixels,
        color: Hsla,
    ) -> Result<()> {
        let scale_factor = self.scale_factor;
        let glyph_origin = origin.scale(scale_factor);
        let subpixel_variant = Point {
            x: (glyph_origin.x.0.fract() * SUBPIXEL_VARIANTS_X as f32).floor() as u8,
            y: (glyph_origin.y.0.fract() * SUBPIXEL_VARIANTS_Y as f32).floor() as u8,
        };
        let params = RenderGlyphParams {
            font_id,
            glyph_id,
            font_size,
            subpixel_variant,
            scale_factor,
            is_emoji: false,
        };
        let raster_bounds = self.text_system.raster_bounds(&params)?;
        if raster_bounds.is_zero() {
            return Ok(());
        }
        let text_system = self.text_system;
        let tile = self
            .atlas
            .get_or_insert_with(&params.clone().into(), &mut || {
                let (size, bytes) = text_system.rasterize_glyph(&params)?;
                Ok(Some((size, Cow::Owned(bytes))))
            })?
            .expect("Callback above only errors or returns Some");
        let bounds = Bounds {
            origin: glyph_origin.map(|px| px.floor()) + raster_bounds.origin.map(Into::into),
            size: tile.bounds.size.map(Into::into),
        };
        let (bounds, projection) = self.stretched(bounds, glyph_origin);
        self.scene.insert_primitive(MonochromeSprite {
            order: 0,
            clip_shape: self.clip_shape,
            bounds,
            content_mask: self.content_mask.scale(scale_factor),
            color: color.opacity(self.opacity),
            tile,
            transformation: TransformationMatrix::unit(),
            projection,
            projection_pad: 0,
        });
        Ok(())
    }

    pub(crate) fn emoji(
        self,
        origin: Point<Pixels>,
        font_id: FontId,
        glyph_id: GlyphId,
        font_size: Pixels,
    ) -> Result<()> {
        let scale_factor = self.scale_factor;
        let glyph_origin = origin.scale(scale_factor);
        let params = RenderGlyphParams {
            font_id,
            glyph_id,
            font_size,
            // We don't render emojis with subpixel variants.
            subpixel_variant: Default::default(),
            scale_factor,
            is_emoji: true,
        };
        let raster_bounds = self.text_system.raster_bounds(&params)?;
        if raster_bounds.is_zero() {
            return Ok(());
        }
        let text_system = self.text_system;
        let tile = self
            .atlas
            .get_or_insert_with(&params.clone().into(), &mut || {
                let (size, bytes) = text_system.rasterize_glyph(&params)?;
                Ok(Some((size, Cow::Owned(bytes))))
            })?
            .expect("Callback above only errors or returns Some");
        let bounds = Bounds {
            origin: glyph_origin.map(|px| px.floor()) + raster_bounds.origin.map(Into::into),
            size: tile.bounds.size.map(Into::into),
        };
        let (bounds, projection) = self.stretched(bounds, glyph_origin);
        self.scene.insert_primitive(PolychromeSprite {
            order: 0,
            clip_shape: self.clip_shape,
            grayscale: false,
            bounds,
            corner_radii: Default::default(),
            content_mask: self.content_mask.scale(scale_factor),
            tile,
            opacity: self.opacity,
            corner_smoothing: 0.,
            upscaling: crate::Upscaling::Smooth as u32,
            content: ContentTransform::IDENTITY,
            projection,
            sphere: 0,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn image(
        self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        data: Arc<RenderImage>,
        frame_index: usize,
        grayscale: bool,
        content: Content,
        upscaling: crate::Upscaling,
    ) -> Result<()> {
        let scale_factor = self.scale_factor;
        let bounds = bounds.scale(scale_factor);
        let params = RenderImageParams {
            image_id: data.id,
            frame_index,
        };
        let tile = self
            .atlas
            .get_or_insert_with(&params.into(), &mut || {
                Ok(Some((
                    data.size(frame_index),
                    Cow::Borrowed(
                        data.as_bytes(frame_index)
                            .expect("It's the caller's job to pass a valid frame index"),
                    ),
                )))
            })?
            .expect("Callback above only returns Some");
        // Plays: the image's shader finds its place in a sphere itself.
        let sphere = if content.is_sphere() {
            self.scene.push_sphere(content)
        } else {
            0
        };
        self.scene.insert_primitive(PolychromeSprite {
            order: 0,
            clip_shape: self.clip_shape,
            grayscale,
            bounds: bounds
                .map_origin(|origin| origin.floor())
                .map_size(|size| size.ceil()),
            content_mask: self.content_mask.scale(scale_factor),
            corner_radii: corner_radii.scale(scale_factor),
            tile,
            opacity: self.opacity,
            corner_smoothing: corner_smoothing.clamp(0., 1.),
            upscaling: upscaling as u32,
            content: content.corners(),
            projection: self.projection.0,
            sphere,
        });
        Ok(())
    }

    /// `bounds` of a glyph whose origin is `origin`, as much wider about it
    /// as glyphs painted now are stretched, and the projection they're
    /// drawn through.
    fn stretched(
        &self,
        bounds: Bounds<ScaledPixels>,
        origin: Point<ScaledPixels>,
    ) -> (Bounds<ScaledPixels>, u32) {
        let (projection, Projection { stretch, .. }) = self.projection;
        if stretch == 1. {
            return (bounds, projection);
        }
        let left = origin.x.0 + (bounds.origin.x.0 - origin.x.0) * stretch;
        let stretched = Bounds {
            origin: point(ScaledPixels(left), bounds.origin.y),
            size: size(
                ScaledPixels(bounds.size.width.0 * stretch),
                bounds.size.height,
            ),
        };
        (stretched, projection)
    }
}

/// Add a clip shape of `edges`, in pixels, or out of them (`inverse`),
/// within the `outer` one, to `scene`; the number primitives clipped to it
/// name it by.
pub(crate) fn push_clip_shape(
    scene: &mut Scene,
    edges: impl IntoIterator<Item = [Point<Pixels>; 2]>,
    inverse: bool,
    outer: u32,
    scale_factor: f32,
) -> u32 {
    let edges = edges
        .into_iter()
        .map(|edge| edge.map(|point| point.scale(scale_factor)));
    scene.push_clip_shape(edges, inverse, outer)
}

/// Add `projection`, in pixels, after the one it's within, `outer`, to
/// `scene`: the number sprites drawn through it name it by, and it.
pub(crate) fn push_projection(
    scene: &mut Scene,
    (_, outer): (u32, Projection),
    projection: Projection,
    scale_factor: f32,
) -> (u32, Projection) {
    let projection = outer.after(&projection);
    let at = scene.push_projection(&projection.scaled(scale_factor));
    (at, projection)
}

/// Start a blur, or a shape if it's `grown`, in pixels, laid within
/// `content_mask` and `clip_shape`.
pub(crate) fn push_effect(
    scene: &mut Scene,
    blur: Blur,
    grown: Option<[Pixels; 2]>,
    content_mask: &ContentMask<Pixels>,
    clip_shape: u32,
    scale_factor: f32,
) {
    let content_mask = content_mask.scale(scale_factor);
    let blur = Blur {
        sigma: blur.sigma.map(|sigma| sigma * scale_factor),
        ..blur
    };
    match grown {
        Some(grown) => {
            let grown = grown.map(|by| f32::from(by) * scale_factor);
            scene.push_shape(grown, blur, content_mask, clip_shape);
        }
        None => scene.push_blur(blur, content_mask, clip_shape),
    }
}

/// Where a layer of `bounds`, in pixels, shows within `content_mask`, in
/// device pixels: through the scene's `projection` if it's one.
pub(crate) fn layer_bounds(
    scene: &Scene,
    projection: u32,
    bounds: Bounds<Pixels>,
    content_mask: &ContentMask<Pixels>,
    scale_factor: f32,
) -> Bounds<ScaledPixels> {
    match projection {
        0 => bounds.intersect(&content_mask.bounds).scale(scale_factor),
        // Where it shows, if what's in it is drawn through a projection.
        at => scene.projections[at as usize - 1]
            .bounds(&bounds.scale(scale_factor))
            .intersect(&content_mask.bounds.scale(scale_factor)),
    }
}

impl Painter for Window {
    fn scale_factor(&self) -> f32 {
        Window::scale_factor(self)
    }

    fn viewport_size(&self) -> Size<Pixels> {
        Window::viewport_size(self)
    }

    fn content_mask(&self) -> ContentMask<Pixels> {
        Window::content_mask(self)
    }

    fn projected(&self) -> bool {
        Window::projected(self)
    }

    fn draws_shapes(&self) -> bool {
        Window::draws_shapes(self)
    }

    fn text_system(&self) -> &TextSystem {
        Window::text_system(self)
    }

    fn with_content_mask<R>(
        &mut self,
        mask: Option<ContentMask<Pixels>>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        Window::with_content_mask(self, mask, f)
    }

    fn with_clip_shape<R>(
        &mut self,
        edges: impl IntoIterator<Item = [Point<Pixels>; 2]>,
        inverse: bool,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        Window::with_clip_shape(self, edges, inverse, f)
    }

    fn with_projection<R>(&mut self, projection: Projection, f: impl FnOnce(&mut Self) -> R) -> R {
        Window::with_projection(self, projection, f)
    }

    fn with_blur<R>(&mut self, blur: Blur, f: impl FnOnce(&mut Self) -> R) -> R {
        Window::with_blur(self, blur, f)
    }

    fn with_shape(&mut self, grown: [Pixels; 2], blur: Blur, paint: impl FnMut(&mut Self, bool)) {
        Window::with_shape(self, grown, blur, paint)
    }

    fn paint_layer<R>(&mut self, bounds: Bounds<Pixels>, f: impl FnOnce(&mut Self) -> R) -> R {
        Window::paint_layer(self, bounds, f)
    }

    fn paint_quad(&mut self, quad: PaintQuad) {
        Window::paint_quad(self, quad)
    }

    fn paint_underline(&mut self, origin: Point<Pixels>, width: Pixels, style: &UnderlineStyle) {
        Window::paint_underline(self, origin, width, style)
    }

    fn paint_strikethrough(
        &mut self,
        origin: Point<Pixels>,
        width: Pixels,
        style: &StrikethroughStyle,
    ) {
        Window::paint_strikethrough(self, origin, width, style)
    }

    fn paint_glyph(
        &mut self,
        origin: Point<Pixels>,
        font_id: FontId,
        glyph_id: GlyphId,
        font_size: Pixels,
        color: Hsla,
    ) -> Result<()> {
        Window::paint_glyph(self, origin, font_id, glyph_id, font_size, color)
    }

    fn paint_emoji(
        &mut self,
        origin: Point<Pixels>,
        font_id: FontId,
        glyph_id: GlyphId,
        font_size: Pixels,
    ) -> Result<()> {
        Window::paint_emoji(self, origin, font_id, glyph_id, font_size)
    }

    fn paint_image_with_content(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        data: Arc<RenderImage>,
        frame_index: usize,
        grayscale: bool,
        content: ContentTransform,
    ) -> Result<()> {
        Window::paint_image_with_content(
            self,
            bounds,
            corner_radii,
            corner_smoothing,
            data,
            frame_index,
            grayscale,
            content,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Window {
    /// Plays: a `ScenePainter` painting as this window paints: a scene its
    /// size, at its scale factor, its glyphs and images in its atlas.
    pub fn scene_painter(&self) -> ScenePainter {
        let scale_factor = Window::scale_factor(self);
        let viewport_size = Window::viewport_size(self);
        let device =
            |pixels: Pixels| DevicePixels((f32::from(pixels) * scale_factor).round() as i32);
        let mut painter = ScenePainter::new(
            self.sprite_atlas.clone(),
            self.text_system().shared(),
            size(device(viewport_size.width), device(viewport_size.height)),
            scale_factor,
        );
        painter.viewport_size = viewport_size;
        painter
    }

    /// Plays: what the window painted for its last frame, as
    /// `ScenePainter::painted` has what's painted into it.
    pub fn painted_scene(&self) -> String {
        described(&self.rendered_frame.scene)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ScenePainter {
    /// What's painted into it, as `Window::painted_scene` has what a window
    /// painted: each kind of primitive in its order, and the clip shapes,
    /// projections, spheres and blurs they're drawn within.
    pub fn painted(&mut self) -> String {
        self.scene.finish();
        described(&self.scene)
    }
}

/// `scene`'s primitives and what they're drawn within, as text.
#[cfg(any(test, feature = "test-support"))]
fn described(scene: &Scene) -> String {
    format!(
        "{:#?}",
        (
            &scene.quads,
            &scene.holes,
            &scene.underlines,
            &scene.monochrome_sprites,
            &scene.polychrome_sprites,
            &scene.clip_shapes,
            &scene.clip_edges,
            &scene.projections,
            &scene.spheres,
            &scene.blurs,
        )
    )
}
