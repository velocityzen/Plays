use std::fs;
use std::net::TcpStream;
use std::path::Path;

use gpui::{
    Focusable, Modifiers, MouseButton, TestAppContext, VisualTestContext, WindowHandle, point,
};

use network::mdns::{AdvertError, Advertised};
use ui::testing::{click, draw, fade_over, find, hover, icons, painted, shows};

use super::*;
use crate::testing::Scratch;

/// The window, keeping its files in `scratch`, at loopback, unannounced.
fn open(scratch: &Scratch, cx: &mut TestAppContext) -> WindowHandle<PlayCast> {
    open_keeping(Some(scratch.folder()), cx)
}

/// As `open`, what it keeps kept in `folder`, or nowhere.
fn open_keeping(folder: Option<Folder>, cx: &mut TestAppContext) -> WindowHandle<PlayCast> {
    let setup = Setup {
        folder,
        at: Ipv4Addr::LOCALHOST.into(),
        announces: false,
        sound: false,
        logged: Arc::default(),
    };
    cx.update(|cx| {
        set_up(cx);
        // Shown and hidden at once, but in tests of fading, which set them.
        Fades::NONE.set(cx);
    });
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
    field: impl FnOnce(&PlayCast) -> Entity<TextInput>,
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

/// Its panes and tooltips fade in and out as it starts.
#[gpui::test]
fn it_fades_what_shows_and_hides(cx: &mut TestAppContext) {
    cx.update(|cx| {
        set_up(cx);
        assert_eq!(Fades::get(cx), Fades::UI);
        let Fades { fade_in, fade_out } = Fades::UI;
        assert_eq!(cx.tooltip_fades(), (fade_in, fade_out));
    });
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
        late: Late::at(0.25),
        plays: Capabilities::default(),
    };
    kept.write(&scratch.folder()).unwrap();
    let identity = kept::airplay_identity(&scratch.folder());
    let window = open(&scratch, cx);
    assert_eq!(read(window, cx, |view| view.settings().clone()), kept);
    let set = read(window, cx, |view| view.network().get());
    assert_eq!(set.speed, kept.speed);
    assert!(!set.cut);
    // The slider's knob is where the speed is.
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let knob = cx.debug_bounds("speed-knob").expect("the speed's knob");
    let kept_at = along(cx, "speed", kept.speed.share() as f32);
    assert!((knob.center().x - kept_at.x).abs() < px(0.5), "{knob:?}");
    assert_eq!(read(window, cx, |view| view.network().late()), kept.late);
    let knob = cx.debug_bounds("late-knob").expect("the late's knob");
    let kept_at = along(cx, "late", kept.late.share() as f32);
    assert!((knob.center().x - kept_at.x).abs() < px(0.5), "{knob:?}");
    // What it plays is fetched through the network it shows.
    assert!(read(window, cx, |view| Arc::ptr_eq(
        view.network(),
        &view.airplay().unwrap().network()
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

/// Where the slider `slider` is at `share`: where its knob's center is
/// then, which goes from half the knob's width in from its start to as
/// far in from its end.
fn along(
    cx: &mut VisualTestContext,
    slider: &'static str,
    share: f32,
) -> gpui::Point<gpui::Pixels> {
    let bounds = cx.debug_bounds(slider).expect(slider);
    // Selectors are looked up as static strings: one a test leaks is all.
    let knob = cx
        .debug_bounds(format!("{slider}-knob").leak())
        .expect("its knob");
    let inset = knob.size.width / 2.;
    point(
        bounds.origin.x + inset + (bounds.size.width - inset * 2.) * share,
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
    let point = along(cx, "speed", 0.25);
    cx.simulate_mouse_down(point, MouseButton::Left, none);
    let Speed::Limited(pressed) = speed(cx) else {
        panic!("limited once pressed")
    };
    assert!(
        (Speed::Limited(pressed).share() - 0.25).abs() < 0.01,
        "{pressed}"
    );
    let point = along(cx, "speed", 0.5);
    cx.simulate_mouse_move(point, MouseButton::Left, none);
    let slid = speed(cx);
    assert!((slid.share() - 0.5).abs() < 0.01, "{slid:?}");
    assert_eq!(
        Settings::read(&scratch.folder()).speed,
        Speed::Unlimited,
        "not kept while it slides"
    );
    let point = along(cx, "speed", 0.5);
    cx.simulate_mouse_up(point, MouseButton::Left, none);
    assert_eq!(Settings::read(&scratch.folder()).speed, slid);
    // Past its end, it's unlimited.
    let point = along(cx, "speed", 0.9);
    cx.simulate_mouse_down(point, MouseButton::Left, none);
    let point = at(cx, "speed", 1.5);
    cx.simulate_mouse_move(point, MouseButton::Left, none);
    let point = at(cx, "speed", 1.5);
    cx.simulate_mouse_up(point, MouseButton::Left, none);
    assert_eq!(speed(cx), Speed::Unlimited);
    assert_eq!(Settings::read(&scratch.folder()).speed, Speed::Unlimited);
}

/// How late it answers, slid to, is the network's as it slides, and is
/// said; it's kept once let go. Slid past its start, it answers at once.
#[gpui::test]
fn how_late_it_answers_slid_to_is_set_and_kept_once_let_go(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let late = |cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, _| view.network().late())
            .unwrap()
    };
    assert_eq!(late(cx), Late::default());
    assert!(painted_text(cx, "At once"));
    let none = Modifiers::none();
    let point = along(cx, "late", 0.25);
    cx.simulate_mouse_down(point, MouseButton::Left, none);
    assert_eq!(late(cx), Late::at(0.25));
    let point = along(cx, "late", 0.5);
    cx.simulate_mouse_move(point, MouseButton::Left, none);
    assert_eq!(late(cx), Late::at(0.5));
    assert!(painted_text(cx, "Up to 1000 ms"));
    assert_eq!(
        Settings::read(&scratch.folder()).late,
        Late::default(),
        "not kept while it slides"
    );
    cx.simulate_mouse_up(point, MouseButton::Left, none);
    assert_eq!(Settings::read(&scratch.folder()).late, Late::at(0.5));
    // Past its start, it answers at once.
    cx.simulate_mouse_down(point, MouseButton::Left, none);
    let point = at(cx, "late", -0.5);
    cx.simulate_mouse_move(point, MouseButton::Left, none);
    cx.simulate_mouse_up(point, MouseButton::Left, none);
    assert_eq!(late(cx), Late::default());
    assert_eq!(Settings::read(&scratch.folder()).late, Late::default());
    assert!(painted_text(cx, "At once"));
}

/// While what plays has versions, the speed's slider has a mark at each
/// one's bitrate. Dragged near one, the speed is that bitrate exactly, and
/// the tip names the version; further, it's where it's dragged. A file
/// with no versions has a mark at its bitrate; nothing playing, none.
#[gpui::test]
fn the_speed_s_slider_marks_each_version_and_lands_on_one_near_it(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    assert!(!shows(cx, "notch-0"), "nothing plays");
    let plays = |cx: &mut VisualTestContext, change: &dyn Fn(&mut Session)| {
        window
            .update(cx, |view, _, cx| {
                view.session.change(change);
                cx.notify();
            })
            .unwrap();
    };
    plays(cx, &|session| {
        session.playback = Some(two_versions(Instant::now()))
    });
    let (low, high) = (
        Speed::Limited(900_000.0).share() as f32,
        Speed::Limited(3_000_000.0).share() as f32,
    );
    for (notch, share) in [("notch-0", low), ("notch-1", high)] {
        let x = find(cx, notch).center().x;
        assert!((x - along(cx, "speed", share).x).abs() < px(1.), "{notch}");
    }
    assert!(!shows(cx, "notch-2"));

    let speed = |cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, _| view.network().get().speed)
            .unwrap()
    };
    let none = Modifiers::none();
    let near = along(cx, "speed", high) + point(px(4.), px(0.));
    cx.simulate_mouse_move(near, None, none);
    let tip = find(cx, "speed-tip");
    let said: Vec<_> = painted(cx)
        .into_iter()
        .filter(|(_, at)| tip.contains(&at.center()))
        .map(|(text, _)| text)
        .collect();
    // Over the row above it, which shows through where it's drawn.
    assert!(
        said.iter().any(|said| said == "Version 2, 3.0 Mbit/s"),
        "{said:?}"
    );
    cx.simulate_mouse_down(near, MouseButton::Left, none);
    assert_eq!(speed(cx), Speed::Limited(3_000_000.0));
    let far = along(cx, "speed", high) + point(px(10.), px(0.));
    cx.simulate_mouse_move(far, MouseButton::Left, none);
    let Speed::Limited(bits) = speed(cx) else {
        panic!("limited")
    };
    assert!(bits > 3_000_000.0, "where it's dragged: {bits}");
    let near = along(cx, "speed", low) - point(px(5.), px(0.));
    cx.simulate_mouse_move(near, MouseButton::Left, none);
    cx.simulate_mouse_up(near, MouseButton::Left, none);
    assert_eq!(speed(cx), Speed::Limited(900_000.0));
    assert_eq!(
        Settings::read(&scratch.folder()).speed,
        Speed::Limited(900_000.0)
    );

    // None past either end of the slider.
    plays(cx, &|session| {
        let playback = session.playback.as_mut().unwrap();
        let slowest = playback.versions[0].clone();
        for (version, bandwidth) in playback.versions.iter_mut().zip([200_000, 900_000_000]) {
            version.bandwidth = bandwidth;
        }
        playback.versions.insert(1, slowest);
    });
    assert!(shows(cx, "notch-0"));
    assert!(!shows(cx, "notch-1"));
    let x = find(cx, "notch-0").center().x;
    assert!((x - along(cx, "speed", low).x).abs() < px(1.));
    plays(cx, &|session| {
        let playback = session.playback.as_mut().unwrap();
        playback.versions.clear();
        playback.bitrate = Some(2_000_000.0);
    });
    assert!(shows(cx, "notch-0"));
    assert!(!shows(cx, "notch-1"));
    plays(cx, &|session| session.playback = None);
    assert!(!shows(cx, "notch-0"));
}

/// A device or sign-in clicked is picked: it starts again as that, and
/// keeps it.
#[gpui::test]
fn what_is_clicked_is_picked(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let point = at(cx, "device", 0.5);
    cx.simulate_click(point, Modifiers::none());
    cx.run_until_parked();
    let point = at(cx, "device-2", 0.5);
    cx.simulate_click(point, Modifiers::none());
    assert_eq!(Settings::read(&scratch.folder()).device, Device::ALL[2]);
    cx.run_until_parked();
    let point = at(cx, "sign-in-Open", 0.5);
    cx.simulate_click(point, Modifiers::none());
    let kept = Settings::read(&scratch.folder());
    assert_eq!((kept.device, kept.sign_in), (Device::ALL[2], SignIn::Open));
}

/// The device is picked from its dropdown: one clicked in it is picked,
/// and it closes. A click outside it, or Escape, closes it and picks
/// nothing.
#[gpui::test]
fn the_device_is_picked_from_its_dropdown(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let open = |cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, _| view.device_menu_open())
            .unwrap()
    };
    let device = |cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, _| view.settings().device)
            .unwrap()
    };
    let drop_down = |cx: &mut VisualTestContext| {
        let point = at(cx, "device", 0.5);
        cx.simulate_click(point, Modifiers::none());
        cx.run_until_parked();
        assert!(open(cx));
    };
    assert!(!open(cx));
    assert!(
        cx.debug_bounds("device-2").is_none(),
        "no menu till it's opened"
    );
    drop_down(cx);
    let point = at(cx, "device-2", 0.5);
    cx.simulate_click(point, Modifiers::none());
    cx.run_until_parked();
    assert!(!open(cx));
    assert_eq!(device(cx), Device::ALL[2]);
    assert_eq!(Settings::read(&scratch.folder()).device, Device::ALL[2]);
    assert!(cx.debug_bounds("device-2").is_none(), "closed");

    drop_down(cx);
    cx.simulate_keystrokes("escape");
    assert!(!open(cx));
    drop_down(cx);
    let point = at(cx, "video", 0.5);
    cx.simulate_click(point, Modifiers::none());
    cx.run_until_parked();
    assert!(!open(cx));
    assert_eq!(device(cx), Device::ALL[2]);
}

/// Tab and ⇧Tab go through the window's controls, from a field to the
/// next and back again; Tab with a command doesn't.
#[gpui::test]
fn tab_goes_through_the_controls(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let in_name = |cx: &mut TestAppContext| {
        window
            .update(cx, |view, window, cx| {
                view.name.focus_handle(cx).is_focused(window)
            })
            .unwrap()
    };
    type_in(window, cx, |view| view.name.clone(), "secondary-tab");
    assert!(in_name(cx), "a command with Tab stays");
    type_in(window, cx, |view| view.name.clone(), "tab");
    assert!(!in_name(cx), "Tab goes on");
    cx.simulate_keystrokes(window.into(), "shift-tab");
    window.update(cx, |_, window, _| window.refresh()).unwrap();
    cx.run_until_parked();
    assert!(in_name(cx), "⇧Tab comes back");
    // Left by Tab, the name was given as it was.
    assert_eq!(Settings::read(&scratch.folder()).name, "PlayCast");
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
                &view.airplay().unwrap().network()
            ))
            .unwrap()
    );
    assert!(cut(cx));
    let again = open(&scratch, cx);
    assert!(!read(again, cx, |view| view.network().get().cut));
}

/// Each state's badge is in its color: green playing, red failed, gray
/// paused or ended, and orange loading or waiting.
#[test]
fn each_state_s_badge_is_in_its_color() {
    use ui::theme::system::light::{GRAY, GREEN, ORANGE, RED};
    for (state, color) in [
        ("Playing", GREEN),
        ("Failed", RED),
        ("Paused", GRAY),
        ("Ended", GRAY),
        ("Loading", ORANGE),
        ("Waiting for more", ORANGE),
    ] {
        assert_eq!(state_color(state), color, "{state}");
    }
}

/// How far through it is and how much is loaded ahead are shares of how
/// long it is and of the most it loads; how far through is none where how
/// long it is isn't known, or is nothing.
#[test]
fn how_far_through_and_how_much_is_loaded_are_shares() {
    let now = Instant::now();
    let mut playback = two_versions(now);
    assert_eq!(through(&playback, now), None);
    assert!((loaded(&playback, now) - 12.0 / 30.0).abs() < 1e-9);
    playback.duration = Some(24.0);
    let later = now + Duration::from_secs(6);
    assert_eq!(through(&playback, later), Some(0.25));
    assert!((loaded(&playback, later) - 6.0 / 30.0).abs() < 1e-9);
    playback.duration = Some(0.0);
    assert_eq!(through(&playback, later), None);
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
            version: None,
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
    screen.go_on(now, playback.moving());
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

/// The sound of what plays goes to the speaker as the window's told of it,
/// not as it's drawn: covered, it isn't. Nothing playing, there's none.
#[gpui::test]
fn the_speaker_plays_what_plays_with_nothing_drawn(cx: &mut TestAppContext) {
    use crate::speaker::Speaker;

    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let screen = crate::screen::Screen::new(crate::buffer::Buffer::new());
    window
        .update(cx, |view, _, cx| {
            view.video = Video::new(Some(Speaker::silent()));
            // It's drawn only once this ends.
            let mut plays = |playing: Option<&Arc<crate::screen::Screen>>| {
                let screen = playing.map(|screen| Shared(Arc::clone(screen)));
                view.session.change(|session| session.screen = screen);
                view.nudged(cx);
                view.video.speaker().unwrap().playing()
            };
            assert!(plays(Some(&screen)).is_some_and(|playing| Arc::ptr_eq(&playing, &screen)));
            assert!(plays(None).is_none());
        })
        .unwrap();
    // It's told each time what plays changes.
    let session = read(window, cx, |view| Arc::clone(&view.session));
    session.change(|session| session.screen = Some(Shared(screen)));
    cx.run_until_parked();
    assert!(read(window, cx, |view| view
        .video
        .speaker()
        .unwrap()
        .playing()
        .is_some()));
}

#[test]
fn the_stream_is_said_as_it_is() {
    let url = url::Url::parse("http://192.0.2.1/0.m3u8").unwrap();
    let full = Version {
        url: url.clone(),
        bandwidth: 8_000_000,
        codecs: Some("hvc1.2.4.L150.B0,mp4a.40.2".into()),
        resolution: Some((1920, 1080)),
        frame_rate: Some(23.976),
        range: Some("PQ".into()),
    };
    assert_eq!(
        version_said(&full),
        "1920×1080, 23.976 fps, HDR PQ, hvc1.2.4.L150.B0, mp4a.40.2, 8.0 Mbit/s"
    );
    let bare = Version {
        url,
        bandwidth: 600_000,
        codecs: None,
        resolution: None,
        frame_rate: None,
        range: None,
    };
    assert_eq!(version_said(&bare), "SDR, 600 kbit/s");
    // As a mark on the speed's slider says them.
    assert_eq!(mark_said(0, &full), "1920×1080, 8.0 Mbit/s");
    assert_eq!(mark_said(2, &bare), "Version 3, 600 kbit/s");
    let video = VideoStream {
        codec: "h264".into(),
        size: Some((1280, 710)),
        frame_rate: Some(30.0),
    };
    assert_eq!(video_said(&video), "h264, 1280×710, 30 fps");
    let bare_video = VideoStream {
        codec: "av1".into(),
        size: None,
        frame_rate: None,
    };
    assert_eq!(video_said(&bare_video), "av1");
    let sound = |codec: &str, channels, rate| SoundStream {
        codec: codec.into(),
        channels,
        rate,
    };
    assert_eq!(
        sound_said(&sound("eac3", 6, 48_000)),
        "eac3, 6 channels, 48 kHz"
    );
    assert_eq!(
        sound_said(&sound("aac", 1, 44_100)),
        "aac, 1 channel, 44.1 kHz"
    );
    assert_eq!(fps(29.97), "29.97 fps");
    assert_eq!(fps(60_000.0 / 1001.0), "59.94 fps");
    assert_eq!(fps(25.0), "25 fps");
    assert_eq!(frames(0), "0 frames");
    assert_eq!(frames(1), "1 frame");
    assert_eq!(frames(12), "12 frames");
}

/// What plays an HLS stream of two versions, the second fetched, 12 s
/// loaded ahead of its start.
fn two_versions(now: Instant) -> crate::loader::Playback {
    let url = url::Url::parse("http://192.0.2.1/video.m3u8").unwrap();
    let mut playback = crate::loader::Loader::new(
        crate::fetch::Client::default(),
        url.clone(),
        crate::loader::Start::Seconds(0.0),
        1.0,
        None,
        crate::speed::Set {
            speed: Speed::Unlimited,
            cut: false,
        },
        now,
    )
    .playback();
    playback.playhead.waiting = false;
    playback.loaded.add(0.0, 12.0);
    playback.throughput = Some(6_000_000.0);
    playback.versions = [900_000, 3_000_000]
        .map(|bandwidth| Version {
            url: url.clone(),
            bandwidth,
            codecs: None,
            resolution: None,
            frame_rate: None,
            range: None,
        })
        .into();
    playback.version = Some(1);
    playback
}

/// Each tick takes a sample of what plays, as the network is then, and
/// none while nothing plays.
#[gpui::test]
fn each_tick_takes_a_sample_of_what_plays(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let now = Instant::now();
    let samples = |cx: &mut TestAppContext| {
        read(window, cx, |view| {
            view.history().samples().iter().copied().collect::<Vec<_>>()
        })
    };
    window.update(cx, |view, _, cx| view.tick(now, cx)).unwrap();
    assert!(samples(cx).is_empty());

    window
        .update(cx, |view, _, cx| {
            view.session
                .change(|session| session.playback = Some(two_versions(now)));
            view.set_speed(Speed::Limited(8_000_000.0), false, cx);
            view.set_cut(true, cx);
            view.tick(now, cx);
        })
        .unwrap();
    let [sample] = samples(cx)[..] else {
        panic!("one sample");
    };
    assert_eq!(sample.at, now);
    assert_eq!(sample.throughput, Some(6_000_000.0));
    assert_eq!(sample.limit, Some(8_000_000.0));
    assert!(sample.cut);
    assert_eq!(sample.ahead, 12.0);
    assert_eq!(
        (sample.version, sample.bandwidth),
        (Some(1), Some(3_000_000.0))
    );

    // A file's bitrate, where it has no versions.
    window
        .update(cx, |view, _, cx| {
            view.set_speed(Speed::Unlimited, false, cx);
            view.session.change(|session| {
                let playback = session.playback.as_mut().unwrap();
                playback.versions.clear();
                playback.version = None;
                playback.bitrate = Some(2_000_000.0);
            });
            view.tick(now + Duration::from_secs(1), cx);
            view.session.change(|session| session.playback = None);
            view.tick(now + Duration::from_secs(2), cx);
        })
        .unwrap();
    let taken = samples(cx);
    assert_eq!(taken.len(), 2, "none once nothing plays");
    assert_eq!(taken[1].limit, None);
    assert_eq!(
        (taken[1].version, taken[1].bandwidth),
        (None, Some(2_000_000.0))
    );
}

/// The graphs are drawn once there are samples, and the version of the
/// picture shown is marked as playing.
#[gpui::test]
fn the_graphs_and_the_version_playing_are_drawn(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    let drawn = |cx: &mut VisualTestContext| {
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
    };
    let now = Instant::now();
    let screen = crate::screen::Screen::new(crate::buffer::Buffer::new());
    let picture = crate::decode::Picture {
        time: 0.0,
        version: Some(1),
        width: 2,
        height: 2,
        bgra: vec![0; 16],
        light: crate::picture::Light::Sdr,
    };
    assert!(crate::decode::Out::picture(&mut screen.out(0), picture));
    window
        .update(cx, |view, _, _| {
            view.session.change(|session| {
                session.playback = Some(two_versions(now));
                session.screen = Some(Shared(Arc::clone(&screen)));
            });
        })
        .unwrap();
    drawn(cx);
    assert!(cx.debug_bounds("graphs").is_none(), "no samples yet");
    window.update(cx, |view, _, cx| view.tick(now, cx)).unwrap();
    // The picture's taken as the video's drawn, after the list.
    drawn(cx);
    drawn(cx);
    assert!(cx.debug_bounds("graphs").is_some());
    let playing = cx.debug_bounds("playing").expect("one playing");
    let first = cx.debug_bounds("version-0").unwrap();
    let second = cx.debug_bounds("version-1").unwrap();
    assert!(second.contains(&playing.center()) && !first.contains(&playing.center()));
}

/// The video's column fits in the window beside the left one, however
/// large the picture it shows: the picture's fitted into it.
#[gpui::test]
fn the_video_fits_in_its_column(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(gpui::size(px(1100.), px(720.)));
    let screen = crate::screen::Screen::new(crate::buffer::Buffer::new());
    let (width, height) = (1280, 720);
    let picture = crate::decode::Picture {
        time: 0.0,
        version: None,
        width,
        height,
        bgra: vec![0; (width * height * 4) as usize],
        light: crate::picture::Light::Sdr,
    };
    assert!(crate::decode::Out::picture(&mut screen.out(0), picture));
    window
        .update(cx, |view, _, _| {
            view.session.change(|session| {
                session.playback = Some(two_versions(Instant::now()));
                session.screen = Some(Shared(Arc::clone(&screen)));
            });
        })
        .unwrap();
    for _ in 0..2 {
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
    }
    assert!(
        window
            .update(cx, |view, _, _| view.video.picture())
            .unwrap()
            .is_some()
    );
    let video = cx.debug_bounds("video").unwrap();
    assert_eq!(video.left(), LEFT_WIDTH, "{video:?}");
    assert_eq!(video.right(), px(1100.) - RIGHT_WIDTH, "{video:?}");
    // Over the log and the status bar.
    assert_eq!(video.top(), px(0.), "{video:?}");
    assert_eq!(
        video.bottom(),
        px(720.) - STATUS_BAR - LOG_HEADING - LOG_HEIGHT,
        "{video:?}"
    );
    let right = cx.debug_bounds("right-column").unwrap();
    assert_eq!(right.right(), px(1100.), "{right:?}");
}

/// The groups that show with nothing playing, by their headings: the left
/// column's, then the right's.
const GROUPS: [&str; 7] = [
    "Device",
    "Identity",
    "Paired senders",
    "Network",
    "Session",
    "Stream",
    "Fetched",
];

/// A tag made of `text`, as tests find what's drawn by.
fn tag(text: String) -> &'static str {
    text.leak()
}

/// Each group folds to its heading, and opens again, a click on its
/// heading at a time; what's folded is kept.
#[gpui::test]
fn each_group_folds_to_its_heading(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    for title in GROUPS {
        let heading = tag(format!("fold-{title}"));
        let rows = tag(format!("fold-{title}-rows"));
        assert!(shows(cx, rows), "{title} starts open");
        click(cx, heading);
        assert!(shows(cx, heading), "{title}'s heading stays");
        assert!(!shows(cx, rows), "{title} folds");
    }
    let folded = Layout::read(&scratch.folder()).folded;
    assert_eq!(folded, GROUPS.map(String::from).into());
    // Folded, what's in a group is gone with it.
    assert!(!shows(cx, "device"));
    assert!(!shows(cx, "speed"));

    click(cx, "fold-Device");
    assert!(shows(cx, "fold-Device-rows"));
    assert!(shows(cx, "device"));
    let folded = Layout::read(&scratch.folder()).folded;
    assert!(!folded.contains("Device"), "{folded:?}");
    assert!(folded.contains("Network"), "{folded:?}");
}

/// Every icon it draws is one it has: the chevrons of its groups and its
/// log, open and folded, and of the device's dropdown.
#[gpui::test]
fn every_icon_it_draws_is_one_it_has(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    let mut drawn = std::collections::BTreeSet::new();
    let mut look = |cx: &mut VisualTestContext| {
        drawn.extend(icons(cx).into_iter().map(|(path, _, _)| path));
    };
    look(cx);
    click(cx, "fold-Identity");
    click(cx, "log-toggle");
    look(cx);
    let expected = [
        "icons/chevron-down.svg",
        "icons/chevron-right.svg",
        "icons/chevron-up.svg",
        "icons/chevron-up-down.svg",
        "icons/panel-bottom.svg",
        "icons/panel-left.svg",
        "icons/panel-right.svg",
    ];
    assert_eq!(drawn, expected.map(SharedString::from).into());
    for path in drawn {
        let had = gpui::AssetSource::load(&crate::assets::Assets, &path).unwrap();
        assert!(had.is_some(), "{path} isn't one it has");
    }
}

/// The log's heading, dim, lights under the mouse, as a group's does:
/// its chevron and title then in the text's color.
#[gpui::test]
fn the_log_s_heading_lights_under_the_mouse(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    let (dim, text, lit) = cx.update(|window, cx| {
        let theme = Theme::get(window, cx);
        (theme.text_muted, theme.text, theme.surface_hover)
    });
    // The color of its chevron and title, and whether it's lit.
    let looks = |cx: &mut VisualTestContext| {
        let heading = find(cx, "log-toggle");
        let chevron = icons(cx)
            .into_iter()
            .find(|(_, at, _)| heading.contains(&at.center()))
            .expect("its chevron")
            .2;
        let title = cx
            .update(|window, _| window.painted_text_colors())
            .into_iter()
            .find(|(said, _)| said == "Log")
            .expect("its title")
            .1;
        let quads = cx.update(|window, _| window.painted_quads());
        let lit = quads
            .iter()
            .any(|&(at, background)| background == lit.into() && heading.contains(&at.center()));
        (chevron, title, lit)
    };
    assert_eq!(looks(cx), (dim, dim, false));
    hover(cx, "log-toggle");
    assert_eq!(looks(cx), (text, text, true));
    hover(cx, "fold-Device");
    assert_eq!(looks(cx), (dim, dim, false));
}

/// It opens laid out as it was kept: the panels hidden stay out of view,
/// and the groups folded stay so, there once their column shows.
#[gpui::test]
fn it_opens_laid_out_as_kept(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let kept = Layout {
        folded: ["Identity".to_owned(), "Fetched".to_owned()].into(),
        log: false,
        left: true,
        right: false,
    };
    kept.write(&scratch.folder()).unwrap();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    assert!(shows(cx, "log-toggle"));
    assert!(!shows(cx, "log-body"));
    assert!(shows(cx, "left-column"));
    assert!(!shows(cx, "right-column"));
    assert!(!shows(cx, "fold-Session"), "its groups with it");
    click(cx, "show-right");
    for title in GROUPS {
        let rows = tag(format!("fold-{title}-rows"));
        let folded = kept.folded.contains(title);
        assert_eq!(shows(cx, rows), !folded, "{title}");
    }
}

/// Hidden, a column leaves the video its room.
fn laid_out(cx: &mut VisualTestContext) -> (bool, bool, Bounds<Pixels>) {
    (
        shows(cx, "left-column"),
        shows(cx, "right-column"),
        find(cx, "center-column"),
    )
}

/// The status bar's buttons slide each panel out of view and back, and
/// it's kept: the left column's at its start, the log's and the right
/// column's at its end. The log's does what its heading does.
#[gpui::test]
fn the_status_bar_s_buttons_slide_each_panel_out_and_back(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(gpui::size(px(1100.), px(720.)));
    let bar = find(cx, "status-bar");
    assert_eq!(bar.bottom(), px(720.));
    assert_eq!(bar.size.height, STATUS_BAR);
    assert!(find(cx, "show-left").center().x < find(cx, "center-column").left());
    let ends = [find(cx, "show-log"), find(cx, "show-right")];
    assert!(ends[0].right() <= ends[1].left());
    assert!(ends[1].right() > find(cx, "center-column").right());
    for button in ["show-left", "show-log", "show-right"] {
        assert!(bar.contains(&find(cx, button).center()), "{button}");
    }
    let (left, right, video) = laid_out(cx);
    assert!(left && right);
    assert_eq!(video.left(), LEFT_WIDTH);
    assert_eq!(video.size.width, px(1100.) - LEFT_WIDTH - RIGHT_WIDTH);
    assert_eq!(video.bottom(), px(720.) - STATUS_BAR);

    click(cx, "show-left");
    let (left, right, video) = laid_out(cx);
    assert!(!left && right);
    assert_eq!(video.left(), px(0.));
    assert_eq!(video.size.width, px(1100.) - RIGHT_WIDTH);
    let kept = Layout::read(&scratch.folder());
    assert!(!kept.left && kept.right && kept.log);

    click(cx, "show-right");
    let (_, right, video) = laid_out(cx);
    assert!(!right);
    assert_eq!(video.size.width, px(1100.));
    assert!(!Layout::read(&scratch.folder()).right);

    click(cx, "show-log");
    assert!(!shows(cx, "log-body"));
    assert!(!Layout::read(&scratch.folder()).log);
    click(cx, "log-toggle");
    assert!(shows(cx, "log-body"), "as its heading does");

    click(cx, "show-left");
    click(cx, "show-right");
    let (left, right, video) = laid_out(cx);
    assert!(left && right);
    assert_eq!(video.size.width, px(1100.) - LEFT_WIDTH - RIGHT_WIDTH);
    assert_eq!(Layout::read(&scratch.folder()), Layout::default());
}

/// A column slides by the UI's fades, out past the window's edge on its
/// side: part of the way partway, and gone once they're done.
/// The window asks for a frame at a time as they slide, and none after.
#[gpui::test]
fn the_columns_slide_as_the_ui_fades(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(gpui::size(px(1100.), px(720.)));
    fade_over(cx, Duration::from_secs(1));
    click(cx, "show-left");
    click(cx, "show-right");
    cx.executor().advance_clock(Duration::from_millis(500));
    for (side, width) in [("left", LEFT_WIDTH), ("right", RIGHT_WIDTH)] {
        let slid = find(cx, format!("{side}-panel").leak());
        assert!(
            slid.size.width > px(0.) && slid.size.width < width,
            "{side}: {slid:?}"
        );
        // Out past its edge, the column as wide as it is.
        let column = find(cx, format!("{side}-column").leak());
        assert_eq!(column.size.width, width, "{side}");
        match side {
            "left" => assert_eq!(column.right(), slid.right()),
            _ => assert_eq!(column.left(), slid.left()),
        }
    }
    let video = find(cx, "center-column");
    assert_eq!(video.left(), find(cx, "left-panel").right());
    assert!(next_frame(cx), "a frame at a time");

    cx.executor().advance_clock(Duration::from_millis(600));
    assert!(!shows(cx, "left-panel"));
    assert!(!shows(cx, "right-panel"));
    assert_eq!(find(cx, "center-column").size.width, px(1100.));
    next_frame(cx);
    draw(cx);
    assert!(!next_frame(cx), "none once they're done");
}

/// The frame the window asked for, as it draws it: whether it asked.
fn next_frame(cx: &mut VisualTestContext) -> bool {
    let asked = cx.update(|window, cx| window.run_next_frame(cx));
    cx.run_until_parked();
    asked
}

/// A panel's button shows its icon in the accent color while the panel
/// shows, and says what a click does.
#[gpui::test]
fn a_panel_s_button_is_lit_while_it_shows(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    let accent = cx.update(|window, cx| Theme::get(window, cx).accent);
    let lit = |cx: &mut VisualTestContext, icon: &str| {
        let path = format!("icons/{icon}.svg");
        let (_, _, color) = icons(cx)
            .into_iter()
            .find(|(drawn, _, _)| *drawn == path)
            .expect("its icon");
        color == accent
    };
    let panels = ["panel-left", "panel-bottom", "panel-right"];
    for (button, icon) in ["show-left", "show-log", "show-right"]
        .into_iter()
        .zip(panels)
    {
        assert!(lit(cx, icon), "{icon}");
        click(cx, button);
        assert!(!lit(cx, icon), "{icon} hidden");
        let others = panels.into_iter().filter(|&other| other != icon);
        for other in others {
            assert!(lit(cx, other), "{other} with {icon} hidden");
        }
        click(cx, button);
    }

    assert_eq!(said(cx, "show-left"), ["Hide the left column"]);
    assert_eq!(said(cx, "show-log"), ["Hide the log"]);
    click(cx, "show-right");
    assert_eq!(said(cx, "show-right"), ["Show the right column"]);
}

/// What the tooltip of the button tagged `button` says, once the mouse
/// comes to rest on it from the video.
fn said(cx: &mut VisualTestContext, button: &'static str) -> Vec<String> {
    let away = find(cx, "center-column").center();
    cx.simulate_mouse_move(away, None, Modifiers::none());
    cx.run_until_parked();
    hover(cx, button);
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    let tooltip = find(cx, "tooltip");
    painted(cx)
        .into_iter()
        .filter(|(_, at)| tooltip.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect()
}

/// A line logged at `ms` milliseconds, at `level`, saying `text`.
fn logged_line(ms: u64, level: log::Level, text: &str) -> Line {
    Line {
        at: Duration::from_millis(ms),
        level,
        target: "PlayCast::loader".into(),
        text: text.to_owned().into(),
    }
}

/// Log `lines`, and draw the window.
fn log_lines(
    window: WindowHandle<PlayCast>,
    cx: &mut VisualTestContext,
    lines: impl IntoIterator<Item = Line>,
) {
    window
        .update(cx, |view, _, _| {
            for line in lines {
                view.setup.logged.push(line);
            }
        })
        .unwrap();
    draw(cx);
}

/// `count` lines, each saying which it is, from `from` on.
fn numbered(from: u64, count: u64) -> impl Iterator<Item = Line> {
    (from..from + count).map(|at| logged_line(at, log::Level::Info, &format!("line {at}")))
}

/// Whether the text `text` is painted.
fn painted_text(cx: &mut VisualTestContext, text: &str) -> bool {
    painted(cx).iter().any(|(painted, _)| painted == text)
}

/// What's logged shows in the log, the newest in view, and the heading
/// says how many lines there are.
#[gpui::test]
fn what_is_logged_shows_the_newest_in_view(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(gpui::size(px(1100.), px(720.)));
    assert!(painted_text(cx, "Nothing logged"));
    assert!(painted_text(cx, "0 lines"));
    log_lines(window, cx, numbered(0, 1));
    assert!(painted_text(cx, "line 0"));
    assert!(painted_text(cx, "1 line"));
    log_lines(window, cx, numbered(1, 99));
    assert!(shows(cx, "log-line-99"));
    assert!(painted_text(cx, "line 99"));
    assert!(!shows(cx, "log-line-0"), "the first is out of view");
    assert!(painted_text(cx, "100 lines"));
    assert!(!painted_text(cx, "Nothing logged"));
}

/// Scroll the log by `by` pixels: up, toward its first lines, if more
/// than 0.
fn scroll_log(cx: &mut VisualTestContext, by: f32) {
    let at = find(cx, "log-body").center();
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    draw(cx);
}

/// Scrolled up from the newest lines, the log stays where it is as more
/// come; scrolled back to them, it follows them again.
#[gpui::test]
fn scrolled_up_the_log_stays_where_it_is(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(gpui::size(px(1100.), px(720.)));
    log_lines(window, cx, numbered(0, 100));
    scroll_log(cx, 100_000.);
    assert!(shows(cx, "log-line-0"));
    log_lines(window, cx, numbered(100, 1));
    assert!(shows(cx, "log-line-0"), "it stays");
    assert!(!shows(cx, "log-line-100"));
    scroll_log(cx, -100_000.);
    assert!(shows(cx, "log-line-100"));
    log_lines(window, cx, numbered(101, 1));
    assert!(shows(cx, "log-line-101"), "it follows");
    assert!(!shows(cx, "log-line-0"));
}

/// A click on the log's heading slides its lines down out of view, and
/// the video takes their room; another slides them back up, with what was
/// logged meanwhile. Each is kept.
#[gpui::test]
fn the_log_slides_out_of_view_and_back(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(gpui::size(px(1100.), px(720.)));
    log_lines(window, cx, numbered(0, 1));
    assert_eq!(find(cx, "log-body").size.height, LOG_HEIGHT);

    click(cx, "log-toggle");
    assert!(!shows(cx, "log-body"));
    let video = find(cx, "video");
    assert_eq!(
        video.bottom(),
        px(720.) - STATUS_BAR - LOG_HEADING,
        "{video:?}"
    );
    // Its heading stays, over the status bar at the window's bottom.
    let heading = find(cx, "log-toggle");
    let middle = px(720.) - STATUS_BAR - LOG_HEADING / 2.;
    assert!((heading.center().y - middle).abs() <= px(1.), "{heading:?}");
    assert!(!Layout::read(&scratch.folder()).log);

    log_lines(
        window,
        cx,
        [logged_line(5, log::Level::Info, "while hidden")],
    );
    assert!(painted_text(cx, "2 lines"), "the heading counts on");
    click(cx, "log-toggle");
    assert_eq!(find(cx, "log-body").size.height, LOG_HEIGHT);
    assert!(painted_text(cx, "while hidden"));
    assert_eq!(
        find(cx, "video").bottom(),
        px(720.) - STATUS_BAR - LOG_HEADING - LOG_HEIGHT
    );
    assert!(Layout::read(&scratch.folder()).log);
}

/// The log's lines slide by the UI's fades: part of the way partway, and
/// gone once they're done.
#[gpui::test]
fn the_log_slides_as_the_ui_fades(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(gpui::size(px(1100.), px(720.)));
    fade_over(cx, Duration::from_secs(1));
    click(cx, "log-toggle");
    cx.executor().advance_clock(Duration::from_millis(500));
    let partway = find(cx, "log-body").size.height;
    assert!(
        partway > px(0.) && partway < LOG_HEIGHT,
        "{partway:?} of {LOG_HEIGHT:?}"
    );
    cx.executor().advance_clock(Duration::from_millis(600));
    assert!(!shows(cx, "log-body"));
}

/// Copy copies every line as it was logged, each on a line of its own;
/// Clear lets them go. With none, neither does anything.
#[gpui::test]
fn copy_copies_the_lines_and_clear_clears_them(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    let lines = [
        logged_line(1, log::Level::Info, "fetched main.m3u8"),
        logged_line(2, log::Level::Error, "could not decode\nframe 12"),
    ];
    log_lines(window, cx, lines.clone());
    click(cx, "log-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let said = format!("{}\n{}", lines[0].to_text(), lines[1].to_text());
    assert_eq!(copied.as_deref(), Some(said.as_str()));

    click(cx, "log-clear");
    assert!(!shows(cx, "log-line-0"));
    assert!(painted_text(cx, "Nothing logged"));
    assert!(painted_text(cx, "0 lines"));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
    click(cx, "log-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("before"), "nothing to copy");
}

/// The heading says how many errors and warnings there are, where there
/// are any; a line of many lines shows on one.
#[gpui::test]
fn errors_and_warnings_are_counted(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    log_lines(window, cx, numbered(0, 2));
    assert!(
        !painted(cx)
            .iter()
            .any(|(painted, _)| painted.contains("error"))
    );
    assert!(
        !painted(cx)
            .iter()
            .any(|(painted, _)| painted.contains("warning"))
    );
    log_lines(
        window,
        cx,
        [
            logged_line(2, log::Level::Error, "could not decode\nframe 12"),
            logged_line(3, log::Level::Error, "lost the sender"),
            logged_line(4, log::Level::Warn, "slow"),
        ],
    );
    assert!(painted_text(cx, "2 errors"));
    assert!(painted_text(cx, "1 warning"));
    assert!(painted_text(cx, "could not decode frame 12"));
}

/// What `script/install-linux --playcast` installs: the desktop file
/// named for the window's app id, which names it and its icon, and the
/// program it installs, by the same name.
#[test]
fn linux_finds_its_desktop_file_and_icon_by_its_app_id() {
    let linux = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/linux");
    let desktop = fs::read_to_string(linux.join(format!("{APP_ID}.desktop"))).unwrap();
    let lines: Vec<&str> = desktop.lines().collect();
    for line in [
        format!("StartupWMClass={APP_ID}"),
        format!("Icon={APP_ID}"),
        format!("Exec={APP_ID}"),
    ] {
        assert!(lines.contains(&line.as_str()), "no {line} in {desktop}");
    }
    let icon = linux.join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg"));
    assert!(icon.is_file(), "no {}", icon.display());
}

/// Click the element `selector`, where it's drawn.
fn click_on(cx: &mut VisualTestContext, selector: &'static str) {
    draw(cx);
    let point = at(cx, selector, 0.5);
    cx.simulate_click(point, Modifiers::none());
    cx.run_until_parked();
}

/// The window, its files in `scratch`, acting as a Plays.
fn open_as_plays(scratch: &Scratch, cx: &mut TestAppContext) -> WindowHandle<PlayCast> {
    let settings = Settings {
        device: Device::Plays,
        ..Settings::default()
    };
    settings.write(&scratch.folder()).unwrap();
    open(scratch, cx)
}

/// An advert that can't be changed.
struct Fixed;

impl Advertised for Fixed {
    fn rename(&mut self, _: &str) -> Result<(), AdvertError> {
        Err(AdvertError::Txt("fixed".into()))
    }

    fn set_txt(&mut self, _: &[(&str, &str)]) -> Result<(), AdvertError> {
        Err(AdvertError::Txt("fixed".into()))
    }
}

/// What it can do, changed, is kept and said alike. Where it can't be said,
/// what's kept and shown is what it still says.
#[gpui::test]
fn what_it_can_do_is_kept_as_it_is_said(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open_as_plays(&scratch, cx);
    let set = |capabilities: &Capabilities, cx: &mut TestAppContext| {
        window
            .update(cx, |view, _, cx| {
                view.set_capabilities(capabilities.clone(), cx);
                let Ok(Running::Plays(plays)) = &view.device else {
                    panic!("no Plays");
                };
                (view.settings().plays.clone(), plays.service("Den").txt)
            })
            .unwrap()
    };
    let stereo = Capabilities {
        channels: Some(2),
        ..Capabilities::default()
    };
    let (kept, said) = set(&stereo, cx);
    assert_eq!(kept, stereo);
    assert_eq!(Settings::read(&scratch.folder()).plays, stereo);

    window
        .update(cx, |view, _, _| {
            let Ok(Running::Plays(plays)) = &mut view.device else {
                panic!("no Plays");
            };
            plays.announce_with("Den", |_, _| Ok(Box::new(Fixed)))
        })
        .unwrap()
        .unwrap();
    assert_eq!(set(&Capabilities::default(), cx), (stereo.clone(), said));
    assert_eq!(Settings::read(&scratch.folder()).plays, stereo);
}

/// Picked, a Plays starts in place of the AirPlay device: senders pair
/// with it by a PIN alone, so no sign-in is offered, and what it says it
/// can do is set in a group of its own. Who it is on AirPlay and as a
/// Plays stays, for when it's that again.
#[gpui::test]
fn a_plays_picked_starts_in_place_of_the_airplay_device(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let on_airplay = id(window, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    assert!(shows(cx, "sign-in"));
    assert!(!shows(cx, "decodes-hevc"), "no Plays group");
    click_on(cx, "device");
    click_on(cx, "device-9");
    assert_eq!(Settings::read(&scratch.folder()).device, Device::Plays);
    let started = |cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, _| {
                let plays = view.plays().map(|plays| plays.id().to_owned());
                let airplay = view.airplay().map(|airplay| airplay.identity().id);
                (plays, airplay)
            })
            .unwrap()
    };
    let (as_plays, none) = started(cx);
    let as_plays = as_plays.expect("a Plays");
    assert_eq!(none, None, "no AirPlay device beside it");
    assert!(!shows(cx, "sign-in"));
    for codec in Codec::ALL {
        let switch = format!("decodes-{}", codec.key()).leak();
        assert!(shows(cx, switch), "{switch}");
    }
    assert!(shows(cx, "hdr-pq") && shows(cx, "screen") && shows(cx, "channels"));

    let pick = |device, cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, cx| view.pick_device(device, cx))
            .unwrap();
        started(cx)
    };
    assert_eq!(pick(Device::AppleTv4k, cx), (None, Some(on_airplay)));
    assert_eq!(pick(Device::Plays, cx), (Some(as_plays), None));
}

/// Picked, a DLNA renderer starts in place of the AirPlay device: anyone
/// casts to it, so no sign-in is offered and none is paired, and it sets
/// nothing of its own. What it's known by stays, as the TV and as the
/// set-top box, for when it's that again.
#[gpui::test]
fn a_renderer_picked_starts_in_place_of_the_airplay_device(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let listed = |cx: &mut VisualTestContext, text: &str| painted_text(cx, text);
    assert!(listed(cx, "Paired senders"));
    let udn = kept::udn(&scratch.folder());
    click_on(cx, "device");
    click_on(cx, "device-4");
    assert_eq!(Settings::read(&scratch.folder()).device, Device::DlnaTv);
    let pick = |device, cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, cx| {
                view.pick_device(device, cx);
                view.dlna().map(|dlna| dlna.udn().to_owned())
            })
            .unwrap()
    };
    for device in [Device::DlnaTv, Device::DlnaBox] {
        assert_eq!(pick(device, cx).as_ref(), Some(&udn), "{device:?}");
        cx.run_until_parked();
        draw(cx);
        assert!(!shows(cx, "sign-in") && !shows(cx, "decodes-hevc"));
        assert!(!listed(cx, "Paired senders"));
        assert!(listed(cx, &udn), "its id");
    }
    assert_eq!(pick(Device::Plays, cx), None);
    assert_eq!(pick(Device::DlnaTv, cx), Some(udn));
}

/// Picked, a Google Cast device starts in place of the AirPlay device:
/// anyone casts to it, so no sign-in is offered and none is paired. Its id
/// and its certificate stay as it's another, till its button makes a new
/// certificate, which is kept, its id the same.
#[gpui::test]
fn a_cast_device_picked_keeps_its_certificate_till_its_changed(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    assert!(!shows(cx, "change-certificate"));
    let first = CastIdentity::read(&scratch.folder()).unwrap();
    click_on(cx, "device");
    click_on(cx, "device-6");
    let kept = Settings::read(&scratch.folder()).device;
    assert_eq!(kept, Device::GoogleTvStreamer);
    let started = |cx: &mut VisualTestContext| {
        let started = window
            .update(cx, |view, _, _| {
                let chromecast = view.chromecast()?;
                assert!(TcpStream::connect(chromecast.address()).is_ok());
                Some(chromecast.identity().clone())
            })
            .unwrap();
        cx.run_until_parked();
        draw(cx);
        started
    };
    let pick = |device, cx: &mut VisualTestContext| {
        window
            .update(cx, |view, _, cx| view.pick_device(device, cx))
            .unwrap();
        started(cx)
    };
    for device in [
        Device::GoogleTvStreamer,
        Device::ChromecastHd,
        Device::Chromecast,
    ] {
        assert_eq!(pick(device, cx).as_ref(), Some(&first), "{device:?}");
        assert!(!shows(cx, "sign-in") && !shows(cx, "decodes-hevc"));
        assert!(!painted_text(cx, "Paired senders"));
        assert!(painted_text(cx, &first.id), "its id");
    }
    assert_eq!(pick(Device::Plays, cx), None);
    assert_eq!(pick(Device::Chromecast, cx), Some(first.clone()));

    click_on(cx, "change-certificate");
    let second = started(cx).expect("on the network again");
    assert_eq!(second.id, first.id);
    assert_ne!(second.certificate, first.certificate);
    let kept = CastIdentity::read(&scratch.folder()).unwrap();
    assert_eq!(kept, second, "kept");
    assert_eq!(pick(Device::Plays, cx), None);
    assert_eq!(pick(Device::Chromecast, cx), Some(second));
}

/// With nowhere to keep it, a Cast device is still who it was as it's
/// another and back, for as long as the window is open.
#[gpui::test]
fn a_cast_device_kept_nowhere_is_who_it_was(cx: &mut TestAppContext) {
    let window = open_keeping(None, cx);
    let mut picked = |device| {
        window
            .update(cx, |view, _, cx| {
                view.pick_device(device, cx);
                view.chromecast()
                    .map(|chromecast| chromecast.identity().clone())
            })
            .unwrap()
    };
    let first = picked(Device::Chromecast).expect("on the network");
    assert_eq!(picked(Device::Plays), None);
    assert_eq!(picked(Device::GoogleTvStreamer), Some(first));
}

/// Each device's name and model fit the menu, and its name the button that
/// opens it, in the font it's drawn in: none is cut short.
#[test]
fn each_device_is_named_whole() {
    let scratch = Scratch::new();
    let mut cx = TestAppContext::with_native_text();
    let window = open(&scratch, &mut cx);
    let cx = &mut VisualTestContext::from_window(window.into(), &cx);
    cx.run_until_parked();
    for device in Device::ALL {
        window
            .update(cx, |view, _, cx| view.pick_device(device, cx))
            .unwrap();
        cx.run_until_parked();
        let button = find(cx, "device");
        let named = |(text, at): &(gpui::SharedString, _)| {
            text.as_ref() == device.name() && button.contains(&Bounds::center(at))
        };
        assert!(painted(cx).iter().any(named), "{device:?} on the button");
    }
    click_on(cx, "device");
    for device in Device::ALL {
        for said in [device.name(), device.model()] {
            assert!(painted_text(cx, said), "{said:?} in the menu");
        }
    }
}

/// What a Plays says it can do is set in the window: each codec and kind
/// of HDR switched, and its screen and sound picked. Each is kept, and
/// said at once.
#[gpui::test]
fn what_a_plays_can_do_is_set_in_the_window(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let window = open_as_plays(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let set = |cx: &mut VisualTestContext| {
        let (set, said) = window
            .update(cx, |view, _, _| {
                let txt = view.plays().unwrap().service("PlayCast").txt;
                let said = Capabilities::from_txt(|key| {
                    txt.iter()
                        .find(|(said, _)| said == key)
                        .map(|(_, value)| value.as_str())
                });
                (view.settings().plays.clone(), said)
            })
            .unwrap();
        assert_eq!(said, set, "said as it's set");
        assert_eq!(Settings::read(&scratch.folder()).plays, set, "kept");
        set
    };
    assert_eq!(set(cx), kept::plays_default());
    click_on(cx, "decodes-hevc");
    assert!(!set(cx).decodes(Codec::Hevc));
    click_on(cx, "decodes-hevc");
    assert!(set(cx).decodes(Codec::Hevc));
    click_on(cx, "hdr-pq");
    assert_eq!(set(cx).hdr, [Hdr::Hlg].into());
    click_on(cx, "screen-1080p");
    assert_eq!(set(cx).screen, Some((1920, 1080)));
    click_on(cx, "screen-None");
    assert_eq!(set(cx).screen, None);
    click_on(cx, "channels-5.1");
    assert_eq!(set(cx).channels, Some(6));
}

/// A Plays paired is listed by the name it said, and forgotten by its
/// button: gone from what's kept, and from the list.
#[gpui::test]
fn a_plays_paired_is_listed_by_its_name_and_forgotten(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let mut identity = kept::plays_identity(&scratch.folder());
    let sender = peers::Controller {
        id: "3F2A1B0C".into(),
        key: [7; 32],
    };
    identity.senders.push((sender, Some("Den laptop".into())));
    kept::keep_plays_identity(&scratch.folder(), &identity).unwrap();
    let window = open_as_plays(&scratch, cx);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let listed = |cx: &mut VisualTestContext| {
        painted(cx)
            .iter()
            .any(|(text, _)| text.as_ref() == "Den laptop")
    };
    assert!(listed(cx));
    click_on(cx, "forget-0");
    assert!(kept::plays_identity(&scratch.folder()).senders.is_empty());
    assert!(!listed(cx));
}
