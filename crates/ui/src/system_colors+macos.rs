use gpui::{Hsla, Rgba};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor, NSColorSpace,
};

use crate::theme::Palette;

/// Returns the system colors for dark or light mode, or `None` if a color is
/// not available.
#[allow(
    deprecated,
    reason = "what replaces it, performAsCurrentDrawingAppearance, is macOS 11's"
)]
pub fn palette(dark: bool) -> Option<Palette> {
    // SAFETY: AppKit's names, which it has from macOS 10.14.
    let name = unsafe {
        if dark {
            NSAppearanceNameDarkAqua
        } else {
            NSAppearanceNameAqua
        }
    };
    let appearance = NSAppearance::appearanceNamed(name)?;
    let previous = NSAppearance::currentAppearance();
    // SAFETY: the appearance that system colors resolve against is set
    // for this thread only, and put back before returning.
    unsafe { NSAppearance::setCurrentAppearance(Some(&appearance)) };
    let palette = read_palette();
    // SAFETY: as above.
    unsafe { NSAppearance::setCurrentAppearance(previous.as_deref()) };
    palette
}

fn read_palette() -> Option<Palette> {
    Some(Palette {
        background: srgb(NSColor::windowBackgroundColor())?,
        text: srgb(NSColor::labelColor())?,
        text_muted: srgb(NSColor::secondaryLabelColor())?,
        border: srgb(NSColor::separatorColor())?,
        accent: srgb(NSColor::controlAccentColor())?,
        danger: srgb(NSColor::systemRedColor())?,
    })
}

/// A color's sRGB value, or none for one without, such as a pattern.
/// Converting a system color resolves it for the current appearance.
fn srgb(color: Retained<NSColor>) -> Option<Hsla> {
    let color = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    Some(
        Rgba {
            r: color.redComponent() as f32,
            g: color.greenComponent() as f32,
            b: color.blueComponent() as f32,
            a: color.alphaComponent() as f32,
        }
        .into(),
    )
}

#[cfg(test)]
#[path = "tests/system_colors+macos.rs"]
mod tests;
