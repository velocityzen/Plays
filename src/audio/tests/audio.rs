use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;

use airplay::fake::{FakeReceiver, Kind};
use gpui::TestAppContext;

use super::*;
use crate::cast::pairings::Pairings;
use crate::files::Folder;
use crate::testing::wait_until;

/// Whether the devices `open_slowly` opens are ready: each waits for
/// it, however long the test takes to say so.
static READY: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// The threads devices were opened on.
static OPENED_ON: Mutex<Vec<ThreadId>> = Mutex::new(Vec::new());

/// Opens any device, once it is ready, as some take a while to.
fn open_slowly(_: &mut AudioOutput, id: Option<&str>, _: OnEvent) -> Result<Playing, OpenError> {
    OPENED_ON.lock().unwrap().push(std::thread::current().id());
    let (ready, readied) = &READY;
    let ready = ready.lock().unwrap();
    drop(readied.wait_while(ready, |ready| !*ready));
    Ok(Playing {
        id: id.map(str::to_owned),
        name: id.unwrap_or("Speakers").into(),
        rate: 44_100,
        channels: 2,
    })
}

fn set_ready(now: bool) {
    let (ready, readied) = &READY;
    *ready.lock().unwrap() = now;
    readied.notify_all();
}

fn playing(cx: &TestAppContext) -> Option<String> {
    cx.read(|cx| match AudioEngine::route(cx) {
        Some(Route::Device { playing, .. }) => Some(playing.name.clone()),
        _ => None,
    })
}

#[gpui::test]
fn opens_devices_without_the_app_waiting_for_them(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Settings::default());
        AudioEngine::start_with(
            Devices {
                local: Local {
                    list: Vec::new,
                    is_connected: |_| true,
                    open: open_slowly,
                    watch: drop,
                },
                bluetooth: Bluetooth::NONE,
                speakers: None,
            },
            cx,
        );
    });
    assert_eq!(playing(cx), None, "the app went on while it opened");
    set_ready(true);
    wait_until(cx, |cx| playing(cx).is_some());
    assert_eq!(playing(cx).as_deref(), Some("Speakers"));

    set_ready(false);
    cx.update(|cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.audio_output.device = Some(AudioDevice {
                id: "desk".into(),
                name: "Desk".into(),
            });
        });
    });
    assert_eq!(playing(cx), None, "the app went on while it opened");
    let shown = cx.read(AudioEngine::device_description);
    assert_eq!(shown, "Opening Desk…");
    set_ready(true);
    wait_until(cx, |cx| playing(cx).is_some());
    assert_eq!(playing(cx).as_deref(), Some("desk"));

    let ui = std::thread::current().id();
    let opened_on = OPENED_ON.lock().unwrap();
    assert_eq!(opened_on.len(), 2);
    assert!(
        opened_on.iter().all(|&thread| thread != ui),
        "opened on the UI thread"
    );
}

#[gpui::test]
fn the_outputs_listed_are_those_of_the_last_list_started_of_those_done(cx: &mut TestAppContext) {
    let output = |id: &str| DeviceInfo {
        id: id.into(),
        name: id.into(),
        bluetooth: false,
        built_in_speakers: false,
    };
    cx.update(|cx| {
        cx.set_global(Settings::default());
        AudioEngine::start_silent(cx);
        let engine = cx.global_mut::<AudioEngine>();
        let listed = |engine: &AudioEngine| {
            engine
                .listed
                .iter()
                .map(|d| d.id.clone())
                .collect::<Vec<_>>()
        };
        let (first, second) = (engine.start_listing(), engine.start_listing());
        assert!(engine.take_listed(second, vec![output("desk")]));
        assert!(
            !engine.take_listed(first, vec![]),
            "found before the second"
        );
        assert_eq!(listed(engine), ["desk"]);
        let (third, fourth) = (engine.start_listing(), engine.start_listing());
        assert!(engine.take_listed(third, vec![output("desk"), output("tv")]));
        assert_eq!(listed(engine), ["desk", "tv"], "found after the second");
        assert!(
            !engine.take_listed(fourth, vec![output("desk"), output("tv")]),
            "as they were"
        );
        assert!(
            !engine.take_listed(third, vec![]),
            "found before the fourth"
        );
        let fifth = engine.start_listing();
        assert!(engine.take_listed(fifth, vec![]));
        assert!(listed(engine).is_empty());
    });
}

/// Leases on a device share its output, which closes as the last of them
/// is let go of, in whatever order, and not before; one taken after is on
/// a new one. Without the engine, there's none.
#[gpui::test]
fn a_devices_output_closes_as_the_last_lease_on_it_is_let_go_of(cx: &mut TestAppContext) {
    let device = |id: &str| AudioDevice {
        id: id.into(),
        name: id.into(),
    };
    let (tv, desk) = (device("tv"), device("desk"));
    cx.update(|cx| {
        cx.set_global(Settings::default());
        assert!(AudioEngine::lease(&tv, cx).is_none(), "no engine");
        AudioEngine::start_silent(cx);
        let first = AudioEngine::lease(&tv, cx).unwrap();
        let second = AudioEngine::lease(&tv, cx).unwrap();
        let other = AudioEngine::lease(&desk, cx).unwrap();
        assert!(Arc::ptr_eq(first.mixer(), second.mixer()), "shared");
        assert!(!Arc::ptr_eq(first.mixer(), other.mixer()));
        assert_eq!((first.device(), other.device()), (&tv, &desk));
        assert_eq!(AudioEngine::other_outputs(cx), 2);

        let played_into = first.mixer().clone();
        drop(first);
        assert_eq!(AudioEngine::other_outputs(cx), 2, "held still");
        drop(second);
        assert_eq!(AudioEngine::other_outputs(cx), 1, "closed with the last");
        let again = AudioEngine::lease(&tv, cx).unwrap();
        assert!(!Arc::ptr_eq(again.mixer(), &played_into), "a new one");
        assert_eq!(AudioEngine::other_outputs(cx), 2);
        drop(other);
        drop(again);
        assert_eq!(AudioEngine::other_outputs(cx), 0);
    });
}

/// Outputs closed aren't kept, however many are leased and let go of.
#[gpui::test]
fn outputs_let_go_of_arent_kept(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Settings::default());
        AudioEngine::start_silent(cx);
        let tv = AudioDevice {
            id: "tv".into(),
            name: "TV".into(),
        };
        let kept = AudioEngine::lease(&tv, cx);
        for at in 0..100 {
            let device = AudioDevice {
                id: format!("{at}"),
                name: format!("Device {at}"),
            };
            drop(AudioEngine::lease(&device, cx));
        }
        assert!(cx.global::<AudioEngine>().others.len() <= 2);
        assert_eq!(AudioEngine::other_outputs(cx), 1);
        drop(kept);
    });
}

/// What plays goes to the output it plays through alone: the app's, or a
/// device's; and no longer, once something else plays, or nothing.
#[gpui::test]
fn what_plays_goes_to_the_output_it_plays_through_alone(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Settings::default());
        let song = |title: &str| NowPlaying {
            title: title.into(),
            ..NowPlaying::default()
        };
        AudioEngine::show(None, Some(song("Unheard")), cx);
        assert_eq!(AudioEngine::shown(None, cx), None, "no engine");
        AudioEngine::start_silent(cx);
        let tv = AudioDevice {
            id: "tv".into(),
            name: "TV".into(),
        };
        let lease = AudioEngine::lease(&tv, cx).unwrap();
        AudioEngine::show(None, Some(song("Here")), cx);
        assert_eq!(AudioEngine::shown(None, cx), Some(song("Here")));
        assert_eq!(AudioEngine::shown(Some(&tv), cx), None);
        AudioEngine::show(Some(&tv), Some(song("There")), cx);
        assert_eq!(AudioEngine::shown(None, cx), None);
        assert_eq!(AudioEngine::shown(Some(&tv), cx), Some(song("There")));
        AudioEngine::show(None, None, cx);
        assert_eq!(AudioEngine::shown(None, cx), None);
        assert_eq!(AudioEngine::shown(Some(&tv), cx), None);
        drop(lease);
    });
}

/// What to show isn't dropped with a routing that a later one makes moot: the
/// speaker opened shows what plays by then, first. Later, it's told what
/// changes, and nothing for the same again.
#[test]
fn a_speaker_shows_what_was_told_before_it_was_routed_to() {
    let speaker = FakeReceiver::start(Kind::OldSpeaker);
    let pairings = Arc::new(Pairings::load(&Folder::app(), None));
    let speakers = Arc::new(Speakers::with(vec![speaker.device()], pairings));
    let id = speakers.list()[0].id.clone();
    let devices = Arc::new(Devices {
        local: Local {
            list: Vec::new,
            is_connected: |_| false,
            open: none_there,
            watch: drop,
        },
        bluetooth: Bluetooth::NONE,
        speakers: Some(speakers),
    });
    let (events, _heard) = futures::channel::mpsc::unbounded();
    let (device, requests) = mpsc::channel();
    let mut output = Output {
        mixer: output::mixer(Time::System),
        now: RefCell::default(),
        device,
        route: Route::Unavailable("not routed yet".into()),
        wanted: AudioOutputSettings::default(),
        generation: 0,
        watch: None,
    };
    let song = |title: &str| NowPlaying {
        title: title.into(),
        ..NowPlaying::default()
    };
    let to = |id: &str| AudioOutputSettings {
        device: Some(AudioDevice {
            id: id.into(),
            name: id.into(),
        }),
        ..AudioOutputSettings::default()
    };
    // All asked for before its thread looks.
    output.show(Some(&song("Before")));
    output.route_to(to("elsewhere"), 1, Arc::clone(&devices));
    output.show(Some(&song("First")));
    output.route_to(to(&id), 2, devices);
    let mixer = output.mixer.clone();
    let thread = std::thread::spawn(move || device_thread(mixer, requests, events));
    let titles = |state: &airplay::fake::State| -> Vec<String> {
        let titles = state.shown.iter().filter_map(|shown| shown.item(b"minm"));
        titles.map(str::to_owned).collect()
    };
    assert!(speaker.wait_for(|state| titles(state) == ["First"]));
    output.show(Some(&song("First")));
    output.show(Some(&song("Second")));
    assert!(speaker.wait_for(|state| titles(state) == ["First", "Second"]));
    drop(output);
    thread.join().unwrap();
}

/// Opens no device: none is connected.
fn none_there(_: &mut AudioOutput, _: Option<&str>, _: OnEvent) -> Result<Playing, OpenError> {
    Err(OpenError::Missing)
}

/// Settings saying whether to wait for a device now, a device's output
/// playing through it plays on, going by them from then on; one that
/// isn't is opened again by them.
#[gpui::test]
fn device_outputs_go_by_whether_to_wait_for_their_devices(cx: &mut TestAppContext) {
    let device = |id: &str| AudioDevice {
        id: id.into(),
        name: id.into(),
    };
    cx.update(|cx| {
        cx.set_global(Settings::default());
        AudioEngine::start_silent(cx);
        let (tv, desk) = (device("tv"), device("desk"));
        let (tv, desk) = (
            AudioEngine::lease(&tv, cx).unwrap(),
            AudioEngine::lease(&desk, cx).unwrap(),
        );
        let wait = !cx.global::<Settings>().audio_output.wait_for_device;
        let engine = cx.global_mut::<AudioEngine>();
        engine.devices = Some(Arc::new(Devices {
            local: Local {
                list: Vec::new,
                is_connected: |_| false,
                open: none_there,
                watch: drop,
            },
            bluetooth: Bluetooth::NONE,
            speakers: None,
        }));
        let playing = Route::Device {
            playing: Playing {
                id: Some("tv".into()),
                name: "tv".into(),
                rate: 48_000,
                channels: 2,
            },
            missing: None,
        };
        tv.output.output.borrow_mut().route = playing.clone();
        desk.output.output.borrow_mut().route = Route::Waiting("desk".into());

        engine.others_wait_for_devices(wait);
        let tv = tv.output.output.borrow();
        assert_eq!(tv.route, playing, "plays on");
        assert_eq!(tv.wanted.wait_for_device, wait);
        let desk = desk.output.output.borrow();
        assert_eq!(desk.route, Route::Opening("desk".into()), "opened again");
        assert_eq!(desk.wanted.wait_for_device, wait);
    });
}

/// What the windows were asked: each output picked no longer, each PIN
/// wanted, by its device's name and what it asks for, and what each
/// speaker asked for, by its device's name, or none for the app's.
#[derive(Default)]
struct Asked {
    unpicked: Vec<String>,
    pins: Vec<(String, Asks)>,
    commands: Vec<(Option<String>, Command)>,
}

/// `Windows` that note in `asked` what they're asked.
fn noting(asked: &Rc<RefCell<Asked>>) -> Windows {
    let (unpicked, pins, commands) = (Rc::clone(asked), Rc::clone(asked), Rc::clone(asked));
    Windows {
        ask_for_pin: Rc::new(move |device, asks, _, _| {
            pins.borrow_mut().pins.push((device.name, asks));
        }),
        unpick: Rc::new(move |id, _| unpicked.borrow_mut().unpicked.push(id.into())),
        speaker_asks: Rc::new(move |device, command, _| {
            let named = device.map(|device| device.name);
            commands.borrow_mut().commands.push((named, command));
        }),
    }
}

/// The app's Settings picking device `den`, and an engine that plays
/// nowhere, with no devices to pair with.
fn picking_den(cx: &mut App) -> (AudioDevice, Arc<Devices>) {
    let den = AudioDevice {
        id: "den".into(),
        name: "Den".into(),
    };
    let mut settings = Settings::default();
    settings.audio_output.device = Some(den.clone());
    cx.set_global(settings);
    AudioEngine::start_silent(cx);
    let devices = Devices {
        local: Local {
            list: Vec::new,
            is_connected: |_| true,
            open: none_there,
            watch: drop,
        },
        bluetooth: Bluetooth::NONE,
        speakers: None,
    };
    (den, Arc::new(devices))
}

/// An output picked no longer is picked in Settings no longer, and the
/// windows are told, for the blocks playing through it; one wanting its
/// PIN, or its password, has them ask for it.
#[gpui::test]
fn the_windows_are_asked_what_only_they_can_do(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (den, devices) = picking_den(cx);
        let asked = Rc::default();
        cx.set_global(noting(&asked));
        AudioEngine::unpick("den", cx);
        assert_eq!(cx.global::<Settings>().audio_output.device, None);
        AudioEngine::ask_for_pin(den, Asks::Password, devices, cx);
        let asked = asked.borrow();
        assert_eq!(asked.unpicked, ["den"]);
        assert_eq!(asked.pins, [("Den".to_owned(), Asks::Password)]);
    });
}

/// Without the app's windows, as an engine of its own, an output picked
/// no longer is still picked in Settings no longer, and a PIN wanted is
/// asked of no one.
#[gpui::test]
fn without_windows_the_engine_asks_nothing_of_them(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (den, devices) = picking_den(cx);
        assert!(!cx.has_global::<Windows>());
        AudioEngine::unpick("den", cx);
        assert_eq!(cx.global::<Settings>().audio_output.device, None);
        // Asked of no one, and nothing fails.
        AudioEngine::ask_for_pin(den, Asks::Pin, devices, cx);
    });
}

/// A test's hooks count each Bluetooth device being connected, and say a
/// change as each is.
#[test]
fn a_tests_hooks_count_each_device_connecting_and_say_when_it_is() {
    use std::sync::atomic::Ordering;

    use super::hooks::{BRINGING, Hooked};
    use crate::testing::changes_here;

    let said = changes_here();
    Hooked::bringing();
    assert!(BRINGING.load(Ordering::SeqCst) > 0);
    assert_eq!(changes_here(), said, "connected already");
    Hooked::brought();
    assert_eq!(changes_here(), said + 1);
}
