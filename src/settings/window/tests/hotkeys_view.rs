//! The Hotkeys pane's commands found by Settings' search, and their keys
//! recorded, as someone at the screen would (see `crate::testing`).

use gpui::{Bounds, TestAppContext, VisualTestContext, px, size};

use crate::hotkeys;
use crate::settings::Settings;
use crate::testing::{self, click, open_settings, press, ringed, shows, tab_to};

/// The Settings window at Hotkeys, tall enough to show every command.
fn hotkeys_pane(cx: &mut TestAppContext) -> VisualTestContext {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Hotkeys");
    let tall = Bounds::new(
        settings.update(|window, _| window.bounds()).origin,
        size(px(900.), px(15_000.)),
    );
    settings.update(|window, _| window.set_frame(tall));
    settings.simulate_resize(tall.size);
    settings.run_until_parked();
    settings
}

fn add(command: &str) -> &'static str {
    Box::leak(format!("hotkey-add-{command}").into_boxed_str())
}

fn listed(cx: &mut VisualTestContext, command: &str) -> bool {
    shows(cx, add(command))
}

/// Type in Settings' search, going to it with ⌘F.
fn search(cx: &mut VisualTestContext, typed: &str) {
    press(cx, "secondary-f");
    cx.simulate_input(typed);
    cx.run_until_parked();
}

/// Clear what was typed, as Escape does.
fn clear(cx: &mut VisualTestContext) {
    press(cx, "escape");
    cx.run_until_parked();
}

#[gpui::test]
fn the_search_finds_commands_by_name_group_keyword_or_keys(cx: &mut TestAppContext) {
    let mut settings = hotkeys_pane(cx);
    let loops = [
        "block.playback.loop.toggle",
        "block.playback.loop.on",
        "block.playback.loop.off",
    ];

    search(&mut settings, "loop");
    for command in loops {
        assert!(listed(&mut settings, command), "{command} by its name");
    }
    assert!(!listed(&mut settings, "window.open_files"));
    assert!(
        !shows(&mut settings, "restore-hotkeys"),
        "nor the defaults' row"
    );
    clear(&mut settings);

    search(&mut settings, "repeat");
    for command in loops {
        assert!(listed(&mut settings, command), "{command} by a keyword");
    }
    assert!(!listed(&mut settings, "window.open_files"));
    clear(&mut settings);

    search(&mut settings, "playback");
    for spec in hotkeys::commands().filter(|spec| spec.namespace() == "block.playback") {
        assert!(listed(&mut settings, spec.id), "{} by its group", spec.id);
    }
    assert!(!listed(&mut settings, "window.open_files"));
    clear(&mut settings);

    // Its keys, as saved and as shown.
    let open = hotkeys::normalize("secondary-o").unwrap();
    for typed in [open.clone(), hotkeys::display(&open)] {
        search(&mut settings, &typed);
        assert!(listed(&mut settings, "window.open_files"), "by {typed}");
        assert!(!listed(&mut settings, "block.playback.loop.toggle"));
        clear(&mut settings);
    }

    // Each word, wherever it's found.
    search(&mut settings, "loop stop");
    assert!(listed(&mut settings, "block.playback.loop.off"));
    assert!(!listed(&mut settings, "block.playback.loop.toggle"));
    clear(&mut settings);

    search(&mut settings, "qqqzzz");
    assert!(!listed(&mut settings, "window.open_files"));
    clear(&mut settings);
    assert!(shows(&mut settings, "restore-hotkeys"), "Escape clears it");
    for spec in hotkeys::commands() {
        assert!(
            listed(&mut settings, spec.id),
            "{} is listed again",
            spec.id
        );
    }
}

#[gpui::test]
fn the_search_stays_while_keys_are_recorded(cx: &mut TestAppContext) {
    let mut settings = hotkeys_pane(cx);
    let keys = |command: &'static str, cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().hotkeys.keys(command).to_vec())
    };

    search(&mut settings, "loop");
    click(&mut settings, add("block.playback.loop.on"));
    press(&mut settings, "secondary-shift-k");
    let recorded = hotkeys::normalize("secondary-shift-k").unwrap();
    assert!(keys("block.playback.loop.on", &mut settings).contains(&recorded));
    assert!(
        !listed(&mut settings, "window.open_files"),
        "the keys pressed aren't typed in the search"
    );

    // Escape cancels a recording, not emptying the search; ⌘F is recorded,
    // not going to it.
    click(&mut settings, add("block.playback.loop.off"));
    press(&mut settings, "escape");
    assert!(!shows(
        &mut settings,
        "hotkey-recording-block.playback.loop.off"
    ));
    assert!(!listed(&mut settings, "window.open_files"));
    click(&mut settings, add("block.playback.loop.off"));
    press(&mut settings, "secondary-f");
    let find = hotkeys::normalize("secondary-f").unwrap();
    assert!(keys("block.playback.loop.off", &mut settings).contains(&find));
}

#[gpui::test]
fn return_on_a_commands_add_chip_records_its_keys_which_stay_on_the_chip(cx: &mut TestAppContext) {
    let mut settings = hotkeys_pane(cx);
    let command = "block.playback.loop.on";
    let recording = "hotkey-recording-block.playback.loop.on";
    let keys = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().hotkeys.keys(command).to_vec())
    };
    search(&mut settings, "loop");
    tab_to(&mut settings, add(command));
    press(&mut settings, "enter");
    assert!(shows(&mut settings, recording), "Return starts it");
    assert_eq!(ringed(&mut settings, &[recording]), Some(recording));
    press(&mut settings, "secondary-shift-k");
    let recorded = hotkeys::normalize("secondary-shift-k").unwrap();
    assert!(keys(&mut settings).contains(&recorded));
    assert_eq!(
        ringed(&mut settings, &[add(command)]),
        Some(add(command)),
        "the keys on its chip, to add another"
    );

    press(&mut settings, "space");
    assert!(shows(&mut settings, recording), "Space too");
    press(&mut settings, "tab");
    assert!(
        keys(&mut settings).contains(&"tab".to_owned()),
        "Tab recorded, not going on: {:?}",
        keys(&mut settings)
    );
}
