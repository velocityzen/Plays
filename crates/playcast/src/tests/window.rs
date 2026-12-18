use gpui::{
    Focusable, Modifiers, MouseButton, TestAppContext, VisualTestContext, WindowHandle, point,
};

use super::*;
use crate::testing::Scratch;

/// The window, keeping its files in `scratch`, at loopback, unannounced.
fn open(scratch: &Scratch, cx: &mut TestAppContext) -> WindowHandle<PlayCast> {
    let setup = Setup {
        folder: Some(scratch.folder()),
        at: Ipv4Addr::LOCALHOST.into(),
        announces: false,
        sound: false,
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
        speed: Speed::Limited(4_000_000.0),
    };
    kept.write(&scratch.folder()).unwrap();
    let identity = kept::airplay_identity(&scratch.folder());
    let window = open(&scratch, cx);
    assert_eq!(read(window, cx, |view| view.settings().clone()), kept);
    let set = read(window, cx, |view| view.network().get());
    assert_eq!(set.speed, kept.speed);
    assert!(!set.cut);
    let slid = window
        .update(cx, |view, _, cx| view.speed().read(cx).share())
        .unwrap();
    assert!((slid - kept.speed.share()).abs() < 1e-9, "{slid}");
    // What it plays is fetched through the network it shows.
    assert!(read(window, cx, |view| Arc::ptr_eq(
        view.network(),
        view.airplay().unwrap().network()
    )));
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

/// Where the element `selector` is: across it at `share`, half way down.
fn at(cx: &mut VisualTestContext, selector: &'static str, share: f32) -> gpui::Point<gpui::Pixels> {
    let bounds = cx.debug_bounds(selector).expect(selector);
    point(
        bounds.origin.x + bounds.size.width * share,
        bounds.origin.y + bounds.size.height / 2.,
    )
}

/// The speed slid to is the network's as it slides, and kept once it's
/// let go: it's the network's speed as it starts again.
#[gpui::test]
fn the_speed_slid_to_is_set_and_kept_once_let_go(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let speed = |cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, _| view.network().get().speed)
            .unwrap()
    };
    assert_eq!(speed(cx), Speed::Unlimited);
    let none = Modifiers::none();
    let point = at(cx, "slider", 0.25);
    cx.simulate_mouse_down(point, MouseButton::Left, none);
    let Speed::Limited(pressed) = speed(cx) else {
        panic!("limited once pressed")
    };
    assert!(
        (Speed::Limited(pressed).share() - 0.25).abs() < 0.01,
        "{pressed}"
    );
    let point = at(cx, "slider", 0.5);
    cx.simulate_mouse_move(point, MouseButton::Left, none);
    let slid = speed(cx);
    assert!((slid.share() - 0.5).abs() < 0.01, "{slid:?}");
    assert_eq!(
        Settings::read(&scratch.folder()).speed,
        Speed::Unlimited,
        "not kept while it slides"
    );
    let point = at(cx, "slider", 0.5);
    cx.simulate_mouse_up(point, MouseButton::Left, none);
    assert_eq!(Settings::read(&scratch.folder()).speed, slid);
    // Past its end, it's unlimited.
    let point = at(cx, "slider", 0.9);
    cx.simulate_mouse_down(point, MouseButton::Left, none);
    let point = at(cx, "slider", 1.5);
    cx.simulate_mouse_move(point, MouseButton::Left, none);
    let point = at(cx, "slider", 1.5);
    cx.simulate_mouse_up(point, MouseButton::Left, none);
    assert_eq!(speed(cx), Speed::Unlimited);
    assert_eq!(Settings::read(&scratch.folder()).speed, Speed::Unlimited);
}

/// The cut button cuts the network and connects it again; it starts
/// connected, cut or not as it was left.
#[gpui::test]
fn the_cut_button_cuts_the_network_and_connects_it_again(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let cut = |cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, _| view.network().get().cut)
            .unwrap()
    };
    assert!(!cut(cx));
    let point = at(cx, "cut", 0.5);
    cx.simulate_click(point, Modifiers::none());
    assert!(cut(cx));
    cx.run_until_parked();
    let point = at(cx, "cut", 0.5);
    cx.simulate_click(point, Modifiers::none());
    assert!(!cut(cx));
    cx.run_until_parked();
    let point = at(cx, "cut", 0.5);
    cx.simulate_click(point, Modifiers::none());
    assert!(cut(cx));
    // Picked as another device, it fetches through the same network.
    window
        .update(cx, |view, _, cx| view.pick_device(Device::AppleTv3, cx))
        .unwrap();
    assert!(
        window
            .update(cx, |view, _, _| Arc::ptr_eq(
                view.network(),
                view.airplay().unwrap().network()
            ))
            .unwrap()
    );
    assert!(cut(cx));
    let again = open(&scratch, cx);
    assert!(!read(again, cx, |view| view.network().get().cut));
}

/// What plays is said as it is: failed, loading, waiting for more,
/// paused, playing, or at its end.
#[test]
fn what_plays_is_said_as_it_is() {
    let now = Instant::now();
    let url = url::Url::parse("http://192.0.2.1/video.m3u8").unwrap();
    let set = crate::speed::Set {
        speed: Speed::Unlimited,
        cut: false,
    };
    let start = crate::loader::Start::Seconds(10.0);
    let fresh = crate::loader::Loader::new(
        crate::fetch::Client::default(),
        url,
        start,
        1.0,
        None,
        set,
        now,
    )
    .playback();
    assert_eq!(state(&fresh, now), "Loading");
    let mut playing = fresh.clone();
    playing.duration = Some(60.0);
    playing.playhead.waiting = false;
    playing.loaded.add(0.0, 20.0);
    assert_eq!(state(&playing, now), "Playing");
    let mut paused = playing.clone();
    paused.playhead.rate = 0.0;
    assert_eq!(state(&paused, now), "Paused");
    let mut waiting = playing.clone();
    waiting.playhead.position = 20.0;
    assert_eq!(state(&waiting, now), "Waiting for more");
    let mut sought = playing.clone();
    sought.playhead.position = 40.0;
    assert_eq!(
        state(&sought, now),
        "Waiting for more",
        "past what's loaded"
    );
    let mut running_out = playing.clone();
    running_out.playhead.since = now - Duration::from_secs(10);
    assert_eq!(
        state(&running_out, now),
        "Waiting for more",
        "at 20 s by now"
    );
    let mut ended = playing.clone();
    ended.loaded.add(20.0, 60.0);
    ended.to_end = true;
    ended.playhead.position = 60.0;
    assert_eq!(state(&ended, now), "Ended");
    let mut failed = playing;
    failed.failed = Some(crate::loader::Failed {
        name: "3.m4s".into(),
        error: crate::fetch::Error::Status(404),
    });
    assert_eq!(state(&failed, now), "Failed");
    assert_eq!(bytes(999), "999 B");
    assert_eq!(bytes(1_500), "2 kB");
    assert_eq!(bytes(2_500_000), "2.5 MB");
}

/// The right column shows the picture of the moment of what plays, and
/// none once nothing plays.
#[gpui::test]
fn the_picture_of_the_moment_is_shown(cx: &mut TestAppContext) {
    use crate::decode::{Out, Picture};
    use crate::picture::Light;
    use crate::screen::Screen;

    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    let screen = Screen::new(crate::buffer::Buffer::new());
    let mut out = screen.out(0);
    let hdr = Light::Hdr(hdr::Transfer::Pq);
    for (time, width, light) in [(0.0, 4, hdr), (1.0, 2, Light::Sdr), (2.0, 6, hdr)] {
        assert!(out.picture(Picture {
            time,
            width,
            height: 2,
            bgra: vec![0; width as usize * 2 * 4],
            light,
        }));
    }
    drop(out);
    // Paused at 1 s.
    let now = Instant::now();
    let mut playback = crate::loader::Loader::new(
        crate::fetch::Client::default(),
        url::Url::parse("http://192.0.2.1/video.m3u8").unwrap(),
        crate::loader::Start::Seconds(1.5),
        0.0,
        None,
        crate::speed::Set {
            speed: Speed::Unlimited,
            cut: false,
        },
        now,
    )
    .playback();
    playback.playhead.waiting = false;
    let drawn = |cx: &mut VisualTestContext| {
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| view.video.picture())
            .unwrap()
    };
    window
        .update(cx, |view, _, _| {
            view.session.change(|session| {
                session.playback = Some(playback);
                session.screen = Some(Shared(Arc::clone(&screen)));
            });
        })
        .unwrap();
    assert_eq!(drawn(cx), Some((2, 2, Light::Sdr)));
    window
        .update(cx, |view, _, _| {
            view.session.change(|session| {
                session.playback = None;
                session.screen = None;
            });
        })
        .unwrap();
    assert_eq!(drawn(cx), None);
}
