//! Plays: what's painted within `Window::with_blur` drawn alone and
//! blurred, and within `Window::with_shape` drawn as one shape, grown and
//! cut out: how the scene keeps them, how far they reach, and the kernels
//! they're blurred by.

use super::{DrawOrder, PaintOperation, Scene};
use crate::{Bounds, ContentMask, ScaledPixels, Size, point};

impl Scene {
    /// What's inserted from now to `pop_blur` is drawn alone,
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

    /// What's inserted from now to `cut_shape` is drawn alone as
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

    /// `layer` begun, at a draw order of its own, and a shape's cut
    /// at the one after it; within another, as it is.
    pub(super) fn push_effect(&mut self, layer: BlurLayer) {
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

    /// What's inserted from now to `pop_blur` cuts out the shape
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

    /// The end of what `push_blur` blurs, or `push_shape` shapes. If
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

    /// What was inserted at `order` taken out, as it's all been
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
}

/// How what's painted within `Window::with_blur` is blurred, as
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

/// What `Window::with_blur` paints, drawn alone at its own draw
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

/// How far a shape (see `BlurLayer`) is grown, as Plays' raster
/// grows outlines: by an ellipse as many device pixels wide across and
/// down, each pixel the most of those within it, those just past its edge
/// as far as it reaches them; up to `GROWN_MOST` each way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grown(pub [f32; 2]);

/// How far a shape's grown in one pass at most, across and down,
/// in device pixels; one grown further is grown in passes each as far.
pub(crate) const GROW_REACH: f32 = 8.;

/// How far a shape's grown at most, across and down, in device
/// pixels.
pub(crate) const GROWN_MOST: f32 = 256.;

impl Grown {
    /// How many passes it's grown in, and by how much each: all of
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

    /// How many pixels past what's drawn it reaches across and down.
    pub(crate) fn reach(&self) -> [f32; 2] {
        let (passes, each) = self.passes();
        each.map(|by| passes as f32 * by.ceil())
    }
}

impl BlurLayer {
    /// How many pixels past what's drawn in it it reaches, across
    /// and down: as far as it's grown, then blurred.
    pub(crate) fn reach(&self) -> [f32; 2] {
        let grown = self.grown.map_or([0.; 2], |grown| grown.reach());
        let blurred = self.blur.reach(1.);
        [grown[0] + blurred[0] as f32, grown[1] + blurred[1] as f32]
    }

    /// The pixels it's blurred over, `bounds` rounded out, in a
    /// viewport `size` (left, top, right and bottom); none if it isn't in
    /// it.
    pub(crate) fn region(&self, size: Size<f32>) -> Option<[f32; 4]> {
        pixels_within(self.bounds, size)
    }

    /// The pixels it's laid over, within its content mask too.
    pub(crate) fn laid(&self, size: Size<f32>) -> Option<[f32; 4]> {
        pixels_within(self.bounds.intersect(&self.content_mask.bounds), size)
    }
}

/// The pixels `bounds` covers, rounded out, in a viewport `size`.
fn pixels_within(bounds: Bounds<ScaledPixels>, size: Size<f32>) -> Option<[f32; 4]> {
    let [left, top] = [bounds.left().0, bounds.top().0].map(|at| at.floor().max(0.));
    let right = bounds.right().0.ceil().min(size.width);
    let bottom = bounds.bottom().0.ceil().min(size.height);
    (right > left && bottom > top).then_some([left, top, right, bottom])
}

/// How many taps a blur's kernel has at most each way of its
/// middle.
pub const BLUR_TAPS: usize = 64;

/// The widest a blur's Gaussian is, its deviation in pixels: three
/// of them reach the 1e6 pixels `Blur::reach` reaches at most.
const BLUR_SIGMA_MOST: f32 = 1e6 / 3.;

/// A kernel a blur blurs by along one axis, each pixel the sum of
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
    /// Give `each` the kernels it blurs by, one after another, along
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

/// The blur being painted, where what's in it is drawn so far, how
/// many blurs within it are being painted, drawn as they are, whether it's
/// a shape being cut out, and from how deep within it what cuts out a
/// shape is being left out, if it is.
pub(super) struct Blurring {
    pub(super) layer: BlurLayer,
    pub(super) drawn: Option<Bounds<ScaledPixels>>,
    pub(super) within: usize,
    pub(super) cutting: bool,
    pub(super) dropping: Option<usize>,
}

#[cfg(test)]
#[path = "tests/blur.rs"]
mod tests;
