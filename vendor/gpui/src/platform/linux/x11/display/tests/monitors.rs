//! Plays: X11's displays, each a RandR monitor: which one is primary,
//! which one a window is on, and what each is named.

use super::*;
use crate::PlatformDisplay as _;

fn display(id: u32, name: Option<&str>, x: f32, width: f32, primary: bool) -> X11Display {
    X11Display {
        id: DisplayId(id),
        name: name.map(str::to_owned),
        bounds: Bounds::new(point(px(x), px(0.)), size(px(width), px(800.))),
        pixels: size(DevicePixels(width as i32), DevicePixels(800)),
        uuid: Uuid::nil(),
        primary,
    }
}

/// A window `width` wide and 100 high, from `x` across and 300 down.
fn window(x: f32, width: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(300.)), size(px(width), px(100.)))
}

/// Two monitors side by side, 1000 wide each, the second primary.
fn side_by_side() -> Vec<X11Display> {
    vec![
        display(1, Some("Left"), 0., 1000., false),
        display(2, Some("Right"), 1000., 1000., true),
    ]
}

fn id(display: Option<X11Display>) -> Option<u32> {
    display.map(|display| display.id.0)
}

/// The display a window `width` wide, from `x` across, is on.
fn on(displays: Vec<X11Display>, x: f32, width: f32) -> Option<u32> {
    id(X11Display::of(displays, window(x, width)))
}

/// A display says the pixels it has, whatever the scale, and its bounds are
/// them at the scale.
#[test]
fn a_display_says_its_pixels_and_has_its_bounds_at_the_scale() {
    for scale in [1., 1.5, 2.] {
        let (bounds, pixels) = X11Display::placed((-3840, 0), (3840, 2160), scale);
        assert_eq!(pixels, size(DevicePixels(3840), DevicePixels(2160)));
        let at_scale = Bounds::new(
            point(px(-3840. / scale), px(0.)),
            size(px(3840. / scale), px(2160. / scale)),
        );
        assert_eq!(bounds, at_scale);
        let display = X11Display {
            bounds,
            pixels,
            ..display(1, None, 0., 0., false)
        };
        assert_eq!(display.pixel_size(), Some(pixels), "at {scale}");
    }
}

/// The primary display is the primary monitor, or else the first, and
/// with no monitors there is none.
#[test]
fn the_primary_display_is_the_primary_monitor_or_else_the_first() {
    assert_eq!(id(X11Display::primary(side_by_side())), Some(2));
    let none_primary = vec![
        display(1, None, 0., 1000., false),
        display(2, None, 1000., 1000., false),
    ];
    assert_eq!(id(X11Display::primary(none_primary)), Some(1));
    assert_eq!(id(X11Display::primary(Vec::new())), None);
}

/// A window is on the display with its middle, its left side a display's
/// own and its right side the next one's.
#[test]
fn a_window_is_on_the_display_with_its_middle() {
    assert_eq!(on(side_by_side(), 1400., 200.), Some(2));
    assert_eq!(on(side_by_side(), 400., 1000.), Some(1));
    assert_eq!(on(side_by_side(), 500., 1000.), Some(2));
    assert_eq!(on(side_by_side(), -100., 200.), Some(1));
}

/// Two monitors one over the other, 800 high each.
fn stacked() -> Vec<X11Display> {
    let at = |id: u32, y: f32| X11Display {
        bounds: Bounds::new(point(px(0.), px(y)), size(px(1000.), px(800.))),
        ..display(id, None, 0., 1000., false)
    };
    vec![at(1, 0.), at(2, 800.)]
}

/// A window up or down is on the display with its middle too, its top a
/// display's own and its bottom the next one's.
#[test]
fn a_window_is_on_the_display_with_its_middle_up_or_down() {
    let on_stacked = |y: f32| {
        let window = Bounds::new(point(px(400.), px(y)), size(px(200.), px(200.)));
        id(X11Display::of(stacked(), window))
    };
    assert_eq!(on_stacked(500.), Some(1));
    assert_eq!(on_stacked(700.), Some(2));
    assert_eq!(on_stacked(1000.), Some(2));
}

/// A window with its middle on no display, as between two with a gap, is
/// on the one it covers most of.
#[test]
fn a_window_with_its_middle_on_none_is_on_the_one_it_covers_most() {
    let apart = || {
        vec![
            display(1, None, 0., 1000., false),
            display(2, None, 1200., 1000., false),
        ]
    };
    assert_eq!(on(apart(), 900., 350.), Some(1));
    assert_eq!(on(apart(), 950., 450.), Some(2));
}

/// A window on no display is on the first, and with no displays on none.
#[test]
fn a_window_on_no_display_is_on_the_first() {
    assert_eq!(on(side_by_side(), 5000., 200.), Some(1));
    assert_eq!(on(Vec::new(), 400., 200.), None);
}

/// A window on no display, up and to the left of both, is on the first,
/// not the one farthest from it; and so is one only touching a display's
/// side.
#[test]
fn a_window_off_every_display_or_touching_one_is_on_the_first() {
    let up_left = Bounds::new(point(px(-700.), px(-400.)), size(px(200.), px(100.)));
    assert_eq!(id(X11Display::of(side_by_side(), up_left)), Some(1));
    assert_eq!(
        on(side_by_side(), 2000., 200.),
        Some(1),
        "touching the second"
    );
}

/// An EDID of 128 bytes, with `descriptors` in its four descriptors'
/// places, each 18 bytes, and the rest left as nothing.
fn edid(descriptors: &[[u8; 18]]) -> Vec<u8> {
    let mut edid = vec![0xAA; 128];
    for (at, descriptor) in descriptors.iter().enumerate() {
        edid[54 + 18 * at..72 + 18 * at].copy_from_slice(descriptor);
    }
    edid
}

/// A display descriptor tagged `tag`, with `text` in its 13 bytes.
fn descriptor(tag: u8, text: &[u8; 13]) -> [u8; 18] {
    let mut descriptor = [0; 18];
    descriptor[3] = tag;
    descriptor[5..].copy_from_slice(text);
    descriptor
}

/// An EDID names its display by the text of its product name descriptor,
/// wherever it is among the four, up to its line feed, whatever comes
/// after it, without spaces before or after.
#[test]
fn an_edid_names_its_display_by_its_product_name() {
    let serial = descriptor(0xFF, b"1234567890\n  ");
    let name = descriptor(0xFC, b"DELL U2720Q\n ");
    assert_eq!(edid_name(&edid(&[name])), Some("DELL U2720Q".to_owned()));
    assert_eq!(
        edid_name(&edid(&[serial, serial, serial, name])),
        Some("DELL U2720Q".to_owned())
    );
    let full = descriptor(0xFC, b"ABCDEFGHIJKLM");
    assert_eq!(edid_name(&edid(&[full])), Some("ABCDEFGHIJKLM".to_owned()));
    let spaced = descriptor(0xFC, b" LG HDR 4K  \n");
    assert_eq!(edid_name(&edid(&[spaced])), Some("LG HDR 4K".to_owned()));
    let zeros = descriptor(0xFC, b"U28E590\n\0\0\0\0\0");
    assert_eq!(edid_name(&edid(&[zeros])), Some("U28E590".to_owned()));
}

/// An EDID with no product name names nothing: none among its
/// descriptors, a timing whose fourth byte happens to be the tag, a name
/// of spaces, or an EDID cut short.
#[test]
fn an_edid_without_a_product_name_names_nothing() {
    let serial = descriptor(0xFF, b"1234567890\n  ");
    assert_eq!(edid_name(&edid(&[serial])), None);
    let mut timing = descriptor(0xFC, b"DELL U2720Q\n ");
    timing[0] = 0x3A;
    assert_eq!(edid_name(&edid(&[timing])), None);
    let blank = descriptor(0xFC, b"\n            ");
    assert_eq!(edid_name(&edid(&[blank])), None);
    let spaces = descriptor(0xFC, b"    \n        ");
    assert_eq!(edid_name(&edid(&[spaces])), None);
    let name = descriptor(0xFC, b"DELL U2720Q\n ");
    assert_eq!(edid_name(&edid(&[name])[..125]), None);
    assert_eq!(edid_name(&[]), None);
}

/// Displays of the same name are told apart by their connectors, but for
/// one named by its connector already; the others keep their names.
#[test]
fn displays_of_the_same_name_are_told_apart_by_their_connectors() {
    let named = |name: Option<&str>, connector: Option<&str>| {
        (
            display(0, name, 0., 1000., false),
            connector.map(str::to_owned),
        )
    };
    let mut displays = [
        named(Some("DELL U2720Q"), Some("DP-1")),
        named(Some("DELL U2720Q"), Some("DP-2")),
        named(Some("LG HDR 4K"), Some("HDMI-1")),
        named(Some("HDMI-2"), Some("HDMI-2")),
        named(Some("HDMI-2"), None),
        named(None, Some("DP-3")),
        named(None, Some("DP-4")),
    ];
    tell_apart(&mut displays);
    let names = displays
        .iter()
        .map(|(display, _)| display.name.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            Some("DELL U2720Q (DP-1)"),
            Some("DELL U2720Q (DP-2)"),
            Some("LG HDR 4K"),
            Some("HDMI-2"),
            Some("HDMI-2"),
            None,
            None,
        ]
    );
}
