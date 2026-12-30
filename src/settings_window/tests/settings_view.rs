//! The Settings window, and the settings the menus change, driven as
//! someone at the screen would (see `crate::testing`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::thread::{self, ThreadId};

use airplay::PinPairing;
use airplay::fake::{FakeReceiver, Kind};
use gpui::{
    Bounds, Decorations, Focusable as _, Pixels, ResizeEdge, ScrollDelta, ScrollWheelEvent,
    TestAppContext, Tiling, VisualTestContext, point, px, size,
};
use parking_lot::Mutex;

use crate::api::commands::output;
use crate::api::{self, Invocation};
use crate::app::about::{self, REPOSITORY};
use crate::app::updates::{self, Found, Source};
use crate::audio::AudioEngine;
use crate::cast::fake::FakeTarget;
use crate::cast::pairings::Said;
use crate::cast::target::{Device, Error, Session};
use crate::cast::{AppPairings, Casting, Looker, Looking, Protocol, Shows, Target};
use crate::files::Folder;
use crate::screens;
use crate::settings::{
    AudioDevice, MusicMode, PanelLook, RowFormat, Save, ScreenshotFormat, Settings, Transparency,
    Visualizer, fields,
};
use crate::settings_window::place::forget_settings_place;
use crate::testing::{
    self, Gate, click, find, open_about, open_settings, press, ringed, shows, tab_to, wait_until,
};
use media::output::DeviceInfo;
use ui::theme::controls::FOCUS_RING;
use ui::theme::frame::EDGE;
use ui::theme::layout::{SETTINGS_WINDOW_MIN_SIZE, SETTINGS_WINDOW_SIZE};
use ui::theme::settings::{PANE_GAP, SIDEBAR_WIDTH, TITLE_HEIGHT};

#[cfg(target_os = "macos")]
#[path = "settings_view+macos.rs"]
mod macos;

mod commands;

/// Move and resize the window to `bounds`, as someone dragging it would.
fn drag_to(window: &mut VisualTestContext, bounds: Bounds<Pixels>) {
    window.update(|window, _| window.set_frame(bounds));
    window.simulate_resize(bounds.size);
    window.run_until_parked();
}

fn close(window: &mut VisualTestContext) {
    window.update(|window, _| window.remove_window());
    window.run_until_parked();
}

fn bounds_of(window: &mut VisualTestContext) -> Bounds<Pixels> {
    window.update(|window, _| window.bounds())
}

#[gpui::test]
fn settings_opens_where_it_was_left_this_launch_or_the_last(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let folder = Folder::for_test("settings-window");
    cx.update(|_, cx| cx.set_global(folder.clone()));
    let main = cx.update(|window, cx| window.display(cx).unwrap().bounds());

    // The first time, in the middle of the screen, at its own size.
    let mut settings = open_settings(&mut cx);
    let first = bounds_of(&mut settings);
    assert_eq!(first.size, SETTINGS_WINDOW_SIZE);
    assert_eq!(first.center(), main.center(), "in the middle");

    let left = Bounds::new(point(px(60.), px(80.)), size(px(900.), px(640.)));
    drag_to(&mut settings, left);
    close(&mut settings);
    let mut settings = open_settings(&mut cx);
    assert_eq!(bounds_of(&mut settings), left, "where it was left");

    // Saved as it closes, the next launch opens it there too.
    let elsewhere = Bounds::new(point(px(300.), px(200.)), size(px(800.), px(600.)));
    drag_to(&mut settings, elsewhere);
    close(&mut settings);
    assert!(
        folder.file("settings-window.json").unwrap().exists(),
        "saved beside the settings"
    );
    cx.update(|_, cx| forget_settings_place(cx));
    let mut settings = open_settings(&mut cx);
    assert_eq!(bounds_of(&mut settings), elsewhere, "the next launch");
    close(&mut settings);

    // Left on a screen since gone: in the middle of the one in use, at
    // the size it had.
    let gone = r#"{"screen": 99, "name": "Gone", "x": 10, "y": 10, "width": 700, "height": 500}"#;
    std::fs::write(folder.file("settings-window.json").unwrap(), gone).unwrap();
    cx.update(|_, cx| forget_settings_place(cx));
    let mut settings = open_settings(&mut cx);
    let centered = bounds_of(&mut settings);
    assert_eq!(centered.size, size(px(700.), px(500.)));
    assert_eq!(centered.center(), main.center());

    // Still open as the app quits, where it is is saved.
    let quitting = Bounds::new(point(px(120.), px(140.)), size(px(760.), px(560.)));
    drag_to(&mut settings, quitting);
    TestAppContext::update(&cx, |cx| cx.shutdown());
    let saved = std::fs::read_to_string(folder.file("settings-window.json").unwrap()).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let at = ["x", "y", "width", "height"].map(|key| saved[key].as_f64());
    assert_eq!(
        at,
        [120., 140., 760., 560.].map(Some),
        "saved as the app quit"
    );
}

/// Where Settings is names its screen as last looked at, not asking the
/// system on every move.
#[gpui::test]
fn settings_names_its_screen_as_last_looked_at(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let folder = Folder::for_test("settings-window-named");
    cx.update(|_, cx| {
        cx.set_global(folder.clone());
        let mut seen = screens::list(cx);
        for screen in &mut seen {
            screen.name = "Looked at".into();
        }
        screens::hooks::remember(seen, cx);
    });
    let mut settings = open_settings(&mut cx);
    drag_to(
        &mut settings,
        Bounds::new(point(px(60.), px(80.)), size(px(900.), px(640.))),
    );
    close(&mut settings);
    let saved = std::fs::read_to_string(folder.file("settings-window.json").unwrap()).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["name"], "Looked at");
}

#[gpui::test]
fn about_opens_in_the_middle_wherever_it_was_left(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let main = cx.update(|window, cx| window.display(cx).unwrap().bounds());
    let mut about = open_about(&mut cx);
    let middle = bounds_of(&mut about);
    assert_eq!(middle.center(), main.center());

    drag_to(
        &mut about,
        Bounds::new(point(px(40.), px(40.)), middle.size),
    );
    close(&mut about);
    let mut about = open_about(&mut cx);
    assert_eq!(bounds_of(&mut about), middle, "back in the middle");
}

/// That `window` shows the link to the app's repository, then its
/// copyright on the line below, within it, and that the link tagged `link`
/// opens the repository.
fn says_the_copyright_and_links_to_the_repository(
    window: &mut VisualTestContext,
    link: &'static str,
) {
    let height = window.update(|window, _| window.viewport_size().height);
    let painted = testing::painted(window);
    let [repository, copyright] = ["github.com/velocityzen/Plays", about::copyright().as_str()]
        .map(|said| {
            let bounds = painted
                .iter()
                .find(|(text, _)| text == said)
                .map(|(_, bounds)| *bounds);
            assert!(
                bounds.is_some_and(|bounds| bounds.bottom() <= height),
                "{said}: {painted:?}"
            );
            bounds.unwrap()
        });
    assert!(
        repository.bottom() <= copyright.origin.y,
        "the link, then the copyright below it: {repository:?}, {copyright:?}"
    );
    click(window, link);
    assert_eq!(window.opened_url().as_deref(), Some(REPOSITORY));
}

#[gpui::test]
fn about_says_the_copyright_and_links_to_the_repository(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut about = open_about(&mut cx);
    says_the_copyright_and_links_to_the_repository(&mut about, "about-repository");
}

#[gpui::test]
fn settings_about_says_the_copyright_and_links_to_the_repository(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-About");
    says_the_copyright_and_links_to_the_repository(&mut settings, "settings-repository");
}

fn autoplay(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| cx.global::<Settings>().autoplay)
}

#[gpui::test]
fn reset_to_defaults_asks_first(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = false));
    let mut settings = open_settings(&mut cx);

    click(&mut settings, "settings-file");
    click(&mut settings, "settings-file-reset");
    let (question, _) = settings.pending_prompt().expect("it asks");
    assert!(question.contains("Reset all settings"), "{question}");
    settings.simulate_prompt_answer("Cancel");
    settings.run_until_parked();
    assert!(!autoplay(&mut settings), "Cancel leaves the settings be");

    click(&mut settings, "settings-file");
    click(&mut settings, "settings-file-reset");
    settings.simulate_prompt_answer("Reset");
    settings.run_until_parked();
    assert!(autoplay(&mut settings), "Reset puts the default back");
}

/// The value shown next to the slider tagged `slider`.
fn shown_by(cx: &mut VisualTestContext, slider: &'static str) -> String {
    let at = testing::find(cx, slider);
    testing::painted(cx)
        .into_iter()
        .find(|(_, bounds)| {
            bounds.left() >= at.right() && at.contains(&point(at.center().x, bounds.center().y))
        })
        .map(|(text, _)| text.to_string())
        .unwrap_or_else(|| panic!("no value shown by {slider}"))
}

#[gpui::test]
fn volumes_past_their_limits_in_the_file_show_at_them(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.max_volume = 5.0;
            settings.default_volume = 3.0;
        });
    });
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Audio");
    assert_eq!(shown_by(&mut settings, "max-volume"), "200%");
    assert_eq!(shown_by(&mut settings, "default-volume"), "200%");
}

/// The slider for new files goes from none to the maximum, as the one of each
/// block does, and a maximum below it holds it.
#[gpui::test]
fn the_volume_for_new_files_goes_up_to_the_maximum(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Audio");
    let end = |cx: &mut VisualTestContext, slider: &'static str, right: bool| {
        let way = if right { 1_000. } else { -1_000. };
        testing::drag_by(cx, slider, point(px(way), px(0.)));
        cx.run_until_parked();
    };
    assert_eq!(shown_by(&mut settings, "max-volume"), "100%", "at first");
    end(&mut settings, "max-volume", true);
    assert_eq!(shown_by(&mut settings, "max-volume"), "200%");
    assert_eq!(shown_by(&mut settings, "default-volume"), "80%", "it stays");
    end(&mut settings, "default-volume", true);
    assert_eq!(shown_by(&mut settings, "default-volume"), "200%");
    end(&mut settings, "max-volume", false);
    assert_eq!(shown_by(&mut settings, "max-volume"), "10%");
    assert_eq!(shown_by(&mut settings, "default-volume"), "10%");
}

#[gpui::test]
fn picking_how_much_of_a_live_stream_is_recorded_sets_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let recorded =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().live_recording());
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "live-recording");
    assert_eq!(recorded(&mut settings), 2 << 30, "the default");
    for (choice, bytes) in [
        ("live-recording-Off", 0),
        ("live-recording-512 MB", 512 << 20),
        ("live-recording-1 GB", 1 << 30),
        ("live-recording-4 GB", 4 << 30),
        ("live-recording-8 GB", 8 << 30),
        ("live-recording-2 GB", 2 << 30),
    ] {
        click(&mut settings, "live-recording");
        click(&mut settings, choice);
        assert_eq!(recorded(&mut settings), bytes, "{choice}");
    }
}

#[gpui::test]
fn picking_how_panels_show_the_video_sets_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let panels = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().panels);
    click(&mut settings, "pane-Appearance");
    testing::scroll_to(&mut settings, "panels");
    assert_eq!(panels(&mut settings), PanelLook::Frosted, "the default");

    for (choice, look) in [
        ("panels-Glass", PanelLook::Glass),
        ("panels-Glow", PanelLook::Glow),
        ("panels-Tint", PanelLook::Tint),
        ("panels-Plain", PanelLook::Plain),
        ("panels-Frosted", PanelLook::Frosted),
    ] {
        click(&mut settings, choice);
        assert_eq!(panels(&mut settings), look, "{choice}");
    }
}

#[gpui::test]
fn music_mode_picks_the_visualizer_whether_the_quality_shows_and_the_cover_blur(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let mode = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().music_mode);
    click(&mut settings, "pane-Music");
    assert_eq!(
        mode(&mut settings),
        MusicMode {
            visualizer: Visualizer::Speaker,
            show_quality: true,
            cover_background: true,
        },
        "the default"
    );

    for (row, visualizer) in [
        ("visualizer-None", Visualizer::None),
        ("visualizer-Wave", Visualizer::Wave),
        ("visualizer-Speaker", Visualizer::Speaker),
    ] {
        click(&mut settings, "visualizer");
        click(&mut settings, row);
        assert_eq!(mode(&mut settings).visualizer, visualizer);
        assert!(!testing::shows(&mut settings, row), "its menu closed");
    }
    click(&mut settings, "show-quality");
    assert!(!mode(&mut settings).show_quality);
    click(&mut settings, "show-quality");
    assert!(mode(&mut settings).show_quality);
    click(&mut settings, "cover-background");
    assert!(!mode(&mut settings).cover_background);
    click(&mut settings, "cover-background");
    assert!(mode(&mut settings).cover_background);
}

/// Each setting shows on its pane as the palette and the commands call it,
/// where they list it: down the panes, and down each. Its name is on one
/// line, however narrow the window.
#[test]
fn every_setting_shows_on_its_pane_by_its_title_in_the_order_listed() {
    let (_, mut cx) = testing::start(&mut TestAppContext::with_native_text());
    let fake = Arc::new(FakeTarget::default());
    cx.update(|_, cx| {
        cx.set_global(Casting::local(vec![fake]));
        // Those that show only as others are set.
        Settings::update(cx, Save::Later, |s| {
            s.quit_with_last_window = false;
            s.menu_bar_icon = true;
            s.playlist_rows.format = RowFormat::Custom;
            s.transparency = Transparency::Color;
            s.screenshots.format = ScreenshotFormat::Jpeg;
            s.audio_output.device = Some(AudioDevice {
                id: "studio".to_owned(),
                name: "Studio".to_owned(),
            });
        });
    });
    let mut settings = open_settings(&mut cx);
    // Tall enough for every pane's rows, as narrow as it goes.
    settings.simulate_resize(size(SETTINGS_WINDOW_MIN_SIZE.width, px(4000.)));
    let fields = fields::all(&[Protocol::Fake, Protocol::Plays]);
    let mut listed = Vec::new();
    // How tall the first one's name is, "Theme": a wrapped one is taller.
    let mut line = None;
    for pane in super::PANES {
        // A tag lasts as long as the test.
        let tag = Box::leak(format!("pane-{}", pane.name()).into_boxed_str());
        click(&mut settings, tag);
        // Its rows' names, at their start, not what they're set to.
        let labels = SIDEBAR_WIDTH..SIDEBAR_WIDTH + px(60.);
        let painted: Vec<_> = testing::painted(&mut settings)
            .into_iter()
            .filter(|(_, bounds)| labels.contains(&bounds.left()))
            .collect();
        let mut above = px(0.);
        for field in fields.iter().filter(|field| field.pane == pane.name()) {
            listed.push(field.key.clone());
            // Each screen's are by its own name, and the bands are the faders
            // of the equalizer.
            let elsewhere = [
                &fields::setting::SCREEN_SPEAKERS,
                &fields::setting::EQUALIZER_BANDS,
            ];
            if elsewhere.iter().any(|setting| setting.key == field.key) {
                continue;
            }
            // What only macOS has.
            let mac = [
                &fields::setting::FULL_SCREEN,
                &fields::setting::MENU_BAR_ICON,
                &fields::setting::HIDE_FROM_DOCK,
                &fields::setting::GET_INFO_DETAILS,
            ];
            if !cfg!(target_os = "macos") && mac.iter().any(|mac| mac.key == field.key) {
                continue;
            }
            let at = (painted.iter())
                .find(|(text, _)| text.as_ref() == field.title)
                .map(|(_, bounds)| *bounds);
            let at = at.unwrap_or_else(|| panic!("{:?} isn't on {}", field.title, field.pane));
            let line = *line.get_or_insert(at.size.height);
            // A pane that is one setting has its name for a title.
            if field.title != pane.name() {
                assert_eq!(at.size.height, line, "{:?} is on one line", field.title);
            }
            let at = at.top();
            assert!(
                at > above,
                "{:?} is listed under what's over it",
                field.title
            );
            above = at;
        }
    }
    let all: Vec<_> = fields.into_iter().map(|field| field.key).collect();
    assert_eq!(listed, all, "pane by pane, as the sidebar has them");
}

#[test]
fn every_setting_is_on_a_pane_the_sidebar_has() {
    let panes: Vec<&str> = super::PANES.iter().map(|pane| pane.name()).collect();
    for field in fields::all(&[Protocol::Chromecast, Protocol::Dlna]) {
        assert!(
            panes.contains(&field.pane),
            "{} is on {:?}, which isn't in {panes:?}",
            field.key,
            field.pane
        );
    }
}

#[gpui::test]
fn the_screensaver_turns_off_and_waits_as_long_as_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Windows");
    // At the foot of the pane.
    testing::scroll_to(&mut settings, "screensaver-minutes");
    let saver = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let s = cx.global::<Settings>();
            (s.screensaver, s.screensaver_minutes)
        })
    };
    assert_eq!(saver(&mut settings), (true, 5), "on, after 5 minutes");

    click(&mut settings, "screensaver-minutes");
    click(&mut settings, "screensaver-minutes-10 min");
    assert_eq!(saver(&mut settings), (true, 10));
    click(&mut settings, "screensaver");
    assert_eq!(saver(&mut settings), (false, 10));
    assert!(
        !shows(&mut settings, "screensaver-minutes"),
        "off, it waits for nothing"
    );
    click(&mut settings, "screensaver");
    testing::scroll_to(&mut settings, "screensaver-minutes");
    click(&mut settings, "screensaver-minutes");
    click(&mut settings, "screensaver-minutes-1 min");
    assert_eq!(saver(&mut settings), (true, 1));
}

#[gpui::test]
fn each_panel_over_the_video_is_switched_off_and_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Appearance");
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let s = cx.global::<Settings>().over_video;
            [s.controls, s.top_bar, s.track_switcher, s.notes]
        })
    };
    let switches = [
        "over_video.controls",
        "over_video.top_bar",
        "over_video.track_switcher",
        "over_video.notes",
    ];
    for (at, switch) in switches.into_iter().enumerate() {
        testing::scroll_to(&mut settings, switch);
        click(&mut settings, switch);
        let mut wanted = [true; 4];
        wanted[at] = false;
        assert_eq!(shown(&mut settings), wanted, "{switch}");
        click(&mut settings, switch);
        assert_eq!(shown(&mut settings), [true; 4], "{switch} again");
    }
}

/// A pane's language list's buttons and menu rows, as tests click them:
/// its pane, then Add Language, Afrikaans and Arabic in its menu, and
/// the second's up, the first's down and the first's remove buttons.
type LanguageButtons = [&'static str; 7];

/// A pane's language list: its buttons, and the languages it has.
type LanguageList = (LanguageButtons, fn(&Settings) -> Vec<String>);

#[gpui::test]
fn languages_are_added_moved_and_taken_off_in_audio_and_subtitles(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    // Tall enough for every row.
    settings.simulate_resize(gpui::size(px(720.), px(1800.)));
    let lists: [LanguageList; 2] = [
        (
            [
                "pane-Audio",
                "audio-languages-add",
                "audio-languages-afr",
                "audio-languages-ara",
                "audio-languages-up-1",
                "audio-languages-down-0",
                "audio-languages-remove-0",
            ],
            |s| s.languages.audio.clone(),
        ),
        (
            [
                "pane-Subtitles",
                "subtitle-languages-add",
                "subtitle-languages-afr",
                "subtitle-languages-ara",
                "subtitle-languages-up-1",
                "subtitle-languages-down-0",
                "subtitle-languages-remove-0",
            ],
            |s| s.languages.subtitles.clone(),
        ),
    ];
    for ([pane, add, afrikaans, arabic, up, down, remove], list) in lists {
        let chosen = |cx: &mut VisualTestContext| cx.update(|_, cx| list(cx.global::<Settings>()));
        click(&mut settings, pane);
        assert!(chosen(&mut settings).is_empty(), "{pane}: none at first");
        assert!(!shows(&mut settings, afrikaans), "{pane}: the menu is shut");
        click(&mut settings, add);
        assert!(shows(&mut settings, afrikaans) && shows(&mut settings, arabic));
        click(&mut settings, afrikaans);
        assert_eq!(chosen(&mut settings), ["afr"], "{pane}");
        assert!(!shows(&mut settings, arabic), "{pane}: the menu shuts");

        click(&mut settings, add);
        assert!(!shows(&mut settings, afrikaans), "{pane}: chosen already");
        click(&mut settings, arabic);
        assert_eq!(chosen(&mut settings), ["afr", "ara"], "{pane}: added last");
        click(&mut settings, up);
        assert_eq!(chosen(&mut settings), ["ara", "afr"], "{pane}: up");
        click(&mut settings, down);
        assert_eq!(chosen(&mut settings), ["afr", "ara"], "{pane}: down");
        click(&mut settings, remove);
        assert_eq!(chosen(&mut settings), ["ara"], "{pane}: taken off");

        // Left open, the menu is shut by a click on another pane, which
        // the next shows, and stays shut there and back.
        click(&mut settings, add);
        assert!(shows(&mut settings, afrikaans), "{pane}: open");
        click(&mut settings, "pane-Shortcuts");
        assert!(!shows(&mut settings, afrikaans), "{pane}: shut");
        click(&mut settings, "pane-Shortcuts");
        assert!(
            shows(&mut settings, "reset-shortcuts"),
            "{pane}: Shortcuts shows"
        );
        click(&mut settings, pane);
        assert!(!shows(&mut settings, afrikaans), "{pane}: shut since");
    }
}

#[gpui::test]
fn picking_an_output_in_the_audio_menu_sets_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let output = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().audio_output.device.clone())
    };
    let device = AudioDevice {
        id: "test-output".into(),
        name: "Test Output".into(),
    };

    cx.dispatch_action(output::set_device(Some(&device)));
    cx.run_until_parked();
    assert_eq!(output(&mut cx), Some(device));

    cx.dispatch_action(output::set_device(None));
    cx.run_until_parked();
    assert_eq!(output(&mut cx), None, "System Default");
}

/// Each protocol, and whether it's looking.
fn looking(cx: &mut VisualTestContext) -> Vec<Looking> {
    cx.update(|_, cx| {
        Casting::protocols(cx)
            .into_iter()
            .map(|(_, looking)| looking)
            .collect()
    })
}

fn found(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| {
        Casting::devices(cx)
            .iter()
            .map(|device| device.name.clone())
            .collect()
    })
}

fn look_with(cx: &mut VisualTestContext, protocol: Protocol, on: bool) {
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.casting.look_with.insert(protocol, on);
        })
    });
    cx.run_until_parked();
}

#[gpui::test]
fn casting_lists_a_speaker_found_with_airplay_and_another_protocol_with_each(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    fake.add("Phantom", Shows::Sound);
    cx.update(|_, cx| {
        cx.set_global(Casting::local(vec![Arc::new(fake.clone())]));
        let phantom = DeviceInfo {
            id: "airplay:ph".into(),
            name: "Phantom".into(),
            bluetooth: false,
            built_in_speakers: false,
        };
        AudioEngine::set_devices(vec![phantom], cx);
    });
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Casting");
    assert!(shows(&mut settings, "found-Fake-Phantom"));
    assert!(
        shows(&mut settings, "found-AirPlay-Phantom"),
        "and as AirPlay"
    );

    look_with(&mut settings, Protocol::AirPlay, false);
    assert!(shows(&mut settings, "found-Fake-Phantom"));
    assert!(
        !shows(&mut settings, "found-AirPlay-Phantom"),
        "not while AirPlay doesn't look"
    );
}

#[gpui::test]
fn casting_lists_the_devices_found_and_a_protocol_turned_off_finds_none(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    fake.add("Den TV", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Casting");
    assert!(shows(&mut settings, "found-Fake-Den TV"));

    fake.add("Kitchen", Shows::Sound);
    settings.update(|_, cx| Casting::refresh(cx));
    settings.run_until_parked();
    assert!(
        // Drawn again by itself, as nothing else changed.
        settings.debug_bounds("found-Fake-Kitchen").is_some(),
        "a device shows as it's found"
    );

    click(&mut settings, "look-with-Fake");
    let set = settings.update(|_, cx| cx.global::<Settings>().casting.clone());
    assert!(!set.looks_with(Protocol::Fake), "it's saved off");
    assert_eq!(looking(&mut settings), [Looking::Off]);
    assert!(found(&mut settings).is_empty());
    assert!(!shows(&mut settings, "found-Fake-Den TV"), "its devices go");

    click(&mut settings, "look-with-Fake");
    assert_eq!(looking(&mut settings), [Looking::On]);
    assert_eq!(found(&mut settings), ["Den TV", "Kitchen"]);
    assert!(shows(&mut settings, "found-Fake-Den TV"));
}

#[gpui::test]
fn a_tv_paired_with_is_listed_and_forgotten_there(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let device = tv.device();
    let credentials = PinPairing::start(&device)
        .and_then(|pairing| pairing.finish("1234"))
        .expect("paired with the fake");
    let pairings = cx.update(|_, cx| Arc::clone(&cx.global::<AppPairings>().0));
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Casting");
    assert!(!shows(&mut settings, "forget-Fake TV"), "none paired yet");

    pairings.keep(&device.id, &device.name, Said::of(&device), &credentials);
    settings.update(|window, _| window.refresh());
    settings.run_until_parked();
    assert!(shows(&mut settings, "forget-Fake TV"));

    click(&mut settings, "forget-Fake TV");
    assert!(pairings.paired().is_empty(), "it asks for its PIN again");
    assert!(pairings.credentials(&device.id).is_none());
    assert!(!shows(&mut settings, "forget-Fake TV"), "it goes");
}

#[gpui::test]
fn a_protocol_looks_only_while_its_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let started = Rc::new(Cell::new(0));
    let last: Rc<RefCell<Weak<FakeTarget>>> = Rc::default();
    let start = {
        let (started, last) = (Rc::clone(&started), Rc::clone(&last));
        move |_| {
            started.set(started.get() + 1);
            let target = Arc::new(FakeTarget::default());
            target.add("Den TV", Shows::Video);
            *last.borrow_mut() = Arc::downgrade(&target);
            Ok(target as Arc<dyn Target>)
        }
    };
    let other = |_| Ok(Arc::new(FakeTarget::default()) as Arc<dyn Target>);
    look_with(&mut cx, Protocol::Fake, false);
    cx.update(|_, cx| {
        cx.set_global(Casting::new(vec![
            Looker::new(Protocol::Fake, start),
            Looker::new(Protocol::Dlna, other),
        ]));
        Casting::watch(cx);
    });
    assert_eq!(started.get(), 0, "off from the start, it never looks");
    assert_eq!(looking(&mut cx), [Looking::Off, Looking::On]);

    look_with(&mut cx, Protocol::Fake, true);
    assert_eq!(started.get(), 1);
    assert_eq!(looking(&mut cx), [Looking::On, Looking::On]);
    assert_eq!(found(&mut cx), ["Den TV"], "what it found is there at once");

    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = false));
    cx.run_until_parked();
    look_with(&mut cx, Protocol::Dlna, false);
    assert_eq!(
        started.get(),
        1,
        "other settings and protocols leave it looking as it is"
    );
    assert_eq!(looking(&mut cx), [Looking::On, Looking::Off]);

    look_with(&mut cx, Protocol::Fake, false);
    assert!(found(&mut cx).is_empty());
    wait_until(&mut cx, |_| last.borrow().upgrade().is_none());
}

/// A protocol that stops looking only once the test lets it, as the real
/// ones wait for their threads to end: the thread it stopped on, once it
/// has. On the windows' thread it doesn't wait, so the test sees it was
/// stopped there, and isn't held up.
struct SlowToStop {
    fake: FakeTarget,
    stopping: Arc<Gate>,
    windows: ThreadId,
    stopped: Arc<Mutex<Option<ThreadId>>>,
}

impl Target for SlowToStop {
    fn kind(&self) -> Protocol {
        Protocol::Fake
    }

    fn devices(&self) -> Vec<Device> {
        self.fake.devices()
    }

    fn connect(&self, device: &Device) -> Result<Box<dyn Session>, Error> {
        self.fake.connect(device)
    }
}

impl Drop for SlowToStop {
    fn drop(&mut self) {
        let here = thread::current().id();
        if here != self.windows {
            self.stopping.pass();
        }
        *self.stopped.lock() = Some(here);
        testing::changed();
    }
}

#[gpui::test]
fn a_protocol_turned_off_stops_looking_without_holding_up_the_windows(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let stopped = Arc::<Mutex<Option<ThreadId>>>::default();
    let stopping = Arc::new(Gate::default());
    let start = {
        let (stopping, stopped) = (Arc::clone(&stopping), Arc::clone(&stopped));
        move |_| {
            let fake = FakeTarget::default();
            fake.add("Den TV", Shows::Video);
            Ok(Arc::new(SlowToStop {
                fake,
                stopping: Arc::clone(&stopping),
                windows: thread::current().id(),
                stopped: Arc::clone(&stopped),
            }) as Arc<dyn Target>)
        }
    };
    cx.update(|_, cx| {
        cx.set_global(Casting::new(vec![Looker::new(Protocol::Fake, start)]));
        Casting::watch(cx);
    });
    assert_eq!(found(&mut cx), ["Den TV"]);

    look_with(&mut cx, Protocol::Fake, false);
    assert!(found(&mut cx).is_empty(), "its devices go at once");
    testing::until(|| stopping.reached() > 0 || stopped.lock().is_some());
    assert_ne!(
        *stopped.lock(),
        Some(thread::current().id()),
        "it stops away from the windows"
    );
    assert_eq!(*stopped.lock(), None, "the windows don't wait for it");
    stopping.open();
    testing::until(|| stopped.lock().is_some());
}

#[gpui::test]
fn a_protocol_that_cant_look_says_why_and_tries_again_when_turned_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let tries = Rc::new(Cell::new(0));
    let start = {
        let tries = Rc::clone(&tries);
        move |_| {
            tries.set(tries.get() + 1);
            if tries.get() == 1 {
                Err("can't look: no network".to_owned())
            } else {
                Ok(Arc::new(FakeTarget::default()) as Arc<dyn Target>)
            }
        }
    };
    cx.update(|_, cx| {
        cx.set_global(Casting::new(vec![Looker::new(Protocol::Fake, start)]));
        Casting::watch(cx);
    });
    assert_eq!(
        looking(&mut cx),
        [Looking::Failed("can't look: no network".into())]
    );
    cx.update(|_, cx| Casting::look_as_set(cx));
    assert_eq!(tries.get(), 1, "it isn't tried again while on");

    look_with(&mut cx, Protocol::Fake, false);
    look_with(&mut cx, Protocol::Fake, true);
    assert_eq!(tries.get(), 2);
    assert_eq!(looking(&mut cx), [Looking::On]);
}

/// A feed with Plays 9.0.0, which downloads and installs at once.
struct Newer;

impl Source for Newer {
    fn check(&self) -> Result<Option<Found>, updates::Error> {
        let release = updater::Release {
            version: updater::Version::new(9, 0, 0),
            published: 0,
            notes: "- Plays **more**.".into(),
            downloads: Default::default(),
        };
        Ok(Some(Found {
            version: release.version.clone(),
            releases: vec![release],
            size: 2_000_000,
        }))
    }

    fn download(
        &self,
        progress: &mut dyn FnMut(u64, u64),
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<(), updates::Error> {
        progress(2_000_000, 2_000_000);
        Ok(())
    }

    fn install(&self) -> Result<(), updates::Error> {
        Ok(())
    }

    fn installed_at(&self) -> std::path::PathBuf {
        "/Applications/Plays.app".into()
    }
}

#[gpui::test]
fn about_says_where_updating_is_and_whats_new_in_an_update_ready(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-About");
    // Off in tests, with nothing to check.
    assert!(!shows(&mut settings, "updates-check"));
    assert!(shows(&mut settings, "check-for-updates"));

    settings.update(|_, cx| updates::start_with(Ok(Arc::new(Newer)), |_, _| {}, cx));
    settings.run_until_parked();
    assert!(!shows(&mut settings, "release-notes"));
    click(&mut settings, "updates-check");
    settings.run_until_parked();
    assert!(shows(&mut settings, "updates-restart"));
    assert!(!shows(&mut settings, "updates-check"));
    assert!(shows(&mut settings, "release-notes"));
    let painted = testing::painted(&mut settings);
    for said in ["Plays 9.0.0 is ready to install", "Plays more."] {
        assert!(
            painted.iter().any(|(text, _)| text.contains(said)),
            "{said}: {painted:?}"
        );
    }
}

#[gpui::test]
fn about_offers_to_move_plays_where_it_was_downloaded(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-About");
    settings.update(|_, cx| {
        updates::start_with(Err("it runs where it was downloaded".into()), |_, _| {}, cx);
    });
    settings.run_until_parked();
    assert!(!shows(&mut settings, "updates-move"), "not offered");
    let moving = updates::Moving {
        from: "/Downloads/Plays.app".into(),
        destinations: Vec::new(),
        trash: |_| Ok(()),
    };
    settings.update(|_, cx| updates::offer_move(moving, cx));
    settings.run_until_parked();
    assert!(shows(&mut settings, "updates-move"));
    click(&mut settings, "updates-move");
    settings.run_until_parked();
    let painted = testing::painted(&mut settings);
    let said = "It can't be moved to Applications: no Applications folder can be written to";
    assert!(
        painted.iter().any(|(text, _)| text.contains(said)),
        "{painted:?}"
    );
    assert!(shows(&mut settings, "updates-move"), "offered again");
}

#[gpui::test]
fn about_credits_what_plays_is_built_with_each_opening_to_its_license(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-About");
    let credits = [
        "credit-plays",
        "credit-library FFmpeg",
        "credit-library dav1d",
        "credit-library GPUI",
        "credit-library Lua",
    ];
    for credit in credits {
        assert!(shows(&mut settings, credit), "{credit}");
    }
    assert!(!shows(&mut settings, "credit-texts"));
    let top = |cx: &mut VisualTestContext, selector| testing::find(cx, selector).origin.y;

    // GPUI's license opens under it, below where updating is.
    testing::scroll_to(&mut settings, "credit-library GPUI");
    click(&mut settings, "credit-library GPUI");
    assert!(top(&mut settings, "credit-texts") > top(&mut settings, "credit-library GPUI"));
    // Plays' own in its place, one at a time.
    testing::scroll_to_top(&mut settings);
    click(&mut settings, "credit-plays");
    let texts = top(&mut settings, "credit-texts");
    assert!(texts > top(&mut settings, "credit-plays"));
    assert!(texts < top(&mut settings, "credit-library FFmpeg"));
    click(&mut settings, "credit-plays");
    assert!(
        !shows(&mut settings, "credit-texts"),
        "and closes, GPUI's too"
    );

    // Closed on leaving the pane.
    testing::scroll_to(&mut settings, "credit-library dav1d");
    click(&mut settings, "credit-library dav1d");
    assert!(shows(&mut settings, "credit-texts"));
    click(&mut settings, "pane-Playback");
    click(&mut settings, "pane-About");
    assert!(
        !shows(&mut settings, "credit-texts"),
        "closed on coming back"
    );
}

#[gpui::test]
fn hotkeys_lists_every_command_that_takes_keys_and_records_any_key(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Shortcuts");
    // Tall enough to show them all.
    let at = bounds_of(&mut settings).origin;
    drag_to(&mut settings, Bounds::new(at, size(px(900.), px(30_000.))));
    let add = |command: &str| -> &'static str {
        Box::leak(format!("hotkey-add-{command}").into_boxed_str())
    };
    let keys = |command: &'static str, cx: &mut VisualTestContext| {
        cx.update(|_, cx| crate::hotkeys::keys(command, cx))
    };
    for spec in crate::hotkeys::commands() {
        assert!(shows(&mut settings, add(spec.id)), "{} is listed", spec.id);
    }
    assert!(!shows(&mut settings, add("window.focus")), "it takes none");

    // A key for one that works anywhere.
    let cmd_shift_k = crate::hotkeys::normalize("secondary-shift-k").unwrap();
    click(&mut settings, add("window.open_files"));
    press(&mut settings, "secondary-shift-k");
    assert!(keys("window.open_files", &mut settings).contains(&cmd_shift_k));
    // While it waits for one, a key that works anywhere is recorded
    // rather than run (asking for files would fail here), and taken from
    // the command that had it.
    let cmd_o = crate::hotkeys::normalize("secondary-o").unwrap();
    click(&mut settings, add("app.settings.open"));
    press(&mut settings, "secondary-o");
    assert!(keys("app.settings.open", &mut settings).contains(&cmd_o));
    assert!(!keys("window.open_files", &mut settings).contains(&cmd_o));
    let note = format!("{} was for “Open…”", crate::hotkeys::display(&cmd_o));
    assert!(
        testing::painted(&mut settings)
            .iter()
            .any(|(text, _)| *text == note),
        "{note}"
    );

    let remove: &'static str =
        Box::leak(format!("hotkey-remove-window.open_files-{cmd_shift_k}").into_boxed_str());
    click(&mut settings, remove);
    assert!(!keys("window.open_files", &mut settings).contains(&cmd_shift_k));
}

#[gpui::test]
fn where_the_app_draws_the_decorations_the_pane_title_is_the_title_bar(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "settings-title");
    assert_eq!(settings.moves(), 0, "the system's title bar moves it");
    assert!(!shows(&mut settings, "close-window"));

    settings.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    settings.run_until_parked();
    click(&mut settings, "settings-title");
    assert_eq!(settings.moves(), 1);
    let title = testing::find(&mut settings, "settings-title");
    for button in ["minimize-window", "zoom-window", "close-window"] {
        let at = testing::find(&mut settings, button);
        assert!(at.left() >= title.right(), "{button} after the title");
        assert!(
            at.top() >= title.top() && at.bottom() <= title.bottom(),
            "{button} in its row"
        );
    }
    click(&mut settings, "close-window");
    let open = cx
        .windows()
        .into_iter()
        .any(|window| window.downcast::<super::SettingsView>().is_some());
    assert!(!open, "closed");
}

/// The pane's title as drawn, its bounds and baseline; and the baseline of
/// the search, the sidebar's first row.
fn title_and_search(settings: &mut VisualTestContext) -> ((Bounds<Pixels>, Pixels), Pixels) {
    settings.update(|window, cx| {
        let baselines = window.painted_text_baselines();
        let title = window
            .painted_text()
            .into_iter()
            .zip(baselines)
            .map(|((_, bounds), (_, baseline))| (bounds, baseline))
            .filter(|(bounds, _)| bounds.left() >= SIDEBAR_WIDTH)
            .min_by(|a, b| a.0.top().partial_cmp(&b.0.top()).expect("a number"))
            .expect("a line");
        let view = window.root::<super::SettingsView>().flatten().unwrap();
        let search = view.read(cx).search.read(cx).baseline().expect("drawn");
        (title, search)
    })
}

#[test]
fn the_pane_title_is_in_line_with_the_traffic_lights_or_the_search() {
    let (_, mut cx) = testing::start(&mut TestAppContext::with_native_text());
    let mut settings = open_settings(&mut cx);
    let ((title, title_baseline), search_baseline) = title_and_search(&mut settings);
    if cfg!(target_os = "macos") {
        // Where a line lands is rounded to the screen's pixels.
        let pixel = px(1. / settings.update(|window, _| window.scale_factor()));
        assert!(
            (title.center().y - TITLE_HEIGHT / 2.).abs() <= pixel / 2.,
            "in line with the traffic lights: {title:?}"
        );
        let search = find(&mut settings, "settings-search");
        assert!(
            search.top() >= TITLE_HEIGHT,
            "the sidebar under them: {search:?}"
        );
    } else {
        // To the pixel's part: both lines start at the same pixel.
        assert!(
            (title_baseline - search_baseline).abs() <= px(0.01),
            "the title's baseline, {title_baseline:?}, the search's, {search_baseline:?}"
        );
    }
}

/// Where the first group in the pane showing is, after the child that
/// scrolls to what keys focus, as it would be unscrolled; and how far the
/// pane has scrolled down.
fn first_group(cx: &mut VisualTestContext) -> (Bounds<Pixels>, Pixels) {
    cx.update(|window, cx| {
        let view = window.root::<super::SettingsView>().flatten().unwrap();
        let scroll = &view.read(cx).scroll;
        (scroll.bounds_for_item(1).unwrap(), -scroll.offset().y)
    })
}

#[gpui::test]
fn the_rows_keep_their_room_under_what_stays_over_them_scrolled_or_not(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    // Subtitles' preview.
    click(&mut settings, "pane-Subtitles");
    let title = find(&mut settings, "settings-title");
    let over = find(&mut settings, "settings-header");
    let under_title = over.top() - title.bottom();
    let (group, scrolled) = first_group(&mut settings);
    assert_eq!(scrolled, px(0.), "opens at the top");
    assert_eq!(
        group.top() - over.bottom(),
        PANE_GAP,
        "the first group as far under it as the groups are apart"
    );
    scroll_down(&mut settings);
    let (group, scrolled) = first_group(&mut settings);
    assert!(group.top() - scrolled < over.bottom(), "scrolled under it");
    assert_eq!(
        find(&mut settings, "settings-pane").top() - over.bottom(),
        PANE_GAP,
        "cut off as far under it"
    );

    // With nothing over them, they start where it would.
    click(&mut settings, "pane-Playback");
    assert_eq!(
        first_group(&mut settings).0.top() - find(&mut settings, "settings-title").bottom(),
        under_title
    );
}

/// Scroll the pane showing down 200 points.
fn scroll_down(cx: &mut VisualTestContext) {
    let middle = find(cx, "settings-pane").center();
    cx.simulate_event(ScrollWheelEvent {
        position: middle,
        delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
}

/// The pane showing, in `PANES`.
fn pane(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| {
        let view = window.root::<super::SettingsView>().flatten().unwrap();
        view.read(cx).pane
    })
}

#[gpui::test]
fn keys_go_from_pane_to_pane_in_the_sidebar_and_from_anywhere(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let last = super::PANES.len() - 1;
    // Clicked, the pane shows, the keys on the window.
    click(&mut settings, "pane-Windows");

    press(&mut settings, "tab");
    assert!(searching(&mut settings), "the search first");
    press(&mut settings, "tab");
    assert_eq!(
        ringed(&mut settings, &["pane-Windows"]),
        Some("pane-Windows"),
        "the sidebar first, at the pane showing"
    );
    press(&mut settings, "up");
    assert_eq!(pane(&mut settings), 0);
    assert_eq!(
        ringed(&mut settings, &["pane-Appearance"]),
        Some("pane-Appearance"),
        "the keys on the pane showing"
    );
    press(&mut settings, "up");
    assert_eq!(pane(&mut settings), 0, "the first stays");
    for _ in 0..=last {
        press(&mut settings, "down");
    }
    assert_eq!(pane(&mut settings), last, "the last stays");
    assert_eq!(
        ringed(&mut settings, &["pane-About"]),
        Some("pane-About"),
        "the keys in the sidebar all the way, past panes that take them"
    );

    // From a pane's controls, ⌘] and ⌘[.
    click(&mut settings, "pane-Appearance");
    assert!(
        !shows(&mut settings, "focus-ring"),
        "no ring once the mouse is pressed"
    );
    tab_to(&mut settings, "panels");
    press(&mut settings, "secondary-] secondary-]");
    assert_eq!(pane(&mut settings), 2);
    press(&mut settings, "secondary-[");
    assert_eq!(pane(&mut settings), 1);
    for _ in 0..=last {
        press(&mut settings, "secondary-]");
    }
    assert_eq!(pane(&mut settings), last, "the last stays");
    press(&mut settings, "secondary-shift-[");
    assert_eq!(pane(&mut settings), last, "not with ⇧");
}

#[gpui::test]
fn keys_on_a_control_gone_with_its_pane_go_back_to_the_window(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Appearance");
    tab_to(&mut settings, "panels");
    // Gone with Appearance.
    press(&mut settings, "secondary-]");
    assert_eq!(pane(&mut settings), 1);
    press(&mut settings, "secondary-]");
    assert_eq!(pane(&mut settings), 2, "keys still reach the window");
    press(&mut settings, "tab");
    assert!(
        searching(&mut settings),
        "and Tab goes on, to the search first"
    );
}

/// Whether the keys go to the search.
fn searching(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let view = window.root::<super::SettingsView>().flatten().unwrap();
        view.read(cx).search.focus_handle(cx).is_focused(window)
    })
}

/// Type `typed` in the search, emptied with Escape, going to it with ⌘F.
fn search(cx: &mut VisualTestContext, typed: &str) {
    press(cx, "escape");
    press(cx, "secondary-f");
    cx.simulate_input(typed);
    cx.run_until_parked();
}

/// The panes the sidebar lists, by name.
fn listed(cx: &mut VisualTestContext) -> Vec<&'static str> {
    super::PANES
        .iter()
        .map(|pane| pane.name())
        .filter(|name| shows(cx, Box::leak(format!("pane-{name}").into_boxed_str())))
        .collect()
}

/// The pane showing, by name.
fn showing(cx: &mut VisualTestContext) -> &'static str {
    super::PANES[pane(cx)].name()
}

#[gpui::test]
fn the_search_lists_the_panes_it_finds_settings_in_each_narrowed_to_them(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    fake.add("Den TV", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake)])));
    let mut settings = open_settings(&mut cx);
    let all: Vec<_> = super::PANES.iter().map(|pane| pane.name()).collect();
    assert_eq!(listed(&mut settings), all);

    search(&mut settings, "SCREENSAVER");
    assert!(listed(&mut settings).contains(&"Windows"));
    assert!(
        !listed(&mut settings).contains(&"Casting"),
        "nor panes with none"
    );
    assert_eq!(showing(&mut settings), "Windows");
    assert!(
        shows(&mut settings, "screensaver"),
        "by its title, whatever the case"
    );
    assert!(
        !shows(&mut settings, "black-out"),
        "nor the rows without it"
    );

    search(&mut settings, "black bars");
    assert!(shows(&mut settings, "lock-to-media"), "by its hint");
    assert!(!shows(&mut settings, "screensaver"));
    search(&mut settings, "gpu");
    assert!(
        shows(&mut settings, "hardware"),
        "by what it doesn't say but is known by"
    );
    search(&mut settings, "light");
    assert!(shows(&mut settings, "theme"), "by a choice's name");

    // A card's heading found, all its rows.
    search(&mut settings, "over the video");
    for field in [
        &fields::setting::OVER_VIDEO_CONTROLS,
        &fields::setting::OVER_VIDEO_NOTES,
    ] {
        let key: &'static str = Box::leak(field.key.to_string().into_boxed_str());
        assert!(shows(&mut settings, key), "{key}");
    }
    assert!(!shows(&mut settings, "theme"));

    // The pane's name found, all of it, with the words left found in it.
    search(&mut settings, "casting");
    assert!(listed(&mut settings).contains(&"Casting"));
    click(&mut settings, "pane-Casting");
    for row in ["look-with-Fake", "found-Fake-Den TV", "draw-text-subtitles"] {
        assert!(shows(&mut settings, row), "{row}");
    }
    search(&mut settings, "casting subtitles");
    assert_eq!(showing(&mut settings), "Casting");
    assert!(shows(&mut settings, "draw-text-subtitles"));
    assert!(!shows(&mut settings, "look-with-Fake"));
    search(&mut settings, "den tv");
    assert!(shows(&mut settings, "found-Fake-Den TV"), "a device found");
    assert!(!shows(&mut settings, "draw-text-subtitles"));

    // Emptied, every pane, and all of the one showing.
    press(&mut settings, "escape");
    assert_eq!(listed(&mut settings), all);
    assert!(shows(&mut settings, "look-with-Fake"));
}

#[gpui::test]
fn the_pane_showing_stays_while_the_search_finds_something_in_it_or_the_first_found_shows(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-About");
    search(&mut settings, "plays");
    let found = listed(&mut settings);
    assert_ne!(found[0], "About");
    assert_eq!(showing(&mut settings), "About", "it has some");

    search(&mut settings, "screensaver");
    let found = listed(&mut settings);
    assert!(!found.contains(&"About"));
    assert_eq!(showing(&mut settings), found[0], "the first found instead");
    // Typed over, found in the one picked again.
    press(&mut settings, "secondary-a");
    settings.simulate_input("plays");
    settings.run_until_parked();
    assert_eq!(showing(&mut settings), "About", "the one picked, found in");
    search(&mut settings, "screensaver");
    press(&mut settings, "escape");
    assert_eq!(showing(&mut settings), "About", "emptied, the one picked");

    // Picked while searching, it shows till something else is.
    search(&mut settings, "screensaver");
    let last = found[found.len() - 1];
    click(
        &mut settings,
        Box::leak(format!("pane-{last}").into_boxed_str()),
    );
    search(&mut settings, "plays");
    press(&mut settings, "escape");
    assert_eq!(showing(&mut settings), last);

    // Edited, the pane found shows from its top.
    press(&mut settings, "escape");
    click(&mut settings, "pane-Shortcuts");
    scroll_down(&mut settings);
    assert!(first_group(&mut settings).1 > px(0.));
    search(&mut settings, "o");
    assert_eq!(showing(&mut settings), "Shortcuts");
    assert_eq!(first_group(&mut settings).1, px(0.), "at its top");
}

#[gpui::test]
fn found_nowhere_the_pane_says_so_till_the_search_is_emptied(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Subtitles");
    // Found in Subtitles till the last letters.
    search(&mut settings, "subtitlesqqq");
    assert_eq!(listed(&mut settings), Vec::<&str>::new());
    assert_eq!(showing(&mut settings), "Subtitles", "the pane stays");
    assert!(shows(&mut settings, "settings-none"));
    assert!(
        !shows(&mut settings, "settings-header"),
        "nor what's over it"
    );

    press(&mut settings, "escape");
    assert_eq!(listed(&mut settings).len(), super::PANES.len());
    assert!(!shows(&mut settings, "settings-none"));
    assert_eq!(showing(&mut settings), "Subtitles");
    assert!(shows(&mut settings, "settings-header"));
}

#[gpui::test]
fn keys_go_to_the_search_and_from_pane_to_pane_it_lists(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    tab_to(&mut settings, "panels");
    press(&mut settings, "secondary-f");
    assert!(searching(&mut settings), "⌘F from a control");

    search(&mut settings, "subtitles");
    let found = listed(&mut settings);
    assert!(
        (2..super::PANES.len()).contains(&found.len()),
        "some: {found:?}"
    );
    assert_eq!(showing(&mut settings), found[0]);
    press(&mut settings, "secondary-]");
    assert_eq!(showing(&mut settings), found[1], "the next one listed");
    press(&mut settings, "secondary-[");
    assert_eq!(showing(&mut settings), found[0]);
    for _ in 0..super::PANES.len() {
        press(&mut settings, "secondary-]");
    }
    assert_eq!(
        showing(&mut settings),
        found[found.len() - 1],
        "the last stays"
    );

    // ↑ and ↓ in the sidebar the same.
    press(&mut settings, "secondary-f");
    press(&mut settings, "tab");
    press(&mut settings, "up");
    assert_eq!(showing(&mut settings), found[found.len() - 2]);
    assert!(!searching(&mut settings));

    // Escape empties it, from anywhere.
    press(&mut settings, "escape");
    assert_eq!(listed(&mut settings).len(), super::PANES.len());
    assert_eq!(showing(&mut settings), found[found.len() - 2]);
}

#[gpui::test]
fn settings_opened_at_a_pane_empties_the_search(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    search(&mut settings, "screensaver");
    cx.update(|_, cx| api::dispatch(Invocation::new("app.default_player"), cx));
    cx.run_until_parked();
    assert_eq!(showing(&mut settings), super::super::DEFAULT_PLAYER);
    assert_eq!(listed(&mut settings).len(), super::PANES.len());
}

/// Whether `inner` lies wholly within `outer`.
fn within(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    inner.top() >= outer.top()
        && inner.bottom() <= outer.bottom()
        && inner.left() >= outer.left()
        && inner.right() <= outer.right()
}

/// Scroll the sidebar's panes down `by` points, up if fewer than none.
fn scroll_sidebar(cx: &mut VisualTestContext, by: f32) {
    let middle = find(cx, "settings-panes").center();
    cx.simulate_event(ScrollWheelEvent {
        position: middle,
        delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
}

/// How far down the sidebar's panes, and the pane showing, are scrolled.
fn scrolled(cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    cx.update(|window, cx| {
        let view = window.root::<super::SettingsView>().flatten().unwrap();
        let view = view.read(cx);
        (-view.sidebar_scroll.offset().y, -view.scroll.offset().y)
    })
}

#[gpui::test]
fn a_window_too_short_for_the_sidebar_scrolls_its_panes(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let last = super::PANES.len() - 1;
    settings.simulate_resize(SETTINGS_WINDOW_MIN_SIZE);
    let search = find(&mut settings, "settings-search");
    let file = find(&mut settings, "settings-file");
    let panes = find(&mut settings, "settings-panes");
    assert!(
        !within(find(&mut settings, "pane-About"), panes),
        "About, the last, out of sight"
    );
    // The rows as wide as the search, under it.
    let first = find(&mut settings, "pane-Appearance");
    assert_eq!(
        (first.left(), first.right()),
        (search.left(), search.right())
    );
    click(&mut settings, "pane-Video");
    assert_eq!(scrolled(&mut settings).0, px(0.), "a row in sight left be");

    scroll_sidebar(&mut settings, 1000.);
    assert!(within(find(&mut settings, "pane-About"), panes));
    assert_eq!(scrolled(&mut settings).1, px(0.), "the pane where it was");
    assert_eq!(find(&mut settings, "settings-search"), search);
    assert_eq!(find(&mut settings, "settings-file"), file);
    assert!(file.bottom() <= SETTINGS_WINDOW_MIN_SIZE.height, "{file:?}");
    click(&mut settings, "pane-About");
    assert_eq!(pane(&mut settings), last);

    // Scrolled away from the pane showing, it stays as the window draws
    // again.
    scroll_sidebar(&mut settings, -1000.);
    settings.update(|window, _| window.refresh());
    settings.run_until_parked();
    assert_eq!(scrolled(&mut settings).0, px(0.));
    assert!(!within(find(&mut settings, "pane-About"), panes));
}

#[gpui::test]
fn going_from_pane_to_pane_by_keys_scrolls_the_sidebar_to_the_ones_row(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let last = super::PANES.len() - 1;
    settings.simulate_resize(SETTINGS_WINDOW_MIN_SIZE);
    let panes = find(&mut settings, "settings-panes");

    // From the window.
    click(&mut settings, "pane-Appearance");
    for _ in 0..last {
        press(&mut settings, "secondary-]");
    }
    assert_eq!(pane(&mut settings), last);
    assert!(within(find(&mut settings, "pane-About"), panes));
    for _ in 0..last {
        press(&mut settings, "secondary-[");
    }
    assert_eq!(pane(&mut settings), 0);
    assert!(within(find(&mut settings, "pane-Appearance"), panes));
    assert_eq!(scrolled(&mut settings).0, px(0.), "back at the top");

    // In the sidebar: its ring in sight too, not cut off, at the top or
    // the foot.
    tab_to(&mut settings, "pane-Appearance");
    let ring = find(&mut settings, "focus-ring");
    assert!(within(ring, panes), "{ring:?} in {panes:?}");
    for _ in 0..last {
        press(&mut settings, "down");
    }
    assert_eq!(ringed(&mut settings, &["pane-About"]), Some("pane-About"));
    let ring = find(&mut settings, "focus-ring");
    assert!(within(ring, panes), "{ring:?} in {panes:?}");

    // Searched while scrolled down, fewer listed, and emptied: the row of
    // the pane showing in sight each time.
    click(&mut settings, "pane-About");
    search(&mut settings, "subtitles");
    let shown = Box::leak(format!("pane-{}", showing(&mut settings)).into_boxed_str());
    assert!(within(find(&mut settings, shown), panes), "{shown}");
    press(&mut settings, "escape");
    assert_eq!(pane(&mut settings), last, "the one picked again");
    assert!(within(find(&mut settings, "pane-About"), panes));

    // Fewer listed, each row after the one left out a place higher than
    // its pane's: the row of each pane showing in sight, down and up,
    // scrolled to as far as it takes and no further, its ring's room from
    // the edge it came in at.
    search(&mut settings, "in");
    let found = listed(&mut settings);
    assert!(!found.contains(&"Music"), "{found:?}");
    let mut moved = 0;
    for (key, down) in [("secondary-[", false), ("secondary-]", true)] {
        for _ in 1..found.len() {
            let before = scrolled(&mut settings).0;
            press(&mut settings, key);
            let shown = Box::leak(format!("pane-{}", showing(&mut settings)).into_boxed_str());
            let row = find(&mut settings, shown);
            assert!(within(row, panes), "{shown}");
            if scrolled(&mut settings).0 != before {
                moved += 1;
                let room = if down {
                    panes.bottom() - row.bottom()
                } else {
                    row.top() - panes.top()
                };
                assert!((room - FOCUS_RING).abs() < px(0.5), "{shown}: {room:?}");
            }
        }
    }
    assert_eq!(pane(&mut settings), last);
    assert!(moved >= 2, "scrolled both ways");
}

#[gpui::test]
fn a_window_tall_enough_for_the_sidebar_doesnt_scroll_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    settings.simulate_resize(size(px(720.), px(1200.)));
    let panes = find(&mut settings, "settings-panes");
    scroll_sidebar(&mut settings, 1000.);
    assert_eq!(scrolled(&mut settings), (px(0.), px(0.)));
    for pane in super::PANES {
        let tag = Box::leak(format!("pane-{}", pane.name()).into_boxed_str());
        assert!(within(find(&mut settings, tag), panes), "{tag}");
    }
}

#[gpui::test]
fn settings_are_resized_by_their_frame_with_their_buttons_where_every_windows_are(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = testing::open_settings(&mut cx);
    testing::decorated(&mut settings, Tiling::default());
    assert_eq!(
        testing::find(&mut settings, "framed-window").origin,
        point(EDGE, EDGE)
    );
    assert_eq!(testing::handles_shown(&mut settings), testing::HANDLES);
    testing::click(&mut settings, "resize-bottom-right");
    settings.run_until_parked();
    assert_eq!(settings.resized_from(), [ResizeEdge::BottomRight]);
    testing::assert_buttons_in_place(&mut settings, "settings-title", "minimize-window");
}
