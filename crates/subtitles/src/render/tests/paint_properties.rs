use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A rectangle with whole-pixel corners, so areas add up exactly; its
/// corners in any order, and empty sometimes.
#[hegel::composite]
fn rectangle(tc: &TestCase) -> Bounds<Pixels> {
    let corner = || f32::from(tc.draw(gs::integers::<i16>().min_value(-40).max_value(140)));
    let (x1, y1, x2, y2) = (corner(), corner(), corner(), corner());
    Bounds::from_corners(
        point(px(x1.min(x2)), px(y1.min(y2))),
        point(px(x1.max(x2)), px(y1.max(y2))),
    )
}

fn area(bounds: &Bounds<Pixels>) -> f32 {
    f32::from(bounds.size.width).max(0.0) * f32::from(bounds.size.height).max(0.0)
}

#[hegel::test]
fn what_shows_around_a_clip_is_the_rest_of_the_window(tc: TestCase) {
    let inner = tc.draw(rectangle());
    let outer = tc.draw(rectangle());
    assert_eq!(masks(inner, false, outer).collect::<Vec<_>>(), [inner]);
    let bands: Vec<_> = masks(inner, true, outer).collect();
    assert!(bands.len() <= 4);
    for (at, band) in bands.iter().enumerate() {
        assert!(area(band) > 0.0, "{band:?}");
        assert_eq!(band.intersect(&outer), *band, "within the window");
        assert_eq!(area(&band.intersect(&inner)), 0.0, "none within the clip");
        for other in &bands[at + 1..] {
            assert_eq!(area(&band.intersect(other)), 0.0, "{band:?} and {other:?}");
        }
    }
    let covered: f32 = bands.iter().map(area).sum();
    assert_eq!(covered, area(&outer) - area(&inner.intersect(&outer)));
}

/// Bitmaps anywhere on a picture anywhere, and a little past it, laid
/// out for any height the setting may have and with the controls
/// anywhere or not showing: those in the lower half come down no lower
/// than text at the bottom does, all as far as the lowest must, keeping
/// their places to each other and their sizes, and never go down; the
/// rest stay where they are.
#[hegel::test]
fn bitmaps_at_the_bottom_come_down_no_lower_than_text_together(tc: TestCase) {
    let at = || tc.draw(gs::floats::<f32>().min_value(-500.0).max_value(500.0));
    let side = || tc.draw(gs::floats::<f32>().min_value(1.0).max_value(2000.0));
    let ((left, top), (width, height)) = ((at(), at()), (side(), side()));
    let picture = bounds_of(left, top, left + width, top + height);
    // From a quarter of the picture before it to a quarter past it.
    let across = || left + width * tc.draw(gs::floats::<f32>().min_value(-0.25).max_value(1.25));
    let down = || top + height * tc.draw(gs::floats::<f32>().min_value(-0.25).max_value(1.25));
    let rects: Vec<Bounds<Pixels>> = (0..tc.draw(gs::integers::<usize>().max_value(4)))
        .map(|_| {
            let (x1, y1, x2, y2) = (across(), down(), across(), down());
            bounds_of(x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2))
        })
        .collect();
    let position = tc.draw(gs::floats::<f32>().min_value(-1.0).max_value(2.0));
    let controls = tc.draw(gs::optional(
        gs::floats::<f32>().min_value(-0.25).max_value(1.25),
    ));
    let controls = controls.map(|at| top + height * at);
    // What f32 rounds positions so far from 0 to, a few times over.
    let slack = 8.0 * f32::EPSILON * (top.abs() + 1.25 * height);
    let place = TextPlace {
        picture,
        framing: None,
        visible: picture,
        area: picture,
        controls_top: controls.map(px),
        as_shapes: false,
    };
    let style = SubtitleStyle {
        position,
        ..SubtitleStyle::default()
    }
    .clamped();
    let lowest = lowest(&place, &style, font_size(&place, &style));
    let risen = risen(rects.clone(), picture, lowest);
    assert_eq!(risen.len(), rects.len());
    let middle = f32::from(picture.center().y);
    let rises: Vec<f32> = (rects.iter().zip(&risen))
        .map(|(rect, risen)| {
            assert_eq!(rect.size, risen.size);
            assert_eq!(rect.origin.x, risen.origin.x);
            f32::from(rect.origin.y) - f32::from(risen.origin.y)
        })
        .collect();
    let low: Vec<usize> = (0..rects.len())
        .filter(|&at| f32::from(rects[at].center().y) > middle)
        .collect();
    for (at, rise) in rises.iter().enumerate() {
        assert!(*rise >= 0.0, "{rise}");
        if low.contains(&at) {
            assert!(
                f32::from(risen[at].bottom()) <= lowest + slack,
                "{:?} {lowest}",
                risen[at]
            );
            assert!((rise - rises[low[0]]).abs() <= slack, "together");
        } else {
            assert_eq!(*rise, 0.0, "{:?} isn't at the bottom", rects[at]);
        }
    }
    // As far as the lowest must, and no further.
    if let Some(&first) = low.first() {
        let reach = low
            .iter()
            .map(|&at| f32::from(rects[at].bottom()))
            .fold(f32::MIN, f32::max);
        assert!((rises[first] - (reach - lowest).max(0.0)).abs() <= slack);
    }
}

fn bounds_of(left: f32, top: f32, right: f32, bottom: f32) -> Bounds<Pixels> {
    Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)))
}
