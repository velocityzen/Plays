use gpui::point;

use super::*;

const HD: (u32, u32) = (1920, 1080);

fn framing(orientation: Orientation, aspect: Option<Ratio>, crop: Option<Ratio>) -> Framing {
    let adjustments = Adjustments {
        orientation,
        aspect,
        crop,
        projection: None,
        colors: None,
    };
    Framing::new(HD, Orientation::UPRIGHT, &adjustments).unwrap()
}

fn close(a: ContentTransform, b: ContentTransform) -> bool {
    let all = |t: ContentTransform| [t.origin, t.across, t.down].concat();
    all(a).iter().zip(all(b)).all(|(a, b)| (a - b).abs() < 1e-6)
}

fn sample(t: ContentTransform, (u, v): (f32, f32)) -> (f32, f32) {
    (
        t.origin[0] + u * t.across[0] + v * t.down[0],
        t.origin[1] + u * t.across[1] + v * t.down[1],
    )
}

#[test]
fn shows_the_picture_as_it_is_by_default() {
    let plain = framing(Orientation::UPRIGHT, None, None);
    assert_eq!(plain.size, (1920.0, 1080.0));
    assert!(close(plain.content(), ContentTransform::IDENTITY));
    assert_eq!(
        Framing::new((0, 10), Orientation::UPRIGHT, &Adjustments::default()),
        None
    );
}

#[test]
fn turns_and_mirrors() {
    // A quarter turn clockwise: the top left corner shows the bottom
    // left of the picture, and going right goes up it.
    let turned = framing(Orientation::new(1, false), None, None);
    assert_eq!(turned.size, (1080.0, 1920.0));
    let expected = ContentTransform {
        origin: [0.0, 1.0],
        across: [0.0, -1.0],
        down: [1.0, 0.0],
    };
    assert!(close(turned.content(), expected));
    let mirrored = framing(Orientation::UPRIGHT.flipped_horizontally(), None, None);
    let expected = ContentTransform {
        origin: [1.0, 0.0],
        across: [-1.0, 0.0],
        down: [0.0, 1.0],
    };
    assert!(close(mirrored.content(), expected));
    // The viewer's turn comes after the file's.
    let phone = Framing::new(
        HD,
        Orientation::new(1, false),
        &Adjustments {
            orientation: Orientation::new(1, false),
            ..Adjustments::default()
        },
    )
    .unwrap();
    assert_eq!(phone.size, (1920.0, 1080.0));
    assert!(close(
        phone.content(),
        framing(Orientation::new(2, false), None, None).content()
    ));
}

#[test]
fn changes_the_aspect_ratio_before_turning() {
    let square = Some(ASPECT_RATIOS[0]);
    assert_eq!(
        framing(Orientation::UPRIGHT, square, None).size,
        (1080.0, 1080.0)
    );
    let wide = Some(ASPECT_RATIOS[5]);
    let turned = framing(Orientation::new(1, false), wide, None);
    assert!((turned.size.0 - 1080.0).abs() < 0.01);
    assert!((turned.size.1 - 1080.0 * 2.35).abs() < 0.01);
    // Squeezing samples all of the picture still.
    assert!(close(
        turned.content(),
        framing(Orientation::new(1, false), None, None).content()
    ));
}

#[test]
fn crops_the_middle_as_it_shows() {
    let square = framing(Orientation::UPRIGHT, None, Some(CROPS[1]));
    assert_eq!(square.size, (1080.0, 1080.0));
    let expected = ContentTransform {
        origin: [0.21875, 0.0],
        across: [0.5625, 0.0],
        down: [0.0, 1.0],
    };
    assert!(close(square.content(), expected));
    // Wider than the picture: the top and bottom go.
    let scope = framing(Orientation::UPRIGHT, None, Some(CROPS[5]));
    assert_eq!(scope.size.0, 1920.0);
    assert!((scope.size.1 - 1920.0 / 2.39).abs() < 0.01);
    // Turned on its side first: 1080 wide, so 16:9 keeps 1080x607.5 of
    // the 1920 tall picture, which is across the decoded one.
    let turned = framing(Orientation::new(1, false), None, Some(CROPS[3]));
    assert!((turned.size.0 - 1080.0).abs() < 0.01);
    assert!((turned.size.1 - 607.5).abs() < 0.01);
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
}

#[test]
fn bars_cut_keeps_the_middle_that_the_shots_picture_fills() {
    let bars = Some(BARS_CUT);
    assert_eq!(CROPS[0], BARS_CUT, "the first crop");
    // A 2.39:1 film in a 16:9 frame: 138 rows of bars above and below.
    let film = ActiveArea::new([0, 0, 138, 138], [1920, 1080]);
    let cut = framing(Orientation::UPRIGHT, None, bars).with_bars(film);
    assert!(near(cut.size, (1920.0, 804.0)), "{:?}", cut.size);
    let expected = ContentTransform {
        origin: [0.0, 138.0 / 1080.0],
        across: [1.0, 0.0],
        down: [0.0, 804.0 / 1080.0],
    };
    assert!(close(cut.content(), expected));
    // Turned on its side, the bars are at its left and right.
    let turned = framing(Orientation::new(1, false), None, bars).with_bars(film);
    assert!(near(turned.size, (804.0, 1920.0)), "{:?}", turned.size);
    // Bars on every side go on every side.
    let boxed = ActiveArea::new([240, 240, 60, 60], [1920, 1080]);
    let cut = framing(Orientation::UPRIGHT, None, bars).with_bars(boxed);
    assert!(near(cut.size, (1440.0, 960.0)), "{:?}", cut.size);
    // At another aspect ratio, the same part is cut.
    let square = Some(ASPECT_RATIOS[0]);
    let cut = framing(Orientation::UPRIGHT, square, bars).with_bars(film);
    assert!(near(cut.size, (1080.0, 804.0)), "{:?}", cut.size);
}

#[test]
fn without_bars_or_cutting_them_the_picture_is_as_it_was() {
    let film = ActiveArea::new([0, 0, 138, 138], [1920, 1080]);
    // Till a shot's bars are known, and for a shot without, it's whole.
    let whole = framing(Orientation::UPRIGHT, None, Some(BARS_CUT));
    assert_eq!(whole.size, (1920.0, 1080.0));
    assert!(close(whole.content(), ContentTransform::IDENTITY));
    assert_eq!(whole.with_bars(None), whole);
    // Other crops, and none, leave the bars.
    for crop in [None, Some(CROPS[1]), Some(CROPS[5])] {
        let framed = framing(Orientation::UPRIGHT, None, crop);
        assert_eq!(framed.with_bars(film), framed, "{crop:?}");
    }
}

/// A bitmap placed on the shown picture lands where the picture shows
/// the part of it the bitmap covers.
#[test]
fn places_bitmaps_where_the_picture_shows_them() {
    let rect = [0.1, 0.7, 0.5, 0.2];
    for i in 0..8 {
        let orientation = Orientation::new(i % 4, i >= 4);
        for crop in [None, Some(CROPS[0]), Some(CROPS[4])] {
            let framing = framing(orientation, None, crop);
            let ([x, y, w, h], bitmap) = framing.place(rect);
            // The corners of where it's placed sample the corners of the
            // rect, and the bitmap's own sampling turns the same way.
            let picture = framing.content();
            for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let (px, py) = sample(picture, (x + u * w, y + v * h));
                let (bx, by) = sample(bitmap, (u, v));
                assert!((px - (rect[0] + bx * rect[2])).abs() < 1e-5, "{i} {crop:?}");
                assert!((py - (rect[1] + by * rect[3])).abs() < 1e-5, "{i} {crop:?}");
            }
        }
    }
}

#[test]
fn fits_or_covers() {
    let block = Bounds {
        origin: point(px(10.), px(20.)),
        size: size(px(400.), px(400.)),
    };
    let contain = fit(block, (1920.0, 1080.0), false);
    assert_eq!(contain.size, size(px(400.), px(225.)));
    assert_eq!(contain.origin, point(px(10.), px(107.5)));
    let cover = fit(block, (1920.0, 1080.0), true);
    assert_eq!(cover.size.height, px(400.));
    assert!((f32::from(cover.size.width) - 711.11).abs() < 0.01);
    assert_eq!(fit(block, (0.0, 0.0), false), block);
}

#[test]
fn a_block_sized_for_its_picture_in_whole_pixels_is_filled() {
    let picture = (1920.0, 1080.0);
    let in_block = |width: f32, height: f32, cover: bool| {
        let block = Bounds {
            origin: point(px(10.), px(20.)),
            size: size(px(width), px(height)),
        };
        (fit(block, picture, cover), block)
    };
    // 853 1/3 wide it would be, and 480 tall.
    for (width, height) in [(853., 480.), (854., 480.), (853., 479.5)] {
        for cover in [false, true] {
            let (shown, block) = in_block(width, height, cover);
            assert_eq!(shown, block, "{width} by {height}");
        }
    }
    // Bars there's room for show.
    let (shown, block) = in_block(853., 490., false);
    assert!(shown.size.height < block.size.height - px(9.));
}

#[test]
fn goes_round_the_ratios_either_way_through_none() {
    let next = |ratio| step_ratio(ratio, &CROPS, false);
    let back = |ratio| step_ratio(ratio, &CROPS, true);
    assert_eq!(next(None), Some(CROPS[0]));
    assert_eq!(next(Some(CROPS[0])), Some(CROPS[1]));
    assert_eq!(next(Some(CROPS[5])), None);
    assert_eq!(back(None), Some(CROPS[5]));
    assert_eq!(back(Some(CROPS[1])), Some(CROPS[0]));
    assert_eq!(back(Some(CROPS[0])), None);
    // One not among them is taken as none.
    let odd = ratio("5:4", 1.25);
    assert_eq!(next(Some(odd)), Some(CROPS[0]));
    assert_eq!(ratio_place(Some(odd), &CROPS), 0);
    assert_eq!(ratio_place(Some(CROPS[2]), &CROPS), 3);
}

#[test]
fn knows_what_it_keeps_of_the_turned_picture() {
    let wide = ratio("2.39:1", 2.39);
    let square = ratio("1:1", 1.0);
    assert_eq!(framing(Orientation::UPRIGHT, None, None).kept(), (1.0, 1.0));
    let (across, down) = framing(Orientation::UPRIGHT, None, Some(wide)).kept();
    assert!(across == 1.0 && (down - 16.0 / 9.0 / 2.39).abs() < 1e-6);
    // Turned, it's 1080 across and 1920 down.
    let (across, down) = framing(Orientation::new(1, false), None, Some(square)).kept();
    assert!(across == 1.0 && (down - 1080.0 / 1920.0).abs() < 1e-6);
}

#[test]
fn knows_the_decoded_size_from_what_shows_of_it() {
    let shown = |width: f32, height: f32| Bounds {
        origin: point(px(10.), px(20.)),
        size: size(px(width), px(height)),
    };
    let plain = framing(Orientation::UPRIGHT, None, None);
    assert_eq!(plain.decoded(shown(960.0, 540.0)), (960.0, 540.0));
    // Turned, its width shows down the screen.
    let turned = framing(Orientation::new(1, false), None, None);
    assert_eq!(turned.decoded(shown(540.0, 960.0)), (960.0, 540.0));
    // Cropped to a square, the middle of it shows.
    let square = ratio("1:1", 1.0);
    let cropped = framing(Orientation::UPRIGHT, None, Some(square));
    assert_eq!(cropped.decoded(shown(540.0, 540.0)), (960.0, 540.0));
    let both = framing(Orientation::new(1, false), None, Some(square));
    assert_eq!(both.decoded(shown(540.0, 540.0)), (960.0, 540.0));
}

#[test]
fn subtitles_are_framed_as_the_picture_is() {
    let framing = framing(Orientation::new(1, true), None, Some(CROPS[0]));
    let framed: &dyn subtitles::render::Framing = &framing;
    let bounds = Bounds {
        origin: point(px(10.), px(20.)),
        size: size(px(640.), px(360.)),
    };
    for cover in [false, true] {
        assert_eq!(framed.fit(bounds, cover), framing.fit(bounds, cover));
    }
    assert_eq!(framed.decoded(bounds), framing.decoded(bounds));
    let rect = [0.1, 0.2, 0.3, 0.4];
    let (placed, sampling) = framed.place(rect);
    let (expected, expected_sampling) = framing.place(rect);
    assert_eq!(placed, expected);
    assert!(close(sampling, expected_sampling));
}

#[test]
fn subtitles_know_how_many_pixels_the_decoded_picture_has() {
    // Before it's turned.
    let turned = framing(Orientation::new(1, false), None, None);
    assert_eq!(
        subtitles::render::Framing::pixels(&turned),
        Some((1920.0, 1080.0))
    );
}

#[test]
fn subtitles_know_how_its_pictures_are_encoded() {
    use subtitles::{Matrix, YCbCr};
    let plain = framing(Orientation::UPRIGHT, None, None);
    assert_eq!(subtitles::render::Framing::ycbcr(&plain), None);
    let hd = YCbCr {
        matrix: Matrix::Bt709,
        full_range: false,
    };
    let encoded = plain.with_ycbcr(Some(hd));
    assert_eq!(subtitles::render::Framing::ycbcr(&encoded), Some(hd));
    assert_eq!(encoded.size, plain.size);
}

/// What a file with a picture of the whole sphere says.
fn whole_sphere() -> Immersive {
    Immersive {
        spherical: Some(ffmpeg_safe::Spherical {
            projection: ffmpeg_safe::SphericalProjection::Equirectangular {
                covers: [0., 0., 1., 1.],
            },
            turned: [0.; 3],
        }),
        stereo: None,
    }
}

/// The framing of a `size` frame of a file that says `file`, as its viewer
/// adjusted it.
fn around(size: (u32, u32), file: &Immersive, adjustments: &Adjustments) -> Framing {
    Framing::new(size, Orientation::UPRIGHT, adjustments)
        .unwrap()
        .with_sphere(file, Orientation::UPRIGHT, adjustments)
}

#[test]
fn a_view_into_a_sphere_fills_its_block_in_any_shape() {
    let plain = Adjustments::default();
    let framing = around((4096, 2048), &whole_sphere(), &plain);
    assert!(framing.is_sphere());
    assert_eq!(framing.projection(), Projection::Full);
    // Its window is as high as the picture, and wide.
    assert_eq!(framing.size.1, 2048.);
    assert!((framing.size.0 / framing.size.1 - 16. / 9.).abs() < 1e-3);
    let tall = Bounds::new(point(px(5.), px(7.)), size(px(200.), px(900.)));
    for cover in [false, true] {
        assert_eq!(framing.fit(tall, cover), tall);
    }
    let shown = framing.seen(Facing::default(), &Zoom::default(), (200., 900.));
    assert!(shown.is_sphere());
    // Subtitles lie on the view, upright and whole.
    let (placed, _) = framing.place([0.1, 0.2, 0.3, 0.4]);
    for (at, expected) in placed.into_iter().zip([0.1, 0.2, 0.3, 0.4]) {
        assert!((at - expected).abs() < 1e-6, "{placed:?}");
    }
    assert_eq!(framing.decoded(tall), (200., 900.));
    // Laid flat, it's the whole picture again.
    let flat = framing.flat();
    assert_eq!(flat.size, (4096., 2048.));
    assert!(!flat.is_sphere());
    let shown = flat.seen(Facing::default(), &Zoom::default(), (200., 900.));
    assert!(!shown.is_sphere());
    assert!(close(shown.part, ContentTransform::IDENTITY));
}

#[test]
fn the_user_says_whether_a_picture_covers_a_sphere() {
    let says = |projection| Adjustments {
        projection,
        ..Adjustments::default()
    };
    let flat = around((4096, 2048), &whole_sphere(), &says(Some(Projection::Flat)));
    assert!(!flat.is_sphere());
    assert_eq!(flat.size, (4096., 2048.));
    let unnamed = Immersive::default();
    assert!(!around((4096, 2048), &unnamed, &says(None)).is_sphere());
    let half = says(Some(Projection::Half));
    let half = around((2048, 2048), &unnamed, &half);
    assert_eq!(half.projection(), Projection::Half);
    // A turn of the head there and back, and none where it's flat.
    let area = (1600., 900.);
    let zoom = Zoom::default();
    let turned = half.moved(Facing::default(), (-100., 0.), &zoom, area);
    assert!(turned.yaw > 5. && turned.pitch.abs() < 1e-3, "{turned:?}");
    let back = half.moved(turned, (100., 0.), &zoom, area);
    assert!(back.yaw.abs() < 1e-3, "{back:?}");
    assert_eq!(flat.moved(turned, (9., 9.), &zoom, area), Facing::default());
}

#[test]
fn one_eye_of_two_shows_and_a_turned_file_the_right_way_up() {
    // One above the other, the right eye's first.
    let file = Immersive {
        stereo: Some(ffmpeg_safe::Stereo::TopBottom { swapped: true }),
        ..whole_sphere()
    };
    let framing = around((4096, 4096), &file, &Adjustments::default());
    let expected = ContentTransform {
        origin: [0., 0.5],
        across: [1., 0.],
        down: [0., 0.5],
    };
    assert!(close(framing.content(), expected));
    assert_eq!(framing.content_size(), (4096., 2048.));
    // Stored a quarter turn off: its top is the frame's left.
    let stream = Orientation::new(1, false);
    let plain = Adjustments::default();
    let turned = Framing::new((2048, 4096), stream, &plain)
        .unwrap()
        .with_sphere(&whole_sphere(), stream, &plain);
    assert_eq!(turned.content_size(), (4096., 2048.));
    let part = turned.content();
    assert_eq!(sample(part, (0., 0.)), (0., 1.));
    assert_eq!(sample(part, (1., 0.)), (0., 0.));
}

#[test]
fn a_picture_of_a_view_has_all_the_detail_in_its_middle() {
    let framing = around((4096, 2048), &whole_sphere(), &Adjustments::default());
    let (once, twice) = (Zoom::default(), Zoom::default().at_scale(2.));
    let (width, height) = framing.view_size(&once, (160., 90.)).unwrap();
    // A sphere's 4096 pixels go round 360 degrees, and 100 degrees across
    // take about as many as a third of them.
    assert!((width - 1553.).abs() < 2., "{width}");
    assert!((width / height - 16. / 9.).abs() < 1e-3);
    let (half, _) = framing.view_size(&twice, (160., 90.)).unwrap();
    assert!((half - width / 2.).abs() < 1e-2);
    // Never smaller than it shows.
    assert_eq!(
        framing.view_size(&twice, (3200., 1800.)),
        Some((3200., 1800.))
    );
    assert_eq!(framing.flat().view_size(&once, (160., 90.)), None);
}
