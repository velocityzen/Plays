// todo("windows"): remove
#![cfg_attr(windows, allow(dead_code))]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AtlasTextureId, AtlasTile, Background, Bounds, ContentMask, Corners, Edges, Hsla, Pixels,
    Point, Radians, ScaledPixels, Size, bounds_tree::BoundsTree, point,
};
use std::{
    fmt::Debug,
    iter::Peekable,
    ops::{Add, Range, Sub},
    slice,
};

// Plays: see `Backdrop`.
mod backdrop;
pub use backdrop::*;
// Plays: see `Blur`.
mod blur;
pub use blur::*;
// Plays: see `ClipShape`.
mod clip_shape;
pub(crate) use clip_shape::*;
// Plays: see `ContentTransform`.
mod content_transform;
pub use content_transform::*;
// Plays: see `SphereView`.
mod sphere_view;
pub use sphere_view::*;
// Plays: see `Projection`.
mod projection;
pub use projection::*;
// Plays: see `Upscaling`.
mod upscaling;
pub use upscaling::*;
// Plays: see `Visualizer`.
mod visualizer;
pub use visualizer::*;

#[allow(non_camel_case_types, unused)]
pub(crate) type PathVertex_ScaledPixels = PathVertex<ScaledPixels>;

pub(crate) type DrawOrder = u32;

#[derive(Default)]
pub(crate) struct Scene {
    pub(crate) paint_operations: Vec<PaintOperation>,
    primitive_bounds: BoundsTree<ScaledPixels>,
    /// Each layer's order, and its bounds (Plays: to order what it paints
    /// after a blur within it over the blur).
    layer_stack: Vec<(DrawOrder, Bounds<ScaledPixels>)>,
    pub(crate) shadows: Vec<Shadow>,
    pub(crate) quads: Vec<Quad>,
    pub(crate) paths: Vec<Path<ScaledPixels>>,
    pub(crate) underlines: Vec<Underline>,
    pub(crate) monochrome_sprites: Vec<MonochromeSprite>,
    pub(crate) polychrome_sprites: Vec<PolychromeSprite>,
    pub(crate) surfaces: Vec<PaintSurface>,
    /// Plays: see `Backdrop`.
    pub(crate) backdrops: Vec<Backdrop>,
    /// Plays: see `Visualizer`.
    pub(crate) visualizers: Vec<Visualizer>,
    /// Plays: quads that clear what's under them (see
    /// `Window::paint_hole`).
    pub(crate) holes: Vec<Quad>,
    /// Plays: the shapes this frame's quads and sprites are clipped to,
    /// their edges, each shape's in a run, and the edges each band of a
    /// shape crosses. See `ClipShape`.
    pub(crate) clip_shapes: Vec<ClipShape>,
    pub(crate) clip_edges: Vec<ClipEdge>,
    pub(crate) clip_bands: Vec<u32>,
    /// Plays: what this frame's sprites are drawn through. See
    /// `Projection`.
    pub(crate) projections: Vec<ProjectionMatrix>,
    /// Plays: the views into spheres this frame's images are drawn with.
    /// See `SphereView`.
    pub(crate) spheres: Vec<Content>,
    /// Plays: what's blurred, each alone at its order. See `BlurLayer`.
    pub(crate) blurs: Vec<BlurLayer>,
    /// Plays: the blur being painted, if one is.
    blurring: Option<Blurring>,
}

impl Scene {
    pub fn clear(&mut self) {
        self.paint_operations.clear();
        self.primitive_bounds.clear();
        self.layer_stack.clear();
        self.paths.clear();
        self.shadows.clear();
        self.quads.clear();
        self.underlines.clear();
        self.monochrome_sprites.clear();
        self.polychrome_sprites.clear();
        self.surfaces.clear();
        self.backdrops.clear();
        self.visualizers.clear();
        self.holes.clear();
        self.clip_shapes.clear();
        self.clip_edges.clear();
        self.clip_bands.clear();
        self.projections.clear();
        self.spheres.clear();
        self.blurs.clear();
        self.blurring = None;
    }

    pub fn len(&self) -> usize {
        self.paint_operations.len()
    }

    pub fn push_layer(&mut self, bounds: Bounds<ScaledPixels>) {
        // Plays: within a blur, at its order, or its cut's.
        let order = match &self.blurring {
            Some(blurring) => blurring.layer.order + u32::from(blurring.cutting),
            None => self.primitive_bounds.insert(bounds),
        };
        self.layer_stack.push((order, bounds));
        self.paint_operations
            .push(PaintOperation::StartLayer(bounds));
    }

    pub fn pop_layer(&mut self) {
        self.layer_stack.pop();
        self.paint_operations.push(PaintOperation::EndLayer);
    }

    pub fn insert_primitive(&mut self, primitive: impl Into<Primitive>) {
        let mut primitive = primitive.into();
        // Plays: where it shows, if it's drawn through a projection.
        let bounds = match primitive.projection() {
            Some(projection @ 1..) => {
                self.projections[projection as usize - 1].bounds(primitive.bounds())
            }
            _ => *primitive.bounds(),
        };
        let clipped_bounds = bounds.intersect(&primitive.content_mask().bounds);

        if clipped_bounds.is_empty() {
            return;
        }
        // Plays: where what's blurred is drawn; what cuts out a shape
        // within another blur is left out.
        if let Some(blurring) = &mut self.blurring {
            if blurring.dropping.is_some() {
                self.paint_operations
                    .push(PaintOperation::Primitive(primitive));
                return;
            }
            if !blurring.cutting {
                blurring.drawn = Some(
                    blurring
                        .drawn
                        .map_or(clipped_bounds, |drawn| drawn.union(&clipped_bounds)),
                );
            }
        }

        // Plays: a backdrop goes over what's drawn before it as far around
        // as it reads, not just where it draws, so that's all drawn first.
        let claimed = match &primitive {
            Primitive::Backdrop(backdrop) => clipped_bounds.dilate(backdrop.reach()),
            _ => clipped_bounds,
        };
        let order = self
            .layer_stack
            .last()
            .map(|(order, _)| *order)
            .unwrap_or_else(|| self.primitive_bounds.insert(claimed));
        match &mut primitive {
            Primitive::Shadow(shadow) => {
                shadow.order = order;
                self.shadows.push(shadow.clone());
            }
            Primitive::Quad(quad) => {
                quad.order = order;
                self.quads.push(quad.clone());
            }
            Primitive::Path(path) => {
                path.order = order;
                path.id = PathId(self.paths.len());
                self.paths.push(path.clone());
            }
            Primitive::Underline(underline) => {
                underline.order = order;
                self.underlines.push(underline.clone());
            }
            Primitive::MonochromeSprite(sprite) => {
                sprite.order = order;
                self.monochrome_sprites.push(sprite.clone());
            }
            Primitive::PolychromeSprite(sprite) => {
                sprite.order = order;
                self.polychrome_sprites.push(sprite.clone());
            }
            Primitive::Surface(surface) => {
                surface.order = order;
                self.surfaces.push(surface.clone());
            }
            Primitive::Backdrop(backdrop) => {
                backdrop.order = order;
                self.backdrops.push(backdrop.clone());
            }
            Primitive::Visualizer(visualizer) => {
                visualizer.order = order;
                self.visualizers.push(visualizer.clone());
            }
            Primitive::Hole(hole) => {
                hole.order = order;
                self.holes.push(hole.clone());
            }
        }
        self.paint_operations
            .push(PaintOperation::Primitive(primitive));
    }

    pub fn replay(&mut self, range: Range<usize>, prev_scene: &Scene) {
        // Plays: the shapes what's replayed is clipped to, added again once
        // each, and numbered as they are now.
        let mut shapes = vec![0; prev_scene.clip_shapes.len()];
        // And the projections it's drawn through.
        let mut projections = vec![0; prev_scene.projections.len()];
        for operation in &prev_scene.paint_operations[range] {
            match operation {
                PaintOperation::Primitive(primitive) => {
                    let mut primitive = primitive.clone();
                    if let Some(shape) = primitive.clip_shape_mut() {
                        *shape = self.replay_clip_shape(*shape, prev_scene, &mut shapes);
                    }
                    if let Some(projection) = primitive.projection_mut()
                        && *projection != 0
                    {
                        let at = *projection as usize - 1;
                        if projections[at] == 0 {
                            self.projections.push(prev_scene.projections[at]);
                            projections[at] = self.projections.len() as u32;
                        }
                        *projection = projections[at];
                    }
                    if let Primitive::PolychromeSprite(PolychromeSprite {
                        sphere: sphere @ 1..,
                        ..
                    }) = &mut primitive
                    {
                        *sphere = self.push_sphere(prev_scene.spheres[*sphere as usize - 1]);
                    }
                    self.insert_primitive(primitive);
                }
                PaintOperation::StartLayer(bounds) => self.push_layer(*bounds),
                PaintOperation::EndLayer => self.pop_layer(),
                PaintOperation::StartBlur(layer) => {
                    let clip_shape =
                        self.replay_clip_shape(layer.clip_shape, prev_scene, &mut shapes);
                    self.push_effect(BlurLayer {
                        clip_shape,
                        ..layer.clone()
                    });
                }
                PaintOperation::CutShape => self.cut_shape(),
                PaintOperation::EndBlur => self.pop_blur(),
            }
        }
    }

    pub fn finish(&mut self) {
        self.shadows.sort_by_key(|shadow| shadow.order);
        self.quads.sort_by_key(|quad| quad.order);
        self.paths.sort_by_key(|path| path.order);
        self.underlines.sort_by_key(|underline| underline.order);
        self.monochrome_sprites
            .sort_by_key(|sprite| (sprite.order, sprite.tile.tile_id));
        self.polychrome_sprites
            .sort_by_key(|sprite| (sprite.order, sprite.tile.tile_id));
        self.surfaces.sort_by_key(|surface| surface.order);
        self.backdrops.sort_by_key(|backdrop| backdrop.order);
        self.visualizers.sort_by_key(|visualizer| visualizer.order);
        self.holes.sort_by_key(|hole| hole.order);
        self.blurs.sort_by_key(|blur| blur.order);
    }

    #[cfg_attr(
        all(
            any(target_os = "linux", target_os = "freebsd"),
            not(any(feature = "x11", feature = "wayland"))
        ),
        allow(dead_code)
    )]
    pub(crate) fn batches(&self) -> impl Iterator<Item = PrimitiveBatch<'_>> {
        BatchIterator {
            shadows: &self.shadows,
            shadows_start: 0,
            shadows_iter: self.shadows.iter().peekable(),
            quads: &self.quads,
            quads_start: 0,
            quads_iter: self.quads.iter().peekable(),
            paths: &self.paths,
            paths_start: 0,
            paths_iter: self.paths.iter().peekable(),
            underlines: &self.underlines,
            underlines_start: 0,
            underlines_iter: self.underlines.iter().peekable(),
            monochrome_sprites: &self.monochrome_sprites,
            monochrome_sprites_start: 0,
            monochrome_sprites_iter: self.monochrome_sprites.iter().peekable(),
            polychrome_sprites: &self.polychrome_sprites,
            polychrome_sprites_start: 0,
            polychrome_sprites_iter: self.polychrome_sprites.iter().peekable(),
            surfaces: &self.surfaces,
            surfaces_start: 0,
            surfaces_iter: self.surfaces.iter().peekable(),
            backdrops: &self.backdrops,
            backdrops_start: 0,
            backdrops_iter: self.backdrops.iter().peekable(),
            visualizers: &self.visualizers,
            visualizers_start: 0,
            visualizers_iter: self.visualizers.iter().peekable(),
            holes: &self.holes,
            holes_start: 0,
            holes_iter: self.holes.iter().peekable(),
            blurs: &self.blurs,
            blurs_at: 0,
            blurring: false,
            cutting: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Default)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) enum PrimitiveKind {
    /// Plays: first, so a backdrop sharing its draw order with what is
    /// drawn on it (in one layer) goes under it.
    Backdrop,
    Shadow,
    /// Plays: under what's drawn on it in one layer.
    Visualizer,
    /// Plays: what's drawn on it in one layer isn't cleared.
    Hole,
    #[default]
    Quad,
    Path,
    Underline,
    MonochromeSprite,
    PolychromeSprite,
    Surface,
}

pub(crate) enum PaintOperation {
    Primitive(Primitive),
    StartLayer(Bounds<ScaledPixels>),
    EndLayer,
    /// Plays: see `Scene::push_blur` and `push_shape`; its order and
    /// bounds aren't known yet.
    StartBlur(BlurLayer),
    /// Plays: see `Scene::cut_shape`.
    CutShape,
    EndBlur,
}

#[derive(Clone)]
pub(crate) enum Primitive {
    Shadow(Shadow),
    Quad(Quad),
    Path(Path<ScaledPixels>),
    Underline(Underline),
    MonochromeSprite(MonochromeSprite),
    PolychromeSprite(PolychromeSprite),
    Surface(PaintSurface),
    Backdrop(Backdrop),
    Visualizer(Visualizer),
    /// Plays: see `Window::paint_hole`.
    Hole(Quad),
}

impl Primitive {
    pub fn bounds(&self) -> &Bounds<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.bounds,
            Primitive::Quad(quad) => &quad.bounds,
            Primitive::Path(path) => &path.bounds,
            Primitive::Underline(underline) => &underline.bounds,
            Primitive::MonochromeSprite(sprite) => &sprite.bounds,
            Primitive::PolychromeSprite(sprite) => &sprite.bounds,
            Primitive::Surface(surface) => &surface.bounds,
            Primitive::Backdrop(backdrop) => &backdrop.bounds,
            Primitive::Visualizer(visualizer) => &visualizer.bounds,
            Primitive::Hole(hole) => &hole.bounds,
        }
    }

    pub fn content_mask(&self) -> &ContentMask<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.content_mask,
            Primitive::Quad(quad) => &quad.content_mask,
            Primitive::Path(path) => &path.content_mask,
            Primitive::Underline(underline) => &underline.content_mask,
            Primitive::MonochromeSprite(sprite) => &sprite.content_mask,
            Primitive::PolychromeSprite(sprite) => &sprite.content_mask,
            Primitive::Surface(surface) => &surface.content_mask,
            Primitive::Backdrop(backdrop) => &backdrop.content_mask,
            Primitive::Visualizer(visualizer) => &visualizer.content_mask,
            Primitive::Hole(hole) => &hole.content_mask,
        }
    }

    /// Plays: the `Projection` it's drawn through, if it can be, numbered
    /// from 1, or 0 for none.
    fn projection(&self) -> Option<u32> {
        match self {
            Primitive::MonochromeSprite(sprite) => Some(sprite.projection),
            Primitive::PolychromeSprite(sprite) => Some(sprite.projection),
            _ => None,
        }
    }

    fn projection_mut(&mut self) -> Option<&mut u32> {
        match self {
            Primitive::MonochromeSprite(sprite) => Some(&mut sprite.projection),
            Primitive::PolychromeSprite(sprite) => Some(&mut sprite.projection),
            _ => None,
        }
    }

    /// Plays: the `ClipShape` it's clipped to, if it can be.
    fn clip_shape_mut(&mut self) -> Option<&mut u32> {
        match self {
            Primitive::Quad(quad) | Primitive::Hole(quad) => Some(&mut quad.clip_shape),
            Primitive::MonochromeSprite(sprite) => Some(&mut sprite.clip_shape),
            Primitive::PolychromeSprite(sprite) => Some(&mut sprite.clip_shape),
            _ => None,
        }
    }
}

#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
struct BatchIterator<'a> {
    shadows: &'a [Shadow],
    shadows_start: usize,
    shadows_iter: Peekable<slice::Iter<'a, Shadow>>,
    quads: &'a [Quad],
    quads_start: usize,
    quads_iter: Peekable<slice::Iter<'a, Quad>>,
    paths: &'a [Path<ScaledPixels>],
    paths_start: usize,
    paths_iter: Peekable<slice::Iter<'a, Path<ScaledPixels>>>,
    underlines: &'a [Underline],
    underlines_start: usize,
    underlines_iter: Peekable<slice::Iter<'a, Underline>>,
    monochrome_sprites: &'a [MonochromeSprite],
    monochrome_sprites_start: usize,
    monochrome_sprites_iter: Peekable<slice::Iter<'a, MonochromeSprite>>,
    polychrome_sprites: &'a [PolychromeSprite],
    polychrome_sprites_start: usize,
    polychrome_sprites_iter: Peekable<slice::Iter<'a, PolychromeSprite>>,
    surfaces: &'a [PaintSurface],
    surfaces_start: usize,
    surfaces_iter: Peekable<slice::Iter<'a, PaintSurface>>,
    backdrops: &'a [Backdrop],
    backdrops_start: usize,
    backdrops_iter: Peekable<slice::Iter<'a, Backdrop>>,
    visualizers: &'a [Visualizer],
    visualizers_start: usize,
    visualizers_iter: Peekable<slice::Iter<'a, Visualizer>>,
    holes: &'a [Quad],
    holes_start: usize,
    holes_iter: Peekable<slice::Iter<'a, Quad>>,
    /// Plays: the blurs, the next one to start or end, whether it's
    /// started, and whether it's a shape being cut out.
    blurs: &'a [BlurLayer],
    blurs_at: usize,
    blurring: bool,
    cutting: bool,
}

impl<'a> Iterator for BatchIterator<'a> {
    type Item = PrimitiveBatch<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut orders_and_kinds = [
            (
                self.shadows_iter.peek().map(|s| s.order),
                PrimitiveKind::Shadow,
            ),
            (self.quads_iter.peek().map(|q| q.order), PrimitiveKind::Quad),
            (self.paths_iter.peek().map(|q| q.order), PrimitiveKind::Path),
            (
                self.underlines_iter.peek().map(|u| u.order),
                PrimitiveKind::Underline,
            ),
            (
                self.monochrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::MonochromeSprite,
            ),
            (
                self.polychrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::PolychromeSprite,
            ),
            (
                self.surfaces_iter.peek().map(|s| s.order),
                PrimitiveKind::Surface,
            ),
            (
                self.backdrops_iter.peek().map(|b| b.order),
                PrimitiveKind::Backdrop,
            ),
            (
                self.visualizers_iter.peek().map(|v| v.order),
                PrimitiveKind::Visualizer,
            ),
            (self.holes_iter.peek().map(|h| h.order), PrimitiveKind::Hole),
        ];
        orders_and_kinds.sort_by_key(|(order, kind)| (order.unwrap_or(u32::MAX), *kind));

        let first = orders_and_kinds[0];
        let second = orders_and_kinds[1];

        // Plays: a blur starts before what's drawn at its order, and ends
        // after it, or a shape's after what cuts it out, at the order after;
        // batches don't reach into it, or out of it.
        while let Some(blur) = self.blurs.get(self.blurs_at) {
            if self.blurring {
                let last = blur.order + u32::from(self.cutting);
                if first.0.is_some_and(|order| order <= last) {
                    break;
                }
                if blur.grown.is_some() && first.0 == Some(blur.order + 1) {
                    self.cutting = true;
                    return Some(PrimitiveBatch::BlurCut(blur));
                }
                self.blurring = false;
                self.cutting = false;
                self.blurs_at += 1;
                return Some(PrimitiveBatch::BlurEnd(blur));
            }
            match first.0 {
                Some(order) if order == blur.order => {
                    self.blurring = true;
                    return Some(PrimitiveBatch::BlurStart(blur));
                }
                // Nothing's drawn in it.
                Some(order) if order > blur.order => self.blurs_at += 1,
                _ => break,
            }
        }
        let limit = self.blurs.get(self.blurs_at).map(|blur| {
            let order = if self.blurring {
                blur.order.saturating_add(1 + u32::from(self.cutting))
            } else {
                blur.order
            };
            (order, PrimitiveKind::Backdrop)
        });

        let (batch_kind, max_order_and_kind) = if first.0.is_some() {
            let next = (second.0.unwrap_or(u32::MAX), second.1);
            (first.1, limit.map_or(next, |limit| next.min(limit)))
        } else {
            return None;
        };

        match batch_kind {
            PrimitiveKind::Shadow => {
                let shadows_start = self.shadows_start;
                let mut shadows_end = shadows_start + 1;
                self.shadows_iter.next();
                while self
                    .shadows_iter
                    .next_if(|shadow| (shadow.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    shadows_end += 1;
                }
                self.shadows_start = shadows_end;
                Some(PrimitiveBatch::Shadows(
                    &self.shadows[shadows_start..shadows_end],
                ))
            }
            PrimitiveKind::Quad => {
                let quads_start = self.quads_start;
                let mut quads_end = quads_start + 1;
                self.quads_iter.next();
                while self
                    .quads_iter
                    .next_if(|quad| (quad.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    quads_end += 1;
                }
                self.quads_start = quads_end;
                Some(PrimitiveBatch::Quads(&self.quads[quads_start..quads_end]))
            }
            PrimitiveKind::Path => {
                let paths_start = self.paths_start;
                let mut paths_end = paths_start + 1;
                self.paths_iter.next();
                while self
                    .paths_iter
                    .next_if(|path| (path.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    paths_end += 1;
                }
                self.paths_start = paths_end;
                Some(PrimitiveBatch::Paths(&self.paths[paths_start..paths_end]))
            }
            PrimitiveKind::Underline => {
                let underlines_start = self.underlines_start;
                let mut underlines_end = underlines_start + 1;
                self.underlines_iter.next();
                while self
                    .underlines_iter
                    .next_if(|underline| (underline.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    underlines_end += 1;
                }
                self.underlines_start = underlines_end;
                Some(PrimitiveBatch::Underlines(
                    &self.underlines[underlines_start..underlines_end],
                ))
            }
            PrimitiveKind::MonochromeSprite => {
                let texture_id = self.monochrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.monochrome_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.monochrome_sprites_iter.next();
                while self
                    .monochrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.monochrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::MonochromeSprites {
                    texture_id,
                    sprites: &self.monochrome_sprites[sprites_start..sprites_end],
                })
            }
            PrimitiveKind::PolychromeSprite => {
                let texture_id = self.polychrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.polychrome_sprites_start;
                let mut sprites_end = self.polychrome_sprites_start + 1;
                self.polychrome_sprites_iter.next();
                while self
                    .polychrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.polychrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::PolychromeSprites {
                    texture_id,
                    sprites: &self.polychrome_sprites[sprites_start..sprites_end],
                })
            }
            PrimitiveKind::Surface => {
                let surfaces_start = self.surfaces_start;
                let mut surfaces_end = surfaces_start + 1;
                self.surfaces_iter.next();
                while self
                    .surfaces_iter
                    .next_if(|surface| (surface.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    surfaces_end += 1;
                }
                self.surfaces_start = surfaces_end;
                Some(PrimitiveBatch::Surfaces(
                    &self.surfaces[surfaces_start..surfaces_end],
                ))
            }
            PrimitiveKind::Backdrop => {
                let backdrops_start = self.backdrops_start;
                let mut backdrops_end = backdrops_start + 1;
                self.backdrops_iter.next();
                while self
                    .backdrops_iter
                    .next_if(|backdrop| (backdrop.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    backdrops_end += 1;
                }
                self.backdrops_start = backdrops_end;
                Some(PrimitiveBatch::Backdrops(
                    &self.backdrops[backdrops_start..backdrops_end],
                ))
            }
            PrimitiveKind::Visualizer => {
                let visualizers_start = self.visualizers_start;
                let mut visualizers_end = visualizers_start + 1;
                self.visualizers_iter.next();
                while self
                    .visualizers_iter
                    .next_if(|visualizer| (visualizer.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    visualizers_end += 1;
                }
                self.visualizers_start = visualizers_end;
                Some(PrimitiveBatch::Visualizers(
                    &self.visualizers[visualizers_start..visualizers_end],
                ))
            }
            PrimitiveKind::Hole => {
                let holes_start = self.holes_start;
                let mut holes_end = holes_start + 1;
                self.holes_iter.next();
                while self
                    .holes_iter
                    .next_if(|hole| (hole.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    holes_end += 1;
                }
                self.holes_start = holes_end;
                Some(PrimitiveBatch::Holes(&self.holes[holes_start..holes_end]))
            }
        }
    }
}

#[derive(Debug)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) enum PrimitiveBatch<'a> {
    Shadows(&'a [Shadow]),
    Quads(&'a [Quad]),
    Paths(&'a [Path<ScaledPixels>]),
    Underlines(&'a [Underline]),
    MonochromeSprites {
        texture_id: AtlasTextureId,
        sprites: &'a [MonochromeSprite],
    },
    PolychromeSprites {
        texture_id: AtlasTextureId,
        sprites: &'a [PolychromeSprite],
    },
    Surfaces(&'a [PaintSurface]),
    /// Plays: see `Backdrop`.
    Backdrops(&'a [Backdrop]),
    /// Plays: see `Visualizer`.
    Visualizers(&'a [Visualizer]),
    /// Plays: see `Window::paint_hole`.
    Holes(&'a [Quad]),
    /// Plays: what's batched up to its end, or a shape's cut, is drawn
    /// alone, to be blurred or made one shape (see `BlurLayer`).
    BlurStart(&'a BlurLayer),
    /// Plays: a shape's drawn, to be grown; what's batched up to its end
    /// cuts it out.
    BlurCut(&'a BlurLayer),
    /// Plays: what's drawn since its start is grown and cut out if it's a
    /// shape, blurred, and laid over what's under it.
    BlurEnd(&'a BlurLayer),
}

#[derive(Default, Debug, Clone)]
#[repr(C)]
pub(crate) struct Quad {
    pub order: DrawOrder,
    pub border_style: BorderStyle,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub background: Background,
    pub border_color: Hsla,
    pub corner_radii: Corners<ScaledPixels>,
    pub border_widths: Edges<ScaledPixels>,
    /// Plays: how far rounded corners are superellipses rather than circular
    /// arcs, from 0 (circular). See `squircle_corner` in the shaders.
    pub corner_smoothing: f32,
    /// Plays: the `ClipShape` it's clipped to, numbered from 1, or 0 for
    /// none. Its padding, which keeps the size a multiple of 8 as WGSL lays
    /// the struct out.
    pub clip_shape: u32,
}

impl From<Quad> for Primitive {
    fn from(quad: Quad) -> Self {
        Primitive::Quad(quad)
    }
}

#[derive(Debug, Clone)]
#[repr(C)]
pub(crate) struct Underline {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub thickness: ScaledPixels,
    pub wavy: u32,
}

impl From<Underline> for Primitive {
    fn from(underline: Underline) -> Self {
        Primitive::Underline(underline)
    }
}

#[derive(Debug, Clone)]
#[repr(C)]
pub(crate) struct Shadow {
    pub order: DrawOrder,
    pub blur_radius: ScaledPixels,
    pub bounds: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
}

impl From<Shadow> for Primitive {
    fn from(shadow: Shadow) -> Self {
        Primitive::Shadow(shadow)
    }
}

/// The style of a border.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[repr(C)]
pub enum BorderStyle {
    /// A solid border.
    #[default]
    Solid = 0,
    /// A dashed border.
    Dashed = 1,
}

/// A data type representing a 2 dimensional transformation that can be applied to an element.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct TransformationMatrix {
    /// 2x2 matrix containing rotation and scale,
    /// stored row-major
    pub rotation_scale: [[f32; 2]; 2],
    /// translation vector
    pub translation: [f32; 2],
}

impl Eq for TransformationMatrix {}

impl TransformationMatrix {
    /// The unit matrix, has no effect.
    pub fn unit() -> Self {
        Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [0.0, 0.0],
        }
    }

    /// Move the origin by a given point
    pub fn translate(mut self, point: Point<ScaledPixels>) -> Self {
        self.compose(Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [point.x.0, point.y.0],
        })
    }

    /// Clockwise rotation in radians around the origin
    pub fn rotate(self, angle: Radians) -> Self {
        self.compose(Self {
            rotation_scale: [
                [angle.0.cos(), -angle.0.sin()],
                [angle.0.sin(), angle.0.cos()],
            ],
            translation: [0.0, 0.0],
        })
    }

    /// Scale around the origin
    pub fn scale(self, size: Size<f32>) -> Self {
        self.compose(Self {
            rotation_scale: [[size.width, 0.0], [0.0, size.height]],
            translation: [0.0, 0.0],
        })
    }

    /// Perform matrix multiplication with another transformation
    /// to produce a new transformation that is the result of
    /// applying both transformations: first, `other`, then `self`.
    #[inline]
    pub fn compose(self, other: TransformationMatrix) -> TransformationMatrix {
        if other == Self::unit() {
            return self;
        }
        // Perform matrix multiplication
        TransformationMatrix {
            rotation_scale: [
                [
                    self.rotation_scale[0][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][0],
                    self.rotation_scale[0][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][1],
                ],
                [
                    self.rotation_scale[1][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][0],
                    self.rotation_scale[1][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][1],
                ],
            ],
            translation: [
                self.translation[0]
                    + self.rotation_scale[0][0] * other.translation[0]
                    + self.rotation_scale[0][1] * other.translation[1],
                self.translation[1]
                    + self.rotation_scale[1][0] * other.translation[0]
                    + self.rotation_scale[1][1] * other.translation[1],
            ],
        }
    }

    /// Apply transformation to a point, mainly useful for debugging
    pub fn apply(&self, point: Point<Pixels>) -> Point<Pixels> {
        let input = [point.x.0, point.y.0];
        let mut output = self.translation;
        for (i, output_cell) in output.iter_mut().enumerate() {
            for (k, input_cell) in input.iter().enumerate() {
                *output_cell += self.rotation_scale[i][k] * *input_cell;
            }
        }
        Point::new(output[0].into(), output[1].into())
    }
}

impl Default for TransformationMatrix {
    fn default() -> Self {
        Self::unit()
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct MonochromeSprite {
    pub order: DrawOrder,
    /// Plays: the `ClipShape` it's clipped to, numbered from 1, or 0 for
    /// none. Its padding, which aligns it to 8 bytes.
    pub clip_shape: u32,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub tile: AtlasTile,
    pub transformation: TransformationMatrix,
    /// Plays: the `Projection` it's drawn through, numbered from 1, or 0
    /// for none, and padding to a multiple of 8, as WGSL lays it out.
    pub projection: u32,
    pub projection_pad: u32,
}

impl From<MonochromeSprite> for Primitive {
    fn from(sprite: MonochromeSprite) -> Self {
        Primitive::MonochromeSprite(sprite)
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct PolychromeSprite {
    pub order: DrawOrder,
    /// Plays: the `ClipShape` it's clipped to, numbered from 1, or 0 for
    /// none. Its padding, which aligns it to 8 bytes.
    pub clip_shape: u32,
    pub grayscale: bool,
    pub opacity: f32,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub tile: AtlasTile,
    /// Plays: how far rounded corners are superellipses, as for `Quad`.
    pub corner_smoothing: f32,
    /// Plays: how the image is scaled up, as `Upscaling` numbers it; it
    /// also keeps the size a multiple of 8, as WGSL lays the struct out.
    pub upscaling: u32,
    /// Plays: the part of the image shown, and turned or mirrored how.
    pub content: ContentTransform,
    /// Plays: the `Projection` it's drawn through, numbered from 1, or 0
    /// for none.
    pub projection: u32,
    /// Plays: the view into the sphere the image covers that it shows, one
    /// of the scene's `spheres`, numbered from 1, or 0 for none.
    pub sphere: u32,
}

// Plays: WGSL puts `ContentTransform`'s vectors on 8-byte boundaries.
const _: () = assert!(std::mem::offset_of!(PolychromeSprite, content) % 8 == 0);
const _: () = assert!(std::mem::size_of::<PolychromeSprite>() % 8 == 0);

impl From<PolychromeSprite> for Primitive {
    fn from(sprite: PolychromeSprite) -> Self {
        Primitive::PolychromeSprite(sprite)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PaintSurface {
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    #[cfg(target_os = "macos")]
    pub image_buffer: core_video::pixel_buffer::CVPixelBuffer,
    /// Plays: how it's drawn.
    #[cfg(target_os = "macos")]
    pub look: crate::SurfaceLook,
    /// Plays: a video frame's planes, which the Linux renderer converts.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub frame: crate::YuvFrame,
    /// Plays: the gamma the frame is drawn with (see PLAYS.md).
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub gamma: f32,
    /// Plays: HDR10+'s curve for the frame's scene, if it's drawn by it.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub scene_curve: Option<hdr::SceneCurve>,
    /// Plays: Dolby Vision's curve for the frame's shot, if it's drawn by
    /// it, before HDR10+'s.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub shot_curve: Option<hdr::ShotCurve>,
    /// Plays: Plays' curve, which the frame is drawn by where neither of
    /// those draws it.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub tone_curve: hdr::ToneCurve,
    /// Plays: the part of the surface shown, and turned or mirrored how, or
    /// the view into the sphere it covers.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    pub content: Content,
    /// Plays: how it's scaled up.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    pub upscaling: Upscaling,
    /// Plays: the video it's a frame of, drawn in a layer of its own where
    /// the window has one for it, and here where it hasn't; none for a
    /// surface drawn here.
    #[cfg(target_os = "macos")]
    pub video: Option<crate::Video>,
}

impl From<PaintSurface> for Primitive {
    fn from(surface: PaintSurface) -> Self {
        Primitive::Surface(surface)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PathId(pub(crate) usize);

/// A line made up of a series of vertices and control points.
#[derive(Clone, Debug)]
pub struct Path<P: Clone + Debug + Default + PartialEq> {
    pub(crate) id: PathId,
    pub(crate) order: DrawOrder,
    pub(crate) bounds: Bounds<P>,
    pub(crate) content_mask: ContentMask<P>,
    pub(crate) vertices: Vec<PathVertex<P>>,
    pub(crate) color: Background,
    start: Point<P>,
    current: Point<P>,
    contour_count: usize,
}

impl Path<Pixels> {
    /// Create a new path with the given starting point.
    pub fn new(start: Point<Pixels>) -> Self {
        Self {
            id: PathId(0),
            order: DrawOrder::default(),
            vertices: Vec::new(),
            start,
            current: start,
            bounds: Bounds {
                origin: start,
                size: Default::default(),
            },
            content_mask: Default::default(),
            color: Default::default(),
            contour_count: 0,
        }
    }

    /// Scale this path by the given factor.
    pub fn scale(&self, factor: f32) -> Path<ScaledPixels> {
        Path {
            id: self.id,
            order: self.order,
            bounds: self.bounds.scale(factor),
            content_mask: self.content_mask.scale(factor),
            vertices: self
                .vertices
                .iter()
                .map(|vertex| vertex.scale(factor))
                .collect(),
            start: self.start.map(|start| start.scale(factor)),
            current: self.current.scale(factor),
            contour_count: self.contour_count,
            color: self.color,
        }
    }

    /// Move the start, current point to the given point.
    pub fn move_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        self.start = to;
        self.current = to;
    }

    /// Draw a straight line from the current point to the given point.
    pub fn line_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }
        self.current = to;
    }

    /// Draw a curve from the current point to the given point, using the given control point.
    pub fn curve_to(&mut self, to: Point<Pixels>, ctrl: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }

        self.push_triangle(
            (self.current, ctrl, to),
            (point(0., 0.), point(0.5, 0.), point(1., 1.)),
        );
        self.current = to;
    }

    /// Push a triangle to the Path.
    pub fn push_triangle(
        &mut self,
        xy: (Point<Pixels>, Point<Pixels>, Point<Pixels>),
        st: (Point<f32>, Point<f32>, Point<f32>),
    ) {
        self.bounds = self
            .bounds
            .union(&Bounds {
                origin: xy.0,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.1,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.2,
                size: Default::default(),
            });

        self.vertices.push(PathVertex {
            xy_position: xy.0,
            st_position: st.0,
            content_mask: Default::default(),
        });
        self.vertices.push(PathVertex {
            xy_position: xy.1,
            st_position: st.1,
            content_mask: Default::default(),
        });
        self.vertices.push(PathVertex {
            xy_position: xy.2,
            st_position: st.2,
            content_mask: Default::default(),
        });
    }
}

impl<T> Path<T>
where
    T: Clone + Debug + Default + PartialEq + PartialOrd + Add<T, Output = T> + Sub<Output = T>,
{
    #[allow(unused)]
    pub(crate) fn clipped_bounds(&self) -> Bounds<T> {
        self.bounds.intersect(&self.content_mask.bounds)
    }
}

impl From<Path<ScaledPixels>> for Primitive {
    fn from(path: Path<ScaledPixels>) -> Self {
        Primitive::Path(path)
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct PathVertex<P: Clone + Debug + Default + PartialEq> {
    pub(crate) xy_position: Point<P>,
    pub(crate) st_position: Point<f32>,
    pub(crate) content_mask: ContentMask<P>,
}

impl PathVertex<Pixels> {
    pub fn scale(&self, factor: f32) -> PathVertex<ScaledPixels> {
        PathVertex {
            xy_position: self.xy_position.scale(factor),
            st_position: self.st_position,
            content_mask: self.content_mask.scale(factor),
        }
    }
}

#[cfg(test)]
#[path = "tests/scene.rs"]
mod tests;
