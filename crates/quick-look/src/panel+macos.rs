//! A panel of glass over the picture, for the controls.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSGlassEffectView, NSGlassEffectViewStyle, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
};
use objc2_core_foundation::{CGPoint, CGRect};

/// A panel. Its short ends are half circles, unless it has a corner of its own.
pub struct Panel {
    view: Retained<NSView>,
    /// The view that the parts of the panel are in.
    content: Retained<NSView>,
    material: Material,
}

enum Material {
    /// The glass of macOS 26 and later, as in the previews of macOS.
    Glass(Retained<NSGlassEffectView>),
    /// A blur of what is behind the panel, on older versions.
    Blur(Retained<NSVisualEffectView>),
}

impl Panel {
    /// Creates a panel of glass, or of a blur if this version of macOS has no
    /// glass.
    pub fn glass(mtm: MainThreadMarker) -> Self {
        if AnyClass::get(c"NSGlassEffectView").is_none() {
            return Self::blur(mtm);
        }
        let glass = NSGlassEffectView::new(mtm);
        glass.setStyle(NSGlassEffectViewStyle::Regular);
        let content = NSView::new(mtm);
        glass.setContentView(Some(&content));
        Self {
            view: Retained::into_super(glass.clone()),
            content,
            material: Material::Glass(glass),
        }
    }

    /// Creates a panel that blurs what is behind it.
    pub fn blur(mtm: MainThreadMarker) -> Self {
        let blur = NSVisualEffectView::new(mtm);
        blur.setMaterial(NSVisualEffectMaterial::Popover);
        blur.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
        blur.setState(NSVisualEffectState::Active);
        blur.setWantsLayer(true);
        let view: Retained<NSView> = Retained::into_super(blur.clone());
        Self {
            content: view.clone(),
            view,
            material: Material::Blur(blur),
        }
    }

    /// Returns the view of the whole panel.
    pub fn view(&self) -> &NSView {
        &self.view
    }

    /// Adds `part` in front of the other parts.
    pub fn add(&self, part: &NSView) {
        self.content.addSubview(part);
    }

    pub fn set_appearance(&self, appearance: Option<&NSAppearance>) {
        self.view.setAppearance(appearance);
    }

    /// Puts the panel at `place`, with corners of the radius `corner`, or with
    /// half circles as its short ends.
    pub fn arrange(&self, place: CGRect, corner: Option<f64>) {
        self.view.setFrame(place);
        let corner = corner.unwrap_or(place.size.width.min(place.size.height) / 2.0);
        match &self.material {
            Material::Glass(glass) => {
                glass.setCornerRadius(corner);
                self.content
                    .setFrame(CGRect::new(CGPoint::ZERO, place.size));
            }
            Material::Blur(blur) => {
                if let Some(layer) = blur.layer() {
                    layer.setCornerRadius(corner);
                    layer.setMasksToBounds(true);
                }
            }
        }
    }
}
