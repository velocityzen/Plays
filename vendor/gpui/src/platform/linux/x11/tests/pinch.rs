use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, ModMask, WindowClass};
use x11rb::wrapper::ConnectionExt as _;

use super::super::client::tests::Server;
use super::*;
use crate::{Modifiers, TouchPhase};

/// A fixed-point number, as the server sends it.
fn fixed(value: f64) -> xinput::Fp1616 {
    (value * 65536.) as xinput::Fp1616
}

/// The event of a pinch over (200, 100) in the window, with Ctrl held.
fn event(event_type: u16, scale: f64) -> xinput::GesturePinchBeginEvent {
    xinput::GesturePinchBeginEvent {
        event_type,
        event_x: fixed(200.),
        event_y: fixed(100.),
        scale: fixed(scale),
        mods: xinput::ModifierInfo {
            effective: u32::from(ModMask::CONTROL.bits()),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn a_pinch_is_told_where_it_is_and_what_changed() {
    let mut pinch = Pinch::default();
    let mut read = |event_type, scale| {
        let read = pinch_from_event(&mut pinch, &event(event_type, scale), 2.).unwrap();
        assert_eq!(read.position, point(px(100.), px(50.)));
        assert_eq!(read.modifiers, Modifiers::control());
        (read.phase, read.delta)
    };
    assert_eq!(
        read(xinput::GESTURE_PINCH_BEGIN_EVENT, 1.),
        (TouchPhase::Started, 0.)
    );
    assert_eq!(
        read(xinput::GESTURE_PINCH_UPDATE_EVENT, 1.5),
        (TouchPhase::Moved, 0.5)
    );
    assert_eq!(
        read(xinput::GESTURE_PINCH_UPDATE_EVENT, 0.75),
        (TouchPhase::Moved, -0.5)
    );
    assert_eq!(
        read(xinput::GESTURE_PINCH_END_EVENT, 0.75),
        (TouchPhase::Ended, 0.)
    );
}

#[test]
fn a_pinch_that_did_not_start_here_says_nothing() {
    let mut pinch = Pinch::default();
    for event_type in [
        xinput::GESTURE_PINCH_UPDATE_EVENT,
        xinput::GESTURE_PINCH_END_EVENT,
        xinput::MOTION_EVENT,
    ] {
        assert!(pinch_from_event(&mut pinch, &event(event_type, 2.), 1.).is_none());
    }
}

/// A connection to `server` that says it knows XInput 2.`minor`, and a
/// window of it.
fn connected(server: &Server, minor: u16) -> (XCBConnection, xproto::Window) {
    let display = std::ffi::CString::new(server.display.as_str()).unwrap();
    let (xcb, screen) = XCBConnection::connect(Some(&display)).unwrap();
    xcb.xinput_xi_query_version(2, minor)
        .unwrap()
        .reply()
        .unwrap();
    let window = xcb.generate_id().unwrap();
    let root = xcb.setup().roots[screen].root;
    let aux = CreateWindowAux::new();
    let class = WindowClass::INPUT_ONLY;
    xcb.create_window(0, window, root, 0, 0, 10, 10, 0, class, 0, &aux)
        .unwrap()
        .check()
        .unwrap();
    (xcb, window)
}

/// The events that `window` asks the server for.
fn selected(xcb: &XCBConnection, window: xproto::Window) -> u32 {
    xcb.sync().unwrap();
    let selected = xcb
        .xinput_xi_get_selected_events(window)
        .unwrap()
        .reply()
        .unwrap();
    selected
        .masks
        .iter()
        .flat_map(|mask| &mask.mask)
        .fold(0, |all, mask| all | u32::from(*mask))
}

#[test]
fn a_window_asks_for_pinches_and_the_pointer_or_for_the_pointer_alone() {
    let Some(server) = Server::start() else {
        return;
    };
    let (xcb, window) = connected(&server, 4);
    let has_pinches = select_events(&xcb, window, XIEventMask::MOTION).unwrap();
    let pinches = if has_pinches { u32::from(pinches()) } else { 0 };
    assert_eq!(
        selected(&xcb, window),
        u32::from(XIEventMask::MOTION) | pinches
    );
}

/// A window that is gone takes no events at all, which is an error and not
/// a server without pinches.
#[test]
fn a_window_that_is_gone_takes_no_events() {
    let Some(server) = Server::start() else {
        return;
    };
    let (xcb, window) = connected(&server, 4);
    xcb.destroy_window(window).unwrap().check().unwrap();
    assert!(select_events(&xcb, window, XIEventMask::MOTION).is_err());
}
