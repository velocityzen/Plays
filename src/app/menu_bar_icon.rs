//! Plays' icon in the system's menu bar (macOS), as Settings → Appearance
//! has it (`Settings::in_menu_bar`), and its menu: what the block in front
//! plays, its controls, and what opens a window or a file. It's set with the
//! app's menus, as what it shows changes (`menus::look_again`). With the
//! icon, Plays can leave the Dock while no window is open
//! (`Settings::leaves_dock`).

use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, MenuItem, StatusItem};

use super::menus::{MenuState, items, recent_menu};
use crate::api::{self, Invocation, Run, Source};
use crate::assets;
use crate::block::Block;
use crate::settings::Settings;

/// How many characters of what plays its menu shows, as wide as a menu is
/// good for.
const TITLE_LENGTH: usize = 40;

/// Run a command, and bring Plays to the front to show what it did: the
/// menu of its icon opens over other apps.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = plays, no_json)]
struct Forward(Invocation);

/// What the block in front plays, as the icon's menu shows it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Playing {
    /// The API's name for its window.
    window: String,
    title: String,
    /// Whether it plays, not paused.
    plays: bool,
    muted: bool,
}

impl Playing {
    /// Of `block`, in the window that the API calls `window`: the title its
    /// tags say, and who it's by, else what its header calls it.
    pub fn of(window: String, block: &Block) -> Self {
        let tags = block.shown_info().map(|(info, _)| block.tags(&info));
        let titled = tags.and_then(|tags| {
            let title = tags.title.as_deref()?;
            Some(match tags.by() {
                Some(by) => format!("{title} — {by}"),
                None => title.to_owned(),
            })
        });
        Self {
            window,
            title: titled.unwrap_or_else(|| block.header_title().to_string()),
            plays: block.has_started(),
            muted: block.is_muted(),
        }
    }
}

pub(super) fn register(cx: &mut App) {
    cx.on_action(|Forward(invocation): &Forward, cx| {
        api::dispatch(invocation.clone(), cx);
        // Once it's done, so that a window it opens has Plays in the Dock,
        // and its menu bar there, as it comes to the front.
        cx.defer(|cx| cx.activate(true));
    });
}

/// The icon and its menu, as `state` has things; none where Settings have
/// none.
pub(super) fn item(state: &MenuState) -> Option<StatusItem> {
    if !state.menu_bar_icon {
        return None;
    }
    let forward = |command: &str| {
        let title = api::find(command).map_or(command, |spec| spec.title);
        let invocation = Invocation::new(command).from(Source::Action);
        MenuItem::action(title.to_owned(), Forward(invocation))
    };
    let mut menu = Vec::new();
    if let Some(playing) = &state.playing {
        menu.extend(controls(playing, state));
        menu.push(MenuItem::separator());
    }
    menu.extend(["window.open_files", "window.open_url"].map(forward));
    menu.extend(recent_menu(state).map(MenuItem::submenu));
    menu.extend([
        forward("window.new"),
        MenuItem::separator(),
        forward("app.settings.open"),
    ]);
    menu.extend(items(&["app.quit"], state));
    Some(StatusItem {
        icon: assets::MENU_BAR_ICON.into(),
        name: "Plays".into(),
        items: menu,
    })
}

/// What plays, which goes to its window, and its controls.
fn controls(playing: &Playing, state: &MenuState) -> Vec<MenuItem> {
    let go = Invocation::new("window.focus")
        .in_window(playing.window.clone())
        .from(Source::Action);
    let named = |name: &'static str, command: &str| MenuItem::action(name, Run::command(command));
    let mut menu = vec![
        MenuItem::action(shortened(&playing.title), Forward(go)),
        named(
            if playing.plays { "Pause" } else { "Play" },
            "block.playback.play_pause",
        ),
    ];
    menu.extend(items(
        &["block.playback.previous_file", "block.playback.next_file"],
        state,
    ));
    menu.push(named(
        if playing.muted { "Unmute" } else { "Mute" },
        "block.audio.mute.toggle",
    ));
    menu
}

/// `title`, on one line, and cut short past `TITLE_LENGTH`.
fn shortened(title: &str) -> String {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.chars().count() <= TITLE_LENGTH {
        return title;
    }
    let kept: String = title.chars().take(TITLE_LENGTH - 1).collect();
    format!("{}…", kept.trim_end())
}

/// Take Plays out of the Dock while no window is open, as Settings say, and
/// put it back as one opens, from now on.
pub(super) fn follow_dock(cx: &mut App) {
    let in_dock = Rc::new(Cell::new(true));
    let look = move |cx: &mut App| {
        let now = !cx.global::<Settings>().leaves_dock() || !cx.windows().is_empty();
        if in_dock.replace(now) != now {
            cx.set_in_dock(now);
        }
    };
    look(cx);
    cx.on_window_opened(look.clone()).detach();
    cx.on_window_closed(look.clone()).detach();
    cx.observe_global::<Settings>(look).detach();
}

#[cfg(test)]
#[path = "tests/menu_bar_icon.rs"]
mod tests;
