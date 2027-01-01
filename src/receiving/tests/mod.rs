use std::cell::RefCell;
use std::net::{Ipv4Addr, SocketAddr};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};
use network::events::Receiver as Heard;
use network::lock;
use network::mdns::AdvertError;
use peers::{Event, Load, Paired, Pick, Sender, State, Subtitles};

use super::*;
use crate::block::Block;
use crate::cast::fake::FakeTarget;
use crate::cast::{Casting, Shows};
use crate::player_window::PlayerWindowHandle;
use crate::settings::Save;
use crate::testing::{self, fixture, wait_until};
use media::hdr::ColorFormat;
use media::testing::http;

/// What was advertised, in turn: `start <instance> <port>`, `rename
/// <instance>`, `withdraw`; and what each TXT record said it can do, as
/// it started and as it said it again.
#[derive(Clone, Default)]
pub(super) struct Adverts(Rc<RefCell<Vec<String>>>, Rc<RefCell<Vec<Capabilities>>>);

impl Adverts {
    fn said(&self) -> Vec<String> {
        self.0.borrow().clone()
    }

    fn told(&self) -> Vec<Capabilities> {
        self.1.borrow().clone()
    }

    fn advertise(&self) -> Advertise {
        let Self(said, told) = self.clone();
        Rc::new(move |host, service| {
            let txt = super::pairs(&service.txt);
            let id = txt.iter().find(|(key, _)| *key == "id").map(|(_, id)| *id);
            assert_eq!(service.kind, peers::SERVICE);
            assert_eq!(Some(host), id.map(advert::host).as_deref());
            said.borrow_mut()
                .push(format!("start {} {}", service.instance, service.port));
            told.borrow_mut().push(read(&txt));
            Ok(Box::new(Recorded(said.clone(), told.clone())))
        })
    }
}

/// What a TXT record says it can do.
fn read(txt: &[(&str, &str)]) -> Capabilities {
    Capabilities::from_txt(|key| {
        txt.iter()
            .find(|(found, _)| *found == key)
            .map(|(_, value)| *value)
    })
}

struct Recorded(Rc<RefCell<Vec<String>>>, Rc<RefCell<Vec<Capabilities>>>);

impl Advertised for Recorded {
    fn rename(&mut self, instance: &str) -> Result<(), AdvertError> {
        self.0.borrow_mut().push(format!("rename {instance}"));
        Ok(())
    }

    fn set_txt(&mut self, txt: &[(&str, &str)]) -> Result<(), AdvertError> {
        self.1.borrow_mut().push(read(txt));
        Ok(())
    }
}

impl Drop for Recorded {
    fn drop(&mut self) {
        self.0.borrow_mut().push("withdraw".into());
    }
}

/// The app, its adverts recorded, receiving as `on` says.
pub(super) fn app(cx: &mut TestAppContext, on: bool) -> (Adverts, VisualTestContext) {
    let (_, mut cx) = testing::start(cx);
    let adverts = Adverts::default();
    cx.update(|_, cx| Receiving::advertise_with(adverts.advertise(), cx));
    if on {
        turn(&mut cx, true);
    }
    (adverts, cx)
}

pub(super) fn turn(cx: &mut VisualTestContext, on: bool) {
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.casting.receive = on));
    wait_until(cx, |cx| cx.update(|cx| Receiving::port(cx).is_some()) == on);
}

pub(super) fn at(cx: &mut VisualTestContext) -> SocketAddr {
    let port = cx.update(|_, cx| Receiving::port(cx)).expect("receiving");
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// What `work` gives, run on a thread of its own, the app running
/// meanwhile, as what it asks of the app may wait for it.
pub(super) fn meanwhile<T: Send + 'static>(
    cx: &mut VisualTestContext,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (done, result) = mpsc::channel();
    thread::spawn(move || {
        done.send(work()).unwrap();
        testing::changed();
    });
    let mut got = None;
    wait_until(cx, |_| {
        got = result.try_recv().ok();
        got.is_some()
    });
    got.unwrap()
}

/// The PIN shown, once it is.
pub(super) fn pin_shown(cx: &mut VisualTestContext) -> String {
    wait_until(cx, |cx| cx.update(|cx| Receiving::pin_window(cx).is_some()));
    cx.update(|_, cx| {
        let window = Receiving::pin_window(cx).unwrap();
        window.read(cx).unwrap().pin().to_owned()
    })
}

/// Paired with the receiver, by the PIN it shows.
pub(super) fn paired(cx: &mut VisualTestContext) -> Paired {
    let at = at(cx);
    let pairing = meanwhile(cx, move || peers::pair(&[at], "Den")).expect("pairing starts");
    let pin = pin_shown(cx);
    let paired = meanwhile(cx, move || pairing.finish(&pin)).expect("paired");
    wait_until(cx, |cx| cx.update(|cx| Receiving::pin_window(cx).is_none()));
    paired
}

/// Connected to the receiver, paired with it.
pub(super) fn connected(cx: &mut VisualTestContext) -> (Sender, Heard<Event>) {
    let paired = paired(cx);
    let at = at(cx);
    meanwhile(cx, move || Sender::connect(&[at], &paired, "Den", "1.0")).expect("connected")
}

/// A load of the fixture `name`, served over HTTP.
pub(super) fn load_of(name: &str) -> Load {
    let at = http::serve(fixture(name).parent().unwrap().to_owned(), None);
    Load {
        url: format!("http://{at}/{name}"),
        certificate: None,
        title: "Holiday".into(),
        artist: None,
        album: None,
        album_artist: None,
        cover: None,
        start: 0.0,
        autoplay: false,
        volume: 1.0,
        muted: false,
        speed: 1.0,
        video: Pick::Default,
        audio: Pick::Default,
        subtitles: None,
        changes: peers::Changes::default(),
        cast: String::new(),
    }
}

/// The player windows open.
pub(super) fn windows(cx: &mut TestAppContext) -> Vec<PlayerWindowHandle> {
    cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(PlayerWindowHandle::of)
            .collect()
    })
}

/// The block playing what's cast, if its file has opened, and its
/// window.
fn found(cx: &mut TestAppContext) -> Option<(PlayerWindowHandle, Entity<Block>)> {
    cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(PlayerWindowHandle::of)
            .find_map(|window| {
                let block = window
                    .read(cx)
                    .ok()?
                    .all_blocks()
                    .into_iter()
                    .find(|block| {
                        block.read(cx).label() == Some("Holiday")
                            && block.read(cx).player().info().is_some()
                    })?;
                Some((window, block))
            })
    })
}

/// The block playing what's cast, once its file has opened, and its
/// window: ticked, as its window ticks it, so it has said so.
fn received(cx: &mut VisualTestContext) -> (PlayerWindowHandle, Entity<Block>) {
    let mut got = None;
    wait_until(cx, |cx| {
        got = found(cx);
        got.is_some()
    });
    testing::wait_until_caught_up(cx, Duration::ZERO);
    got.unwrap()
}

/// The next thing the sender is told, once it is.
pub(super) fn next_event(
    cx: &mut VisualTestContext,
    events: Heard<Event>,
) -> (Event, Heard<Event>) {
    meanwhile(cx, move || {
        let mut events = events;
        let event = network::events::wait(&mut events).expect("an event");
        (event, events)
    })
}

#[gpui::test]
fn nothing_is_advertised_or_listened_on_until_receiving_is_on(cx: &mut TestAppContext) {
    let (adverts, mut cx) = app(cx, false);
    cx.run_until_parked();
    assert_eq!(adverts.said(), Vec::<String>::new());
    assert_eq!(cx.update(|_, cx| Receiving::port(cx)), None);

    turn(&mut cx, true);
    let port = cx.update(|_, cx| Receiving::port(cx)).unwrap();
    let name = computer::name();
    assert_eq!(adverts.said(), [format!("start {name} {port}")]);

    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.casting.receive_name = "Den".into()));
    cx.run_until_parked();
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.casting.receive_name = String::new())
    });
    cx.run_until_parked();
    turn(&mut cx, false);
    assert_eq!(
        adverts.said(),
        [
            format!("start {name} {port}"),
            "rename Den".into(),
            format!("rename {name}"),
            "withdraw".into()
        ]
    );
    // Off, it's no longer there to connect to.
    let gone = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port));
    assert!(gone.is_err());
}

/// Other Plays show it by its name in Settings, else by this computer's,
/// each fitted as a name is, else as Plays.
#[test]
fn it_goes_by_a_name_fitted_as_settings_take_one() {
    assert_eq!(shown_name("Den", "Mac"), "Den");
    assert_eq!(shown_name(" ", "Mac"), "Mac");
    assert_eq!(shown_name("", &"é".repeat(40)), "é".repeat(31), "cut short");
    assert_eq!(shown_name("", "\u{202e}Mac"), "Mac");
    assert_eq!(shown_name("\u{202e}Den", "Mac"), "Den", "as a file had it");
    assert_eq!(shown_name("", "\u{7}"), "Plays");
}

#[test]
fn its_addresses_go_by_a_name_of_its_own() {
    assert_eq!(advert::host("0123456789abcdef"), "plays-01234567.local.");
    assert_eq!(advert::host("abc"), "plays-abc.local.");
}

fn screen(id: u32, across: f32, down: f32) -> screens::Screen {
    screens::Screen {
        id,
        name: format!("Screen {id}"),
        bounds: gpui::Bounds::new(
            gpui::point(gpui::px(0.), gpui::px(0.)),
            gpui::size(gpui::px(across), gpui::px(down)),
        ),
        built_in: false,
    }
}

#[gpui::test]
fn it_says_what_it_can_do_and_says_it_again_as_its_screens_change(cx: &mut TestAppContext) {
    let (adverts, mut cx) = app(cx, false);
    let small = vec![screen(1, 1920., 1080.)];
    cx.update(|_, cx| screens::hooks::remember(small.clone(), cx));
    turn(&mut cx, true);
    let told = adverts.told();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].screen, Some((1920, 1080)));
    assert_eq!(
        told[0].decodes,
        capabilities::hardware_decodes(&decoders::Devices::default()),
        "what its GPU decodes, as the system says"
    );

    let large = vec![screen(1, 1920., 1080.), screen(2, 3840., 2160.)];
    cx.update(|_, cx| screens::hooks::remember(large.clone(), cx));
    cx.run_until_parked();
    let told = adverts.told();
    assert_eq!(told.len(), 2);
    assert_eq!(told[1].screen, Some((3840, 2160)));
    assert_eq!(told[1].decodes, told[0].decodes, "asked once");
    // The same again: nothing new to say.
    cx.update(|_, cx| screens::hooks::remember(large, cx));
    cx.run_until_parked();
    assert_eq!(adverts.told().len(), 2);

    // Off, it says nothing as they change; on again, it says them.
    turn(&mut cx, false);
    cx.update(|_, cx| screens::hooks::remember(small, cx));
    cx.run_until_parked();
    assert_eq!(adverts.told().len(), 2);
    turn(&mut cx, true);
    let told = adverts.told();
    assert_eq!(told.len(), 3);
    assert_eq!(told[2].screen, Some((1920, 1080)));
}

/// A screen that turns HDR on or off, its size as it was, is said at once:
/// what the system says as it notices is said again only where HDR
/// changed, and nothing while it's off.
#[gpui::test]
fn it_says_its_hdr_again_as_a_screen_turns_it_on_or_off(cx: &mut TestAppContext) {
    use std::collections::BTreeSet;
    let (adverts, mut cx) = app(cx, false);
    let shown = vec![screen(1, 3840., 2160.), screen(2, 1920., 1080.)];
    cx.update(|_, cx| screens::hooks::remember(shown.clone(), cx));
    turn(&mut cx, true);
    assert!(adverts.told()[0].hdr.is_empty());
    let noticed = |hdr: &[u32], cx: &mut VisualTestContext| {
        let hdr: BTreeSet<u32> = hdr.iter().copied().collect();
        cx.update(|_, cx| screens::seen(shown.clone(), hdr, cx));
        cx.run_until_parked();
    };

    noticed(&[2], &mut cx);
    let told = adverts.told();
    assert_eq!(told.len(), 2);
    assert_eq!(
        told[1].hdr,
        peers::Hdr::ALL.into(),
        "the second screen shows it"
    );
    assert_eq!(told[1].screen, told[0].screen);
    // Noticed as it was, or HDR on another screen: nothing new to say.
    noticed(&[2], &mut cx);
    noticed(&[1, 2], &mut cx);
    assert_eq!(adverts.told().len(), 2);
    noticed(&[], &mut cx);
    let told = adverts.told();
    assert_eq!(told.len(), 3);
    assert!(told[2].hdr.is_empty(), "none shows it");

    // Off, it says nothing as HDR turns on; on again, it says it.
    turn(&mut cx, false);
    noticed(&[1], &mut cx);
    assert_eq!(adverts.told().len(), 3);
    turn(&mut cx, true);
    let told = adverts.told();
    assert_eq!(told.len(), 4);
    assert_eq!(told[3].hdr, peers::Hdr::ALL.into());
}

/// A screen whose display says its size in pixels, as a Wayland output at
/// a scale does, is said in those pixels, not its scaled size.
#[gpui::test]
fn it_says_its_screen_in_the_pixels_its_display_says(cx: &mut TestAppContext) {
    use gpui::{DevicePixels, px, size};
    let four_k = size(DevicePixels(3840), DevicePixels(2160));
    let scaled = cx.add_display_of(size(px(1920.), px(1080.)), Some(four_k));
    let (adverts, mut cx) = app(cx, false);
    cx.update(|_, cx| {
        let shown = (screens::list(cx).into_iter())
            .filter(|screen| screen.id == u32::from(scaled))
            .collect();
        screens::hooks::remember(shown, cx);
    });
    turn(&mut cx, true);
    assert_eq!(adverts.told()[0].screen, Some((3840, 2160)));
}

/// Opens the default output as six channels, and any other as two.
fn open_any(
    _: &mut media::AudioOutput,
    id: Option<&str>,
    _: Box<dyn Fn(media::output::DeviceEvent) + Send>,
) -> Result<media::output::Playing, media::output::OpenError> {
    Ok(media::output::Playing {
        id: id.map(str::to_owned),
        name: id.unwrap_or("Speakers").into(),
        rate: 48_000,
        channels: if id.is_some() { 2 } else { 6 },
    })
}

#[gpui::test]
fn it_says_its_sounds_channels_again_as_its_sound_moves(cx: &mut TestAppContext) {
    use crate::audio::{AudioEngine, Bluetooth, Devices, Local};
    use crate::settings::AudioDevice;

    let (adverts, mut cx) = app(cx, false);
    cx.update(|_, cx| {
        AudioEngine::start_with(
            Devices {
                local: Local {
                    list: Vec::new,
                    is_connected: |_| true,
                    open: open_any,
                    watch: drop,
                },
                bluetooth: Bluetooth::NONE,
                speakers: None,
            },
            cx,
        )
    });
    let channels = |cx: &mut TestAppContext| {
        cx.update(|cx| match AudioEngine::route(cx) {
            Some(crate::audio::Route::Device { playing, .. }) => Some(playing.channels),
            _ => None,
        })
    };
    wait_until(&mut cx, |cx| channels(cx) == Some(6));
    turn(&mut cx, true);
    assert_eq!(adverts.told()[0].channels, Some(6));

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.audio_output.device = Some(AudioDevice {
                id: "desk".into(),
                name: "Desk".into(),
            })
        })
    });
    wait_until(&mut cx, |cx| channels(cx) == Some(2));
    cx.run_until_parked();
    let told: Vec<_> = adverts.told().iter().map(|told| told.channels).collect();
    assert_eq!(told, [Some(6), Some(2)], "said once, as it opened");
}

/// Its own advert is found on the network too, a moment longer than it
/// receives: no device to cast to, as what's cast to it plays here again.
#[gpui::test]
fn this_plays_is_no_device_of_its_own_while_it_receives_or_after(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let network = FakeTarget::of_players();
    let id = cx.update(|_, cx| Receiving::id(cx)).expect("receiving");
    network.add("Den", Shows::Video);
    network.add_as(&id, "Here", Shows::Video);
    let found = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            Casting::refresh(cx);
            let devices = Casting::devices(cx).iter();
            devices.map(|it| it.name.clone()).collect::<Vec<_>>()
        })
    };
    let target = Arc::new(network.clone());
    cx.update(|_, cx| cx.set_global(Casting::local(vec![target])));
    assert_eq!(found(&mut cx), ["Den"]);
    turn(&mut cx, false);
    assert_eq!(found(&mut cx), ["Den"], "its advert is still heard");
    network.add_as("0123456789abcdef", "Here", Shows::Video);
    assert_eq!(found(&mut cx), ["Den", "Here"], "another of that name");
}

#[gpui::test]
fn it_goes_by_the_name_settings_give_it(cx: &mut TestAppContext) {
    let (adverts, mut cx) = app(cx, false);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.casting.receive_name = "  Den  ".into()
        })
    });
    turn(&mut cx, true);
    let port = cx.update(|_, cx| Receiving::port(cx)).unwrap();
    assert_eq!(adverts.said(), [format!("start Den {port}")]);
    let computer = computer::name();
    assert_eq!(shown_name("", &computer), fitted_name(&computer));
}

#[gpui::test]
fn a_sender_pairs_with_the_pin_shown_and_is_kept(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let at = at(&mut cx);
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    assert!(
        pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit()),
        "{pin}"
    );

    let paired = meanwhile(&mut cx, move || pairing.finish(&pin)).unwrap();
    wait_until(&mut cx, |cx| {
        cx.update(|cx| Receiving::pin_window(cx).is_none() && !Receiving::paired(cx).is_empty())
    });
    let id = cx.update(|_, cx| Receiving::id(cx)).unwrap();
    assert_eq!(paired.accessory, id);
    assert_eq!(
        cx.update(|_, cx| Receiving::paired(cx)),
        std::slice::from_ref(&paired.id)
    );
    // Kept, it connects as it is, with no PIN.
    meanwhile(&mut cx, move || {
        Sender::connect(&[at], &paired, "Den", "1.0")
    })
    .unwrap();
    assert!(cx.update(|_, cx| Receiving::pin_window(cx).is_none()));
}

#[gpui::test]
fn a_sender_paired_is_listed_by_the_name_it_asked_by_till_it_connects(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let at = at(&mut cx);
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Kitchen")).unwrap();
    let pin = pin_shown(&mut cx);
    let paired = meanwhile(&mut cx, move || pairing.finish(&pin)).unwrap();
    let kitchen = vec![(paired.id.clone(), "Kitchen".to_owned())];
    wait_until(&mut cx, |cx| {
        cx.update(|cx| Receiving::senders(cx)) == kitchen
    });

    let den = vec![(paired.id.clone(), "Den".to_owned())];
    let (_sender, _events) = meanwhile(&mut cx, move || {
        Sender::connect(&[at], &paired, "Den", "1.0")
    })
    .unwrap();
    wait_until(&mut cx, |cx| cx.update(|cx| Receiving::senders(cx)) == den);
}

#[gpui::test]
fn a_sender_that_asks_to_be_forgotten_is_and_pairs_again_with_a_pin(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let at = at(&mut cx);
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    let paired = meanwhile(&mut cx, move || pairing.finish(&pin)).unwrap();
    let den = vec![(paired.id.clone(), "Den".to_owned())];
    wait_until(&mut cx, |cx| cx.update(|cx| Receiving::senders(cx)) == den);

    let kept = paired.clone();
    meanwhile(&mut cx, move || peers::forget(&[at], &kept)).unwrap();
    let again = meanwhile(&mut cx, move || {
        Sender::connect(&[at], &paired, "Den", "1.0")
    });
    assert!(again.is_err(), "not as it was paired");

    // Told it was forgotten before it's told of the pairing after.
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    assert!(cx.update(|_, cx| Receiving::senders(cx)).is_empty());
    assert!(cx.update(|_, cx| Receiving::paired(cx)).is_empty());
    let paired = meanwhile(&mut cx, move || pairing.finish(&pin)).unwrap();
    meanwhile(&mut cx, move || {
        Sender::connect(&[at], &paired, "Den", "1.0")
    })
    .unwrap();
}

#[gpui::test]
fn a_sender_forgotten_is_told_let_go_of_and_pairs_again_with_a_pin(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let at = at(&mut cx);
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    let paired = meanwhile(&mut cx, move || pairing.finish(&pin)).unwrap();
    let kept = paired.clone();
    let (mut sender, events) =
        meanwhile(&mut cx, move || Sender::connect(&[at], &kept, "Den", "1.0")).unwrap();
    let den = vec![(paired.id.clone(), "Den".to_owned())];
    wait_until(&mut cx, |cx| cx.update(|cx| Receiving::senders(cx)) == den);

    let id = paired.id.clone();
    cx.update(|_, cx| Receiving::forget_sender(&id, cx));
    assert!(cx.update(|_, cx| Receiving::senders(cx)).is_empty());
    assert!(cx.update(|_, cx| Receiving::paired(cx)).is_empty());
    let (told, _) = next_event(&mut cx, events);
    assert_eq!(told, Event::Forgotten, "told");
    assert!(
        meanwhile(&mut cx, move || sender.status()).is_err(),
        "let go of"
    );
    let kept = paired.clone();
    let again = meanwhile(&mut cx, move || Sender::connect(&[at], &kept, "Den", "1.0"));
    assert!(again.is_err(), "not as it was paired");

    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    let paired = meanwhile(&mut cx, move || pairing.finish(&pin)).unwrap();
    meanwhile(&mut cx, move || {
        Sender::connect(&[at], &paired, "Den", "1.0")
    })
    .unwrap();
}

#[gpui::test]
fn a_wrong_pin_or_a_pairing_turned_down_pairs_nothing(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let at = at(&mut cx);
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    let wrong = if pin == "0000" { "1111" } else { "0000" };
    assert!(meanwhile(&mut cx, move || pairing.finish(wrong)).is_err());
    wait_until(&mut cx, |cx| {
        cx.update(|cx| Receiving::pin_window(cx).is_none())
    });

    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    cx.update(|_, cx| {
        let window = Receiving::pin_window(cx).unwrap();
        Receiving::refuse_pairing(cx);
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    });
    assert!(meanwhile(&mut cx, move || pairing.finish(&pin)).is_err());
    assert!(cx.update(|_, cx| Receiving::paired(cx)).is_empty());
}

/// The pairing is this Plays' own to look at: the PIN that its window shows,
/// and how many were wrong, till receiving is turned off and on again.
#[gpui::test]
fn the_wrong_pins_are_counted_till_receiving_is_turned_on_again(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let state = |cx: &mut VisualTestContext| {
        let look = |core: &peers::Core| (core.pin().map(str::to_owned), core.wrong_pins());
        cx.update(|_, cx| Receiving::look_at_pairing(cx, look))
    };
    assert_eq!(state(&mut cx), Some((None, 0)));
    let at_first = at(&mut cx);
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at_first], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    assert_eq!(state(&mut cx), Some((Some(pin.clone()), 0)));
    let wrong = if pin == "0000" { "1111" } else { "0000" };
    assert!(meanwhile(&mut cx, move || pairing.finish(wrong)).is_err());
    assert_eq!(state(&mut cx), Some((None, 1)));
    turn(&mut cx, false);
    assert_eq!(state(&mut cx), None);
    turn(&mut cx, true);
    at(&mut cx);
    assert_eq!(state(&mut cx), Some((None, 0)));
}

#[gpui::test]
fn turned_off_while_a_pin_shows_it_closes_the_pin(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let at = at(&mut cx);
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    let window = cx.update(|_, cx| Receiving::pin_window(cx).unwrap());
    turn(&mut cx, false);
    cx.run_until_parked();
    assert!(cx.update(|_, cx| Receiving::pin_window(cx).is_none()));
    let shown = cx.update(|_, cx| window.update(cx, |_, _, _| ()).is_ok());
    assert!(!shown, "its window closed");
    assert!(meanwhile(&mut cx, move || pairing.finish(&pin)).is_err());
}

#[gpui::test]
fn what_a_sender_loads_plays_in_a_new_window_in_front_as_it_asks(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let before = windows(&mut cx);
    let (sender, _events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let load = Load {
        start: 1.0,
        volume: 0.5,
        ..load_of("clip.mp4")
    };
    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).load(&load)).unwrap();
    let (window, block) = received(&mut cx);
    assert!(!before.contains(&window), "a new window");
    let front = cx.update(|_, cx| cx.active_window().and_then(PlayerWindowHandle::of));
    assert_eq!(front, Some(window));
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| (block.position() - 1.0).abs() < 0.1)
    });
    block.read_with(&cx, |block, _| {
        assert!(!block.is_playing());
        assert_eq!(block.player().volume(), 0.5);
        assert!(!block.is_looping());
    });

    let status = meanwhile(&mut cx, {
        let sender = sender.clone();
        move || lock(&sender).status()
    })
    .unwrap();
    assert_eq!(status.state, State::Paused);
    assert!((status.position - 1.0).abs() < 0.1, "{status:?}");
    assert!(status.duration.is_some_and(|d| d > 1.0), "{status:?}");

    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).play()).unwrap();
    assert!(block.read_with(&cx, |block, _| block.is_playing()));
    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).pause()).unwrap();
    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).seek(0.5)).unwrap();
    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).set_volume(0.25, true)).unwrap();
    block.read_with(&cx, |block, _| {
        assert!(!block.is_playing());
        assert!((block.position() - 0.5).abs() < 0.1);
        assert_eq!(block.player().volume(), 0.25);
        assert!(block.is_muted());
    });
}

/// The maximum volume of the Plays that plays it holds what a sender asks for.
#[gpui::test]
fn a_sender_makes_nothing_louder_than_the_maximum_volume(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.max_volume = 0.5));
    let (sender, _events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let load = Load {
        volume: 0.9,
        ..load_of("clip.mp4")
    };
    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).load(&load)).unwrap();
    let (_, block) = received(&mut cx);
    let volume = |cx: &VisualTestContext| block.read_with(cx, |block, _| block.player().volume());
    assert_eq!(volume(&cx), 0.5);
    for (asks, plays) in [(0.2, 0.2), (2.0, 0.5)] {
        let asked = sender.clone();
        meanwhile(&mut cx, move || lock(&asked).set_volume(asks, false)).unwrap();
        assert_eq!(volume(&cx), plays);
    }
}

#[gpui::test]
fn a_file_or_a_scheme_plays_doesnt_play_is_refused_and_opens_nothing(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let before = windows(&mut cx);
    let (sender, _events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let here = fixture("clip.mp4").display().to_string();
    for url in [
        format!("file://{here}"),
        format!("FILE://{here}"),
        here,
        "smb://nas/film.mkv".to_owned(),
        "pipe://0".to_owned(),
    ] {
        let load = Load {
            url: url.clone(),
            ..load_of("clip.mp4")
        };
        let asked = sender.clone();
        let refused = meanwhile(&mut cx, move || lock(&asked).load(&load));
        assert!(refused.is_err(), "{url}");
    }
    // Nothing loaded, nothing's played.
    let asked = sender.clone();
    assert!(meanwhile(&mut cx, move || lock(&asked).play()).is_err());
    assert_eq!(windows(&mut cx), before);
}

#[gpui::test]
fn stop_closes_the_window_and_closing_it_tells_the_sender(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let at = at(&mut cx);
    let connect = |cx: &mut VisualTestContext| {
        let paired = paired.clone();
        meanwhile(cx, move || Sender::connect(&[at], &paired, "Den", "1.0")).unwrap()
    };
    let (mut sender, events) = connect(&mut cx);
    let load = load_of("clip.mp4");
    // Kept, so it doesn't go.
    let _sender = meanwhile(&mut cx, move || sender.load(&load).map(|()| sender)).unwrap();
    let (window, block) = received(&mut cx);
    cx.update(|_, cx| {
        let id = block.entity_id();
        window
            .update(cx, |player_window, _, cx| player_window.close(id, cx))
            .unwrap();
    });
    drop(block);
    let (event, _) = next_event(&mut cx, events);
    assert_eq!(event, Event::Stopped);

    // The cast over, it's cast again, and stopped from there.
    let (mut sender, _events) = connect(&mut cx);
    let load = load_of("clip.mp4");
    let sender = meanwhile(&mut cx, move || sender.load(&load).map(|()| sender)).unwrap();
    let (window, _) = received(&mut cx);
    meanwhile(&mut cx, move || sender.stop());
    wait_until(&mut cx, |cx| !windows(cx).contains(&window));
}

#[gpui::test]
fn another_load_plays_in_place_in_the_same_block(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let (sender, _events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let load = load_of("clip.mp4");
    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).load(&load)).unwrap();
    let (window, first) = received(&mut cx);
    let open = windows(&mut cx);
    let load = load_of("clip-subs.mkv");
    let next = source_of(&load.url);
    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).load(&load)).unwrap();
    wait_until(&mut cx, |cx| {
        found(cx).is_some_and(|(_, block)| {
            block.read_with(cx, |block, _| block.player().source() == &next)
        })
    });
    let (again, block) = found(&mut cx).unwrap();
    assert_eq!((again, block), (window, first));
    assert_eq!(windows(&mut cx), open);
    let blocks = window.read_with(&cx, |player_window, _| player_window.all_blocks().len());
    assert_eq!(blocks.unwrap(), 1);
}

/// The source a URL loaded plays.
pub(super) fn source_of(url: &str) -> media::Source {
    media::Source::parse_url(url).expect("a URL")
}

#[gpui::test]
fn turned_off_the_sender_goes_and_what_it_cast_pauses_and_stays(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let (sender, events) = connected(&mut cx);
    let load = Load {
        autoplay: true,
        ..load_of("clip.mp4")
    };
    let sender = Arc::new(Mutex::new(sender));
    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).load(&load)).unwrap();
    let (window, block) = received(&mut cx);
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.is_playing())
    });
    turn(&mut cx, false);
    let (event, _) = next_event(&mut cx, events);
    assert_eq!(event, Event::Gone);
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| !block.is_playing())
    });
    assert!(windows(&mut cx).contains(&window));
}

/// It isn't found, nor does it ask the keychain again and again, till it's
/// turned off and on once that gives its key.
#[gpui::test]
fn while_the_keychain_doesnt_give_its_key_it_says_why_and_receives_nothing(
    cx: &mut TestAppContext,
) {
    use crate::cast::pairings::tests::TestKeys;

    let folder = crate::files::Folder::for_test("receiving-locked");
    let keys = std::sync::Arc::new(TestKeys::default());
    let kept = || Kept::load(&folder, Some(keys.clone()));
    let id = kept().identity().unwrap().id().to_owned();
    let (adverts, mut cx) = app(cx, false);
    *keys.locked.lock() = true;
    cx.update(|_, cx| {
        Receiving::keep_in(kept(), cx);
        Settings::update(cx, Save::Later, |s| s.casting.receive = true);
    });
    wait_until(&mut cx, |cx| {
        cx.update(|cx| Receiving::failure(cx).is_some())
    });
    let why = cx.update(|_, cx| Receiving::failure(cx).unwrap().to_owned());
    assert!(why.ends_with("the keychain is locked"), "{why}");
    *keys.locked.lock() = false;
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.casting.receive_name = "Den".into()));
    cx.run_until_parked();
    assert!(cx.update(|_, cx| Receiving::failure(cx).is_some()), "still");
    assert_eq!(adverts.said(), Vec::<String>::new());

    turn(&mut cx, false);
    assert_eq!(
        cx.update(|_, cx| Receiving::failure(cx).map(str::to_owned)),
        None
    );
    turn(&mut cx, true);
    assert_eq!(cx.update(|_, cx| Receiving::id(cx)), Some(id));
    assert_eq!(adverts.said().len(), 1);
}

#[gpui::test]
fn played_to_its_end_the_sender_is_told(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let (sender, events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let load = load_of("clip.mp4");
    let asked = sender.clone();
    meanwhile(&mut cx, move || lock(&asked).load(&load)).unwrap();
    let (window, block) = received(&mut cx);
    let end = block.read_with(&cx, |block, _| block.duration()).unwrap();
    let asked = sender.clone();
    meanwhile(&mut cx, move || {
        let mut asked = lock(&asked);
        asked.seek(end - 0.2)?;
        asked.play()
    })
    .unwrap();
    let ended = testing::play_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().has_played_out())
    });
    assert!(ended);
    let (event, events) = next_event(&mut cx, events);
    assert_eq!(event, Event::Ended);
    let asked = sender.clone();
    let status = meanwhile(&mut cx, move || lock(&asked).status()).unwrap();
    assert_eq!(status.state, State::Ended);

    // Told once: what it tells next is its block closed.
    cx.update(|_, cx| {
        let id = block.entity_id();
        window
            .update(cx, |player_window, _, cx| player_window.close(id, cx))
            .unwrap();
    });
    drop(block);
    let (event, _) = next_event(&mut cx, events);
    assert_eq!(event, Event::Stopped);
}

/// What `ask` gets of `sender`, asked on a thread of its own.
pub(super) fn ask<T: Send + 'static>(
    cx: &mut VisualTestContext,
    sender: &Arc<Mutex<Sender>>,
    ask: impl FnOnce(&mut Sender) -> peers::Result<T> + Send + 'static,
) -> peers::Result<T> {
    let sender = sender.clone();
    meanwhile(cx, move || ask(&mut lock(&sender)))
}

/// The indices of `block`'s first subtitles, of the sound it plays, and of
/// another sound.
fn tracks_of(block: &Entity<Block>, cx: &VisualTestContext) -> (usize, Option<usize>, usize) {
    use media::tracks::TrackKind;

    block.read_with(cx, |block, _| {
        let info = block.player().info().unwrap();
        let subtitle = info.tracks(TrackKind::Subtitle).next().unwrap().index;
        let audio = info.audio_track.unwrap();
        let other = (info.tracks(TrackKind::Audio))
            .find(|track| track.index != audio)
            .unwrap()
            .index;
        (subtitle, Some(audio), other)
    })
}

#[gpui::test]
fn changes_tracks_and_subtitles_are_played_as_told(cx: &mut TestAppContext) {
    use crate::settings::{Debanding, Deblocking};
    use media::framing::{ASPECT_RATIOS, CROPS};

    let (_, mut cx) = app(cx, true);
    let (sender, _events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let load = load_of("clip-languages.mkv");
    ask(&mut cx, &sender, move |s| s.load(&load)).unwrap();
    let (_, block) = received(&mut cx);
    let (subtitle, audio, other) = tracks_of(&block, &cx);

    let curve = media::hdr::ToneCurve::ALL[1];
    let effects = media::Effects {
        same_loudness: true,
        skip_silence: true,
        ..Default::default()
    };
    let changes = peers::Changes {
        audio_delay: 0.25,
        subtitle_delay: -0.5,
        subtitle_speed: 1.0,
        turns: 1,
        mirrored: true,
        aspect: Some(f64::from(ASPECT_RATIOS[3].value)),
        // Not one of Plays' shapes: as the file is.
        crop: Some(1.234),
        colors: "hlg".into(),
        own_curves: false,
        tone_curve: curve.key().into(),
        deinterlace: true,
        deblock: "strong".into(),
        deband: "light".into(),
        effects,
        loudness: Some(peers::Loudness {
            stream: other as u32,
            lufs: -27.0,
        }),
    };
    ask(&mut cx, &sender, move |s| s.set_changes(&changes)).unwrap();
    ask(&mut cx, &sender, move |s| {
        s.set_tracks(Pick::Default, Pick::Stream(other as u32))
    })
    .unwrap();
    let shown = Subtitles::Stream {
        index: subtitle as u32,
        forced: true,
    };
    ask(&mut cx, &sender, move |s| s.set_subtitles(Some(shown))).unwrap();
    block.read_with(&cx, |block, _| {
        let adjustments = block.adjustments();
        assert_eq!(adjustments.orientation, media::Orientation::new(1, true));
        assert_eq!(adjustments.aspect, Some(ASPECT_RATIOS[3]));
        assert_eq!(adjustments.crop, None);
        assert_eq!(adjustments.colors, Some(ColorFormat::Hlg));
        assert_eq!(block.player().audio_delay(), 0.25);
        assert_eq!(block.player().subtitle_delay(), -0.5);
        assert_eq!(block.tone(), media::picture::Tone::Curve(curve));
        assert!(block.deinterlaces());
        assert_eq!(block.deblocking(), Deblocking::Strong);
        assert_eq!(block.debanding(), Debanding::Light);
        let info = block.player().info().unwrap();
        assert_eq!(info.audio_track, Some(other));
        assert_eq!(info.subtitle_track, Some(subtitle));
        assert!(block.shows_forced_alone());
        assert_eq!(block.effects(), effects);
    });

    // What's left to it, it leaves as it plays; and back to the default.
    let mut theirs = peers::Changes {
        own_curves: true,
        ..peers::Changes::default()
    };
    theirs.crop = Some(f64::from(CROPS[1].value));
    // A format this Plays has no name for: as the file is.
    theirs.colors = "hdr99".into();
    ask(&mut cx, &sender, move |s| s.set_changes(&theirs)).unwrap();
    ask(&mut cx, &sender, |s| {
        s.set_tracks(Pick::Default, Pick::Default)
    })
    .unwrap();
    ask(&mut cx, &sender, |s| s.set_subtitles(None)).unwrap();
    block.read_with(&cx, |block, _| {
        assert_eq!(block.adjustments().crop, Some(CROPS[1]));
        assert_eq!(block.adjustments().colors, None);
        assert_eq!(block.tone(), media::picture::Tone::Auto);
        assert_eq!(block.deblocking(), Deblocking::Strong, "left as it was");
        assert_eq!(block.debanding(), Debanding::Light, "left as it was");
        assert_eq!(block.effects(), media::Effects::default());
        let info = block.player().info().unwrap();
        assert_eq!(info.audio_track, audio);
        assert_eq!(info.subtitle_track, None);
    });

    // A stream it hasn't is refused, and nothing changes.
    let refused = ask(&mut cx, &sender, |s| {
        s.set_tracks(Pick::Stream(99), Pick::Default)
    });
    assert!(refused.is_err());
    let audio_now = block.read_with(&cx, |block, _| block.player().info().unwrap().audio_track);
    assert_eq!(audio_now, audio);

    // No sound is refused, saying why, and the sound plays on.
    let refused = ask(&mut cx, &sender, |s| s.set_tracks(Pick::Default, Pick::Off));
    let why = refused.unwrap_err().to_string();
    assert!(why.contains("the sound can't be turned off"), "{why}");
    let audio_now = block.read_with(&cx, |block, _| block.player().info().unwrap().audio_track);
    assert_eq!(audio_now, audio);
}

#[gpui::test]
fn a_subtitle_file_beside_the_stream_is_fetched_and_shown(cx: &mut TestAppContext) {
    use media::tracks::TrackKind;

    let (_, mut cx) = app(cx, true);
    let (sender, _events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let at = http::serve(fixture("clip.srt").parent().unwrap().to_owned(), None);
    let load = Load {
        subtitles: Some(Subtitles::File {
            url: format!("http://{at}/clip.srt"),
            certificate: None,
            stream: 0,
            forced: false,
            class: None,
        }),
        ..load_of("clip.mp4")
    };
    ask(&mut cx, &sender, move |s| s.load(&load)).unwrap();
    let (_, block) = received(&mut cx);
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| {
            let Some(info) = block.player().info() else {
                return false;
            };
            info.tracks(TrackKind::Subtitle).any(|track| {
                Some(track.index) == info.subtitle_track
                    && track.file.as_ref().is_some_and(|file| {
                        file.path.ends_with("clip.srt")
                            && file.path.starts_with(std::env::temp_dir())
                    })
            })
        })
    });
}

#[gpui::test]
fn a_stream_at_another_scheme_plays_here_from_its_own_url(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let (sender, _events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let at = media::testing::tcp::serve(fixture("clip-chapters.mkv"));
    let url = format!("TCP://{at}");
    let load = Load {
        url: url.clone(),
        ..load_of("clip.mp4")
    };
    ask(&mut cx, &sender, move |s| s.load(&load)).unwrap();
    let (_, block) = received(&mut cx);
    let source = block.read_with(&cx, |block, _| block.player().source().clone());
    assert_eq!(source, media::Source::Url(format!("tcp://{at}")));
}

#[gpui::test]
fn a_stream_at_another_scheme_it_cant_reach_is_told_as_failed(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let (sender, events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    // A port nothing listens on any more.
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .unwrap();
    let load = Load {
        url: format!("rtsp://{closed}/cam"),
        ..load_of("clip.mp4")
    };
    ask(&mut cx, &sender, move |s| s.load(&load)).unwrap();
    told_it_failed(&mut cx, &sender, events);
}

#[gpui::test]
fn a_stream_that_cant_play_is_told_as_failed(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let (sender, events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let load = load_of("missing.mp4");
    ask(&mut cx, &sender, move |s| s.load(&load)).unwrap();
    told_it_failed(&mut cx, &sender, events);
}

/// Once what `sender` cast fails here, it's told so, as its window draws,
/// before it asks anything: the cast is over, so it drives nothing there.
pub(super) fn told_it_failed(
    cx: &mut VisualTestContext,
    sender: &Arc<Mutex<Sender>>,
    events: Heard<Event>,
) {
    let mut failed = None;
    wait_until(cx, |cx| {
        failed = windows(cx).into_iter().find(|window| {
            window
                .read_with(cx, |player_window, cx| {
                    (player_window.all_blocks().iter())
                        .any(|block| block.read(cx).player().error().is_some())
                })
                .unwrap_or(false)
        });
        failed.is_some()
    });
    testing::tick(failed.unwrap(), cx);
    assert!(ask(cx, sender, |s| s.play()).is_err());
    let (event, _) = next_event(cx, events);
    assert!(matches!(event, Event::Failed(_)), "{event:?}");
}

#[gpui::test]
fn another_file_played_in_its_block_ends_the_cast(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let (sender, events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let load = load_of("clip.mp4");
    ask(&mut cx, &sender, move |s| s.load(&load)).unwrap();
    let (_, block) = received(&mut cx);
    block.update(&mut cx, |block, cx| {
        block.play_instead(fixture("clip-subs.mkv"), cx)
    });
    let (event, _) = next_event(&mut cx, events);
    assert_eq!(event, Event::Replaced);
    // It's no longer the sender's to drive.
    assert!(ask(&mut cx, &sender, |s| s.pause()).is_err());
}
