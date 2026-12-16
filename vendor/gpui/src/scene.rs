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
        self.blurs.clear();
        self.blurring = None;
    }

    /// Plays: add `projection`, in device pixels, for sprites to be drawn
    /// through, numbered from 1, as their `projection`s name it.
    pub(crate) fn push_projection(&mut self, projection: &Projection) -> u32 {
        let [r0, r1, r2] = projection.matrix;
        let row = |[a, b, c]: [f32; 3]| [a, b, c, 0.];
        self.projections.push(ProjectionMatrix {
            rows: [row(r0), row(r1), row(r2)],
            least: projection.floor,
            pad: [0; 3],
        });
        self.projections.len() as u32
    }

    /// Plays: add a shape of `edges` to clip to, or (`inverse`) out of,
    /// within the `outer` one, numbered from 1, which it's clipped to as
    /// well, or 0 for none; it's numbered from 1, as primitives'
    /// `clip_shape`s name it.
    pub fn push_clip_shape(
        &mut self,
        edges: impl IntoIterator<Item = [Point<ScaledPixels>; 2]>,
        inverse: bool,
        outer: u32,
    ) -> u32 {
        debug_assert!(outer as usize <= self.clip_shapes.len());
        let start = self.clip_edges.len();
        let (mut min, mut max) = (
            point(ScaledPixels(f32::MAX), ScaledPixels(f32::MAX)),
            point(ScaledPixels(f32::MIN), ScaledPixels(f32::MIN)),
        );
        for [from, to] in edges {
            // Across, it covers nothing.
            if from.y == to.y {
                continue;
            }
            min = min.min(&from).min(&to);
            max = max.max(&from).max(&to);
            self.clip_edges.push(ClipEdge { from, to });
        }
        let count = self.clip_edges.len() - start;
        let bounds = if count == 0 {
            Bounds::default()
        } else {
            Bounds::from_corners(min, max)
        };
        let bands = self.push_clip_bands(start, bounds);
        self.clip_shapes.push(ClipShape {
            bounds,
            start: start as u32,
            count: count as u32,
            inverse: u32::from(inverse),
            outer,
            bands,
            rows: CLIP_BAND_ROWS,
        });
        self.clip_shapes.len() as u32
    }

    /// Plays: list the clip edges from `start` by the bands of `bounds`
    /// they cross, as `ClipShape::bands` says: where they start in
    /// `clip_bands`.
    fn push_clip_bands(&mut self, start: usize, bounds: Bounds<ScaledPixels>) -> u32 {
        let at = self.clip_bands.len();
        let rows = CLIP_BAND_ROWS as f32;
        let top = bounds.origin.y.0.floor();
        let bottom = (bounds.origin.y + bounds.size.height).0.ceil();
        let count = ((bottom - top) / rows).ceil() as usize;
        // The bands an edge crosses, some of each: one at least, none
        // being across.
        let crossed = |edge: &ClipEdge| {
            let (low, high) = (edge.from.y.0.min(edge.to.y.0), edge.from.y.0.max(edge.to.y.0));
            let first = ((low - top) / rows).floor() as usize;
            let last = ((high - top) / rows).ceil() as usize;
            first..last.min(count)
        };
        let edges = &self.clip_edges[start..];
        // Where each band's edges start, and the last's end.
        let mut ends = vec![0; count + 1];
        for edge in edges {
            for band in crossed(edge) {
                ends[band + 1] += 1;
            }
        }
        ends[0] = (at + count + 1) as u32;
        for band in 0..count {
            ends[band + 1] += ends[band];
        }
        self.clip_bands.extend_from_slice(&ends);
        self.clip_bands.resize(ends[count] as usize, 0);
        for (index, edge) in edges.iter().enumerate() {
            for band in crossed(edge) {
                self.clip_bands[ends[band] as usize] = (start + index) as u32;
                ends[band] += 1;
            }
        }
        at as u32
    }

    /// Plays: `shape` of `prev_scene`, and those it's within, added again
    /// once each, as `shapes` numbers them now.
    fn replay_clip_shape(&mut self, shape: u32, prev_scene: &Scene, shapes: &mut [u32]) -> u32 {
        if shape == 0 {
            return 0;
        }
        let at = shape as usize - 1;
        if shapes[at] == 0 {
            let ClipShape {
                start,
                count,
                inverse,
                outer,
                ..
            } = prev_scene.clip_shapes[at];
            // One added before it, so this ends.
            let outer = self.replay_clip_shape(outer, prev_scene, shapes);
            let edges = &prev_scene.clip_edges[start as usize..][..count as usize];
            shapes[at] = self.push_clip_shape(
                edges.iter().map(|edge| [edge.from, edge.to]),
                inverse != 0,
                outer,
            );
        }
        shapes[at]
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

    /// Plays: what's inserted from now to `pop_blur` is drawn alone,
    /// blurred by `blur`, in device pixels, and laid over what's under it
    /// within `content_mask` and the clip shape `clip_shape` (see
    /// `BlurLayer`). Within another blur, it's drawn as it is, blurred with
    /// that one.
    pub(crate) fn push_blur(
        &mut self,
        blur: Blur,
        content_mask: ContentMask<ScaledPixels>,
        clip_shape: u32,
    ) {
        self.push_effect(BlurLayer {
            order: 0,
            blur,
            grown: None,
            bounds: Bounds::default(),
            content_mask,
            clip_shape,
        });
    }

    /// Plays: what's inserted from now to `cut_shape` is drawn alone as
    /// one shape, grown by `grown` (see `Grown`), cut out by what's
    /// inserted from then to `pop_blur`, blurred by `blur`, and laid over
    /// what's under it as `push_blur` lays it (see `BlurLayer`). Within
    /// another blur, it's drawn as it is, and what cuts it out isn't.
    pub(crate) fn push_shape(
        &mut self,
        grown: [f32; 2],
        blur: Blur,
        content_mask: ContentMask<ScaledPixels>,
        clip_shape: u32,
    ) {
        self.push_effect(BlurLayer {
            order: 0,
            blur,
            grown: Some(Grown(grown)),
            bounds: Bounds::default(),
            content_mask,
            clip_shape,
        });
    }

    /// Plays: `layer` begun, at a draw order of its own, and a shape's cut
    /// at the one after it; within another, as it is.
    fn push_effect(&mut self, layer: BlurLayer) {
        self.paint_operations
            .push(PaintOperation::StartBlur(layer.clone()));
        if let Some(blurring) = &mut self.blurring {
            blurring.within += 1;
            return;
        }
        let order = self.primitive_bounds.reserve();
        if layer.grown.is_some() {
            // Its cut's, `order + 1`, as nothing's inserted between.
            self.primitive_bounds.reserve();
        }
        self.layer_stack.push((order, Bounds::default()));
        self.blurring = Some(Blurring {
            layer: BlurLayer { order, ..layer },
            drawn: None,
            within: 0,
            cutting: false,
            dropping: None,
        });
    }

    /// Plays: what's inserted from now to `pop_blur` cuts out the shape
    /// `push_shape` began, as far as it covers it, at the order after the
    /// shape's; within another blur, it's left out.
    pub(crate) fn cut_shape(&mut self) {
        self.paint_operations.push(PaintOperation::CutShape);
        let Some(blurring) = &mut self.blurring else {
            return;
        };
        if blurring.within > 0 {
            blurring.dropping.get_or_insert(blurring.within);
            return;
        }
        if blurring.layer.grown.is_none() {
            return;
        }
        blurring.cutting = true;
        if let Some((order, _)) = self.layer_stack.last_mut() {
            *order = blurring.layer.order + 1;
        }
    }

    /// Plays: the end of what `push_blur` blurs, or `push_shape` shapes. If
    /// none of it shows, it's taken out.
    pub(crate) fn pop_blur(&mut self) {
        self.paint_operations.push(PaintOperation::EndBlur);
        let Some(blurring) = &mut self.blurring else {
            return;
        };
        if blurring.within > 0 {
            if blurring.dropping == Some(blurring.within) {
                blurring.dropping = None;
            }
            blurring.within -= 1;
            return;
        }
        let Some(Blurring {
            mut layer, drawn, ..
        }) = self.blurring.take()
        else {
            return;
        };
        self.layer_stack.pop();
        let [across, down] = layer.reach();
        let grown = drawn.map(|drawn| Bounds {
            origin: point(
                drawn.origin.x - ScaledPixels(across),
                drawn.origin.y - ScaledPixels(down),
            ),
            size: Size {
                width: ScaledPixels(drawn.size.width.0 + 2. * across),
                height: ScaledPixels(drawn.size.height.0 + 2. * down),
            },
        });
        let shown = grown.map(|grown| grown.intersect(&layer.content_mask.bounds));
        match grown.zip(shown).filter(|(_, shown)| !shown.is_empty()) {
            Some((grown, shown)) => {
                layer.bounds = grown;
                self.primitive_bounds.insert_reserved(shown, layer.order);
                self.blurs.push(layer);
            }
            None => {
                if layer.grown.is_some() {
                    self.take_out(layer.order + 1);
                }
                self.take_out(layer.order);
            }
        }
        // What a layer it's within paints after it goes over it.
        if let Some((order, bounds)) = self.layer_stack.last_mut() {
            *order = self.primitive_bounds.insert(*bounds);
        }
    }

    /// Plays: what was inserted at `order` taken out, as it's all been
    /// inserted since anything else.
    fn take_out(&mut self, order: DrawOrder) {
        fn take<T>(primitives: &mut Vec<T>, order: DrawOrder, of: impl Fn(&T) -> DrawOrder) {
            while primitives
                .last()
                .is_some_and(|primitive| of(primitive) == order)
            {
                primitives.pop();
            }
        }
        take(&mut self.shadows, order, |shadow| shadow.order);
        take(&mut self.quads, order, |quad| quad.order);
        take(&mut self.paths, order, |path| path.order);
        take(&mut self.underlines, order, |underline| underline.order);
        take(&mut self.monochrome_sprites, order, |sprite| sprite.order);
        take(&mut self.polychrome_sprites, order, |sprite| sprite.order);
        take(&mut self.surfaces, order, |surface| surface.order);
        take(&mut self.backdrops, order, |backdrop| backdrop.order);
        take(&mut self.visualizers, order, |visualizer| visualizer.order);
        take(&mut self.holes, order, |hole| hole.order);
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

/// Plays: a shape quads and sprites show only within, or (`inverse`) only
/// outside, and within the `outer` one too, numbered from 1, if it isn't
/// 0, which is always one before it: closed contours of straight edges,
/// `count` of `Scene::clip_edges` from `start`, in device pixels, filled
/// as libass fills a drawing. Each pixel shows as much of it as they cover: each
/// edge counts, with its direction, for how much of the pixel is right of
/// it, and their sum's size is no more than all of it, so what's covered
/// twice the same way is covered once, and twice opposite ways not at all.
/// `bounds` is around them, and nothing outside it is covered.
///
/// A pixel goes by the edges its band crosses alone, the others covering
/// none of its row: `bands` is where they're listed in `Scene::clip_bands`,
/// for each band of `rows` rows of pixels from the top of the row `bounds`
/// starts in, where its edges start there and, after them all, where the
/// last's end, then each band's edges, by where they are in
/// `Scene::clip_edges`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub(crate) struct ClipShape {
    pub bounds: Bounds<ScaledPixels>,
    pub start: u32,
    pub count: u32,
    pub inverse: u32,
    pub outer: u32,
    pub bands: u32,
    pub rows: u32,
}

/// Plays: how many rows of pixels each band of a `ClipShape` is.
const CLIP_BAND_ROWS: u32 = 4;

/// Plays: an edge of a `ClipShape`, from one point to another.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub(crate) struct ClipEdge {
    pub from: Point<ScaledPixels>,
    pub to: Point<ScaledPixels>,
}

/// Plays: a projective transform of the plane that glyphs and images are
/// drawn through (see `Window::with_projection`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    /// By rows: a point (x, y) shows at (X / W, Y / W), where (X, Y, W) is
    /// this times (x, y, 1).
    pub matrix: [[f32; 3]; 3],
    /// The least W, past 0, so what would be behind the eye shows far off
    /// in front of it.
    pub floor: f32,
    /// How many times as wide glyphs are drawn first, about their origins.
    pub stretch: f32,
}

impl Projection {
    /// Drawn as it is.
    pub const IDENTITY: Self = Self {
        matrix: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        floor: f32::MIN_POSITIVE,
        stretch: 1.,
    };

    /// Where `point` shows.
    pub fn apply(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [across, down, w] = self.matrix.map(|[a, b, c]| a * x + b * y + c);
        let w = w.max(self.floor);
        [across / w, down / w]
    }

    /// `inner`, then this, its floor the greater, its stretch both.
    pub fn after(&self, inner: &Self) -> Self {
        let (a, b) = (self.matrix, inner.matrix);
        Self {
            matrix: std::array::from_fn(|row| {
                std::array::from_fn(|column| (0..3).map(|k| a[row][k] * b[k][column]).sum())
            }),
            floor: self.floor.max(inner.floor),
            stretch: self.stretch * inner.stretch,
        }
    }

    /// The same, in units `scale` times as many: device pixels for logical
    /// ones.
    pub(crate) fn scaled(&self, scale: f32) -> Self {
        let [[a, b, c], [d, e, f], [g, h, i]] = self.matrix;
        Self {
            matrix: [
                [a, b, c * scale],
                [d, e, f * scale],
                [g / scale, h / scale, i],
            ],
            ..*self
        }
    }
}

/// Plays: how what's painted within `Window::with_blur` is blurred, as
/// libass blurs ASS lines: by a Gaussian of `sigma` pixels across and down
/// (its standard deviation), then `passes` times by [1 2 1] ⊗ [1 2 1] / 16,
/// a pixel of what it's drawn on apart.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blur {
    /// The Gaussian's standard deviation across and down, in pixels.
    pub sigma: [f32; 2],
    /// How many times it's blurred by the 3×3 kernel after that.
    pub passes: u8,
}

impl Blur {
    /// How many pixels past what's blurred it reaches across and down, at
    /// `scale` pixels to each of its own: three of its Gaussian's standard
    /// deviations, and as far as libass lets its passes go, the passes
    /// themselves up to 3, then 4 up to 7, then 5.
    pub fn reach(&self, scale: f32) -> [u32; 2] {
        let passes = match self.passes {
            passes @ 0..=3 => u32::from(passes),
            4..=7 => 4,
            _ => 5,
        };
        self.sigma
            .map(|sigma| (3. * sigma * scale).ceil().clamp(0., 1e6) as u32 + passes)
    }
}

/// Plays: what `Window::with_blur` paints, drawn alone at its own draw
/// order and blurred as libass blurs, by a Gaussian of `blur`'s deviations
/// across and down, then its passes of [1 2 1] ⊗ [1 2 1] / 16, nothing past
/// `bounds`, where it's drawn grown by as far as it reaches, in device
/// pixels; then laid over what's under it within `content_mask` and
/// `clip_shape` (one past the `ClipShape`'s index, 0 for none). What's
/// painted within it isn't clipped by them, nor drawn within another
/// blur. What `Window::with_shape` paints is one too, `grown`: drawn as one
/// shape, each pixel the most of what's drawn over it, grown, then cut out
/// by what's drawn at the order after its own, before it's blurred.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BlurLayer {
    pub order: DrawOrder,
    pub blur: Blur,
    pub grown: Option<Grown>,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub clip_shape: u32,
}

/// Plays: how far a shape (see `BlurLayer`) is grown, as Plays' raster
/// grows outlines: by an ellipse as many device pixels wide across and
/// down, each pixel the most of those within it, those just past its edge
/// as far as it reaches them; up to `GROWN_MOST` each way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grown(pub [f32; 2]);

/// Plays: how far a shape's grown in one pass at most, across and down,
/// in device pixels; one grown further is grown in passes each as far.
pub(crate) const GROW_REACH: f32 = 8.;

/// Plays: how far a shape's grown at most, across and down, in device
/// pixels.
pub(crate) const GROWN_MOST: f32 = 256.;

impl Grown {
    /// Plays: how many passes it's grown in, and by how much each: all of
    /// it in one, up to `GROW_REACH` each way, and past that in as few
    /// even parts as keep within it, each by an ellipse as wide as a part,
    /// near enough as wide all together.
    pub(crate) fn passes(&self) -> (u32, [f32; 2]) {
        let by = self.0.map(|by| by.max(0.).min(GROWN_MOST));
        let widest = by[0].max(by[1]);
        if widest <= 0. {
            return (0, [0.; 2]);
        }
        let passes = (widest / GROW_REACH).ceil().max(1.);
        (passes as u32, by.map(|by| by / passes))
    }

    /// Plays: how many pixels past what's drawn it reaches across and down.
    pub(crate) fn reach(&self) -> [f32; 2] {
        let (passes, each) = self.passes();
        each.map(|by| passes as f32 * by.ceil())
    }
}

impl BlurLayer {
    /// Plays: how many pixels past what's drawn in it it reaches, across
    /// and down: as far as it's grown, then blurred.
    pub(crate) fn reach(&self) -> [f32; 2] {
        let grown = self.grown.map_or([0.; 2], |grown| grown.reach());
        let blurred = self.blur.reach(1.);
        [grown[0] + blurred[0] as f32, grown[1] + blurred[1] as f32]
    }

    /// Plays: the pixels it's blurred over, `bounds` rounded out, in a
    /// viewport `size` (left, top, right and bottom); none if it isn't in
    /// it.
    pub(crate) fn region(&self, size: Size<f32>) -> Option<[f32; 4]> {
        pixels_within(self.bounds, size)
    }

    /// Plays: the pixels it's laid over, within its content mask too.
    pub(crate) fn laid(&self, size: Size<f32>) -> Option<[f32; 4]> {
        pixels_within(self.bounds.intersect(&self.content_mask.bounds), size)
    }
}

/// Plays: the pixels `bounds` covers, rounded out, in a viewport `size`.
fn pixels_within(bounds: Bounds<ScaledPixels>, size: Size<f32>) -> Option<[f32; 4]> {
    let [left, top] = [bounds.left().0, bounds.top().0].map(|at| at.floor().max(0.));
    let right = bounds.right().0.ceil().min(size.width);
    let bottom = bounds.bottom().0.ceil().min(size.height);
    (right > left && bottom > top).then_some([left, top, right, bottom])
}

/// Plays: how many taps a blur's kernel has at most each way of its
/// middle.
pub const BLUR_TAPS: usize = 64;

/// Plays: the widest a blur's Gaussian is, its deviation in pixels: three
/// of them reach the 1e6 pixels `Blur::reach` reaches at most.
const BLUR_SIGMA_MOST: f32 = 1e6 / 3.;

/// Plays: a kernel a blur blurs by along one axis, each pixel the sum of
/// its taps' pixels times their weights, nothing past what's blurred.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurKernel {
    /// The taps' weights, from the middle out, all of them together one.
    pub weights: [f32; BLUR_TAPS + 1],
    /// How many taps there are each way of the middle.
    pub taps: u32,
    /// How many pixels apart they are.
    pub spacing: u32,
}

impl BlurKernel {
    /// Weights `weight` gives each tap from the middle out, `spacing`
    /// pixels apart, as many as it gives more than none, up to
    /// `BLUR_TAPS`, all of them together one.
    fn new(spacing: u32, weight: impl Fn(u32) -> f64) -> Self {
        let mut weights = [0.; BLUR_TAPS + 1];
        let mut taps = 0;
        let mut sum = 0.;
        for at in 0..=BLUR_TAPS as u32 {
            let weight = weight(at);
            if weight <= 0. {
                break;
            }
            weights[at as usize] = weight;
            taps = at;
            sum += if at == 0 { weight } else { 2. * weight };
        }
        Self {
            weights: weights.map(|weight| (weight / sum) as f32),
            taps,
            spacing,
        }
    }
}

impl Blur {
    /// Plays: give `each` the kernels it blurs by, one after another, along
    /// an axis where its Gaussian's deviation is `sigma` pixels: the
    /// Gaussian, out to three deviations, unless its square is 0.001 or
    /// less; past `BLUR_TAPS`, a box as wide as its taps are then apart
    /// first, and the taps of what's left of it; then its passes, up to
    /// `BLUR_TAPS` at a time, as the binomial weights of twice as many.
    pub fn kernels(&self, sigma: f32, mut each: impl FnMut(&BlurKernel)) {
        // As far as `reach` lets it reach.
        let sigma = sigma.min(BLUR_SIGMA_MOST);
        let gaussian = |sigma: f32, spacing: u32| {
            let (sigma, reach) = (f64::from(sigma), (3. * sigma).ceil() as u32);
            BlurKernel::new(spacing, |at| {
                let x = f64::from(at * spacing);
                if at * spacing > reach {
                    0.
                } else {
                    (-x * x / (2. * sigma * sigma)).exp()
                }
            })
        };
        if sigma * sigma > 0.001 {
            let reach = (3. * sigma).ceil() as u32;
            if reach <= BLUR_TAPS as u32 {
                each(&gaussian(sigma, 1));
            } else {
                let spacing = reach.div_ceil(BLUR_TAPS as u32) | 1;
                each(&BlurKernel::new(1, |at| {
                    f64::from(u8::from(at <= spacing / 2))
                }));
                let boxed = (spacing * spacing - 1) as f32 / 12.;
                each(&gaussian((sigma * sigma - boxed).max(0.).sqrt(), spacing));
            }
        }
        let mut passes = u32::from(self.passes);
        while passes > 0 {
            let chunk = passes.min(BLUR_TAPS as u32);
            passes -= chunk;
            // From the middle out: C(2n, n + at) / 4^n, up to a factor.
            each(&BlurKernel::new(1, |at| {
                (0..at)
                    .map(|i| f64::from(chunk - i) / f64::from(chunk + i + 1))
                    .product::<f64>()
                    * f64::from(u8::from(at <= chunk))
            }));
        }
    }
}

/// Plays: the blur being painted, where what's in it is drawn so far, how
/// many blurs within it are being painted, drawn as they are, whether it's
/// a shape being cut out, and from how deep within it what cuts out a
/// shape is being left out, if it is.
struct Blurring {
    layer: BlurLayer,
    drawn: Option<Bounds<ScaledPixels>>,
    within: usize,
    cutting: bool,
    dropping: Option<usize>,
}

/// Plays: a `Projection`, in device pixels, as shaders read it: its
/// matrix's rows, each padded to four, and its floor, the least W.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub(crate) struct ProjectionMatrix {
    pub rows: [[f32; 4]; 3],
    pub least: f32,
    pub pad: [u32; 3],
}

impl ProjectionMatrix {
    /// Around where `bounds` shows through it.
    pub(crate) fn bounds(&self, bounds: &Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        let (min, max) = (bounds.origin, bounds.bottom_right());
        let corners = [
            (min.x, min.y),
            (max.x, min.y),
            (min.x, max.y),
            (max.x, max.y),
        ];
        let [r0, r1, r2] = self.rows;
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for (x, y) in corners {
            let at = |[a, b, c, _]: [f32; 4]| a * x.0 + b * y.0 + c;
            let w = at(r2).max(self.least);
            for (axis, row) in [r0, r1].into_iter().enumerate() {
                let shown = at(row) / w;
                low[axis] = low[axis].min(shown);
                high[axis] = high[axis].max(shown);
            }
        }
        Bounds::from_corners(
            point(ScaledPixels(low[0]), ScaledPixels(low[1])),
            point(ScaledPixels(high[0]), ScaledPixels(high[1])),
        )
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

/// Plays: how an element's backdrop shows what is drawn under it, behind
/// its own background and children: blurred, its colors and brightness
/// changed, bent along the edge like glass, with a rim of light and a glow
/// of the colors around it (see `Styled::backdrop`). Where the window
/// under it is clear, as see-through, what's behind the window shows
/// through it, as much as its brightness and tint let it, sharp unless it
/// asks the system to blur it or lay its glass under it (`behind`), and
/// nothing glows.
/// Renderers that can't read back what they drew (Windows) leave it out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BackdropStyle {
    /// How far what's under it is blurred, about the blur's radius. Even 0
    /// blurs it a little, as it is read at half the window's resolution.
    pub blur: Pixels,
    /// How colorful it is: 1 as it is, 0 gray, more to brighten colors.
    pub saturation: f32,
    /// What its brightness is multiplied by.
    pub brightness: f32,
    /// A color laid over it, as far as the color's alpha says.
    pub tint: Hsla,
    /// How far it is the average color around each point (from about the
    /// window's 1/64th) rather than what is right under it: 1 shows only
    /// that, a tint of the colors around.
    pub average: f32,
    /// How far, at the most, the edge bends what shows through it toward
    /// the outside, as the rim of a lens does.
    pub refraction: Pixels,
    /// How wide the band along the edge is that bends, catches the light
    /// and glows.
    pub edge: Pixels,
    /// How bright the rim of light along the edge is, brightest where it
    /// faces the top left or the bottom right.
    pub rim: f32,
    /// How strongly the colors around it glow inside its edge and color
    /// the rim.
    pub glow: f32,
    /// What glows in place of the colors around, as far as its alpha says:
    /// all of it glows over a clear window too.
    #[serde(default)]
    pub glow_color: Hsla,
    /// How far the glow spills outside the element.
    pub halo: Pixels,
    /// How far it covers what's under it.
    pub opacity: f32,
    /// What the system does to what's behind the window, where it shows
    /// through, where the system can (see `Behind`, `BehindRegion`).
    #[serde(default)]
    pub behind: Behind,
}

/// Plays: what the system does to what's behind a see-through window, under
/// a backdrop, where it shows through (`BackdropStyle::behind`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Behind {
    /// Nothing: it shows sharp, darkened and tinted as the backdrop is.
    #[default]
    Sharp,
    /// It's blurred: on macOS, and on Linux under KWin.
    Blurred,
    /// The system's glass is laid under the backdrop, bending what's behind
    /// along its edge, softening it and catching the light: on macOS 26
    /// and later. Elsewhere it's blurred, as `Blurred` is.
    Glass,
}

impl Behind {
    /// It as a backdrop primitive keeps it.
    fn code(self) -> u32 {
        match self {
            Self::Sharp => 0,
            Self::Blurred => 1,
            Self::Glass => 2,
        }
    }

    /// The one a backdrop primitive keeps as `code`.
    fn of_code(code: u32) -> Self {
        match code {
            1 => Self::Blurred,
            2 => Self::Glass,
            _ => Self::Sharp,
        }
    }
}

impl Default for BackdropStyle {
    fn default() -> Self {
        Self {
            blur: Pixels::ZERO,
            saturation: 1.,
            brightness: 1.,
            tint: Hsla::transparent_black(),
            average: 0.,
            refraction: Pixels::ZERO,
            edge: Pixels::ZERO,
            rim: 0.,
            glow: 0.,
            glow_color: Hsla::transparent_black(),
            halo: Pixels::ZERO,
            opacity: 1.,
            behind: Behind::Sharp,
        }
    }
}

/// Plays: how many times what's under backdrops is halved, to 1/64th.
pub(crate) const BACKDROP_LEVELS: usize = 6;

/// Plays: an element's backdrop (see `BackdropStyle`). Renderers copy what
/// they drew so far around a batch of them, halve it again and again
/// (`BACKDROP_LEVELS`), and draw each from those.
#[derive(Debug, Clone)]
#[repr(C)]
pub(crate) struct Backdrop {
    pub order: DrawOrder,
    pub pad: u32,
    /// Where it draws: its shape, and the halo around it.
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    /// The element's shape.
    pub shape: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub tint: Hsla,
    pub glow_color: Hsla,
    pub corner_smoothing: f32,
    pub blur: ScaledPixels,
    pub saturation: f32,
    pub brightness: f32,
    pub average: f32,
    pub refraction: ScaledPixels,
    pub edge: ScaledPixels,
    pub rim: f32,
    pub glow: f32,
    pub halo: ScaledPixels,
    pub opacity: f32,
    /// What the system does to what's behind the window under it, as
    /// `Behind::code` numbers it, for the platform
    /// (`Scene::behind_regions`), which shaders don't read. It keeps the
    /// size a multiple of 8, as WGSL lays the struct out.
    pub behind: u32,
}

impl From<Backdrop> for Primitive {
    fn from(backdrop: Backdrop) -> Self {
        Primitive::Backdrop(backdrop)
    }
}

impl Backdrop {
    /// A backdrop for an element of `bounds` and `corner_radii`, inside
    /// `content_mask`, as `style` says and `opacity` (the element's) fades
    /// it, at `scale_factor`.
    pub(crate) fn new(
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        style: BackdropStyle,
        content_mask: ContentMask<Pixels>,
        opacity: f32,
        scale_factor: f32,
    ) -> Self {
        let halo = style.halo.max(Pixels::ZERO);
        Self {
            order: 0,
            pad: 0,
            bounds: bounds.dilate(halo).scale(scale_factor),
            content_mask: content_mask.scale(scale_factor),
            shape: bounds.scale(scale_factor),
            corner_radii: corner_radii.scale(scale_factor),
            tint: style.tint,
            glow_color: style.glow_color,
            corner_smoothing,
            blur: style.blur.scale(scale_factor),
            saturation: style.saturation,
            brightness: style.brightness,
            average: style.average,
            refraction: style.refraction.scale(scale_factor),
            edge: style.edge.scale(scale_factor),
            rim: style.rim,
            glow: style.glow,
            halo: halo.scale(scale_factor),
            opacity: style.opacity * opacity,
            behind: style.behind.code(),
        }
    }

    /// What the system does to what's behind the window under it.
    pub(crate) fn behind(&self) -> Behind {
        Behind::of_code(self.behind)
    }

    /// How far around where it draws a backdrop reads what's under it: as
    /// far as its edge bends, and as far as the coarsest level it reads
    /// does. It blends that level's texels a texel and a half around, each
    /// made from the level before up to three of its texels around, and so
    /// on down to the frame (see `backdrop_level_region`).
    pub(crate) fn reach(&self) -> ScaledPixels {
        let last = BACKDROP_LEVELS - 1;
        let level = if self.average > 0. || self.glow > 0. {
            // The colors around.
            last
        } else {
            let lod = (self.blur.0.max(2.).log2() - 1.).clamp(0., last as f32);
            lod.ceil() as usize
        };
        let texel = (2u32 << level) as f32;
        ScaledPixels(self.refraction.0.max(0.) + 5.5 * texel)
    }

    /// Where a batch of backdrops draws, in device pixels, with room for
    /// how far their edges bend what shows through them. None if empty.
    #[cfg_attr(
        all(
            any(target_os = "linux", target_os = "freebsd"),
            not(any(feature = "x11", feature = "wayland"))
        ),
        allow(dead_code)
    )]
    pub(crate) fn region(backdrops: &[Backdrop]) -> Option<Bounds<ScaledPixels>> {
        backdrops
            .iter()
            .map(|backdrop| {
                backdrop
                    .bounds
                    .intersect(&backdrop.content_mask.bounds)
                    .dilate(ScaledPixels(backdrop.refraction.0.max(0.)))
            })
            .reduce(|region, bounds| region.union(&bounds))
            .filter(|region| !region.is_empty())
    }
}

/// Plays: where the system blurs what's behind a see-through window, or lays
/// its glass over it, under a backdrop that asks it to
/// (`BackdropStyle::behind`), in the window's logical pixels: as much of
/// its shape as shows. See `Scene::behind_regions` and
/// `PlatformWindow::set_behind_regions`.
#[derive(Clone, Debug, PartialEq)]
pub struct BehindRegion {
    /// Where it is.
    pub bounds: Bounds<Pixels>,
    /// Each corner's radius, none where a side by it is clipped.
    pub corner_radii: Corners<Pixels>,
    /// How far its corners are smoothed, as its backdrop's are.
    pub corner_smoothing: f32,
    /// How far it covers what's under it, as its backdrop does.
    pub opacity: f32,
    /// What's done to it: blurred or under glass, never left sharp.
    pub behind: Behind,
}

impl BehindRegion {
    /// Rectangles covering it, top to bottom, at `scale`, in whole pixels, its rounded
    /// corners stepped a row of pixels at a time: left, top, width and
    /// height of each, for a compositor that takes only rectangles, as
    /// KWin's blur does.
    pub fn rects(&self, scale: f32) -> Vec<[i32; 4]> {
        let pixel = |at: Pixels| (at.0 * scale).round() as i32;
        let (left, top) = (pixel(self.bounds.left()), pixel(self.bounds.top()));
        let (right, bottom) = (pixel(self.bounds.right()), pixel(self.bounds.bottom()));
        let (width, height) = (right - left, bottom - top);
        if width <= 0 || height <= 0 {
            return Vec::new();
        }
        let most = width.min(height) as f32 / 2.;
        let radius = |radius: Pixels| (radius.0 * scale).clamp(0., most);
        let radii = &self.corner_radii;
        let [top_left, top_right, bottom_right, bottom_left] = [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ]
        .map(radius);
        // How far in from its side the `row`th row from a corner's edge
        // starts, along the circle through its middle.
        let inset = |radius: f32, row: i32| {
            let up = radius - row as f32 - 0.5;
            if up <= 0. {
                0
            } else {
                (radius - (radius * radius - up * up).max(0.).sqrt()).round() as i32
            }
        };
        let row = |y: i32, from: i32, (left_radius, right_radius): (f32, f32)| {
            let (start, end) = (
                left + inset(left_radius, from),
                right - inset(right_radius, from),
            );
            [start, y, end - start, 1]
        };
        let top_rows = top_left.max(top_right).ceil() as i32;
        let bottom_rows = (bottom_left.max(bottom_right).ceil() as i32).min(height - top_rows);
        let mut rects: Vec<_> = (0..top_rows)
            .map(|from| row(top + from, from, (top_left, top_right)))
            .collect();
        let middle = height - top_rows - bottom_rows;
        if middle > 0 {
            rects.push([left, top + top_rows, width, middle]);
        }
        rects.extend(
            (0..bottom_rows)
                .rev()
                .map(|from| row(bottom - 1 - from, from, (bottom_left, bottom_right))),
        );
        rects
    }

    /// The rects of `regions` KWin blurs, at `scale`: those under glass
    /// too, as it has no glass, and as its blur has no strength, from
    /// halfway as a region fades in or out.
    pub fn kwin_rects(regions: &[BehindRegion], scale: f32) -> Vec<[i32; 4]> {
        (regions.iter())
            .filter(|region| region.opacity >= 0.5)
            .flat_map(|region| region.rects(scale))
            .collect()
    }
}

impl Scene {
    /// Plays: where this frame blurs what's behind the window or lays glass
    /// over it, at `scale_factor`, in the order its backdrops are drawn:
    /// each one's shape that asks for either, within its content mask,
    /// unless none of it shows or it's faded out.
    pub fn behind_regions(&self, scale_factor: f32) -> Vec<BehindRegion> {
        let unscaled = |at: ScaledPixels| Pixels(at.0 / scale_factor);
        self.backdrops
            .iter()
            .filter(|backdrop| backdrop.behind() != Behind::Sharp && backdrop.opacity > 0.)
            .filter_map(|backdrop| {
                let (shape, mask) = (backdrop.shape, backdrop.content_mask.bounds);
                let shown = shape.intersect(&mask);
                if shown.is_empty() {
                    return None;
                }
                // Which sides of it show whole.
                let left = mask.left() <= shape.left();
                let right = mask.right() >= shape.right();
                let top = mask.top() <= shape.top();
                let bottom = mask.bottom() >= shape.bottom();
                let radii = backdrop.corner_radii;
                let corner = |whole: bool, radius: ScaledPixels| {
                    if whole {
                        unscaled(radius)
                    } else {
                        Pixels::ZERO
                    }
                };
                Some(BehindRegion {
                    bounds: Bounds::new(
                        point(unscaled(shown.origin.x), unscaled(shown.origin.y)),
                        Size::new(unscaled(shown.size.width), unscaled(shown.size.height)),
                    ),
                    corner_radii: Corners {
                        top_left: corner(top && left, radii.top_left),
                        top_right: corner(top && right, radii.top_right),
                        bottom_right: corner(bottom && right, radii.bottom_right),
                        bottom_left: corner(bottom && left, radii.bottom_left),
                    },
                    corner_smoothing: backdrop.corner_smoothing,
                    opacity: backdrop.opacity,
                    behind: backdrop.behind(),
                })
            })
            .collect()
    }
}

/// Plays: the part of a `level` of what's under backdrops to make for a
/// batch drawing in `region` (see `Backdrop::region`), in the viewport's
/// pixels, inside the viewport of `width` by `height`. Backdrops read a
/// level a texel and a half around where they draw, and each level reads
/// the one before up to three of its texels around it, so a level reaches
/// as far out as the levels after it need, and a texel more.
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) fn backdrop_level_region(
    region: Bounds<ScaledPixels>,
    level: usize,
    width: f32,
    height: f32,
) -> [f32; 4] {
    let texel = (2u32 << level) as f32;
    let last_texel = (2u32 << (BACKDROP_LEVELS - 1)) as f32;
    // Three texels of each level from this one to the last, from 2^(level
    // + 1) to 2^BACKDROP_LEVELS, and one of this level.
    let margin = 3. * (2. * last_texel - texel) + texel;
    let left = (region.origin.x.0 - margin).floor().clamp(0., width);
    let top = (region.origin.y.0 - margin).floor().clamp(0., height);
    let right = (region.origin.x.0 + region.size.width.0 + margin)
        .ceil()
        .clamp(0., width);
    let bottom = (region.origin.y.0 + region.size.height.0 + margin)
        .ceil()
        .clamp(0., height);
    [left, top, right - left, bottom - top]
}

/// Plays: the size of a level of what's under backdrops, `level` from 0
/// (half the viewport) to `BACKDROP_LEVELS` - 1.
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) fn backdrop_level_size(width: u32, height: u32, level: usize) -> (u32, u32) {
    let texel = 2u32 << level;
    (width.div_ceil(texel).max(1), height.div_ceil(texel).max(1))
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

/// Plays: which fragment shader draws a visualizer, and what it's fed (see
/// `Window::paint_visualizer`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VisualizerShader {
    /// A speaker seen from the front, in the middle, as wide as fits: two
    /// thin rings, blurred a little, which move out with `level`, from 0 to
    /// 1: its basket's rim, a point wide, and inside it its cone's edge,
    /// two points wide, which moves twice as far.
    Speaker {
        /// How loud it plays, from 0 to 1.
        level: f32,
    },
}

impl VisualizerShader {
    /// Its number in the shaders, and the parameters they read, drawn at
    /// `scale_factor` device pixels a point.
    pub(crate) fn encode(self, scale_factor: f32) -> (VisualizerKind, [f32; 4]) {
        match self {
            Self::Speaker { level } => (
                VisualizerKind::Speaker,
                [level.clamp(0., 1.), scale_factor, 0., 0.],
            ),
        }
    }

    /// The visualizer `kind` and `params` came from.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn decode(kind: VisualizerKind, params: [f32; 4]) -> Self {
        match kind {
            VisualizerKind::Speaker => Self::Speaker { level: params[0] },
        }
    }
}

/// Plays: which fragment shader draws a `Visualizer`, as the shaders number
/// them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub(crate) enum VisualizerKind {
    #[default]
    Speaker = 0,
}

/// Plays: a quad drawn by a fragment shader of its own, which `kind` names,
/// in `color`, fed `params` (see `VisualizerShader`), such as a sound's
/// level; drawn as is, under what's drawn on it.
#[derive(Clone, Debug, Default)]
#[repr(C)]
pub(crate) struct Visualizer {
    pub order: DrawOrder,
    pub kind: VisualizerKind,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub params: [f32; 4],
}

// WGSL puts `bounds` on an 8-byte boundary, and so its size on a multiple
// of 8: 72 bytes, as blade checks on Linux.
const _: () = assert!(std::mem::offset_of!(Visualizer, bounds) % 8 == 0);
const _: () = assert!(std::mem::size_of::<Visualizer>() == 72);

impl From<Visualizer> for Primitive {
    fn from(visualizer: Visualizer) -> Self {
        Primitive::Visualizer(visualizer)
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
    /// for none, and padding to a multiple of 8, as WGSL lays it out.
    pub projection: u32,
    pub projection_pad: u32,
}

// Plays: WGSL puts `ContentTransform`'s vectors on 8-byte boundaries.
const _: () = assert!(std::mem::offset_of!(PolychromeSprite, content) % 8 == 0);
const _: () = assert!(std::mem::size_of::<PolychromeSprite>() % 8 == 0);

/// Plays: the part of an image or surface a sprite shows, and turned or
/// mirrored how, as where its texture is sampled: at the sprite's top left
/// corner, and how that moves across the sprite's width and down its height,
/// in fractions of the image. `IDENTITY` shows the whole image as it is;
/// another picks a part (cropping) or swaps and reverses the directions
/// (quarter turns and mirroring).
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct ContentTransform {
    /// Where the top left corner samples.
    pub origin: [f32; 2],
    /// What going from the left edge to the right one adds.
    pub across: [f32; 2],
    /// What going from the top edge to the bottom one adds.
    pub down: [f32; 2],
}

impl ContentTransform {
    /// The whole image, as it is.
    pub const IDENTITY: Self = Self {
        origin: [0., 0.],
        across: [1., 0.],
        down: [0., 1.],
    };
}

impl Default for ContentTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Plays: how a picture drawn bigger than its texture fills the screen
/// pixels between its texels. One drawn smaller is mixed smoothly, however
/// it's scaled up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Upscaling {
    /// Mixed from the texels around each screen pixel, softly.
    #[default]
    Smooth = 0,
    /// Each texel a block of its own, edges mixed over a screen pixel, so
    /// blocks look as wide as each other at any scale.
    Sharp = 1,
    /// Each screen pixel the texel it falls in: blocks with hard edges,
    /// some a screen pixel wider than others where the scale isn't whole.
    Nearest = 2,
}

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
    pub scene_curve: Option<crate::SceneCurve>,
    /// Plays: Dolby Vision's curve for the frame's shot, if it's drawn by
    /// it, before HDR10+'s.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub shot_curve: Option<crate::ShotCurve>,
    /// Plays: Plays' curve, which the frame is drawn by where neither of
    /// those draws it.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub tone_curve: crate::ToneCurve,
    /// Plays: the part of the surface shown, and turned or mirrored how.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    pub content: ContentTransform,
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
mod tests {
    use super::*;

    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Bounds<ScaledPixels> {
        Bounds::from_corners(
            point(ScaledPixels(left), ScaledPixels(top)),
            point(ScaledPixels(right), ScaledPixels(bottom)),
        )
    }

    fn all() -> ContentMask<ScaledPixels> {
        ContentMask {
            bounds: rect(0., 0., 1000., 1000.),
        }
    }

    /// A quad over `bounds`, within `mask`, told apart by its `width`.
    fn quad(bounds: Bounds<ScaledPixels>, mask: ContentMask<ScaledPixels>, width: f32) -> Quad {
        Quad {
            bounds,
            content_mask: mask,
            corner_smoothing: width,
            ..Default::default()
        }
    }

    /// What `scene` batches, each quad by its width, and where blurs start
    /// and end, and shapes' cuts start.
    fn batched(scene: &Scene) -> Vec<String> {
        scene
            .batches()
            .map(|batch| match batch {
                PrimitiveBatch::Quads(quads) => {
                    let quads: Vec<_> = quads
                        .iter()
                        .map(|quad| quad.corner_smoothing.to_string())
                        .collect();
                    quads.join(" ")
                }
                PrimitiveBatch::Holes(holes) => {
                    let holes: Vec<_> = holes
                        .iter()
                        .map(|hole| format!("hole {}", hole.corner_smoothing))
                        .collect();
                    holes.join(" ")
                }
                PrimitiveBatch::BlurStart(_) => "(".into(),
                PrimitiveBatch::BlurCut(_) => "|".into(),
                PrimitiveBatch::BlurEnd(_) => ")".into(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    const BLUR: Blur = Blur {
        sigma: [2., 1.],
        passes: 1,
    };

    #[test]
    fn a_hole_is_batched_between_what_it_clears_and_whats_drawn_on_it() {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(rect(0., 0., 100., 100.), all(), 1.));
        scene.insert_primitive(Primitive::Hole(quad(rect(10., 10., 50., 50.), all(), 2.)));
        scene.insert_primitive(quad(rect(20., 20., 30., 30.), all(), 3.));
        scene.finish();
        assert_eq!(batched(&scene), ["1", "hole 2", "3"]);
    }

    #[test]
    fn a_blur_is_batched_alone_between_its_start_and_end() {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(rect(0., 0., 10., 10.), all(), 1.));
        scene.push_blur(BLUR, all(), 0);
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        scene.insert_primitive(quad(rect(50., 50., 60., 60.), all(), 3.));
        scene.pop_blur();
        // Over it, and apart from all of it.
        scene.insert_primitive(quad(rect(8., 8., 12., 12.), all(), 4.));
        scene.insert_primitive(quad(rect(200., 200., 210., 210.), all(), 5.));
        scene.finish();
        assert_eq!(batched(&scene), ["1 5", "(", "2 3", ")", "4"]);
        let [layer] = &scene.blurs[..] else { panic!() };
        // What's in it grown by as far as it reaches: seven pixels across
        // and four down.
        assert_eq!(layer.bounds, rect(-2., 1., 67., 64.));
        assert_eq!(
            layer.region(Size {
                width: 100.,
                height: 40.
            }),
            Some([0., 1., 67., 40.])
        );
    }

    #[test]
    fn a_blurs_layers_are_its_own_and_what_a_layer_around_it_paints_after_it_is_over_it() {
        let mut scene = Scene::default();
        scene.push_layer(rect(0., 0., 100., 100.));
        scene.insert_primitive(quad(rect(0., 0., 10., 10.), all(), 1.));
        scene.push_blur(BLUR, all(), 0);
        scene.push_layer(rect(0., 0., 100., 100.));
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        scene.pop_layer();
        // Blurred with this one, as it is, and what's after it too.
        scene.push_blur(BLUR, all(), 0);
        scene.insert_primitive(quad(rect(20., 5., 25., 15.), all(), 3.));
        scene.pop_blur();
        scene.insert_primitive(quad(rect(26., 5., 28., 15.), all(), 5.));
        scene.pop_blur();
        scene.insert_primitive(quad(rect(30., 30., 40., 40.), all(), 4.));
        scene.pop_layer();
        scene.finish();
        assert_eq!(batched(&scene), ["1", "(", "2 3 5", ")", "4"]);
        assert_eq!(scene.blurs.len(), 1);
    }

    #[test]
    fn a_blur_that_shows_nowhere_is_taken_out_and_one_that_does_is_laid_within_its_mask() {
        let mut scene = Scene::default();
        let mask = ContentMask {
            bounds: rect(100., 100., 200., 200.),
        };
        scene.insert_primitive(quad(rect(0., 0., 10., 10.), all(), 1.));
        scene.push_blur(BLUR, mask.clone(), 3);
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        scene.pop_blur();
        scene.push_blur(BLUR, mask.clone(), 3);
        scene.insert_primitive(quad(rect(90., 90., 98., 98.), all(), 3.));
        scene.pop_blur();
        scene.finish();
        assert_eq!(batched(&scene), ["1", "(", "3", ")"]);
        let [layer] = &scene.blurs[..] else { panic!() };
        assert_eq!((layer.content_mask.clone(), layer.clip_shape), (mask, 3));
        let size = Size {
            width: 1000.,
            height: 1000.,
        };
        assert_eq!(layer.laid(size), Some([100., 100., 105., 102.]));
    }

    #[test]
    fn a_blur_nothing_is_drawn_in_is_passed_over() {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(rect(0., 0., 10., 10.), all(), 1.));
        let order = scene.primitive_bounds.reserve();
        scene.insert_primitive(quad(rect(0., 0., 10., 10.), all(), 2.));
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 3.));
        scene.blurs.push(BlurLayer {
            order,
            blur: BLUR,
            grown: None,
            bounds: rect(0., 0., 10., 10.),
            content_mask: all(),
            clip_shape: 0,
        });
        scene.finish();
        assert_eq!(batched(&scene), ["1", "2 3"]);
    }

    #[test]
    fn a_replayed_blur_is_blurred_again() {
        let mut painted = Scene::default();
        painted.push_clip_shape(
            [[
                point(ScaledPixels(0.), ScaledPixels(0.)),
                point(ScaledPixels(5.), ScaledPixels(9.)),
            ]],
            false,
            0,
        );
        painted.push_blur(BLUR, all(), 1);
        painted.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        painted.pop_blur();
        let mut scene = Scene::default();
        scene.insert_primitive(quad(rect(0., 0., 10., 10.), all(), 1.));
        scene.replay(0..painted.paint_operations.len(), &painted);
        scene.finish();
        assert_eq!(batched(&scene), ["1", "(", "2", ")"]);
        assert_eq!(scene.blurs[0].clip_shape, 1);
        assert_eq!(scene.clip_shapes.len(), 1);
    }

    #[test]
    fn a_shape_is_drawn_then_cut_out_between_its_start_and_end() {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(rect(0., 0., 10., 10.), all(), 1.));
        scene.push_shape([2.5, 1.], Blur::default(), all(), 0);
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        scene.insert_primitive(quad(rect(50., 50., 60., 60.), all(), 3.));
        scene.cut_shape();
        scene.push_layer(rect(0., 0., 100., 100.));
        scene.insert_primitive(quad(rect(6., 6., 8., 8.), all(), 6.));
        scene.pop_layer();
        scene.insert_primitive(quad(rect(70., 70., 80., 80.), all(), 7.));
        scene.pop_blur();
        // Over it, and apart from all of it.
        scene.insert_primitive(quad(rect(8., 8., 12., 12.), all(), 4.));
        scene.insert_primitive(quad(rect(200., 200., 210., 210.), all(), 5.));
        scene.finish();
        assert_eq!(batched(&scene), ["1 5", "(", "2 3", "|", "6 7", ")", "4"]);
        let [layer] = &scene.blurs[..] else { panic!() };
        // Where it's drawn grown by as far as it's grown, not where what
        // cuts it out is.
        assert_eq!(layer.grown, Some(Grown([2.5, 1.])));
        assert_eq!(layer.bounds, rect(2., 4., 63., 61.));
    }

    #[test]
    fn a_shape_nothing_cuts_out_ends_once_its_drawn() {
        let mut scene = Scene::default();
        scene.push_shape([1., 1.], BLUR, all(), 0);
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        scene.cut_shape();
        scene.pop_blur();
        scene.insert_primitive(quad(rect(8., 8., 12., 12.), all(), 4.));
        scene.finish();
        assert_eq!(batched(&scene), ["(", "2", ")", "4"]);
        // Grown, then blurred.
        assert_eq!(scene.blurs[0].bounds, rect(-3., 0., 23., 20.));
    }

    #[test]
    fn a_shape_within_a_blur_is_drawn_as_it_is_and_what_cuts_it_out_is_left_out() {
        let mut painted = Scene::default();
        painted.push_blur(BLUR, all(), 0);
        painted.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        painted.push_shape([2., 2.], BLUR, all(), 0);
        painted.insert_primitive(quad(rect(20., 5., 25., 15.), all(), 3.));
        painted.cut_shape();
        painted.insert_primitive(quad(rect(20., 5., 22., 15.), all(), 6.));
        painted.pop_blur();
        painted.insert_primitive(quad(rect(26., 5., 28., 15.), all(), 5.));
        painted.pop_blur();
        let mut scene = Scene::default();
        scene.replay(0..painted.paint_operations.len(), &painted);
        for scene in [&mut painted, &mut scene] {
            scene.finish();
            assert_eq!(batched(scene), ["(", "2 3 5", ")"]);
            let [layer] = &scene.blurs[..] else { panic!() };
            assert_eq!(layer.grown, None);
        }
    }

    #[test]
    fn a_shape_that_shows_nowhere_is_taken_out_with_what_cuts_it_out() {
        let mut scene = Scene::default();
        let mask = ContentMask {
            bounds: rect(100., 100., 200., 200.),
        };
        scene.insert_primitive(quad(rect(0., 0., 10., 10.), all(), 1.));
        scene.push_shape([3., 3.], Blur::default(), mask.clone(), 0);
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        scene.cut_shape();
        scene.insert_primitive(quad(rect(5., 5., 150., 150.), all(), 3.));
        scene.pop_blur();
        scene.finish();
        assert_eq!(batched(&scene), ["1"]);
        assert!(scene.blurs.is_empty());
    }

    #[test]
    fn a_replayed_shape_is_cut_out_again() {
        let mut painted = Scene::default();
        painted.push_shape([1., 0.], Blur::default(), all(), 0);
        painted.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        painted.cut_shape();
        painted.insert_primitive(quad(rect(6., 6., 8., 8.), all(), 3.));
        painted.pop_blur();
        let mut scene = Scene::default();
        scene.insert_primitive(quad(rect(0., 0., 10., 10.), all(), 1.));
        scene.replay(0..painted.paint_operations.len(), &painted);
        scene.finish();
        assert_eq!(batched(&scene), ["1", "(", "2", "|", "3", ")"]);
        assert_eq!(scene.blurs[0].bounds, rect(4., 5., 16., 15.));
    }

    #[test]
    fn a_blur_after_a_shape_ends_with_what_it_blurs() {
        let mut scene = Scene::default();
        scene.push_shape([1., 1.], Blur::default(), all(), 0);
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        scene.cut_shape();
        scene.insert_primitive(quad(rect(6., 6., 8., 8.), all(), 3.));
        scene.pop_blur();
        scene.push_blur(BLUR, all(), 0);
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 4.));
        scene.pop_blur();
        scene.insert_primitive(quad(rect(8., 8., 12., 12.), all(), 5.));
        scene.finish();
        assert_eq!(
            batched(&scene),
            ["(", "2", "|", "3", ")", "(", "4", ")", "5"]
        );
    }

    #[test]
    fn a_blur_that_isnt_a_shape_isnt_cut_out() {
        let mut scene = Scene::default();
        scene.push_blur(BLUR, all(), 0);
        scene.insert_primitive(quad(rect(5., 5., 15., 15.), all(), 2.));
        scene.cut_shape();
        scene.insert_primitive(quad(rect(20., 5., 30., 15.), all(), 3.));
        scene.pop_blur();
        scene.insert_primitive(quad(rect(8., 8., 12., 12.), all(), 4.));
        scene.finish();
        assert_eq!(batched(&scene), ["(", "2 3", ")", "4"]);
        assert_eq!(scene.blurs[0].bounds, rect(-2., 1., 37., 19.));
    }

    #[test]
    fn a_shape_is_grown_at_once_up_to_its_reach_then_in_even_parts() {
        let passes = |by: [f32; 2]| Grown(by).passes();
        assert_eq!(passes([3., 1.]), (1, [3., 1.]));
        assert_eq!(passes([8., 0.]), (1, [8., 0.]));
        assert_eq!(passes([0., 9.]), (2, [0., 4.5]));
        assert_eq!(passes([20., 4.]), (3, [20. / 3., 4. / 3.]));
        for nothing in [[0., 0.], [-1., -2.], [f32::NAN, 0.]] {
            assert_eq!(passes(nothing), (0, [0.; 2]));
        }
        assert_eq!(passes([1e9, f32::INFINITY]), (32, [8., 8.]));
        // As far as each pass reaches, a pixel at a time.
        assert_eq!(Grown([3.5, 0.]).reach(), [4., 0.]);
        assert_eq!(Grown([20., 4.]).reach(), [21., 6.]);
        assert_eq!(Grown([0.; 2]).reach(), [0.; 2]);
    }

    /// The kernels `blur` blurs by along an axis of `sigma` pixels.
    fn kernels(blur: &Blur, sigma: f32) -> Vec<BlurKernel> {
        let mut kernels = Vec::new();
        blur.kernels(sigma, |kernel| kernels.push(*kernel));
        kernels
    }

    /// A pixel spread by `kernels`, one after another, `reach` each way.
    fn spread(kernels: &[BlurKernel], reach: usize) -> Vec<f64> {
        let mut line = vec![0.; 2 * reach + 1];
        line[reach] = 1.;
        for kernel in kernels {
            let mut next = vec![0.; line.len()];
            for (at, next) in next.iter_mut().enumerate() {
                for tap in -(kernel.taps as i64)..=kernel.taps as i64 {
                    let near = at as i64 + tap * i64::from(kernel.spacing);
                    if let Some(pixel) = usize::try_from(near).ok().and_then(|near| line.get(near))
                    {
                        *next += pixel * f64::from(kernel.weights[tap.unsigned_abs() as usize]);
                    }
                }
            }
            line = next;
        }
        line
    }

    #[test]
    fn a_blurs_gaussian_is_weighted_out_to_three_deviations_and_none_if_it_is_slight() {
        let blur = Blur::default();
        let [gaussian] = kernels(&blur, 1.5)[..] else {
            panic!()
        };
        assert_eq!((gaussian.taps, gaussian.spacing), (5, 1));
        let weight = |at: f32| (-(at * at) / 4.5).exp();
        let sum: f32 = (-5..=5).map(|at| weight(at as f32)).sum();
        for at in 0..=5 {
            let expected = weight(at as f32) / sum;
            assert!((gaussian.weights[at] - expected).abs() < 1e-7, "{at}");
        }
        assert!(gaussian.weights[6..].iter().all(|weight| *weight == 0.));
        assert!(kernels(&blur, 0.0316).is_empty());
        assert_eq!(kernels(&blur, 0.0317).len(), 1);
        assert_eq!(kernels(&blur, 21.3)[0].taps, 64);
    }

    #[test]
    fn a_wide_blurs_gaussian_is_a_box_then_taps_as_far_apart_as_it_is_wide() {
        for sigma in [21.4_f32, 30., 100., 850.] {
            let kernels = kernels(&Blur::default(), sigma);
            let [boxed, gaussian] = kernels[..] else {
                panic!("{sigma}: {kernels:?}")
            };
            let spacing = gaussian.spacing;
            assert!(spacing % 2 == 1 && spacing > 1, "{sigma}: {spacing}");
            assert_eq!((boxed.taps, boxed.spacing), (spacing / 2, 1));
            assert!(gaussian.taps <= BLUR_TAPS as u32);
            let reach = (spacing / 2 + gaussian.taps * spacing) as usize;
            assert!(
                reach as f32 <= 3. * sigma + spacing as f32,
                "{sigma}: {reach}"
            );
            let line = spread(&kernels, reach + 1);
            let mass: f64 = line.iter().sum();
            let variance: f64 = (line.iter().enumerate())
                .map(|(at, pixel)| pixel * (at as f64 - (reach + 1) as f64).powi(2))
                .sum();
            // As a Gaussian's, cut at three deviations: 1 - 6φ(3) / (2Φ(3) - 1)
            // of its deviation squared.
            let cut = f64::from(sigma).powi(2) * 0.973_34;
            assert!((mass - 1.).abs() < 1e-5, "{sigma}: {mass}");
            assert!((variance / cut - 1.).abs() < 0.01, "{sigma}: {variance}");
            assert_eq!((line[0], line[2 * reach + 2]), (0., 0.));
        }
    }

    #[test]
    fn a_blurs_passes_are_binomial_weights_up_to_sixty_four_at_a_time() {
        let passes = |passes: u8| {
            kernels(
                &Blur {
                    sigma: [0.; 2],
                    passes,
                },
                0.,
            )
        };
        assert!(passes(0).is_empty());
        let [one] = passes(1)[..] else { panic!() };
        assert_eq!((one.taps, &one.weights[..3]), (1, &[0.5, 0.25, 0.][..]));
        let [two] = passes(2)[..] else { panic!() };
        assert_eq!(&two.weights[..4], &[0.375, 0.25, 0.0625, 0.]);
        let many = passes(127);
        assert_eq!(
            many.iter().map(|kernel| kernel.taps).collect::<Vec<_>>(),
            [64, 63]
        );
        // As many passes of [1 2 1] / 4 one after another.
        let line = spread(&many, 127);
        let mut passed = vec![0.; 255];
        passed[127] = 1.;
        for _ in 0..127 {
            passed = (0..255_usize)
                .map(|at| {
                    let near =
                        |at: Option<usize>| at.and_then(|at| passed.get(at)).copied().unwrap_or(0.);
                    (near(at.checked_sub(1)) + 2. * passed[at] + near(Some(at + 1))) / 4.
                })
                .collect();
        }
        for (at, (pixel, passed)) in line.iter().zip(&passed).enumerate() {
            assert!((pixel - passed).abs() < 1e-6, "{at}: {pixel}, not {passed}");
        }
    }

    #[test]
    fn a_blurs_gaussian_comes_before_its_passes() {
        let blur = Blur {
            sigma: [2., 0.],
            passes: 3,
        };
        let kernels = kernels(&blur, 2.);
        assert_eq!(
            kernels.iter().map(|kernel| kernel.taps).collect::<Vec<_>>(),
            [6, 3]
        );
    }

    /// A backdrop of `bounds`, its corners rounded by 10, within `mask`,
    /// asking for what's behind the window to be done `behind`, faded to
    /// `opacity`, at twice the window's pixels.
    fn behind(
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
        behind: Behind,
        opacity: f32,
    ) -> Backdrop {
        let style = BackdropStyle {
            behind,
            ..Default::default()
        };
        let mask = ContentMask { bounds: mask };
        Backdrop::new(
            bounds,
            Corners::all(crate::px(10.)),
            0.6,
            style,
            mask,
            opacity,
            2.,
        )
    }

    fn at(left: f32, top: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(
            point(crate::px(left), crate::px(top)),
            crate::size(crate::px(width), crate::px(height)),
        )
    }

    #[test]
    fn backdrops_that_ask_blur_whats_behind_the_window_or_glass_it_as_far_as_they_show() {
        let window = at(0., 0., 400., 300.);
        let panel = at(20., 30., 100., 50.);
        let glass = at(200., 100., 80., 40.);
        let mut scene = Scene::default();
        scene.backdrops = vec![
            behind(panel, window, Behind::Blurred, 1.),
            // Not asking, or faded out.
            behind(panel, window, Behind::Sharp, 1.),
            behind(panel, window, Behind::Blurred, 0.),
            behind(glass, window, Behind::Glass, 0.),
            // Clipped on its left and bottom, its corners there square,
            // and on its top and right.
            behind(panel, at(50., 0., 400., 60.), Behind::Blurred, 0.5),
            behind(panel, at(0., 40., 100., 400.), Behind::Blurred, 1.),
            // Clipped away.
            behind(panel, at(200., 0., 10., 10.), Behind::Blurred, 1.),
            behind(glass, window, Behind::Glass, 0.8),
        ];
        let px = crate::px;
        assert_eq!(
            scene.behind_regions(2.),
            [
                BehindRegion {
                    bounds: panel,
                    corner_radii: Corners::all(px(10.)),
                    corner_smoothing: 0.6,
                    opacity: 1.,
                    behind: Behind::Blurred,
                },
                BehindRegion {
                    bounds: at(50., 30., 70., 30.),
                    corner_radii: Corners {
                        top_left: px(0.),
                        top_right: px(10.),
                        bottom_right: px(0.),
                        bottom_left: px(0.),
                    },
                    corner_smoothing: 0.6,
                    opacity: 0.5,
                    behind: Behind::Blurred,
                },
                BehindRegion {
                    bounds: at(20., 40., 80., 40.),
                    corner_radii: Corners {
                        top_left: px(0.),
                        top_right: px(0.),
                        bottom_right: px(0.),
                        bottom_left: px(10.),
                    },
                    corner_smoothing: 0.6,
                    opacity: 1.,
                    behind: Behind::Blurred,
                },
                BehindRegion {
                    bounds: glass,
                    corner_radii: Corners::all(px(10.)),
                    corner_smoothing: 0.6,
                    opacity: 0.8,
                    behind: Behind::Glass,
                },
            ]
        );
    }

    #[test]
    fn a_backdrop_keeps_what_it_asks_done_behind_the_window() {
        let window = at(0., 0., 400., 300.);
        for each in [Behind::Sharp, Behind::Blurred, Behind::Glass] {
            assert_eq!(behind(window, window, each, 1.).behind(), each);
        }
    }

    fn region(bounds: Bounds<Pixels>, corner_radii: Corners<Pixels>) -> BehindRegion {
        BehindRegion {
            bounds,
            corner_radii,
            corner_smoothing: 0.,
            opacity: 1.,
            behind: Behind::Blurred,
        }
    }

    #[test]
    fn a_region_is_rects_stepping_round_its_corners() {
        let px = crate::px;
        let square = region(at(10., 20., 30., 20.), Corners::default());
        assert_eq!(square.rects(2.), [[20, 40, 60, 40]]);
        // Rounded by 4 at the top left: four rows each starting where the
        // circle through its middle does, then the rest.
        let corner = Corners {
            top_left: px(4.),
            ..Default::default()
        };
        assert_eq!(
            region(at(10., 20., 30., 20.), corner).rects(1.),
            [
                [12, 20, 28, 1],
                [11, 21, 29, 1],
                [10, 22, 30, 1],
                [10, 23, 30, 1],
                [10, 24, 30, 16],
            ]
        );
        // Every corner rounded, at most by half its shorter side: rows
        // down it without a gap or overlap, as wide at the middle as it
        // is, and about as much of it as a rounded rectangle covers.
        for (radius, scale, tall) in [
            (8., 1., 48.),
            (8., 1.5, 48.),
            (40., 1., 48.),
            (40., 1., 47.),
        ] {
            let round = region(at(5., 5., 64., tall), Corners::all(px(radius)));
            let rects = round.rects(scale);
            let (width, height) = (64. * scale, tall * scale);
            let mut y = (5. * scale).round() as i32;
            for [_, top, _, tall] in &rects {
                assert_eq!(*top, y, "{radius} at {scale}, {tall} tall");
                y += tall;
            }
            assert_eq!(y, ((5. + tall) * scale).round() as i32);
            let widest = rects.iter().map(|rect| rect[2]).max().unwrap();
            assert_eq!(widest, width as i32);
            let area: i32 = rects.iter().map(|rect| rect[2] * rect[3]).sum();
            let r = (radius * scale).min(height / 2.);
            let expected = width * height - (4. - std::f32::consts::PI) * r * r;
            assert!(
                (area as f32 - expected).abs() <= 2. * r,
                "{radius} at {scale}, {tall} tall: {area}, not about {expected}"
            );
        }
        // Nothing of nothing.
        assert!(region(at(10., 10., 0., 5.), corner).rects(1.).is_empty());
    }

    #[test]
    fn kwin_blurs_regions_at_least_half_opaque_those_under_glass_too() {
        let faded = |bounds, opacity| BehindRegion {
            opacity,
            ..region(bounds, Corners::default())
        };
        let glass = BehindRegion {
            behind: Behind::Glass,
            ..faded(at(60., 0., 10., 10.), 1.)
        };
        let regions = [
            faded(at(0., 0., 10., 10.), 1.),
            faded(at(20., 0., 10., 10.), 0.49),
            faded(at(40., 0., 10., 10.), 0.5),
            // It has no glass.
            glass,
        ];
        assert_eq!(
            BehindRegion::kwin_rects(&regions, 2.),
            [[0, 0, 20, 20], [80, 0, 20, 20], [120, 0, 20, 20]]
        );
    }
}
