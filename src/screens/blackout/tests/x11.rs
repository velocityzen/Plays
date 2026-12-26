use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};

use gpui::{Bounds, Pixels, size};
use test_skipped::Need;
use x11rb::CURRENT_TIME;
use x11rb::NONE;
use x11rb::protocol::xproto::{BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ImageFormat, MapState};
use x11rb::protocol::xtest::ConnectionExt as _;

use super::*;

const BLACK: u32 = 0;
const WHITE: u32 = 0xff_ffff;

/// An X server of a test's own, Xvfb, on a display it picked: one screen
/// of 1600 by 1000 pixels. It's killed as it goes.
struct Server {
    xvfb: Child,
    display: String,
}

impl Server {
    /// Started and ready, or `None` where Xvfb can't start, said so.
    fn start() -> Option<Self> {
        Self::start_on(None)
    }

    /// As `start`, on `display`, or on the lowest one free.
    fn start_on(display: Option<&str>) -> Option<Self> {
        let started = Command::new("Xvfb")
            .args(display)
            .args(["-displayfd", "1", "-screen", "0", "1600x1000x24"])
            .args(["-nolisten", "tcp"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut xvfb = match started {
            Ok(xvfb) => xvfb,
            Err(err) => {
                test_skipped::skip(Need::X11, &format!("Xvfb can't start: {err}"));
                return None;
            }
        };
        // Its display's number, said once it takes connections.
        let mut number = String::new();
        BufReader::new(xvfb.stdout.take().unwrap())
            .read_line(&mut number)
            .unwrap();
        assert!(!number.trim().is_empty(), "Xvfb said no display");
        Some(Self {
            xvfb,
            display: format!(":{}", number.trim()),
        })
    }

    /// A connection to it of the test's own.
    fn connect(&self) -> X {
        connect(Some(&self.display)).unwrap()
    }

    /// Covers on it.
    fn covers(&self) -> Covers {
        Covers {
            display: Some(self.display.clone()),
            ..Covers::default()
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.xvfb.kill().ok();
        self.xvfb.wait().ok();
    }
}

/// Everything `x` asked for done, as an answer to what's asked after it
/// says.
fn done(x: &X) {
    x.connection.get_input_focus().unwrap().reply().unwrap();
}

/// Everything `covers` asked for done.
fn covers_done(covers: &Covers) {
    done(covers.x.as_ref().expect("connected"));
}

/// Where a window is: its left, top, width and height.
type Place = (i16, i16, u16, u16);

/// The windows over the root that show, from the bottom up: whether a
/// window manager leaves each alone, and where it is.
fn shown(x: &X) -> Vec<(bool, Place)> {
    let tree = x.connection.query_tree(x.root).unwrap().reply().unwrap();
    (tree.children.into_iter())
        .filter_map(|window| {
            let attributes = (x.connection.get_window_attributes(window).unwrap())
                .reply()
                .unwrap();
            let geometry = x.connection.get_geometry(window).unwrap().reply().unwrap();
            (attributes.map_state == MapState::VIEWABLE).then_some((
                attributes.override_redirect,
                (geometry.x, geometry.y, geometry.width, geometry.height),
            ))
        })
        .collect()
}

/// The color the screen shows at `x`, `y`, as 0xRRGGBB.
fn color_at(on: &X, (x, y): (i16, i16)) -> u32 {
    let image = (on
        .connection
        .get_image(ImageFormat::Z_PIXMAP, on.root, x, y, 1, 1, !0))
    .unwrap()
    .reply()
    .unwrap();
    u32::from_le_bytes(image.data[..4].try_into().unwrap()) & WHITE
}

/// A white window over the whole screen, framed as any app's is.
fn white_screen(x: &X) {
    let window = x.connection.generate_id().unwrap();
    let white = x.connection.setup().roots[0].white_pixel;
    (x.connection.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        x.root,
        0,
        0,
        1600,
        1000,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().background_pixel(white),
    ))
    .unwrap();
    x.connection.map_window(window).unwrap();
    done(x);
}

fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Two screens side by side, in gpui's pixels at a scale of 2: the left
/// and right halves of the X server's.
fn halves() -> [Area; 2] {
    [
        Area {
            screen: 1,
            bounds: at(0., 0., 400., 500.),
        },
        Area {
            screen: 2,
            bounds: at(400., 0., 400., 500.),
        },
    ]
}

/// Each area is covered in black at its bounds, at the scale, over what
/// was there, by a window no window manager frames. Covered again, only
/// the new areas are, and nothing to cover takes every cover away.
#[test]
fn each_area_is_covered_over_what_shows_and_uncovered_again() {
    let Some(server) = Server::start() else {
        return;
    };
    let x = server.connect();
    white_screen(&x);
    let everything = (false, (0, 0, 1600, 1000));
    let (left, right) = ((100, 100), (1500, 900));
    assert_eq!(shown(&x), [everything]);
    assert_eq!(color_at(&x, left), WHITE);
    let mut covers = server.covers();
    let [one, two] = halves();

    covers.show(&[one, two.clone()], 2.);
    covers_done(&covers);
    assert_eq!(
        shown(&x),
        [
            everything,
            (true, (0, 0, 800, 1000)),
            (true, (800, 0, 800, 1000))
        ]
    );
    assert_eq!((color_at(&x, left), color_at(&x, right)), (BLACK, BLACK));

    covers.show(&[two], 2.);
    covers_done(&covers);
    assert_eq!(shown(&x), [everything, (true, (800, 0, 800, 1000))]);
    assert_eq!((color_at(&x, left), color_at(&x, right)), (WHITE, BLACK));

    covers.show(&[], 2.);
    covers_done(&covers);
    assert_eq!(shown(&x), [everything]);
    assert_eq!((color_at(&x, left), color_at(&x, right)), (WHITE, WHITE));
}

/// The mouse is on the screen it's over, where gpui has it at the scale,
/// or on the first where it's over none of them, and busy while a button
/// is down. With no screens, it's nowhere.
#[test]
fn the_mouse_is_on_the_screen_under_it_and_busy_while_a_button_is_down() {
    let Some(server) = Server::start() else {
        return;
    };
    let x = server.connect();
    (x.connection
        .warp_pointer(NONE, x.root, 0, 0, 0, 0, 1000, 300))
    .unwrap();
    done(&x);
    let mut covers = server.covers();
    let screens = halves();
    let on = |screen| Spot {
        screen,
        at: Some(point(px(500.), px(150.))),
    };
    assert_eq!(
        covers.mouse(&screens, 2.),
        Some(Mouse {
            spot: on(2),
            at: (1000., 300.),
            busy: false,
        })
    );
    assert_eq!(
        covers.mouse(&screens[..1], 2.).map(|mouse| mouse.spot),
        Some(on(1))
    );
    assert_eq!(covers.mouse(&[], 2.), None);

    let button = |kind| {
        (x.connection
            .xtest_fake_input(kind, 1, CURRENT_TIME, x.root, 0, 0, 0))
        .unwrap();
        done(&x);
    };
    button(BUTTON_PRESS_EVENT);
    assert!(covers.mouse(&screens, 2.).unwrap().busy, "a button down");
    button(BUTTON_RELEASE_EVENT);
    assert!(!covers.mouse(&screens, 2.).unwrap().busy, "let go");
}

/// With no X server where it's to connect, nothing is covered and the
/// mouse is nowhere, with no panic. It tries once, and what it says names
/// the display.
#[test]
fn with_no_x_server_nothing_is_covered_and_it_says_why() {
    let mut covers = Covers {
        display: Some("nowhere".into()),
        ..Covers::default()
    };
    covers.show(&halves(), 2.);
    assert!(covers.windows.is_empty());
    assert_eq!(covers.mouse(&halves(), 2.), None);
    assert!(covers.tried && covers.x.is_none(), "tried once");
    let why = connect(Some("nowhere")).err().unwrap();
    assert!(why.contains("no X server at nowhere"), "{why}");

    // A display where an X server was, but is no more. It's one of this
    // run's own: the lowest one free would go to the next server started,
    // by a test beside this one.
    let gone = format!(":{}", 1000 + std::process::id() % 20_000);
    let Some(server) = Server::start_on(Some(&gone)) else {
        return;
    };
    assert_eq!(server.display, gone);
    drop(server.connect());
    drop(server);
    let why = connect(Some(&gone)).err().unwrap();
    assert!(why.contains(&format!("no X server at {gone}")), "{why}");
}
