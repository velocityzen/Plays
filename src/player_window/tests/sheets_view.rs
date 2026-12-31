//! The sheets over a player window, asked for as the app's commands ask,
//! and how they come and go.

use std::sync::Arc;
use std::time::Duration;

use gpui::{ClipboardItem, Modifiers, TestAppContext, VisualTestContext, point, px};
use serde_json::Value;

use super::*;
use crate::api::Invocation;
use crate::cast::Casting;
use crate::cast::pairing::StartPairing;
use crate::cast::target::{Asks, Error, Pairing as Pairs};
use crate::palette;
use crate::player_window::PlayerWindowHandle;
use crate::settings::AudioDevice;
use crate::testing::{self, A_MOMENT, SLOWLY, click, fixture, press, shows};

/// Pairs with any PIN.
struct PairsWithAny;

impl Pairs for PairsWithAny {
    fn finish(self: Box<Self>, _: &str) -> Result<(), Error> {
        Ok(())
    }
}

/// What to pair with to play the sound through `name`.
fn speaker(name: &str) -> Ask {
    let start: StartPairing = Arc::new(|| Ok(Box::new(PairsWithAny)));
    Ask::Pin(Pin {
        name: name.into(),
        asks: Asks::Pin,
        start,
        then: Then::Play(AudioDevice {
            id: name.into(),
            name: name.into(),
        }),
    })
}

/// Asks for a sheet over a window.
type Asking = Box<dyn Fn(PlayerWindowHandle, &mut VisualTestContext)>;

/// A sheet: how it's asked for, what it's tagged, and the one the window
/// holds.
struct Case {
    ask: Asking,
    sheet: &'static str,
    held: fn(&Sheets) -> Option<EntityId>,
}

fn id<T: 'static>(sheet: &Option<(Entity<T>, Subscription)>) -> Option<EntityId> {
    sheet.as_ref().map(|(sheet, _)| sheet.entity_id())
}

fn command(
    command: &'static str,
    sheet: &'static str,
    held: fn(&Sheets) -> Option<EntityId>,
) -> Case {
    let ask = move |_: PlayerWindowHandle, cx: &mut VisualTestContext| {
        let ask = Invocation::new(command).with_args(Value::Null);
        TestAppContext::update(cx, |cx| api::run(ask, cx)).unwrap();
        cx.run_until_parked();
    };
    Case {
        ask: Box::new(ask),
        sheet,
        held,
    }
}

fn cases() -> [Case; 6] {
    let pin = |window: PlayerWindowHandle, cx: &mut VisualTestContext| {
        ask(window, cx, &speaker("Fake TV"));
    };
    [
        command("window.open_url", "addresses-sheet", |sheets| {
            id(&sheets.open_url)
        }),
        command(
            "window.rename",
            "rename-window",
            |sheets| id(&sheets.naming),
        ),
        command("block.rename", "rename-block", |sheets| id(&sheets.naming)),
        command(palette::COMMAND, "palette", |sheets| id(&sheets.palette)),
        command(palette::GO_TO, "palette", |sheets| id(&sheets.palette)),
        Case {
            ask: Box::new(pin),
            sheet: "pairing",
            held: |sheets| (sheets.pairing.as_ref()).map(|pairing| pairing.sheet.entity_id()),
        },
    ]
}

fn ask(window: PlayerWindowHandle, cx: &mut VisualTestContext, ask: &Ask) {
    (window.view())
        .update(cx, |view, window, cx| view.ask(ask, window, cx))
        .unwrap();
    // The PIN sheet looks at how pairing goes every so often.
    cx.executor().advance_clock(A_MOMENT);
    testing::draw(cx);
}

/// A window with a block in it, its sheets with no fade.
fn start(cx: &mut TestAppContext) -> (PlayerWindowHandle, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| cx.set_global(Casting::local(Vec::new())));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    (window, cx)
}

fn held(window: PlayerWindowHandle, cx: &VisualTestContext, case: &Case) -> Option<EntityId> {
    window
        .view()
        .read_with(cx, |view, _| (case.held)(&view.sheets))
        .unwrap()
}

/// Dismissed, each fades out over a window that has the keys back, and takes
/// nothing meanwhile; then the window lets go of it.
#[gpui::test]
fn each_fades_out_taking_nothing_and_is_let_go_of(cx: &mut TestAppContext) {
    let (window, mut cx) = start(cx);
    for case in cases() {
        let sheet = case.sheet;
        testing::fade_over(&mut cx, Duration::ZERO);
        (case.ask)(window, &mut cx);
        assert!(shows(&mut cx, sheet), "{sheet}");
        assert!(!testing::takes_keys(window, &mut cx), "{sheet} has them");

        testing::fade_over(&mut cx, SLOWLY);
        press(&mut cx, "escape");
        cx.executor().advance_clock(A_MOMENT);
        assert!(shows(&mut cx, sheet), "{sheet}: on its way out");
        assert!(testing::takes_keys(window, &mut cx), "{sheet}: given back");
        click(&mut cx, "text-input");
        assert!(
            testing::takes_keys(window, &mut cx),
            "{sheet}: its field takes none now"
        );
        cx.simulate_click(point(px(2.), px(2.)), Modifiers::none());
        assert!(
            testing::takes_keys(window, &mut cx),
            "{sheet}: nor does a click around it"
        );
        assert!(held(window, &cx, &case).is_some(), "{sheet}");

        // By the frame it asks for alone, with nothing else to draw.
        cx.executor().advance_clock(SLOWLY);
        cx.update(|window, cx| window.run_next_frame(cx));
        cx.run_until_parked();
        assert_eq!(held(window, &cx, &case), None, "{sheet}: let go of");
        assert!(!shows(&mut cx, sheet), "{sheet}: gone once out");
    }
}

/// Asked for while it's up, each stays as it is; as it fades out, another
/// comes in its place, with the keys.
#[gpui::test]
fn each_can_be_asked_for_again_as_it_fades_out(cx: &mut TestAppContext) {
    let (window, mut cx) = start(cx);
    for case in cases() {
        let sheet = case.sheet;
        testing::fade_over(&mut cx, Duration::ZERO);
        (case.ask)(window, &mut cx);
        let first = held(window, &cx, &case);
        (case.ask)(window, &mut cx);
        assert_eq!(held(window, &cx, &case), first, "{sheet}: up already");

        testing::fade_over(&mut cx, SLOWLY);
        press(&mut cx, "escape");
        cx.executor().advance_clock(A_MOMENT);
        assert!(shows(&mut cx, sheet), "{sheet}: on its way out");
        (case.ask)(window, &mut cx);
        assert_ne!(held(window, &cx, &case), first, "{sheet}: anew");
        assert!(!testing::takes_keys(window, &mut cx), "{sheet}: up again");

        cx.executor().advance_clock(SLOWLY);
        assert!(shows(&mut cx, sheet), "{sheet}: it stays");
        testing::fade_over(&mut cx, Duration::ZERO);
        press(&mut cx, "escape");
        assert!(!shows(&mut cx, sheet), "{sheet}");
    }
}

/// Up, each still shows once the window is drawn again for something else,
/// as for a block that has more of its file, and not the sheet.
#[gpui::test]
fn each_still_shows_as_the_window_around_it_is_drawn_again(cx: &mut TestAppContext) {
    let (window, mut cx) = start(cx);
    for case in cases() {
        let sheet = case.sheet;
        (case.ask)(window, &mut cx);
        let up = testing::find(&mut cx, sheet);
        for _ in 0..2 {
            (window.view())
                .update(&mut cx, |_, _, cx| cx.notify())
                .unwrap();
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds(sheet), Some(up), "{sheet}");
        }
        press(&mut cx, "escape");
        assert!(!shows(&mut cx, sheet), "{sheet}: gone");
    }
}

/// A name that's taken keeps the sheet up, which fades out only once one
/// that will do is given; Return pressed again as it does names nothing.
#[gpui::test]
fn the_name_sheet_fades_out_once_its_name_will_do(cx: &mut TestAppContext) {
    let (window, mut cx) = start(cx);
    let [_, rename, ..] = cases();
    (rename.ask)(window, &mut cx);
    testing::fade_over(&mut cx, SLOWLY);
    cx.write_to_clipboard(ClipboardItem::new_string("Hall\0".to_owned()));
    press(&mut cx, "secondary-a secondary-v enter");
    cx.executor().advance_clock(A_MOMENT);
    assert!(shows(&mut cx, "rename-window-error"));
    assert!(!testing::takes_keys(window, &mut cx), "it's up still");

    cx.update(|_, cx| api::hooks::intercept(cx));
    press(&mut cx, "secondary-a");
    cx.simulate_input("Den");
    press(&mut cx, "enter");
    cx.executor().advance_clock(A_MOMENT);
    assert!(shows(&mut cx, "rename-window"), "on its way out");
    assert!(testing::takes_keys(window, &mut cx));
    click(&mut cx, "name-confirm");
    let sent = cx.update(|_, cx| api::hooks::recorded(cx));
    let commands: Vec<_> = sent.iter().map(|sent| &*sent.command).collect();
    assert_eq!(commands, ["window.rename"], "once");
}

/// While one speaker's PIN is asked for, another's isn't; once that sheet
/// is on its way out, it is.
#[gpui::test]
fn another_speakers_pin_is_asked_for_once_the_first_is_done_with(cx: &mut TestAppContext) {
    let (window, mut cx) = start(cx);
    let says = |cx: &mut VisualTestContext| {
        (window.view())
            .read_with(cx, |view, cx| {
                view.pairing(cx).map(|sheet| sheet.read(cx).says())
            })
            .unwrap()
    };
    let den = Some("Enter the PIN Den shows.".to_owned());
    ask(window, &mut cx, &speaker("Den"));
    ask(window, &mut cx, &speaker("Hall"));
    assert_eq!(says(&mut cx), den, "still");

    testing::fade_over(&mut cx, SLOWLY);
    press(&mut cx, "escape");
    assert_eq!(says(&mut cx), None);
    ask(window, &mut cx, &speaker("Hall"));
    assert_eq!(says(&mut cx), Some("Enter the PIN Hall shows.".to_owned()));
}
