//! The motion settings of the desktop, from the desktop portal.
//!
//! The portal is a service that gives apps access to the settings of the
//! desktop. KDE and GNOME have a setting to reduce motion. GNOME and other GTK
//! desktops also have a setting to turn animations off.

use std::pin::pin;

use ashpd::desktop::settings::{APPEARANCE_NAMESPACE, Settings};
use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedSender;
use gpui::App;

/// A setting's namespace and key.
const REDUCED_MOTION: (&str, &str) = (APPEARANCE_NAMESPACE, "reduced-motion");
const ANIMATIONS: (&str, &str) = ("org.gnome.desktop.interface", "enable-animations");

/// Sends whether the desktop reduces motion, now and after each change of a
/// setting.
///
/// Sends nothing if there is no desktop portal.
pub fn watch(told: UnboundedSender<bool>, cx: &App) {
    cx.background_executor()
        .spawn(async move {
            if let Err(err) = tell(told).await {
                log::debug!("the desktop doesn't say whether to reduce motion: {err}");
            }
        })
        .detach();
}

async fn tell(told: UnboundedSender<bool>) -> ashpd::Result<()> {
    let settings = Settings::new().await?;
    // Listened to before they're read, so no change goes by in between.
    let mut changes = pin!(settings.receive_setting_changed().await?.filter(|changed| {
        let changed = (changed.namespace(), changed.key());
        std::future::ready(changed == REDUCED_MOTION || changed == ANIMATIONS)
    }));
    loop {
        // One the desktop doesn't have isn't read.
        let (namespace, key) = REDUCED_MOTION;
        let reduced_motion = settings.read::<u32>(namespace, key).await.ok();
        let (namespace, key) = ANIMATIONS;
        let animations = settings.read::<bool>(namespace, key).await.ok();
        let listening = told.unbounded_send(reduces(reduced_motion, animations));
        if listening.is_err() || changes.next().await.is_none() {
            return Ok(());
        }
    }
}

/// Whether motion is reduced, by either setting, of those the desktop has:
/// `reduced_motion` 1 (any other number says nothing), or no `animations`.
fn reduces(reduced_motion: Option<u32>, animations: Option<bool>) -> bool {
    reduced_motion == Some(1) || animations == Some(false)
}

#[cfg(test)]
#[path = "tests/motion+linux.rs"]
mod tests;
