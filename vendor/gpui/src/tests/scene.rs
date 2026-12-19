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
