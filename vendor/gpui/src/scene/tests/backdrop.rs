//! Plays: how far backdrops read what's under them, the levels they read
//! it from, and what the system does behind a see-through window under
//! them, as their regions.

use super::*;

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

/// A backdrop of `bounds`, within `mask`, as `style` says, at the window's
/// pixels.
fn styled(bounds: Bounds<Pixels>, mask: Bounds<Pixels>, style: BackdropStyle) -> Backdrop {
    let mask = ContentMask { bounds: mask };
    Backdrop::new(bounds, Corners::default(), 0., style, mask, 1., 1.)
}

/// A backdrop 100 pixels square as `style` says, shown whole.
fn reaching(style: BackdropStyle) -> f32 {
    let bounds = at(0., 0., 100., 100.);
    styled(bounds, bounds, style).reach().0
}

/// A backdrop reads as far around as its edge bends, and five and a half
/// texels of the coarsest level its blur reads, or of the last level where
/// it reads the colors around.
#[test]
fn a_backdrop_reaches_as_far_as_its_edge_bends_and_the_coarsest_level_it_reads() {
    let blurred = |blur: f32| BackdropStyle {
        blur: crate::px(blur),
        ..Default::default()
    };
    // Under 2 pixels, level 0, of 2 pixel texels; 8 pixels, level 2;
    // a little more, level 3; far more, the last, of 64 pixel texels.
    assert_eq!(reaching(blurred(0.)), 11.);
    assert_eq!(reaching(blurred(8.)), 44.);
    assert_eq!(reaching(blurred(9.)), 88.);
    assert_eq!(reaching(blurred(10_000.)), 352.);
    let around = [
        BackdropStyle {
            average: 0.5,
            ..Default::default()
        },
        BackdropStyle {
            glow: 0.5,
            ..Default::default()
        },
    ];
    for style in around {
        assert_eq!(reaching(style), 352.);
    }
    let bent = |refraction: f32| BackdropStyle {
        refraction: crate::px(refraction),
        ..blurred(8.)
    };
    assert_eq!(reaching(bent(10.)), 54.);
    // An edge that bends less than not at all reads no nearer.
    assert_eq!(reaching(bent(-10.)), 44.);
}

/// A batch of backdrops draws where they show, halos and all, with room for
/// how far their edges bend, and nowhere if none shows.
#[test]
fn a_batch_draws_where_its_backdrops_show_with_room_for_their_edges_or_nowhere() {
    let style = BackdropStyle {
        halo: crate::px(5.),
        refraction: crate::px(10.),
        ..Default::default()
    };
    let shown = styled(at(20., 20., 40., 40.), at(0., 0., 1000., 1000.), style);
    // Its halo past its mask is cut off.
    let cut = styled(at(100., 0., 50., 50.), at(100., 0., 1000., 1000.), style);
    let hidden = styled(at(500., 500., 50., 50.), at(0., 0., 10., 10.), style);
    let region = |backdrops: &[Backdrop]| {
        Backdrop::region(backdrops).map(|region| {
            let (origin, size) = (region.origin, region.size);
            [origin.x.0, origin.y.0, size.width.0, size.height.0]
        })
    };
    assert_eq!(
        region(std::slice::from_ref(&shown)),
        Some([5., 5., 70., 70.])
    );
    assert_eq!(region(&[shown, cut]), Some([5., -10., 160., 85.]));
    assert_eq!(region(&[hidden]), None);
    assert_eq!(region(&[]), None);
    let flat = BackdropStyle {
        refraction: crate::px(-10.),
        ..style
    };
    let unbent = styled(at(20., 20., 40., 40.), at(0., 0., 1000., 1000.), flat);
    assert_eq!(region(&[unbent]), Some([15., 15., 50., 50.]));
}

/// A level is made as far out around a batch as the levels after it read,
/// three of their texels each, and a texel of its own, in whole pixels,
/// within the viewport.
#[test]
fn a_level_reaches_as_far_out_as_the_levels_after_it_read_within_the_viewport() {
    let region = Bounds::new(
        point(ScaledPixels(500.5), ScaledPixels(500.)),
        Size::new(ScaledPixels(10.), ScaledPixels(10.)),
    );
    // The last level reads 3 of its 64 pixel texels and one more: 256.
    assert_eq!(
        backdrop_level_region(region, 5, 2000., 2000.),
        [244., 244., 523., 522.]
    );
    // The first, 3 texels of each level after it and one of its own: 380.
    assert_eq!(
        backdrop_level_region(region, 0, 2000., 2000.),
        [120., 120., 771., 770.]
    );
    // It stops at the viewport's edges.
    assert_eq!(
        backdrop_level_region(region, 5, 600., 700.),
        [244., 244., 356., 456.]
    );
    let corner = Bounds::new(
        point(ScaledPixels(10.), ScaledPixels(10.)),
        Size::new(ScaledPixels(10.), ScaledPixels(10.)),
    );
    assert_eq!(
        backdrop_level_region(corner, 5, 2000., 2000.),
        [0., 0., 276., 276.]
    );
}

/// Each level is the viewport halved once more, rounded up, and never
/// empty, however small the viewport.
#[test]
fn each_level_is_the_viewport_halved_once_more_rounded_up_and_never_empty() {
    let sizes: Vec<_> = (0..BACKDROP_LEVELS)
        .map(|level| backdrop_level_size(1920, 1081, level))
        .collect();
    assert_eq!(
        sizes,
        [
            (960, 541),
            (480, 271),
            (240, 136),
            (120, 68),
            (60, 34),
            (30, 17)
        ]
    );
    assert_eq!(backdrop_level_size(1, 1, BACKDROP_LEVELS - 1), (1, 1));
    assert_eq!(backdrop_level_size(0, 0, 0), (1, 1));
}
