use cocoa::foundation::NSArray;

use super::*;
use crate::platform::mac::alone::alone;
use crate::{Bounds, Corners, Pixels, point, px, size};

fn region(corner_radii: Corners<Pixels>) -> BehindRegion {
    BehindRegion {
        bounds: Bounds::new(point(px(20.), px(30.)), size(px(100.), px(50.))),
        corner_radii,
        corner_smoothing: 0.,
        opacity: 1.,
        behind: Behind::Blurred,
    }
}

#[test]
fn a_view_behind_is_placed_from_the_bottom_with_its_rounded_corners_masked() {
    let top = Corners {
        top_left: px(6.),
        top_right: px(8.),
        ..Default::default()
    };
    let (frame, radius, mask) = behind_view_frame(&region(top), 300.);
    assert_eq!(
        (
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height
        ),
        (20., 220., 100., 50.)
    );
    assert_eq!((radius, mask), (8., 12));
    // Each corner alone, by Core Animation's bit for it, its y going up.
    let alone = [
        (|corners: &mut Corners<Pixels>| corners.bottom_left = px(4.)) as fn(&mut _),
        |corners| corners.bottom_right = px(4.),
        |corners| corners.top_left = px(4.),
        |corners| corners.top_right = px(4.),
    ];
    for (round, bit) in alone.into_iter().zip([1, 2, 4, 8]) {
        let mut corners = Corners::default();
        round(&mut corners);
        let (_, radius, mask) = behind_view_frame(&region(corners), 300.);
        assert_eq!((radius, mask), (4., bit));
    }
    // No more than half its shorter side.
    let (_, radius, mask) = behind_view_frame(&region(Corners::all(px(40.))), 300.);
    assert_eq!((radius, mask), (25., 15));
    let (_, radius, mask) = behind_view_frame(&region(Corners::default()), 300.);
    assert_eq!((radius, mask), (0., 0));
}

#[test]
fn regions_under_glass_get_glass_where_the_system_has_it_and_a_blur_elsewhere() {
    let blurred = region(Corners::default());
    let glass = BehindRegion {
        behind: Behind::Glass,
        ..region(Corners::all(px(4.)))
    };
    let regions = [glass.clone(), blurred.clone(), glass.clone()];
    assert_eq!(
        split_behind(&regions, true),
        (vec![&blurred], vec![&glass, &glass])
    );
    assert_eq!(
        split_behind(&regions, false),
        (vec![&glass, &blurred, &glass], vec![])
    );
}

/// The system's glass, or none and why, to skip a test.
fn glass() -> Option<&'static Class> {
    let glass = glass_class();
    if glass.is_none() {
        eprintln!("skipped: no NSGlassEffectView, which macOS 26 brought");
    }
    glass
}

#[test]
fn a_glass_view_is_the_systems_clear_glass() {
    if !alone(module_path!(), "a_glass_view_is_the_systems_clear_glass") {
        return;
    }
    let Some(class) = glass() else { return };
    unsafe {
        let view = new_glass_view(class);
        let is: BOOL = msg_send![view, isKindOfClass: class];
        let style: NSInteger = msg_send![view, style];
        assert_eq!((is, style), (YES, 1));
        let _: () = msg_send![view, release];
    }
}

#[test]
fn views_behind_follow_their_regions_under_the_content_and_go_with_them() {
    if !alone(
        module_path!(),
        "views_behind_follow_their_regions_under_the_content_and_go_with_them",
    ) {
        return;
    }
    let Some(class) = glass() else { return };
    unsafe {
        let zero = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
        let content: id = msg_send![class!(NSView), alloc];
        let content = NSView::initWithFrame_(content, zero);
        let drawn: id = msg_send![class!(NSView), alloc];
        let drawn = NSView::initWithFrame_(drawn, zero);
        let _: () = msg_send![content, addSubview: drawn];
        let subviews = || -> Vec<id> {
            let views: id = msg_send![content, subviews];
            (0..NSArray::count(views))
                .map(|at| NSArray::objectAtIndex(views, at))
                .collect()
        };
        let mut views = Vec::new();
        let glass = BehindRegion {
            behind: Behind::Glass,
            opacity: 0.5,
            ..region(Corners::all(px(8.)))
        };
        let moved = BehindRegion {
            bounds: Bounds::new(point(px(60.), px(10.)), size(px(30.), px(20.))),
            ..glass
        };
        let place = |views: &mut Vec<id>, regions: &[&BehindRegion]| {
            place_behind_views(views, regions, content, drawn, 300., &|| {
                new_glass_view(class)
            })
        };
        place(&mut views, &[&glass, &moved]);
        assert_eq!(views.len(), 2);
        // Under what's drawn, in order.
        assert_eq!(subviews(), [views[0], views[1], drawn]);
        for (view, region) in views.iter().zip([&glass, &moved]) {
            let frame: NSRect = msg_send![*view, frame];
            let (want, radius, _) = behind_view_frame(region, 300.);
            assert_eq!(
                (
                    frame.origin.x,
                    frame.origin.y,
                    frame.size.width,
                    frame.size.height
                ),
                (
                    want.origin.x,
                    want.origin.y,
                    want.size.width,
                    want.size.height
                )
            );
            let alpha: f64 = msg_send![*view, alphaValue];
            let round: f64 = msg_send![*view, cornerRadius];
            assert_eq!((alpha, round), (0.5, radius));
        }
        // One fewer: the last goes, the first is kept and moved.
        let first = views[0];
        place(&mut views, &[&moved]);
        assert_eq!(views, [first]);
        assert_eq!(subviews(), [first, drawn]);
        let frame: NSRect = msg_send![first, frame];
        assert_eq!((frame.origin.x, frame.origin.y), (60., 270.));
        place(&mut views, &[]);
        assert!(views.is_empty());
        assert_eq!(subviews(), [drawn]);
        let _: () = msg_send![drawn, release];
        let _: () = msg_send![content, release];
    }
}

#[test]
fn a_region_blurred_gets_a_blur_and_one_under_glass_the_systems_glass() {
    if !alone(
        module_path!(),
        "a_region_blurred_gets_a_blur_and_one_under_glass_the_systems_glass",
    ) {
        return;
    }
    unsafe {
        let zero = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
        let content: id = msg_send![class!(NSView), alloc];
        let content = NSView::initWithFrame_(content, zero);
        let drawn: id = msg_send![class!(NSView), alloc];
        let drawn = NSView::initWithFrame_(drawn, zero);
        let _: () = msg_send![content, addSubview: drawn];
        let blurred = region(Corners::all(px(4.)));
        let glass = BehindRegion {
            behind: Behind::Glass,
            ..region(Corners::all(px(6.)))
        };
        let regions = [blurred.clone(), glass, blurred];
        // A blur's layer rounded by each one's radius.
        let rounded = |blurs: &[id]| -> Vec<(BOOL, f64)> {
            (blurs.iter())
                .map(|view| {
                    let is: BOOL = msg_send![*view, isKindOfClass: class!(NSVisualEffectView)];
                    let layer: id = msg_send![*view, layer];
                    let round: f64 = msg_send![layer, cornerRadius];
                    (is, round)
                })
                .collect()
        };
        match glass_class() {
            Some(class) => {
                let (mut blurs, mut glasses) = (Vec::new(), Vec::new());
                place_behind(
                    &mut blurs,
                    &mut glasses,
                    &regions,
                    content,
                    drawn,
                    300.,
                    Some(class),
                );
                assert_eq!(rounded(&blurs), [(YES, 4.), (YES, 4.)]);
                assert_eq!(glasses.len(), 1);
                let is: BOOL = msg_send![glasses[0], isKindOfClass: class];
                let round: f64 = msg_send![glasses[0], cornerRadius];
                assert_eq!((is, round), (YES, 6.));
            }
            None => {
                eprintln!("skipped the glass: no NSGlassEffectView, which macOS 26 brought")
            }
        }
        // Where the system has no glass, one under glass is blurred.
        let (mut blurs, mut glasses) = (Vec::new(), Vec::new());
        place_behind(
            &mut blurs,
            &mut glasses,
            &regions,
            content,
            drawn,
            300.,
            None,
        );
        assert_eq!(rounded(&blurs), [(YES, 4.), (YES, 6.), (YES, 4.)]);
        assert!(glasses.is_empty());
        let _: () = msg_send![drawn, release];
        let _: () = msg_send![content, release];
    }
}

#[test]
fn the_systems_material_fills_the_window_under_all_in_it_dark_or_light_till_taken_away() {
    if !alone(
        module_path!(),
        "the_systems_material_fills_the_window_under_all_in_it_dark_or_light_till_taken_away",
    ) {
        return;
    }
    unsafe {
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(300., 200.));
        let content: id = msg_send![class!(NSView), alloc];
        let content = NSView::initWithFrame_(content, frame);
        let drawn: id = msg_send![class!(NSView), alloc];
        let drawn = NSView::initWithFrame_(drawn, frame);
        let _: () = msg_send![content, addSubview: drawn];
        // A panel's blur, there before it.
        let mut blurs = Vec::new();
        place_behind_views(
            &mut blurs,
            &[&region(Corners::default())],
            content,
            drawn,
            200.,
            &|| new_blurred_view(),
        );
        let subviews = || -> Vec<id> {
            let views: id = msg_send![content, subviews];
            (0..NSArray::count(views))
                .map(|at| NSArray::objectAtIndex(views, at))
                .collect()
        };
        let mut material = None;
        place_material(&mut material, None, content);
        assert_eq!((material, subviews()), (None, vec![blurs[0], drawn]));

        let mut first = None;
        for (dark, name) in [
            (true, NSAppearanceNameDarkAqua),
            (false, NSAppearanceNameAqua),
            (true, NSAppearanceNameDarkAqua),
        ] {
            place_material(&mut material, Some(dark), content);
            let view = material.expect("a view");
            assert_eq!(*first.get_or_insert(view), view, "the same one");
            assert_eq!(subviews(), [view, blurs[0], drawn], "under all else");
            let appearance: id = msg_send![view, appearance];
            let named: id = msg_send![appearance, name];
            let is: BOOL = msg_send![named, isEqualToString: name];
            assert_eq!(is, YES, "dark: {dark}");
        }
        let view = first.expect("a view");
        let (kind, state): (NSInteger, NSInteger) =
            (msg_send![view, material], msg_send![view, state]);
        // `NSVisualEffectMaterialUnderWindowBackground`, and
        // `NSVisualEffectStateActive`, whichever window is in front.
        assert_eq!((kind, state), (21, 1));
        // It grows with the window.
        NSView::setFrameSize(content, NSSize::new(500., 400.));
        let frame: NSRect = msg_send![view, frame];
        assert_eq!((frame.size.width, frame.size.height), (500., 400.));

        place_material(&mut material, None, content);
        assert_eq!((material, subviews()), (None, vec![blurs[0], drawn]));
        let _: () = msg_send![drawn, release];
        let _: () = msg_send![content, release];
    }
}
