//! The Hotkeys pane's search, typed in as someone at the screen would (see
//! `crate::testing`).

use gpui::{Bounds, TestAppContext, VisualTestContext, px, size};

use crate::hotkeys;
use crate::settings::Settings;
use crate::testing::{self, click, open_settings, press, shows};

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

fn search(cx: &mut VisualTestContext, typed: &str) {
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

    // Typed at once, the search taking the keys as the pane opens.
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
    assert!(shows(&mut settings, "hotkeys-none"));
    assert!(!listed(&mut settings, "window.open_files"));
    clear(&mut settings);
    assert!(!shows(&mut settings, "hotkeys-none"));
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
fn the_search_stays_while_keys_are_recorded_and_clears_as_the_pane_opens(cx: &mut TestAppContext) {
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

    // Escape cancels a recording, not the search.
    click(&mut settings, add("block.playback.loop.off"));
    press(&mut settings, "escape");
    assert!(!shows(
        &mut settings,
        "hotkey-recording-block.playback.loop.off"
    ));
    assert!(!listed(&mut settings, "window.open_files"));

    // Open again, it lists them all and takes what's typed.
    click(&mut settings, "pane-Playback");
    click(&mut settings, "pane-Hotkeys");
    assert!(shows(&mut settings, "restore-hotkeys"));
    assert!(listed(&mut settings, "window.open_files"));
    search(&mut settings, "repeat");
    assert!(!listed(&mut settings, "window.open_files"));
}
