use super::*;

/// A cover `width` by `height`, each texel `texel` at its column and row,
/// blue, green, red and alpha, as gpui keeps them.
pub(in crate::block) fn cover(
    width: u32,
    height: u32,
    texel: impl Fn(u32, u32) -> [u8; 4],
) -> RenderImage {
    let bytes = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| texel(x, y))
        .collect();
    let image = RgbaImage::from_raw(width, height, bytes).unwrap();
    RenderImage::new(vec![Frame::new(image)])
}

/// Its size, and each texel, row by row, its border and all.
fn all_texels(image: &RenderImage) -> ((u32, u32), Vec<[u8; 4]>) {
    let size = image.size(0);
    let size = (size.width.0 as u32, size.height.0 as u32);
    let texels = image.as_bytes(0).unwrap().as_chunks::<4>().0.to_vec();
    (size, texels)
}

/// The size of a background within its border, and each texel there, row
/// by row.
pub(super) fn texels(image: &RenderImage) -> ((u32, u32), Vec<[u8; 4]>) {
    let ((wide, tall), all) = all_texels(image);
    let (across, down) = (wide - 2 * BORDER, tall - 2 * BORDER);
    let texels = (BORDER..tall - BORDER)
        .flat_map(|y| (BORDER..wide - BORDER).map(move |x| (x, y)))
        .map(|(x, y)| all[(y * wide + x) as usize])
        .collect();
    ((across, down), texels)
}

/// `color`, blue, green and red, its difference from its brightness grown
/// by the background's saturation.
fn more_colorful(color: [u8; 3]) -> [f32; 3] {
    let color = color.map(f32::from);
    let brightness: f32 = color.iter().zip(LUMA).map(|(c, w)| c * w).sum();
    color.map(|c| (brightness + (c - brightness) * COVER_BACKGROUND_SATURATION).clamp(0., 255.))
}

#[test]
fn a_grey_cover_makes_a_background_of_its_grey() {
    let blurred = blur(&cover(300, 200, |_, _| [200, 200, 200, 255])).unwrap();
    let (size, texels) = texels(&blurred);
    assert_eq!(size, (96, 64), "96 on its long side");
    assert!(texels.iter().all(|&texel| texel == [200, 200, 200, 255]));
}

#[test]
fn a_cover_of_one_color_makes_a_background_more_colorful() {
    let color = [100, 120, 160];
    let blurred = blur(&cover(64, 64, |_, _| [100, 120, 160, 255])).unwrap();
    let expected = more_colorful(color);
    for texel in texels(&blurred).1 {
        for (channel, wanted) in texel.iter().zip(expected) {
            assert!(
                (f32::from(*channel) - wanted).abs() <= 1.,
                "{texel:?}, not {expected:?}"
            );
        }
        assert_eq!(texel[3], 255);
    }
    // Red is farther from blue than it was.
    assert!(expected[2] - expected[0] > 60.);
}

/// A cover of one color makes one color all over, however many of its
/// texels each of the background's reads: here 2 or 3 of its rows.
#[test]
fn a_cover_of_one_color_makes_one_color_all_over_however_much_each_texel_reads() {
    let blurred = blur(&cover(2, 193, |_, _| [51, 197, 236, 255])).unwrap();
    let (size, texels) = texels(&blurred);
    assert_eq!(size, (1, 96));
    assert!(texels.iter().all(|&texel| texel == texels[0]), "{texels:?}");
}

#[test]
fn a_colorful_cover_is_kept_within_what_a_texel_holds() {
    let blurred = blur(&cover(8, 8, |_, _| [0, 0, 255, 255])).unwrap();
    assert!(
        texels(&blurred)
            .1
            .iter()
            .all(|&texel| texel == [0, 0, 255, 255])
    );
}

/// Red on its left half and blue on its right blend into each other
/// across it, softly, with no edge between them, the same all the way
/// down.
#[test]
fn the_background_blends_one_half_of_the_cover_into_the_other() {
    let red_then_blue = cover(96, 96, |x, _| {
        if x < 48 {
            [0, 0, 255, 255]
        } else {
            [255, 0, 0, 255]
        }
    });
    let ((across, down), texels) = texels(&blur(&red_then_blue).unwrap());
    assert_eq!((across, down), (96, 96));
    let row = &texels[..across as usize];
    for y in 1..down as usize {
        assert_eq!(&texels[y * across as usize..][..across as usize], row);
    }
    let (first, last) = (row[0], row[row.len() - 1]);
    assert!(
        first[2] > 200 && first[0] < 55,
        "red at its left: {first:?}"
    );
    assert!(last[0] > 200 && last[2] < 55, "blue at its right: {last:?}");
    for middle in &row[47..49] {
        assert!(
            (40..216).contains(&middle[0]) && (40..216).contains(&middle[2]),
            "both in the middle: {middle:?}"
        );
    }
    for pair in row.windows(2) {
        let [left, right] = [pair[0], pair[1]];
        assert!(right[2] <= left[2] && right[0] >= left[0], "{pair:?}");
        assert!(left[2] - right[2] < 48, "no edge: {pair:?}");
    }
}

/// Red on its top half and blue below blend into each other down it, the
/// same all the way across.
#[test]
fn the_background_blends_the_top_of_the_cover_into_its_bottom() {
    let red_over_blue = cover(96, 96, |_, y| {
        if y < 48 {
            [0, 0, 255, 255]
        } else {
            [255, 0, 0, 255]
        }
    });
    let ((across, down), texels) = texels(&blur(&red_over_blue).unwrap());
    let column: Vec<[u8; 4]> = (0..down).map(|y| texels[(y * across) as usize]).collect();
    for (y, texel) in column.iter().enumerate() {
        let row = &texels[y * across as usize..][..across as usize];
        assert!(row.iter().all(|other| other == texel), "row {y}");
    }
    let (top, bottom) = (column[0], column[column.len() - 1]);
    assert!(top[2] > 200 && top[0] < 55, "red at its top: {top:?}");
    assert!(
        bottom[0] > 200 && bottom[2] < 55,
        "blue at its foot: {bottom:?}"
    );
    for middle in &column[47..49] {
        assert!(
            (40..216).contains(&middle[0]) && (40..216).contains(&middle[2]),
            "both in the middle: {middle:?}"
        );
    }
}

/// Where the cover is clear, so is the background, fading into it, and
/// what color its clear texels hold does not tint the rest. The cover is
/// larger than the background, so that each texel is the average of
/// several.
#[test]
fn where_the_cover_is_clear_so_is_its_background() {
    let grey_then_clear = cover(192, 192, |x, _| {
        if x < 96 {
            [100, 100, 100, 255]
        } else {
            [255, 255, 255, 0]
        }
    });
    let ((across, _), texels) = texels(&blur(&grey_then_clear).unwrap());
    let row = &texels[..across as usize];
    assert!(row[0][3] > 240, "{:?}", row[0]);
    assert!(row[row.len() - 1][3] < 15, "{:?}", row[row.len() - 1]);
    for middle in &row[47..49] {
        assert!((40..216).contains(&middle[3]), "fading: {middle:?}");
    }
    assert!(row.windows(2).all(|pair| pair[1][3] <= pair[0][3]));
    for texel in row.iter().filter(|texel| texel[3] > 8) {
        assert!(
            texel[..3].iter().all(|&c| c.abs_diff(100) <= 1),
            "grey: {texel:?}"
        );
    }
}

#[test]
fn a_clear_cover_makes_no_background() {
    assert!(blur(&cover(32, 32, |_, _| [90, 30, 200, 0])).is_none());
}

#[test]
fn a_cover_with_no_pixels_makes_no_background() {
    for (width, height) in [(0, 0), (0, 5), (5, 0)] {
        let empty = cover(width, height, |_, _| [0; 4]);
        assert!(blur(&empty).is_none(), "{width}×{height}");
    }
}

#[test]
fn a_background_has_as_many_texels_as_its_side_or_its_cover_in_its_shape() {
    assert_eq!(shrunk(1000, 1000), (96, 96));
    assert_eq!(shrunk(192, 128), (96, 64));
    assert_eq!(shrunk(128, 192), (64, 96));
    assert_eq!(shrunk(1001, 1000), (96, 96), "near enough square");
    assert_eq!(shrunk(20, 12), (20, 12), "no more than the cover has");
    assert_eq!(shrunk(4000, 10), (96, 1), "at least one");
    assert_eq!(shrunk(10, 4000), (1, 96));
    assert_eq!(shrunk(1, 1), (1, 1));
    let blurred = blur(&cover(4, 2, |x, _| [x as u8 * 60, 0, 0, 255])).unwrap();
    assert_eq!(texels(&blurred).0, (4, 2));
}

#[test]
fn a_large_cover_is_read_at_a_few_places_for_each_texel() {
    let places = span(0, 96, 9600);
    assert_eq!(places.len(), SAMPLES as usize);
    assert!(places.iter().all(|&place| place < 100), "{places:?}");
    assert!(
        places.windows(2).all(|pair| pair[0] < pair[1]),
        "{places:?}"
    );
    // In the middle of their parts: as far in from either end.
    assert_eq!(places[0], 99 - places[places.len() - 1], "{places:?}");
    let last = span(95, 96, 9600);
    assert!(last.iter().all(|&place| (9500..9600).contains(&place)));
    assert_eq!(span(5, 96, 96), [5], "each texel of a small one");
    assert_eq!((span(0, 2, 3), span(1, 2, 3)), (vec![0], vec![1, 2]));
}

#[test]
fn a_gaussians_weights_add_up_to_one_and_fall_from_its_middle() {
    for deviation in [0., 0.5, 3.84, 10.] {
        let kernel = gaussian(deviation);
        let total = kernel[0] + 2. * kernel[1..].iter().sum::<f32>();
        assert!((total - 1.).abs() < 1e-5, "{deviation}: {total}");
        assert!(kernel.windows(2).all(|pair| pair[1] <= pair[0]));
    }
    assert_eq!(gaussian(3.84).len(), 13, "out to three deviations");
    assert_eq!(gaussian(0.).len(), 2, "at least one texel");
}

/// Around the background, each texel is a copy of the one at the edge next
/// to it, the corners of the corners.
#[test]
fn a_backgrounds_border_copies_its_edge() {
    let corners = cover(4, 3, |x, y| [x as u8 * 60, y as u8 * 100, 30, 255]);
    let blurred = blur(&corners).unwrap();
    let ((wide, tall), all) = all_texels(&blurred);
    let ((across, down), inner) = texels(&blurred);
    assert_eq!((wide, tall), (across + 2 * BORDER, down + 2 * BORDER));
    let at = |x: u32, y: u32| all[(y * wide + x) as usize];
    let within = |x: u32, y: u32| inner[(y * across + x) as usize];
    for x in 0..across {
        assert_eq!(at(x + BORDER, 0), within(x, 0), "top");
        assert_eq!(at(x + BORDER, tall - 1), within(x, down - 1), "bottom");
    }
    for y in 0..down {
        assert_eq!(at(0, y + BORDER), within(0, y), "left");
        assert_eq!(at(wide - 1, y + BORDER), within(across - 1, y), "right");
    }
    assert_eq!(at(0, 0), within(0, 0));
    assert_eq!(at(wide - 1, tall - 1), within(across - 1, down - 1));
    assert_ne!(within(0, 0), within(across - 1, down - 1), "not all one");
}

/// Within its border, a background covers its block, centered; its border
/// lies past the block's edges, one texel wide all around.
#[test]
fn a_background_covers_its_block_with_its_border_outside() {
    let bounds = Bounds::new(point(px(10.), px(20.)), size(px(900.), px(400.)));
    let square = size(DevicePixels(98), DevicePixels(98));
    let drawn = drawn_at(bounds, square);
    let texel = drawn.size.width / 98.;
    assert!((texel - px(900. / 96.)).abs() < px(0.01), "{texel:?}");
    let within = drawn.dilate(-texel);
    assert!(
        (within.left() - bounds.left()).abs() < px(0.01),
        "{within:?}"
    );
    assert!(
        (within.right() - bounds.right()).abs() < px(0.01),
        "{within:?}"
    );
    assert!(within.top() < bounds.top() && within.bottom() > bounds.bottom());
    assert!((drawn.center() - bounds.center()).x.abs() < px(0.01));
    assert!((drawn.center() - bounds.center()).y.abs() < px(0.01));

    // A tall block, and a background wider than tall.
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(800.)));
    let wide = size(DevicePixels(98), DevicePixels(66));
    let drawn = drawn_at(bounds, wide);
    let texel = drawn.size.height / 66.;
    let within = drawn.dilate(-texel);
    assert!((within.top() - bounds.top()).abs() < px(0.01), "{within:?}");
    assert!((within.bottom() - bounds.bottom()).abs() < px(0.01));
    assert!(within.left() < bounds.left() && within.right() > bounds.right());
    assert!((drawn.size.width / drawn.size.height - 98. / 66.).abs() < 1e-4);
}

#[test]
fn a_cover_is_blurred_once_while_it_shows() {
    let shown = cover(16, 16, |_, _| [10, 200, 30, 255]);
    let mut background = CoverBackground::default();
    assert!(background.shown().is_none());
    assert!(background.follow(Some(&shown)).is_none(), "none before it");
    let made = background.shown().expect("blurred");
    assert!(background.follow(Some(&shown)).is_none());
    assert!(Arc::ptr_eq(&made, &background.shown().unwrap()), "kept");
}

#[test]
fn another_cover_or_none_lets_go_of_the_one_before() {
    let (first, second) = (
        cover(16, 16, |_, _| [10, 200, 30, 255]),
        cover(16, 16, |_, _| [200, 10, 30, 255]),
    );
    let mut background = CoverBackground::default();
    background.follow(Some(&first));
    let before = background.shown().unwrap();
    let gone = background.follow(Some(&second)).expect("let go of");
    assert!(Arc::ptr_eq(&gone, &before));
    let now = background.shown().unwrap();
    assert_ne!(now.id, before.id, "the second's");
    assert!(Arc::ptr_eq(&background.follow(None).unwrap(), &now));
    assert!(background.shown().is_none());
    assert!(background.follow(None).is_none(), "none to let go of");
}

#[test]
fn a_clear_cover_shows_none_and_leaves_none_to_let_go_of() {
    let (clear, shown) = (
        cover(16, 16, |_, _| [0; 4]),
        cover(16, 16, |_, _| [10, 200, 30, 255]),
    );
    let mut background = CoverBackground::default();
    assert!(background.follow(Some(&clear)).is_none());
    assert!(background.shown().is_none());
    assert!(background.follow(Some(&shown)).is_none());
    assert!(background.shown().is_some());
}

#[test]
fn taken_it_shows_none() {
    let shown = cover(16, 16, |_, _| [10, 200, 30, 255]);
    let mut background = CoverBackground::default();
    assert!(background.take().is_none());
    background.follow(Some(&shown));
    let made = background.shown().unwrap();
    assert!(Arc::ptr_eq(&background.take().unwrap(), &made));
    assert!(background.shown().is_none());
    assert!(background.take().is_none());
}
