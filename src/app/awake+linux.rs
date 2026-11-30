use ashpd::desktop::Request;
use ashpd::desktop::inhibit::{InhibitFlags, InhibitProxy};

use super::Awake;

pub struct Hold(Request<()>);

pub async fn hold(awake: Awake) -> Option<Hold> {
    let (flags, reason) = match awake {
        Awake::Nothing => return None,
        Awake::Computer => (InhibitFlags::Suspend, "Playing sound"),
        Awake::Screen => (InhibitFlags::Idle, "Playing a video"),
    };
    let request = async {
        InhibitProxy::new()
            .await?
            .inhibit(None, flags.into(), reason)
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

pub async fn release(hold: Hold) {
    if let Err(err) = hold.0.close().await {
        log::debug!("could not stop keeping awake: {err}");
    }
}
