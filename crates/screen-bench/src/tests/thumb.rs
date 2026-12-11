use super::*;

/// A BGRA picture `width`×`height`, each pixel as `color` says of it.
fn bgra(width: usize, height: usize, color: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            pixels.extend(color(x, y));
        }
    }
    pixels
}

fn whole(width: usize, height: usize) -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: width as f64,
        height: height as f64,
    }
}

#[test]
fn a_wider_room_puts_bars_left_and_right() {
    let fitted = Rect::fitted(whole(1600, 900), 4.0 / 3.0);
    assert_eq!(
        fitted,
        Rect {
            x: 200.0,
            y: 0.0,
            width: 1200.0,
            height: 900.0
        }
    );
}

#[test]
fn a_taller_room_puts_bars_above_and_below() {
    let fitted = Rect::fitted(whole(1600, 900), 2.0);
    assert_eq!(
        fitted,
        Rect {
            x: 0.0,
            y: 50.0,
            width: 1600.0,
            height: 800.0
        }
    );
}

#[test]
fn a_room_of_the_same_shape_is_filled() {
    let room = Rect {
        x: 10.0,
        y: 20.0,
        width: 1600.0,
        height: 900.0,
    };
    assert_eq!(Rect::fitted(room, 16.0 / 9.0), room);
}

#[test]
fn grey_weighs_green_twice() {
    for (color, grey) in [
        ([0, 255, 0, 255], 127),
        ([255, 0, 0, 255], 63),
        ([0, 0, 255, 255], 63),
        ([255, 255, 255, 255], 255),
    ] {
        let pixels = bgra(32, 18, |_, _| color);
        let thumb = Thumb::of_bgra(&pixels, 32 * 4, 32, 18, whole(32, 18)).unwrap();
        assert!(thumb.0.iter().all(|&cell| cell == grey), "{color:?}");
    }
}

#[test]
fn each_cell_is_its_own_part() {
    // White on the right half, black on the left.
    let pixels = bgra(
        320,
        180,
        |x, _| if x >= 160 { [255; 4] } else { [0, 0, 0, 255] },
    );
    let thumb = Thumb::of_bgra(&pixels, 320 * 4, 320, 180, whole(320, 180)).unwrap();
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let expected = if column >= COLUMNS / 2 { 255 } else { 0 };
            assert_eq!(thumb.0[row * COLUMNS + column], expected, "{row}, {column}");
        }
    }
}

#[test]
fn only_the_rect_is_shrunk() {
    // A grey square in black, with rows padded past the picture.
    let stride = 200 * 4 + 64;
    let mut pixels = vec![0; stride * 100];
    for y in 20..60 {
        for x in 50..130 {
            pixels[y * stride + x * 4..][..4].copy_from_slice(&[100, 100, 100, 255]);
        }
    }
    let rect = Rect {
        x: 50.0,
        y: 20.0,
        width: 80.0,
        height: 40.0,
    };
    let thumb = Thumb::of_bgra(&pixels, stride, 200, 100, rect).unwrap();
    assert!(thumb.0.iter().all(|&cell| cell == 100));
}

#[test]
fn a_picture_too_short_or_a_rect_outside_it_has_none() {
    let pixels = bgra(32, 18, |_, _| [9; 4]);
    assert_eq!(
        Thumb::of_bgra(&pixels[1..], 32 * 4, 32, 18, whole(32, 18)),
        None
    );
    assert_eq!(Thumb::of_bgra(&pixels, 31 * 4, 32, 18, whole(32, 18)), None);
    assert_eq!(Thumb::of_bgra(&pixels, 32 * 4, 32, 18, whole(33, 18)), None);
    let off = Rect {
        x: -1.0,
        ..whole(16, 9)
    };
    assert_eq!(Thumb::of_bgra(&pixels, 32 * 4, 32, 18, off), None);
    let empty = Rect {
        width: 0.0,
        ..whole(16, 9)
    };
    assert_eq!(Thumb::of_bgra(&pixels, 32 * 4, 32, 18, empty), None);
}

#[test]
fn a_grey_picture_shrinks_the_same() {
    let (width, height) = (COLUMNS * SAMPLES, ROWS * SAMPLES);
    let grey: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| ((x / SAMPLES) * 16 + y / SAMPLES) as u8))
        .collect();
    let thumb = Thumb::of_grey(&grey, width, width, height).unwrap();
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            assert_eq!(thumb.0[row * COLUMNS + column] as usize, column * 16 + row);
        }
    }
}

#[test]
fn a_grey_picture_too_short_or_empty_has_none() {
    let grey = vec![0; 64 * 36];
    assert_eq!(Thumb::of_grey(&grey[1..], 64, 64, 36), None);
    assert_eq!(Thumb::of_grey(&grey, 63, 64, 36), None);
    assert_eq!(Thumb::of_grey(&grey, 64, 0, 36), None);
    assert_eq!(Thumb::of_grey(&grey, 64, 64, 0), None);
}

#[test]
fn the_rows_compared_leave_out_the_top_and_bottom() {
    let mut cells = [0; CELLS];
    for (index, cell) in cells.iter_mut().enumerate() {
        *cell = (index / COLUMNS) as u8;
    }
    let compared = Thumb(cells);
    let compared = compared.compared();
    assert_eq!(compared.len(), COMPARED_CELLS);
    assert_eq!(compared.first(), Some(&2));
    assert_eq!(compared.last(), Some(&6));
}
