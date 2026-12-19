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
                if let Some(pixel) = usize::try_from(near).ok().and_then(|near| line.get(near)) {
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
fn behind(bounds: Bounds<Pixels>, mask: Bounds<Pixels>, behind: Behind, opacity: f32) -> Backdrop {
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
