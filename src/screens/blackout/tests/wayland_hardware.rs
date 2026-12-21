//! Covers on the compositor `WAYLAND_DISPLAY` names, with what a test
//! drives it by.

use gpui::{Bounds, px, size};
use test_skipped::{Need, skip};
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use super::tests::{at, screen};
use super::*;

/// Held by each test on the compositor `WAYLAND_DISPLAY` names, as one
/// adds an output, which moves the pointer another moves.
static LIVE: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// The interfaces of the globals of the compositor `WAYLAND_DISPLAY`
/// names, asked on a connection of the test's own; none where there's no
/// compositor.
fn globals_here() -> Option<Vec<String>> {
    let connection = Connection::connect_to_env().ok()?;
    let (globals, _) = registry_queue_init::<Bare>(&connection).ok()?;
    let list = globals.contents().clone_list();
    Some(list.into_iter().map(|global| global.interface).collect())
}

/// The outputs of the compositor `WAYLAND_DISPLAY` names, each a screen,
/// where it has layer-shell and two outputs or more, as headless Sway has
/// with `WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=2`; else none, and
/// why.
fn live_screens(covers: &mut Covers) -> Option<Vec<Area>> {
    let Some(globals) = globals_here() else {
        skip(
            Need::Wayland,
            "no Wayland compositor (WAYLAND_DISPLAY) to cover outputs on",
        );
        return None;
    };
    let count = |interface: &str| globals.iter().filter(|name| *name == interface).count();
    if count(ZwlrLayerShellV1::interface().name) == 0 {
        skip(Need::Wayland, "the compositor has no layer-shell");
        return None;
    }
    if count(WlOutput::interface().name) < 2 {
        skip(Need::Wayland, "the compositor has one output");
        return None;
    }
    let outputs = covers.outputs().expect("covers, as there's layer-shell");
    assert_eq!(outputs.len(), count(WlOutput::interface().name));
    Some(
        (0u32..)
            .zip(&outputs)
            .map(|(id, bounds)| screen(id, *bounds))
            .collect(),
    )
}

#[test]
fn covers_go_over_the_outputs_of_the_screens_to_cover_and_only_those() {
    let _live = LIVE.lock();
    let mut covers = Covers::default();
    let Some(screens) = live_screens(&mut covers) else {
        return;
    };
    let sized = |screen: &Area| {
        let size = screen.bounds.size;
        Some((f32::from(size.width) as u32, f32::from(size.height) as u32))
    };

    let all_but_first: Vec<bool> = (0..screens.len()).map(|nth| nth > 0).collect();
    covers.show(&screens[1..]);
    let covered = covers.covered().unwrap();
    let expected: Vec<_> = screens[1..]
        .iter()
        .map(|screen| (screen.screen, sized(screen)))
        .collect();
    assert_eq!(covered, expected, "each the size of its output");
    looks(&mut covers, &screens, &all_but_first);

    // Those up stay up, once each, and the one added joins them.
    covers.show(&screens);
    let mut covered = covers.covered().unwrap();
    covered.sort_by_key(|(screen, _)| *screen);
    let all: Vec<_> = screens
        .iter()
        .map(|screen| (screen.screen, sized(screen)))
        .collect();
    assert_eq!(covered, all, "every one, once");
    looks(&mut covers, &screens, &vec![true; screens.len()]);

    covers.show(&screens[..1]);
    assert_eq!(
        covers.covered().unwrap(),
        [(0, sized(&screens[0]))],
        "the others taken away"
    );
    let first: Vec<bool> = all_but_first.iter().map(|covered| !covered).collect();
    looks(&mut covers, &screens, &first);

    covers.show(&[screen(9, at(-5000., 0., 640., 480.))]);
    assert!(covers.covered().unwrap().is_empty(), "no output there");
    assert_eq!(covers.mouse(), None, "the mouse never over a cover");
    looks(&mut covers, &screens, &vec![false; screens.len()]);
}

/// Wait till `screens` look covered, black, where `black` says, and as
/// they were otherwise, as grim screenshots Sway's outputs; not where
/// there's no grim or swaymsg. Each screenshot is of the next frame Sway
/// draws, so it looks again till Sway has drawn what's asked. What never
/// looks so holds the test till its job runs out of time.
fn looks(covers: &mut Covers, screens: &[Area], black: &[bool]) {
    loop {
        covers.covered().unwrap();
        let Some(seen) = black_over(screens) else {
            skip(
                Need::Wayland,
                "no grim and swaymsg to screenshot Sway's outputs",
            );
            return;
        };
        if seen == black {
            return;
        }
    }
}

/// Whether Sway shows black in the middle of each of `screens`, as grim
/// screenshots the output of its size, the only one that size (an output
/// says nothing of where it is); none where it can't.
fn black_over(screens: &[Area]) -> Option<Vec<bool>> {
    let outputs = sways_outputs()?;
    let black = |screen: &Area| {
        let alike: Vec<_> = outputs
            .iter()
            .filter(|(_, bounds)| bounds.size == screen.bounds.size)
            .collect();
        let [(name, _)] = alike.as_slice() else {
            return None;
        };
        let shot = std::process::Command::new("grim")
            .args(["-o", name, "-t", "ppm", "-"])
            .output()
            .ok()
            .filter(|ran| ran.status.success())?;
        Some(middle(&shot.stdout)? == [0, 0, 0])
    };
    screens.iter().map(black).collect()
}

/// The pixel in the middle of a binary PPM's picture.
fn middle(ppm: &[u8]) -> Option<[u8; 3]> {
    let mut parts = ppm.splitn(4, |&byte| byte == b'\n');
    let (_, size, _, pixels) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let (width, height) = std::str::from_utf8(size).ok()?.split_once(' ')?;
    let (width, height): (usize, usize) = (width.parse().ok()?, height.parse().ok()?);
    let at = (height / 2 * width + width / 2) * 3;
    pixels.get(at..at + 3)?.try_into().ok()
}

/// Sway's outputs, each its name and where it is, as `swaymsg` asks the
/// Sway `SWAYSOCK` names; none where it can't.
fn sways_outputs() -> Option<Vec<(String, Bounds<Pixels>)>> {
    let ran = std::process::Command::new("swaymsg")
        .args(["-t", "get_outputs", "-r"])
        .output()
        .ok()
        .filter(|ran| ran.status.success())?;
    let outputs: Vec<serde_json::Value> = serde_json::from_slice(&ran.stdout).ok()?;
    let output = |output: &serde_json::Value| {
        let side = |name: &str| output["rect"][name].as_f64().map(|value| value as f32);
        let bounds = at(side("x")?, side("y")?, side("width")?, side("height")?);
        Some((output["name"].as_str()?.to_owned(), bounds))
    };
    Some(outputs.iter().filter_map(output).collect())
}

/// The names of Sway's outputs; none where `swaymsg` can't ask.
fn sways_names() -> Option<Vec<String>> {
    let outputs = sways_outputs()?;
    Some(outputs.into_iter().map(|(name, _)| name).collect())
}

/// Have Sway do `command`, as `swaymsg` does.
fn sway(command: &str) {
    let ran = std::process::Command::new("swaymsg")
        .arg(command)
        .output()
        .unwrap();
    assert!(ran.status.success(), "swaymsg {command}: {ran:?}");
}

#[test]
fn an_output_unplugged_takes_its_cover_with_it() {
    let _live = LIVE.lock();
    let mut covers = Covers::default();
    let Some(screens) = live_screens(&mut covers) else {
        return;
    };
    let Some(before) = sways_names() else {
        skip(
            Need::Wayland,
            "no Sway (swaymsg, SWAYSOCK) to add an output to",
        );
        return;
    };
    let outputs = covers.outputs().unwrap();
    sway("create_output");
    let added = sways_names()
        .unwrap()
        .into_iter()
        .find(|name| !before.contains(name))
        .expect("an output added");
    // A size of its own, as outputs say nothing of where they are.
    sway(&format!("output {added} mode 1000x700"));
    // Bound, then told how big it is.
    for _ in 0..2 {
        covers.covered().unwrap();
    }
    let now = covers.outputs().unwrap();
    assert_eq!(now.len(), outputs.len() + 1, "{now:?}");
    let its = *now
        .iter()
        .find(|bounds| bounds.size == size(px(1000.), px(700.)))
        .expect("its size said");
    let over_it = screen(screens.len() as u32, its);
    // Another output's cover too, which stays: the compositor closes the
    // unplugged one's itself, and that's not to take the others.
    let kept = screens[0].clone();
    covers.show(&[kept.clone(), over_it]);
    assert_eq!(covers.covered().unwrap().len(), 2, "covered");

    sway(&format!("output {added} unplug"));
    let covered = covers.covered().unwrap();
    assert_eq!(
        covered
            .iter()
            .map(|&(screen, _)| screen)
            .collect::<Vec<_>>(),
        [kept.screen],
        "its cover gone, the other's kept"
    );
    assert_eq!(covers.outputs().unwrap(), outputs, "and the output");
}

#[test]
fn a_cover_sees_the_mouse_moved_or_pressed_over_it_till_nothing_is_full_screen() {
    let _live = LIVE.lock();
    let mut covers = Covers::default();
    let Some(screens) = live_screens(&mut covers) else {
        return;
    };
    let Some(mut hand) = Hand::new(&screens) else {
        skip(Need::Wayland, "the compositor has no virtual pointers");
        return;
    };
    let other = &screens[1];
    let middle = |screen: &Area| {
        let center = screen.bounds.center();
        (f32::from(center.x) as u32, f32::from(center.y) as u32)
    };
    let (x, y) = middle(other);
    let seen = |covers: &mut Covers| {
        covers.covered();
        covers.mouse()
    };

    hand.to(middle(&screens[0]));
    covers.show(&screens[1..]);
    assert_eq!(seen(&mut covers), None, "not over a cover");

    hand.to((x, y));
    let first = seen(&mut covers).expect("seen over a cover");
    assert_eq!(first.spot.screen, other.screen);
    hand.to((x + 5, y));
    let moved = seen(&mut covers).unwrap();
    assert_ne!(moved.at, first.at, "moved");
    hand.press(true);
    assert!(seen(&mut covers).unwrap().busy, "a button down");
    hand.press(false);
    assert!(
        !seen(&mut covers).unwrap().busy,
        "let go, over its cover, which sees it move"
    );

    // Its cover taken away, as the mouse shows its screen.
    covers.show(&screens[2..]);
    hand.to((x + 10, y));
    let peeking = seen(&mut covers).expect("seen there still, with no covers");
    assert_eq!(peeking.spot.screen, other.screen);
    assert!(peeking.busy, "input that hasn't rested");
    rest(&mut covers);
    assert!(!seen(&mut covers).unwrap().busy, "rested");

    covers.forget();
    assert_eq!(
        covers.mouse(),
        None,
        "forgotten once nothing is full screen"
    );
}

/// Wait till the compositor says input rests, as it does once there's
/// been none for `POLL`.
fn rest(covers: &mut Covers) {
    let wayland = covers.wayland.as_mut().expect("connected");
    while wayland.state.sight.stirring {
        wayland.queue.blocking_dispatch(&mut wayland.state).unwrap();
    }
}

/// A mouse of the test's own, as a person's, on a connection of its own:
/// where the compositor has virtual pointers.
struct Hand {
    queue: EventQueue<Bare>,
    pointer: ZwlrVirtualPointerV1,
    /// The desktop's size, which places are given within.
    extent: (u32, u32),
    time: u32,
}

struct Bare;

/// The left button, as Linux numbers it.
const LEFT: u32 = 0x110;

impl Hand {
    fn new(screens: &[Area]) -> Option<Hand> {
        let connection = Connection::connect_to_env().ok()?;
        let (globals, mut queue) = registry_queue_init::<Bare>(&connection).ok()?;
        let qh = queue.handle();
        let manager: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 1..=2, ()).ok()?;
        let pointer = manager.create_virtual_pointer(None, &qh, ());
        queue.roundtrip(&mut Bare).ok()?;
        let edge = |far: fn(&Bounds<Pixels>) -> Pixels| {
            screens
                .iter()
                .map(|screen| f32::from(far(&screen.bounds)) as u32)
                .max()
                .unwrap_or(0)
        };
        Some(Hand {
            queue,
            pointer,
            extent: (edge(Bounds::right), edge(Bounds::bottom)),
            time: 0,
        })
    }

    /// To `x`, `y` on the desktop.
    fn to(&mut self, (x, y): (u32, u32)) {
        self.time += 10;
        let (width, height) = self.extent;
        self.pointer.motion_absolute(self.time, x, y, width, height);
        self.send();
    }

    fn press(&mut self, down: bool) {
        self.time += 10;
        let state = if down {
            wl_pointer::ButtonState::Pressed
        } else {
            wl_pointer::ButtonState::Released
        };
        self.pointer.button(self.time, LEFT, state);
        self.send();
    }

    fn send(&mut self) {
        self.pointer.frame();
        self.queue.roundtrip(&mut Bare).unwrap();
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Bare {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Bare: ZwlrVirtualPointerManagerV1);
delegate_noop!(Bare: ZwlrVirtualPointerV1);
