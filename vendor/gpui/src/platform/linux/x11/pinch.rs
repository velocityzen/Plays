//! Plays: two fingers on a touchpad that go apart or together, which X
//! servers tell of since XInput 2.4.

use x11rb::protocol::xinput::{self, ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto;
use x11rb::xcb_ffi::XCBConnection;

use super::{XINPUT_ALL_DEVICE_GROUPS, check_reply, modifiers_from_xinput_info};
use crate::{Pinch, PinchEvent, point, px};

/// The start, the changes and the end of a pinch. x11rb has no names for
/// these bits, only for the numbers of the events.
fn pinches() -> XIEventMask {
    [
        xinput::GESTURE_PINCH_BEGIN_EVENT,
        xinput::GESTURE_PINCH_UPDATE_EVENT,
        xinput::GESTURE_PINCH_END_EVENT,
    ]
    .into_iter()
    .fold(XIEventMask::default(), |mask, event| {
        mask | XIEventMask::from(1u32 << event)
    })
}

/// Asks for the pointer `events` of `window`, and for a touchpad's pinches
/// if the server has them. Whether it has.
pub(super) fn select_events(
    xcb: &XCBConnection,
    window: xproto::Window,
    events: XIEventMask,
) -> anyhow::Result<bool> {
    let select = |events| {
        check_reply(
            || "X11 XiSelectEvents failed.",
            xcb.xinput_xi_select_events(
                window,
                &[xinput::EventMask {
                    deviceid: XINPUT_ALL_DEVICE_GROUPS,
                    mask: vec![events],
                }],
            ),
        )
    };
    match select(events | pinches()) {
        Ok(()) => Ok(true),
        Err(err) => {
            log::info!("x11: no pinches of a touchpad: {err:?}");
            select(events).map(|()| false)
        }
    }
}

/// What `event`, a pinch that starts, goes on or ends, says after `pinch`.
pub(super) fn pinch_from_event(
    pinch: &mut Pinch,
    event: &xinput::GesturePinchBeginEvent,
    scale_factor: f32,
) -> Option<PinchEvent> {
    let real = |fixed: xinput::Fp1616| (f64::from(fixed) / 65536.) as f32;
    let (phase, delta) = match event.event_type {
        xinput::GESTURE_PINCH_BEGIN_EVENT => pinch.begin(),
        xinput::GESTURE_PINCH_UPDATE_EVENT => pinch.update(real(event.scale))?,
        xinput::GESTURE_PINCH_END_EVENT => pinch.end()?,
        _ => return None,
    };
    Some(PinchEvent {
        position: point(
            px(real(event.event_x) / scale_factor),
            px(real(event.event_y) / scale_factor),
        ),
        delta,
        modifiers: modifiers_from_xinput_info(event.mods),
        phase,
    })
}

#[cfg(test)]
#[path = "tests/pinch.rs"]
mod tests;
