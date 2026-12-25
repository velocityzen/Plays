//! Plays' icon in the menu bar, and whether Plays is in the Dock.

use gpui::{Menu, TestAppContext};
use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::app::set_up_for_tests;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::settings::Save;
use crate::settings_window::SettingsView;
use crate::testing::{self, fixture};
use ui::theme::layout::WINDOW_SIZE;

fn set(cx: &mut TestAppContext, change: impl FnOnce(&mut Settings)) {
    cx.update(|cx| Settings::update(cx, Save::Later, change));
    cx.run_until_parked();
}

/// Plays kept running with no window open, its icon in the menu bar.
fn keep_in_menu_bar(cx: &mut TestAppContext) {
    set(cx, |s| {
        s.quit_with_last_window = false;
        s.menu_bar_icon = true;
    });
}

/// What the icon's menu lists, a separator as "-", as it's opened.
fn listed(cx: &mut TestAppContext) -> Vec<String> {
    cx.run_until_parked();
    let items = cx.status_item().expect("the icon").items;
    (items.iter())
        .map(|item| match item {
            MenuItem::Action { name, .. } => name.to_string(),
            MenuItem::Submenu(Menu { name, .. }) => format!("{name}…"),
            _ => "-".into(),
        })
        .collect()
}

/// Pick the item called `picked` in the icon's menu.
fn pick(picked: &str, cx: &mut TestAppContext) {
    cx.run_until_parked();
    let items = cx.status_item().expect("the icon").items;
    let action = (items.into_iter())
        .find_map(|item| match item {
            MenuItem::Action { name, action, .. } if name == picked => Some(action),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {picked}"));
    cx.update(|cx| {
        assert!(cx.is_menu_action_enabled(action.as_ref()), "{picked}");
        cx.dispatch_action(action.as_ref());
    });
    cx.run_until_parked();
}

fn player_windows(cx: &mut TestAppContext) -> Vec<PlayerWindowHandle> {
    cx.update(|cx| {
        (cx.windows().into_iter())
            .filter_map(PlayerWindowHandle::of)
            .collect()
    })
}

fn close_windows(cx: &mut TestAppContext) {
    for window in cx.update(|cx| cx.windows()) {
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    }
    cx.run_until_parked();
}

/// What the menu lists with nothing to control.
const UNCONTROLLED: [&str; 6] = [
    "Open…",
    "Open URL…",
    "New Window",
    "-",
    "Settings…",
    "Quit Plays",
];

#[gpui::test]
fn the_icon_shows_only_while_plays_keeps_running_and_settings_say(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    cx.run_until_parked();
    assert!(cx.status_item().is_none(), "none by default");
    set(cx, |s| s.menu_bar_icon = true);
    assert!(
        cx.status_item().is_none(),
        "it quits with its last window, icon and all"
    );
    set(cx, |s| s.quit_with_last_window = false);
    let item = cx.status_item().expect("the icon");
    assert_eq!(item.name, "Plays");
    assert!(
        assets_have(&item.icon),
        "{} isn't built in, and would show as Plays' name",
        item.icon
    );
    set(cx, |s| s.menu_bar_icon = false);
    assert!(cx.status_item().is_none());
}

fn assets_have(path: &str) -> bool {
    use gpui::AssetSource as _;
    assets::Assets.load(path).unwrap().is_some()
}

#[gpui::test]
fn with_no_window_open_the_menu_opens_one(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    keep_in_menu_bar(cx);
    assert_eq!(listed(cx), UNCONTROLLED);
    let forward = cx.app_activations();
    pick("New Window", cx);
    assert_eq!(player_windows(cx).len(), 1);
    assert_eq!(cx.app_activations(), forward + 1, "over the app in front");
    assert_eq!(listed(cx), UNCONTROLLED, "an empty window");
    close_windows(cx);

    pick("Settings…", cx);
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    assert_eq!(player_windows(cx).len(), 0, "Settings");
    assert_eq!(cx.app_activations(), forward + 2);
    pick("Open URL…", cx);
    assert_eq!(player_windows(cx).len(), 1, "a window to ask in");
    pick("Quit Plays", cx);
    assert_eq!(cx.quits(), 1);
}

#[gpui::test]
fn the_menu_controls_what_plays_in_front(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    keep_in_menu_bar(&mut cx);
    let song = |cx: &mut gpui::VisualTestContext| {
        window
            .update(cx, |player_window, _, cx| {
                player_window.open_paths(vec![fixture("tune.flac")], cx)
            })
            .unwrap();
        testing::wait_until(cx, |cx| testing::all_started(window, 1, cx));
        testing::caught_up(cx, testing::STEP);
    };
    song(&mut cx);
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.active_player().unwrap()
        })
        .unwrap();
    let (title, by) = block.read_with(&cx, |block, _| {
        let tags = block.tags(&block.shown_info().unwrap().0);
        (tags.title.clone().unwrap(), tags.by().unwrap().to_owned())
    });
    let playing = listed(&mut cx);
    assert_eq!(
        playing[..6],
        [
            &format!("{title} — {by}"),
            "Pause",
            "Previous File",
            "Next File",
            "Mute",
            "-"
        ]
    );
    let playing_title = playing[0].clone();

    let forward = cx.app_activations();
    pick("Pause", &mut cx);
    assert!(!block.read_with(&cx, |block, _| block.has_started()));
    testing::caught_up(&mut cx, testing::STEP);
    assert_eq!(listed(&mut cx)[1], "Play");
    pick("Mute", &mut cx);
    assert!(block.read_with(&cx, |block, _| block.is_muted()));
    assert_eq!(listed(&mut cx)[4], "Unmute");
    pick("Unmute", &mut cx);
    assert_eq!(listed(&mut cx)[4], "Mute");
    assert_eq!(cx.app_activations(), forward, "it stays behind others");

    // Its title goes to its window.
    pick(&playing_title, &mut cx);
    assert_eq!(cx.app_activations(), forward + 1);
    // Closed, there's nothing to control.
    close_windows(&mut cx);
    let listed = listed(&mut cx);
    assert_eq!(listed[..2], UNCONTROLLED[..2]);
}

#[gpui::test]
fn a_file_with_no_tags_is_called_by_its_name_or_its_label(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    keep_in_menu_bar(&mut cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert_eq!(listed(&mut cx)[0], "clip.mp4");
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.active_player().unwrap()
        })
        .unwrap();
    cx.update(|_, cx| {
        block.update(cx, |block, cx| block.set_label(Some("Trailer".into()), cx));
    });
    testing::caught_up(&mut cx, testing::STEP);
    assert_eq!(listed(&mut cx)[0], "Trailer");
}

#[test]
fn a_long_title_is_cut_short() {
    assert_eq!(shortened("Song"), "Song");
    assert_eq!(shortened(" Two\n lines "), "Two lines");
    let fits = "a".repeat(TITLE_LENGTH);
    assert_eq!(shortened(&fits), fits);
    let cut = shortened(&format!("{fits}b"));
    assert_eq!(cut, format!("{}…", "a".repeat(TITLE_LENGTH - 1)));
}

#[hegel::test]
fn any_title_fits_on_a_line_of_the_menu(tc: TestCase) {
    let title = tc.draw(gs::text());
    let shown = shortened(&title);
    assert!(shown.chars().count() <= TITLE_LENGTH, "{shown:?}");
    assert!(!shown.contains('\n'), "{shown:?}");
}

#[gpui::test]
fn plays_leaves_the_dock_at_once_with_or_without_windows(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    cx.update(follow_dock);
    let open = |cx: &mut TestAppContext| {
        cx.update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx).unwrap());
    };
    open(cx);
    // Settings' window, where it's set.
    cx.update(SettingsView::open_window);
    keep_in_menu_bar(cx);
    assert!(cx.in_dock(), "till it's set");
    set(cx, |s| s.hide_from_dock = true);
    assert!(!cx.in_dock(), "windows are open");
    close_windows(cx);
    assert!(!cx.in_dock());
    open(cx);
    assert!(!cx.in_dock(), "one opened");
    set(cx, |s| s.hide_from_dock = false);
    assert!(cx.in_dock());
}

#[gpui::test]
fn plays_launches_out_of_the_dock_where_its_set_so(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    keep_in_menu_bar(cx);
    set(cx, |s| s.hide_from_dock = true);
    cx.update(follow_dock);
    assert!(!cx.in_dock());
}

/// With no icon in the menu bar, nothing would show that Plays runs.
#[gpui::test]
fn plays_stays_in_the_dock_without_its_icon_in_the_menu_bar(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    set(cx, |s| {
        s.quit_with_last_window = false;
        s.hide_from_dock = true;
    });
    cx.update(follow_dock);
    assert!(cx.in_dock(), "no icon");
    set(cx, |s| s.menu_bar_icon = true);
    assert!(!cx.in_dock());
    set(cx, |s| s.quit_with_last_window = true);
    assert!(cx.in_dock(), "nor kept running");
}
