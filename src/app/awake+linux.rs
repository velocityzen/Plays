use ashpd::desktop::Request;
use ashpd::desktop::inhibit::{InhibitFlags, InhibitOptions, InhibitProxy};

use super::Awake;

/// A request to the desktop portal to stay awake. The portal is the D-Bus
/// service for requests from apps to the desktop.
pub struct Hold(Request<()>);

/// Asks the desktop portal to keep the computer or the screen awake.
///
/// Returns `None` for [`Awake::Nothing`], or if the portal does not answer or
/// refuses. Pass the result to [`release`] to end the request.
pub async fn hold(awake: Awake) -> Option<Hold> {
    let (flags, reason) = match awake {
        Awake::Nothing => return None,
        Awake::Computer => (InhibitFlags::SUSPEND, "Playing sound"),
        Awake::Screen => (InhibitFlags::IDLE, "Playing a video"),
    };
    let request = async {
        InhibitProxy::new()
            .await?
            .inhibit(None, flags, InhibitOptions::default().set_reason(reason))
            .await
    };
    match request.await {
        Ok(request) => Some(Hold(request)),
        Err(err) => {
            log::warn!("could not keep awake: {err}");
            None
        }
    }
}

/// Ends the request, so that the system can sleep again.
pub async fn release(hold: Hold) {
    if let Err(err) = hold.0.close().await {
        log::debug!("could not stop keeping awake: {err}");
    }
}
