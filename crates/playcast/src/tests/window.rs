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
    cx.update(set_up);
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
    // The slider's knob is where the speed is.
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let knob = cx.debug_bounds("speed-knob").expect("the speed's knob");
    let kept_at = along(cx, kept.speed.share() as f32);
    assert!((knob.center().x - kept_at.x).abs() < px(0.5), "{knob:?}");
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

/// Where the speed's slider is at `share`: where its knob's center is
/// then, which goes from half the knob's width in from its start to as
/// far in from its end.
fn along(cx: &mut VisualTestContext, share: f32) -> gpui::Point<gpui::Pixels> {
    let bounds = cx.debug_bounds("speed").expect("the speed's slider");
    let knob = cx.debug_bounds("speed-knob").expect("the speed's knob");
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
    let point = along(cx, 0.25);
    cx.simulate_mouse_down(point, MouseButton::Left, none);
    let Speed::Limited(pressed) = speed(cx) else {
        panic!("limited once pressed")
    };
    assert!(
        (Speed::Limited(pressed).share() - 0.25).abs() < 0.01,
        "{pressed}"
    );
    let point = along(cx, 0.5);
    cx.simulate_mouse_move(point, MouseButton::Left, none);
    let slid = speed(cx);
    assert!((slid.share() - 0.5).abs() < 0.01, "{slid:?}");
    assert_eq!(
        Settings::read(&scratch.folder()).speed,
        Speed::Unlimited,
        "not kept while it slides"
    );
    let point = along(cx, 0.5);
    cx.simulate_mouse_up(point, MouseButton::Left, none);
    assert_eq!(Settings::read(&scratch.folder()).speed, slid);
    // Past its end, it's unlimited.
    let point = along(cx, 0.9);
    cx.simulate_mouse_down(point, MouseButton::Left, none);
    let point = at(cx, "speed", 1.5);
    cx.simulate_mouse_move(point, MouseButton::Left, none);
    let point = at(cx, "speed", 1.5);
    cx.simulate_mouse_up(point, MouseButton::Left, none);
    assert_eq!(speed(cx), Speed::Unlimited);
    assert_eq!(Settings::read(&scratch.folder()).speed, Speed::Unlimited);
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
                view.airplay().unwrap().network()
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
    let right = cx.debug_bounds("right-column").unwrap();
    assert_eq!(right.right(), px(1100.), "{right:?}");
}
