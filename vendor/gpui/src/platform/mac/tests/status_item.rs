use super::*;
use cocoa::base::BOOL;

/// The icon is black where it's covered, at two pixels a point, and marked
/// for the menu bar to color.
#[test]
fn an_icon_is_a_template_of_what_it_covers() {
    let side = STATUS_ICON_SIZE;
    let mask: Vec<u8> = (0..side * side).map(|at| (at % 251) as u8).collect();
    // SAFETY: an image of memory alone, which any thread can make.
    unsafe {
        let image = template_image(&mask).expect("an image");
        let template: BOOL = msg_send![*image, isTemplate];
        assert_eq!(template, YES);
        let points: NSSize = msg_send![*image, size];
        assert_eq!((points.width, points.height), (18., 18.));
        let drawn: id = msg_send![*image, representations];
        let bitmap: id = msg_send![drawn, firstObject];
        let pixels: *const u8 = msg_send![bitmap, bitmapData];
        let pixels = std::slice::from_raw_parts(pixels, side * side * 4);
        for (pixel, &covered) in pixels.chunks(4).zip(&mask) {
            assert_eq!(pixel, [0, 0, 0, covered]);
        }
    }
}

#[test]
fn a_mask_of_another_size_makes_no_icon() {
    // SAFETY: as above.
    unsafe {
        assert!(template_image(&[]).is_none());
        assert!(template_image(&vec![255; STATUS_ICON_SIZE]).is_none());
    }
}

const SOON: Duration = Duration::from_millis(20);

/// A click on the icon takes an app out of the Dock from the front: just
/// before its menu opens, or just after. It comes back once either way.
#[test]
fn a_click_on_the_icon_gives_the_front_back_to_the_app() {
    let now = Instant::now();
    let mut front = Front::default();
    assert!(!front.left(now), "its menu is yet to open");
    assert!(front.menu_opened(false, now + SOON));
    assert!(!front.left(now + SOON * 2), "once");

    let mut front = Front::default();
    assert!(!front.menu_opened(true, now), "it's in front");
    assert!(front.left(now + SOON));
    assert!(!front.left(now + SOON * 2), "once");
}

/// An app that was behind another stays there as its icon's menu opens, and
/// one that a click elsewhere takes from the front doesn't come back, its
/// menu open or not.
#[test]
fn an_app_left_for_another_stays_behind_it() {
    let now = Instant::now();
    let mut front = Front::default();
    assert!(!front.menu_opened(false, now), "never in front");
    assert!(!front.left(now));
    assert!(
        !front.menu_opened(false, now + CLICK),
        "left before the click"
    );
    assert!(
        !front.menu_opened(false, now + CLICK),
        "nor at the next one"
    );

    let mut front = Front::default();
    assert!(!front.menu_opened(true, now));
    assert!(!front.left(now + CLICK), "left after the click");
}
