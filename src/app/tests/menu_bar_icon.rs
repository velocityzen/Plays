//! Plays' icons in the menu bar and in the Dock, their menus, and whether
//! Plays is in the Dock.

use gpui::{Menu, TestAppContext};
use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::app::menus::MenuBar;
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

/// The menu of the icon in the menu bar, as it's opened.
fn icon_menu(cx: &mut TestAppContext) -> Vec<MenuItem> {
    cx.run_until_parked();
    cx.status_item().expect("the icon").items
}

/// The menu of the icon in the Dock, as it's opened.
fn dock_menu(cx: &mut TestAppContext) -> Vec<MenuItem> {
    cx.run_until_parked();
    cx.dock_menu()
}

/// What `menu` lists, a separator as "-".
fn names(menu: &[MenuItem]) -> Vec<String> {
    (menu.iter())
        .map(|item| match item {
            MenuItem::Action { name, .. } => name.to_string(),
            MenuItem::Submenu(Menu { name, .. }) => format!("{name}…"),
            _ => "-".into(),
        })
        .collect()
}

/// What the menu bar icon's menu lists, as `names` has it.
fn listed(cx: &mut TestAppContext) -> Vec<String> {
    names(&icon_menu(cx))
}

/// The action of the item called `picked` in `menu`.
fn action(menu: Vec<MenuItem>, picked: &str) -> Box<dyn gpui::Action> {
    (menu.into_iter())
        .find_map(|item| match item {
            MenuItem::Action { name, action, .. } if name == picked => Some(action),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {picked}"))
}

/// Pick the item called `picked` in the menu bar icon's menu.
fn pick(picked: &str, cx: &mut TestAppContext) {
    let menu = icon_menu(cx);
    pick_in(menu, picked, cx);
}

/// Pick the item called `picked` in `menu`.
fn pick_in(menu: Vec<MenuItem>, picked: &str, cx: &mut TestAppContext) {
    let action = action(menu, picked);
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
    play_song(window, &mut cx);
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.active_player().unwrap()
        })
        .unwrap();
    let (title, by) = block.read_with(&cx, |block, _| {
        let tags = block.tags(&block.shown_info().unwrap().0);
        (
            tags.title.clone().unwrap(),
            tags.artist_or_album_artist().unwrap().to_owned(),
        )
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
    testing::wait_until_caught_up(&mut cx, testing::STEP);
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

/// Play tune.flac in `window`, alone there.
fn play_song(window: PlayerWindowHandle, cx: &mut gpui::VisualTestContext) {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("tune.flac")], cx)
        })
        .unwrap();
    testing::wait_until(cx, |cx| testing::tick_and_check_started(window, 1, cx));
    testing::wait_until_caught_up(cx, testing::STEP);
}

/// The Dock's menu is the menu bar icon's, item for item, but for Quit,
/// which macOS adds: with nothing to control, playing, paused and muted.
#[gpui::test]
fn the_dock_menu_is_the_icons_without_quit(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    keep_in_menu_bar(&mut cx);
    let same = |cx: &mut gpui::VisualTestContext| {
        let (mut icon, dock) = (icon_menu(cx), dock_menu(cx));
        let quit = icon.pop().expect("an item");
        assert_eq!(names(&[quit]), ["Quit Plays"]);
        assert_eq!(names(&dock), names(&icon));
        assert!(dock == icon, "they run or check others");
    };
    same(&mut cx);
    play_song(window, &mut cx);
    same(&mut cx);
    assert_eq!(names(&dock_menu(&mut cx))[1], "Pause");
    for picked in ["Pause", "Mute"] {
        pick(picked, &mut cx);
        testing::wait_until_caught_up(&mut cx, testing::STEP);
        same(&mut cx);
    }
    let paused = names(&dock_menu(&mut cx));
    assert_eq!((&*paused[1], &*paused[4]), ("Play", "Unmute"));
}

/// The Dock's menu controls what plays with no icon in the menu bar, and
/// opens a window with none open.
#[gpui::test]
fn the_dock_menu_controls_plays_without_its_icon_in_the_menu_bar(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    set(&mut cx, |s| s.quit_with_last_window = false);
    play_song(window, &mut cx);
    assert!(cx.status_item().is_none());
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.active_player().unwrap()
        })
        .unwrap();
    let forward = cx.app_activations();
    let menu = dock_menu(&mut cx);
    pick_in(menu, "Pause", &mut cx);
    assert!(!block.read_with(&cx, |block, _| block.has_started()));
    testing::wait_until_caught_up(&mut cx, testing::STEP);
    assert_eq!(names(&dock_menu(&mut cx))[1], "Play", "it follows");
    assert_eq!(cx.app_activations(), forward, "it stays behind others");

    close_windows(&mut cx);
    let none_open = dock_menu(&mut cx);
    let opens: Vec<_> = (names(&none_open).into_iter())
        .filter(|name| name != "Open Recent…")
        .collect();
    assert_eq!(opens, UNCONTROLLED[..5]);
    pick_in(none_open, "New Window", &mut cx);
    assert_eq!(player_windows(&mut cx).len(), 1);
    assert_eq!(cx.app_activations(), forward + 1, "over the app in front");
}

/// The Dock's menu may still be open as what it controls is gone: nothing
/// that controls it can run, nor does anything as it's picked.
#[gpui::test]
fn whats_picked_for_a_block_gone_since_does_nothing(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    set(&mut cx, |s| s.quit_with_last_window = false);
    play_song(window, &mut cx);
    let open = dock_menu(&mut cx);
    close_windows(&mut cx);
    for picked in ["Pause", "Previous File", "Next File", "Mute"] {
        let action = action(open.clone(), picked);
        // Not `VisualTestContext`'s, whose window is closed.
        TestAppContext::update(&cx, |cx| {
            assert!(!cx.is_menu_action_enabled(action.as_ref()), "{picked}");
            cx.dispatch_action(action.as_ref());
        });
        cx.run_until_parked();
        assert_eq!(player_windows(&mut cx).len(), 0, "{picked}");
    }
}

/// Where the system shows no menu bar, as on Linux, no Dock menu is made.
#[gpui::test]
fn no_dock_menu_is_made_where_theres_no_menu_bar(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(MenuBar(false)));
    cx.update(set_up_for_tests);
    set(cx, |s| s.quit_with_last_window = false);
    assert!(names(&dock_menu(cx)).is_empty());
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
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    assert_eq!(listed(&mut cx)[0], "clip.mp4");
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.active_player().unwrap()
        })
        .unwrap();
    cx.update(|_, cx| {
        block.update(cx, |block, cx| block.set_label(Some("Trailer".into()), cx));
    });
    testing::wait_until_caught_up(&mut cx, testing::STEP);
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
