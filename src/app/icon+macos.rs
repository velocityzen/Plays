//! The app icon on macOS: the icon in the Dock, and the custom icon of the app
//! bundle.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSImage, NSWorkspace, NSWorkspaceIconCreationOptions};
use objc2_foundation::NSString;

use super::Moment;
use crate::settings::IconColor;
use crate::settings::fields::ICON_COLORS;

/// The file Finder keeps a folder's own icon in, as pasting one in Get
/// Info makes it.
const OWN_ICON: &str = "Icon\r";

/// Whose turn it is to give a bundle its icon: macOS keeps it in the
/// bundle's resources, by a part of it that two threads at once break,
/// failing, throwing or crashing.
static GIVING: Mutex<()> = Mutex::new(());

/// Shows the icon of `color` in the Dock, and saves it as the custom icon of
/// the app bundle.
///
/// It does nothing if Plays does not run from an app bundle. It also does
/// nothing outside the main thread, because AppKit is not available there.
pub fn show(color: IconColor, moment: Moment) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(bundle) = std::env::current_exe().ok().and_then(|exe| bundle_of(&exe)) else {
        return;
    };
    let image = match icon_name(color) {
        None => None,
        Some(name) => match NSImage::imageNamed(&NSString::from_str(&name)) {
            Some(image) => Some(image),
            None => {
                log::warn!(
                    "{} has no {name}: script/bundle-macos compiles it",
                    bundle.display()
                );
                return;
            }
        },
    };
    // SAFETY: none puts back the app's own, as AppKit says it does.
    unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(image.as_deref()) };
    if let Err(err) = keep(&bundle, image.as_deref(), moment) {
        log::warn!("can't give {} its icon: {err}", bundle.display());
    }
}

/// Returns the app bundle that contains the program `exe`, or `None` if there
/// is none.
///
/// For `Plays.app/Contents/MacOS/plays`, this is `Plays.app`.
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let named = |path: &Path, name: &str| path.file_name().is_some_and(|it| it == name);
    let app = bundle.extension().is_some_and(|it| it == "app");
    (named(macos, "MacOS") && named(contents, "Contents") && app).then(|| bundle.to_owned())
}

/// Returns the name of the icon for `color` in the app bundle.
///
/// Returns `None` for pink, which is the icon of the bundle itself.
/// `script/bundle-macos` creates the other icons under these names.
pub fn icon_name(color: IconColor) -> Option<String> {
    let (_, name) = ICON_COLORS.iter().find(|&&(each, _)| each == color)?;
    (color != IconColor::Pink).then(|| format!("AppIcon{name}"))
}

/// Returns `true` if the app `bundle` has a custom icon.
pub fn has_own(bundle: &Path) -> bool {
    bundle.join(OWN_ICON).exists()
}

/// Sets `image` as the custom icon of the app `bundle`, and returns whether
/// the icon changed.
///
/// `None` as the image removes the custom icon. With [`Moment::Launch`], an
/// icon is set only if the bundle has none, and nothing is removed. This
/// restores the icon after an update and keeps an icon that the user set. Any
/// thread can call this function. The calls run one at a time.
pub fn keep(bundle: &Path, image: Option<&NSImage>, moment: Moment) -> Result<bool, String> {
    let _turn = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    let own = has_own(bundle);
    let change = match (moment, image) {
        (Moment::Launch, Some(_)) => !own,
        (Moment::Launch, None) => false,
        (Moment::Picked, Some(_)) => true,
        (Moment::Picked, None) => own,
    };
    if !change {
        return Ok(false);
    }
    let path = NSString::from_str(&bundle.to_string_lossy());
    // No options: with both that leave older parts out, macOS gives a
    // folder no icon, saying it's done; with either alone or none, one.
    let options = NSWorkspaceIconCreationOptions::empty();
    if NSWorkspace::sharedWorkspace().setIcon_forFile_options(image, &path, options) {
        Ok(true)
    } else {
        Err("macOS didn't change it".into())
    }
}

#[cfg(test)]
#[path = "tests/icon+macos.rs"]
mod tests;
