//! Plays: how far blurs and shapes reach, the pixels they're drawn over,
//! how shapes are grown, and the kernels blurs are blurred by.

use super::*;

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
    Bounds::new(
        point(ScaledPixels(x), ScaledPixels(y)),
        Size {
            width: ScaledPixels(width),
            height: ScaledPixels(height),
        },
    )
}

/// A blur of `sigma`, maybe a shape `grown`, drawn over `bounds` within
/// `mask`.
fn layer(
    sigma: [f32; 2],
    grown: Option<[f32; 2]>,
    bounds: Bounds<ScaledPixels>,
    mask: Bounds<ScaledPixels>,
) -> BlurLayer {
    BlurLayer {
        order: 1,
        blur: Blur { sigma, passes: 0 },
        grown: grown.map(Grown),
        bounds,
        content_mask: ContentMask { bounds: mask },
        clip_shape: 0,
    }
}

/// A blur reaches three of its Gaussian's deviations, at as many pixels
/// to each of its own as it's scaled by, then as far as libass lets its
/// passes go: the passes themselves up to 3, then 4 up to 7, then 5.
#[test]
fn a_blur_reaches_three_deviations_then_as_far_as_libass_lets_its_passes() {
    let reach = |sigma, passes, scale| Blur { sigma, passes }.reach(scale);
    assert_eq!(reach([1.5, 0.], 0, 1.), [5, 0]);
    assert_eq!(reach([1.5, 0.], 0, 2.), [9, 0]);
    assert_eq!(reach([0.; 2], 3, 1.), [3, 3]);
    assert_eq!(reach([0.; 2], 4, 1.), [4, 4]);
    assert_eq!(reach([0.; 2], 7, 1.), [4, 4]);
    assert_eq!(reach([0.; 2], 8, 1.), [5, 5]);
    assert_eq!(reach([0.; 2], 255, 1.), [5, 5]);
}

/// A blur too wide reaches 1e6 pixels at most, and one of no width or
/// less none, but for its passes.
#[test]
fn a_blur_reaches_a_million_pixels_at_most_and_none_of_no_width() {
    let reach = |sigma| Blur { sigma, passes: 2 }.reach(1.);
    assert_eq!(reach([1e9, f32::INFINITY]), [1_000_002; 2]);
    assert_eq!(reach([-2., f32::NAN]), [2, 2]);
}

/// A blur's layer reaches as far as its shape's grown, then blurred, and
/// a blur's not grown at all.
#[test]
fn a_layer_reaches_as_far_as_its_shape_is_grown_then_blurred() {
    let all = rect(0., 0., 100., 100.);
    assert_eq!(layer([1., 0.], Some([3.5, 0.]), all, all).reach(), [7., 0.]);
    assert_eq!(layer([1., 0.], None, all, all).reach(), [3., 0.]);
}

/// A layer is blurred over the pixels its bounds cover, rounded out,
/// within the viewport, and laid over those within its content mask too.
#[test]
fn a_layer_is_blurred_over_its_pixels_rounded_out_and_laid_within_its_mask() {
    let viewport = Size {
        width: 8.,
        height: 30.,
    };
    let drawn = layer(
        [1., 1.],
        None,
        rect(-2.5, 1.2, 10.4, 20.),
        rect(0., 0., 5., 10.),
    );
    assert_eq!(drawn.region(viewport), Some([0., 1., 8., 22.]));
    assert_eq!(drawn.laid(viewport), Some([0., 1., 5., 10.]));
}

/// A layer past the viewport is blurred over no pixels, and one wholly
/// outside its content mask laid over none.
#[test]
fn a_layer_past_the_viewport_or_its_mask_has_no_pixels() {
    let viewport = Size {
        width: 8.,
        height: 30.,
    };
    let past = layer([1., 1.], None, rect(9., 0., 3., 3.), rect(0., 0., 30., 30.));
    assert_eq!((past.region(viewport), past.laid(viewport)), (None, None));
    let masked = layer([1., 1.], None, rect(0., 0., 3., 3.), rect(5., 5., 2., 2.));
    assert_eq!(masked.region(viewport), Some([0., 0., 3., 3.]));
    assert_eq!(masked.laid(viewport), None);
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
