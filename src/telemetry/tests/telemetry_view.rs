use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Invocation, Target};
use crate::testing;

/// The telemetry windows open.
fn telemetry_windows(cx: &mut VisualTestContext) -> Vec<WindowHandle<TelemetryView>> {
    cx.update(|_, cx| {
        cx.windows()
            .into_iter()
            .filter_map(|window| window.downcast::<TelemetryView>())
            .collect()
    })
}

/// What `app.telemetry.toggle` says it is: whether the window is open.
fn state(cx: &mut VisualTestContext) -> Value {
    cx.update(|_, cx| api::state("app.telemetry.toggle", &Target::default(), cx))
        .unwrap()
}

#[gpui::test]
fn ctrl_backtick_in_a_player_window_opens_it_once_and_closes_it_again(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    assert_eq!(state(&mut cx), json!(false));
    testing::press(&mut cx, "ctrl-`");
    cx.run_until_parked();
    assert_eq!(telemetry_windows(&mut cx).len(), 1);
    assert_eq!(state(&mut cx), json!(true));
    // It takes no keys from the video: the same key closes it.
    testing::press(&mut cx, "ctrl-`");
    cx.run_until_parked();
    assert!(telemetry_windows(&mut cx).is_empty());
    assert_eq!(state(&mut cx), json!(false));
}

#[gpui::test]
fn closed_by_its_own_button_it_opens_again_from_its_command(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let run = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| api::run(Invocation::new("app.telemetry.toggle"), cx))
    };
    assert_eq!(run(&mut cx), Ok(Value::Null));
    cx.run_until_parked();
    let opened = telemetry_windows(&mut cx);
    opened[0]
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(state(&mut cx), json!(false));
    run(&mut cx).unwrap();
    cx.run_until_parked();
    assert_eq!(telemetry_windows(&mut cx).len(), 1);
}

#[gpui::test]
fn it_shows_each_part_of_the_app_and_the_file_open(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    testing::press(&mut cx, "ctrl-`");
    cx.run_until_parked();
    let telemetry = telemetry_windows(&mut cx)[0];
    let mut telemetry = VisualTestContext::from_window(telemetry.into(), &cx);
    let painted: Vec<String> = testing::painted(&mut telemetry)
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    for shown in [
        "Process",
        "Memory",
        "Frame caches",
        "Decoder pool",
        "On the GPU",
        "Players",
        "clip.mp4",
    ] {
        assert!(
            painted.iter().any(|text| text == shown),
            "{shown} in {painted:?}"
        );
    }
    let facts = cx.update(|_, cx| telemetry_of(cx));
    assert_eq!(facts.windows.blocks, 1);
    assert_eq!(facts.players.len(), 1);
    assert_eq!(facts.caches.len(), 1);
    assert_eq!(facts.caches[0].file, "clip.mp4");
    assert!(facts.usage.memory > 0 && facts.usage.threads > 0);
}

/// A click on a group's heading folds it to the heading, and the window
/// draws it at once; opened again, the window opens with it folded, and a
/// click opens it again.
#[gpui::test]
fn a_group_folds_to_its_heading_and_opens_so_again(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let open_telemetry = |cx: &mut VisualTestContext| {
        testing::press(cx, "ctrl-`");
        cx.run_until_parked();
        let telemetry = telemetry_windows(cx)[0];
        let mut telemetry = VisualTestContext::from_window(telemetry.into(), cx);
        testing::draw(&mut telemetry);
        telemetry
    };
    let open_in_last_frame =
        |cx: &mut VisualTestContext, rows: &'static str| cx.debug_bounds(rows).is_some();
    let mut telemetry = open_telemetry(&mut cx);
    assert!(open_in_last_frame(&mut telemetry, "fold-Process-rows"));
    testing::click(&mut telemetry, "fold-Process");
    telemetry.run_until_parked();
    assert!(!open_in_last_frame(&mut telemetry, "fold-Process-rows"));
    assert!(open_in_last_frame(&mut telemetry, "fold-Players-rows"));
    let kept = telemetry.update(|_, cx| {
        (
            folded::TELEMETRY.folded("Process", cx),
            folded::CONSOLE.folded("Process", cx),
        )
    });
    assert_eq!(kept, (true, false), "kept as the telemetry's");

    testing::press(&mut cx, "ctrl-`");
    cx.run_until_parked();
    assert!(telemetry_windows(&mut cx).is_empty());
    let mut telemetry = open_telemetry(&mut cx);
    assert!(!open_in_last_frame(&mut telemetry, "fold-Process-rows"));
    testing::click(&mut telemetry, "fold-Process");
    telemetry.run_until_parked();
    assert!(open_in_last_frame(&mut telemetry, "fold-Process-rows"));
}

/// The facts the telemetry window read last.
fn telemetry_of(cx: &mut App) -> Facts {
    let handle = open(cx).expect("open");
    handle.read(cx).unwrap().facts.clone().expect("read")
}

#[test]
fn its_command_is_a_developer_one_left_out_of_the_reference_and_lua() {
    let spec = api::find("app.telemetry.toggle").expect("in a debug build");
    assert!(spec.developer);
    assert_eq!(spec.keys, ["ctrl-`"]);
}
