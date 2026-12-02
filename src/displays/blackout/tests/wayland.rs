use gpui::{Bounds, point, px, size};
use skipped::{Need, skip};
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use super::*;

fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn screen(display: u32, bounds: Bounds<Pixels>) -> Screen {
    Screen { display, bounds }
}

#[test]
fn an_output_is_where_gpui_has_it_once_its_place_and_size_are_said() {
    assert_eq!(bounds(None, Some((1920, 1080)), 1), None, "no place yet");
    assert_eq!(bounds(Some((0, 0)), None, 1), None, "no size yet");
    assert_eq!(
        bounds(Some((1920, 0)), Some((1920, 1080)), 1),
        Some(at(1920., 0., 1920., 1080.))
    );
    assert_eq!(
        bounds(Some((3840, 0)), Some((3840, 2160)), 2),
        Some(at(1920., 0., 1920., 1080.)),
        "its scale divides both, as gpui's do"
    );
}

#[test]
fn a_connection_that_cant_be_made_is_tried_again_less_often_each_time() {
    let waits: Vec<u64> = (1..=8).map(|failed| wait_after(failed).as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60], "a minute at most");
    assert_eq!(wait_after(u32::MAX), MOST_WAIT);
}

#[test]
fn each_screen_is_covered_on_the_output_at_its_bounds() {
    let (left, right, far) = (
        at(0., 0., 1920., 1080.),
        at(1920., 0., 1920., 1080.),
        at(3840., 0., 1280., 1024.),
    );
    let outputs = [(31, left), (32, right), (33, far)];
    assert!(outputs_of(&[], &outputs).is_empty(), "nothing to cover");
    assert_eq!(
        outputs_of(&[screen(2, right), screen(3, far)], &outputs),
        [(32, screen(2, right)), (33, screen(3, far))]
    );
    assert!(
        outputs_of(&[screen(9, at(0., 0., 800., 600.))], &outputs).is_empty(),
        "a screen at no output's bounds"
    );

    // Two outputs mirroring one place: each a display of its own.
    let mirrored = [(31, left), (32, left), (33, right)];
    assert_eq!(
        outputs_of(&[screen(2, left), screen(3, right)], &mirrored),
        [(33, screen(3, right))],
        "the other mirror shows the window full screen"
    );
    assert_eq!(
        outputs_of(&[screen(1, left), screen(2, left)], &mirrored),
        [(31, screen(1, left)), (32, screen(2, left))],
        "both mirrors are covered"
    );
}

#[test]
fn the_mouse_is_on_the_display_whose_cover_it_was_last_over() {
    let right = screen(2, at(1920., 0., 1920., 1080.));
    let far = screen(3, at(3840., 0., 1280., 1024.));
    let covered = |display: u32| display != 2;
    let mut sight = Sight::default();
    assert_eq!(sight.mouse(covered), None, "not seen yet");

    sight.entered(right.clone(), (10., 20.));
    let mouse = sight.mouse(covered).unwrap();
    assert_eq!(
        mouse.spot,
        Spot {
            display: 2,
            at: None
        }
    );
    assert_eq!(mouse.at, (1930., 20.), "on the whole desktop");
    assert!(!mouse.busy);

    sight.moved((15., 20.));
    assert_eq!(sight.mouse(covered).unwrap().at, (1935., 20.), "moved");

    sight.entered(far.clone(), (100., 100.));
    let mouse = sight.mouse(covered).unwrap();
    assert_eq!(mouse.spot.display, 3);
    assert_eq!(
        mouse.at,
        (1935., 20.),
        "a cover put up under it isn't the mouse moving"
    );

    sight.pressed(true);
    assert!(sight.mouse(covered).unwrap().busy, "a button down");
    sight.left();
    assert!(!sight.mouse(covered).unwrap().busy, "let go elsewhere");

    sight.rested(false);
    assert!(
        !sight.mouse(covered).unwrap().busy,
        "input on its display's cover is the cover's to see"
    );
    sight.entered(right, (0., 0.));
    assert!(
        sight.mouse(covered).unwrap().busy,
        "its display's cover gone, input that hasn't rested"
    );
    sight.rested(true);
    assert!(!sight.mouse(covered).unwrap().busy, "rested");
}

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
fn live_screens(covers: &mut Covers) -> Option<Vec<Screen>> {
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
            .map(|(display, bounds)| screen(display, *bounds))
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
    let sized = |screen: &Screen| {
        let size = screen.bounds.size;
        Some((f32::from(size.width) as u32, f32::from(size.height) as u32))
    };

    let all_but_first: Vec<bool> = (0..screens.len()).map(|nth| nth > 0).collect();
    covers.show(&screens[1..]);
    let covered = covers.covered().unwrap();
    let expected: Vec<_> = screens[1..]
        .iter()
        .map(|screen| (screen.display, sized(screen)))
        .collect();
    assert_eq!(covered, expected, "each the size of its output");
    looks(&mut covers, &screens, &all_but_first);

    // Those up stay up, once each, and the one added joins them.
    covers.show(&screens);
    let mut covered = covers.covered().unwrap();
    covered.sort_by_key(|(display, _)| *display);
    let all: Vec<_> = screens
        .iter()
        .map(|screen| (screen.display, sized(screen)))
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

/// Check `screens` look covered, black, where `black` says, and as they
/// were otherwise, as grim screenshots Sway's outputs, once Sway has
/// drawn what's asked; not where there's no grim or swaymsg.
fn looks(covers: &mut Covers, screens: &[Screen], black: &[bool]) {
    let mut seen = None;
    for _ in 0..40 {
        covers.covered().unwrap();
        seen = black_over(screens);
        if seen.as_deref().is_none_or(|seen| seen == black) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    match seen {
        Some(seen) => assert_eq!(seen, black, "black over the screens covered alone"),
        None => skip(
            Need::Wayland,
            "no grim and swaymsg to screenshot Sway's outputs",
        ),
    }
}

/// Whether Sway shows black in the middle of each of `screens`, as grim
/// screenshots the output of its size, the only one that size (an output
/// says nothing of where it is); none where it can't.
fn black_over(screens: &[Screen]) -> Option<Vec<bool>> {
    let outputs = sways_outputs()?;
    let black = |screen: &Screen| {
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
            .map(|&(display, _)| display)
            .collect::<Vec<_>>(),
        [kept.display],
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
    let middle = |screen: &Screen| {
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
    assert_eq!(first.spot.display, other.display);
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

    // Its cover taken away, as the mouse shows its display.
    covers.show(&screens[2..]);
    hand.to((x + 10, y));
    let peeking = seen(&mut covers).expect("seen there still, with no covers");
    assert_eq!(peeking.spot.display, other.display);
    assert!(peeking.busy, "input that hasn't rested");
    std::thread::sleep(BLACKOUT_POLL * 3);
    assert!(!seen(&mut covers).unwrap().busy, "rested");

    covers.forget();
    assert_eq!(
        covers.mouse(),
        None,
        "forgotten once nothing is full screen"
    );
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
    fn new(screens: &[Screen]) -> Option<Hand> {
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
