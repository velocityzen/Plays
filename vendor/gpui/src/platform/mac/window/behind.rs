//! Plays: views under a see-through window's content where what's behind
//! the window is blurred or under the system's glass, as its backdrops ask
//! (`Behind`, `PlatformWindow::set_behind_regions`), and one of the
//! system's material under all of it (`WindowBackgroundAppearance::Material`).

use cocoa::{
    appkit::{
        NSView, NSViewHeightSizable, NSViewWidthSizable, NSVisualEffectMaterial,
        NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowOrderingMode,
    },
    base::{id, nil},
    foundation::{NSInteger, NSPoint, NSRect, NSSize, NSUInteger},
};
use objc::{
    class, msg_send,
    runtime::{BOOL, Class, YES},
    sel, sel_impl,
};

use super::{BLURRED_VIEW_CLASS, MacWindowState};
use crate::{
    Behind, BehindRegion,
    platform::mac::{
        ns_string,
        window_appearance::{NSAppearanceNameAqua, NSAppearanceNameDarkAqua},
    },
};

impl MacWindowState {
    /// Place a view under the content for each of `regions`.
    pub(super) fn set_behind_regions(&mut self, regions: &[BehindRegion]) {
        unsafe {
            let content_view = self.native_window.contentView();
            let height = NSView::bounds(content_view).size.height;
            // In step with the frame drawn next, not animated.
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: YES];
            place_behind(
                &mut self.blur_views,
                &mut self.glass_views,
                regions,
                content_view,
                self.native_view.as_ptr() as id,
                height,
                glass_class(),
            );
            let _: () = msg_send![class!(CATransaction), commit];
        }
    }

    /// Have the system's material, dark or light, under the window's
    /// content, or none.
    pub(super) fn set_material(&mut self, dark: Option<bool>) {
        unsafe {
            let content_view = self.native_window.contentView();
            place_material(&mut self.material_view, dark, content_view);
        }
    }
}

/// The system's material for windows filling `content_view`, `dark` or
/// light, under all else in it, kept in `material`; none, any there was
/// taken away, where `dark` is none.
unsafe fn place_material(material: &mut Option<id>, dark: Option<bool>, content_view: id) {
    unsafe {
        let Some(dark) = dark else {
            if let Some(view) = material.take() {
                NSView::removeFromSuperview(view);
            }
            return;
        };
        let view = *material.get_or_insert_with(|| {
            let view: id = msg_send![class!(NSVisualEffectView), alloc];
            let view = NSView::initWithFrame_(view, NSView::bounds(content_view));
            view.setMaterial_(NSVisualEffectMaterial::UnderWindowBackground);
            // As see-through with another window in front, such as the
            // app's own settings.
            view.setState_(NSVisualEffectState::Active);
            view.setAutoresizingMask_(NSViewWidthSizable | NSViewHeightSizable);
            let _: () = msg_send![
                content_view,
                addSubview: view
                positioned: NSWindowOrderingMode::NSWindowBelow
                relativeTo: nil
            ];
            let _: () = msg_send![view, release];
            view
        });
        let name = if dark {
            NSAppearanceNameDarkAqua
        } else {
            NSAppearanceNameAqua
        };
        let appearance: id = msg_send![class!(NSAppearance), appearanceNamed: name];
        let _: () = msg_send![view, setAppearance: appearance];
    }
}

/// The regions of `regions` blurred, and those under glass where the
/// system has it (`glass`), which elsewhere are blurred too.
fn split_behind(regions: &[BehindRegion], glass: bool) -> (Vec<&BehindRegion>, Vec<&BehindRegion>) {
    let (glassed, blurred) =
        (regions.iter()).partition(|region| glass && region.behind == Behind::Glass);
    (blurred, glassed)
}

/// Views under `below` in `content_view`, `height` points tall, over
/// what's behind the window in `regions`: the system's glass, `glass`,
/// where there's any, for each one under glass, kept in `glass_views`, and
/// a blur for each other one, kept in `blur_views`.
unsafe fn place_behind(
    blur_views: &mut Vec<id>,
    glass_views: &mut Vec<id>,
    regions: &[BehindRegion],
    content_view: id,
    below: id,
    height: f64,
    glass: Option<&Class>,
) {
    let (blurred, glassed) = split_behind(regions, glass.is_some());
    unsafe {
        let make = || new_blurred_view();
        place_behind_views(blur_views, &blurred, content_view, below, height, &make);
        if let Some(glass) = glass {
            let make = || new_glass_view(glass);
            place_behind_views(glass_views, &glassed, content_view, below, height, &make);
        }
    }
}

/// The system's glass, on macOS 26 and later.
fn glass_class() -> Option<&'static Class> {
    Class::get("NSGlassEffectView")
}

/// A view blurring what's behind the window, colorless, as the
/// window's whole blur is, its layer's corners to be rounded.
unsafe fn new_blurred_view() -> id {
    unsafe {
        let view: id = msg_send![BLURRED_VIEW_CLASS, alloc];
        let view =
            NSView::initWithFrame_(view, NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.)));
        view.setWantsLayer(YES);
        view
    }
}

/// A view of the system's glass, `class`, clear, the least frosted
/// of its styles, as a panel over video is.
unsafe fn new_glass_view(class: &Class) -> id {
    unsafe {
        let view: id = msg_send![class, alloc];
        let view =
            NSView::initWithFrame_(view, NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.)));
        // `NSGlassEffectViewStyleClear`.
        let _: () = msg_send![view, setStyle: 1 as NSInteger];
        view
    }
}

/// A view for each of `regions` under `below` in `content_view`,
/// `height` tall, in order, made by `make` where there are too few and
/// those left over taken away, each where its region is, faded as it is
/// and its corners rounded as they are: a glass view's all by the largest,
/// as it takes one radius, a blurred view's layer's each by its own.
unsafe fn place_behind_views(
    views: &mut Vec<id>,
    regions: &[&BehindRegion],
    content_view: id,
    below: id,
    height: f64,
    make: &dyn Fn() -> id,
) {
    unsafe {
        while views.len() > regions.len() {
            if let Some(view) = views.pop() {
                NSView::removeFromSuperview(view);
            }
        }
        for (at, region) in regions.iter().enumerate() {
            let view = match views.get(at) {
                Some(&view) => view,
                None => {
                    let view = make();
                    let _: () = msg_send![
                        content_view,
                        addSubview: view
                        positioned: NSWindowOrderingMode::NSWindowBelow
                        relativeTo: below
                    ];
                    let _: () = msg_send![view, release];
                    views.push(view);
                    view
                }
            };
            let (frame, radius, corners) = behind_view_frame(region, height);
            let _: () = msg_send![view, setFrame: frame];
            let _: () = msg_send![view, setAlphaValue: f64::from(region.opacity)];
            if region.behind == Behind::Glass {
                let _: () = msg_send![view, setCornerRadius: radius];
                continue;
            }
            let layer: id = msg_send![view, layer];
            if layer.is_null() {
                continue;
            }
            let _: () = msg_send![layer, setCornerRadius: radius];
            let _: () = msg_send![layer, setMaskedCorners: corners];
            let _: () = msg_send![layer, setMasksToBounds: YES];
            let curves: BOOL = msg_send![layer, respondsToSelector: sel!(setCornerCurve:)];
            if curves == YES {
                let curve = if region.corner_smoothing > 0. {
                    "continuous"
                } else {
                    "circular"
                };
                let _: () = msg_send![layer, setCornerCurve: ns_string(curve)];
            }
        }
    }
}

/// Where a view over what's behind the window in `region` goes in a
/// content view `height` points tall, which counts up from its bottom; the
/// radius it rounds corners by, the largest of `region`'s, at most half its
/// shorter side; and which corners it rounds, as a `CACornerMask`: those
/// `region` rounds.
fn behind_view_frame(region: &BehindRegion, height: f64) -> (NSRect, f64, NSUInteger) {
    let bounds = region.bounds;
    let (width, tall) = (
        f64::from(bounds.size.width.0),
        f64::from(bounds.size.height.0),
    );
    let frame = NSRect::new(
        NSPoint::new(
            f64::from(bounds.origin.x.0),
            height - f64::from(bounds.bottom().0),
        ),
        NSSize::new(width, tall),
    );
    let radii = &region.corner_radii;
    // The layer's y goes up, as the view's does.
    let corners = [
        (radii.bottom_left, 1),
        (radii.bottom_right, 2),
        (radii.top_left, 4),
        (radii.top_right, 8),
    ];
    let mask = (corners.iter())
        .filter(|(radius, _)| radius.0 > 0.)
        .fold(0, |mask, (_, corner)| mask | corner);
    let radius = (corners.iter())
        .map(|(radius, _)| f64::from(radius.0))
        .fold(0., f64::max)
        .min(width.min(tall) / 2.);
    (frame, radius, mask)
}

#[cfg(test)]
#[path = "tests/behind.rs"]
mod tests;
