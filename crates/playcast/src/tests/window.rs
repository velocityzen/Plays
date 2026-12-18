use gpui::{Focusable, TestAppContext, WindowHandle};

use super::*;
use crate::testing::Scratch;

/// The window, keeping its files in `scratch`, at loopback, unannounced.
fn open(scratch: &Scratch, cx: &mut TestAppContext) -> WindowHandle<PlayCast> {
    let setup = Setup {
        folder: Some(scratch.folder()),
        at: Ipv4Addr::LOCALHOST.into(),
        announces: false,
    };
    let window = cx.add_window(|window, cx| PlayCast::new(setup, window, cx));
    // In front, as it opens: what leaves a field is told only then.
    window
        .update(cx, |_, window, _| window.activate_window())
        .unwrap();
    window
}

fn read<R>(
    window: WindowHandle<PlayCast>,
    cx: &mut TestAppContext,
    read: impl FnOnce(&PlayCast) -> R,
) -> R {
    window.update(cx, |view, _, _| read(view)).unwrap()
}

/// Its id, as it says it.
fn id(window: WindowHandle<PlayCast>, cx: &mut TestAppContext) -> String {
    read(window, cx, |view| view.airplay().unwrap().identity().id)
}

/// Type `keys` in `field`.
fn type_in(
    window: WindowHandle<PlayCast>,
    cx: &mut TestAppContext,
    field: impl FnOnce(&PlayCast) -> Entity<TextField>,
    keys: &str,
) {
    window
        .update(cx, |view, window, cx| {
            window.focus(&field(view).focus_handle(cx));
            // Drawn, so the field takes keys.
            window.refresh();
        })
        .unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes(window.into(), keys);
    // Drawn, so it's left: focus moves as the window's drawn.
    window.update(cx, |_, window, _| window.refresh()).unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn it_starts_as_kept(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let kept = Settings {
        device: Device::AppleTv3,
        name: "Den".into(),
        sign_in: SignIn::Open,
        password: String::new(),
    };
    kept.write(&scratch.folder()).unwrap();
    let identity = kept::airplay_identity(&scratch.folder());
    let window = open(&scratch, cx);
    assert_eq!(read(window, cx, |view| view.settings().clone()), kept);
    assert_eq!(id(window, cx), identity.id);
    let at = read(window, cx, |view| view.airplay().unwrap().address());
    assert!(at.ip().is_loopback(), "{at}");
}

/// A device or sign-in picked starts it again as that, the same device to
/// its senders, and is kept.
#[gpui::test]
fn what_is_picked_starts_it_again_as_the_same_device(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let before = id(window, cx);
    window
        .update(cx, |view, _, cx| view.pick_device(Device::AppleTvHd, cx))
        .unwrap();
    assert_eq!(Settings::read(&scratch.folder()).device, Device::AppleTvHd);
    window
        .update(cx, |view, _, cx| view.pick_sign_in(SignIn::Open, cx))
        .unwrap();
    assert_eq!(id(window, cx), before);
    let services = read(window, cx, |view| view.airplay().unwrap().services("TV"));
    let txt = |key: &str| {
        services[0]
            .txt
            .iter()
            .find(|(found, _)| found == key)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(txt("model").as_deref(), Some("AppleTV5,3"));
    assert_eq!(txt("flags").as_deref(), Some("0x444"), "open");
    let kept = Settings::read(&scratch.folder());
    assert_eq!(
        (kept.device, kept.sign_in),
        (Device::AppleTvHd, SignIn::Open)
    );
}

/// A name typed is its name, kept; none typed keeps the one it has.
#[gpui::test]
fn a_name_typed_is_kept(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let erase = vec!["backspace"; "PlayCast".len()].join(" ");
    type_in(
        window,
        cx,
        |view| view.name.clone(),
        &format!("{erase} D e n space 2 enter"),
    );
    assert_eq!(
        read(window, cx, |view| view.settings().name.clone()),
        "Den 2"
    );
    assert_eq!(Settings::read(&scratch.folder()).name, "Den 2");

    type_in(
        window,
        cx,
        |view| view.name.clone(),
        "backspace backspace backspace backspace backspace escape",
    );
    assert_eq!(
        read(window, cx, |view| view.settings().name.clone()),
        "Den 2"
    );
    let shown = window
        .update(cx, |view, _, cx| view.name.read(cx).text().to_owned())
        .unwrap();
    assert_eq!(shown, "Den 2", "the field shows the name it keeps");
}

/// A password typed is asked for, and kept; keys with a command are not
/// typed.
#[gpui::test]
fn a_password_typed_is_asked_for(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    window
        .update(cx, |view, _, cx| view.pick_sign_in(SignIn::Password, cx))
        .unwrap();
    type_in(
        window,
        cx,
        |view| view.password.clone(),
        "o p cmd-v e n tab enter",
    );
    assert_eq!(Settings::read(&scratch.folder()).password, "open");
    let mut pairs = |password: &str| {
        read(window, cx, |view| {
            let airplay = view.airplay().unwrap();
            let at = airplay.address();
            let services = airplay.services("TV");
            let record = |service: &network::mdns::Service| airplay::Record {
                instance: service.instance.clone(),
                addresses: vec![at.ip()],
                port: service.port,
                txt: service.txt.iter().cloned().collect(),
            };
            let found = airplay::Device::from_records(
                Some(&record(&services[0])),
                Some(&record(&services[1])),
            )
            .unwrap();
            airplay::PasswordPairing::start(&found)
                .and_then(|pairing| pairing.finish(password))
                .is_ok()
        })
    };
    assert!(pairs("open"));
    assert!(!pairs("op"));
}

/// Forgotten in the window, a sender is gone from what's kept.
#[gpui::test]
fn a_sender_forgotten_is_gone_from_what_is_kept(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let mut identity = kept::airplay_identity(&scratch.folder());
    identity.paired.push(airplay::receiver::Paired {
        id: "Plays".into(),
        key: [7; 32],
    });
    kept::keep_airplay_identity(&scratch.folder(), &identity).unwrap();
    let window = open(&scratch, cx);
    window
        .update(cx, |view, _, cx| view.forget("Plays", cx))
        .unwrap();
    assert!(kept::airplay_identity(&scratch.folder()).paired.is_empty());
}
