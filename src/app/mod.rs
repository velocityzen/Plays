//! The app: how it starts, runs in the background and quits.
//!
//! The commands of the app are in the API (`crate::api`). `keymap` binds their
//! keys, and `menus` shows them in the menu bar. `windows` moves between
//! windows.

pub mod about;
mod awake;
mod changes;
pub mod default_player;
mod history;
mod icon;
mod keymap;
mod media_session;
mod menu_bar_icon;
mod menus;
mod now_playing;
mod refresh_rate;
mod session;
#[cfg(feature = "smoke")]
pub mod smoke;
pub mod updates;
mod windows;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::App;
use serde_json::json;

pub use awake::{Awake, playing};
pub(crate) use history::FocusHistory;
#[cfg(test)]
use menus::MenuBar;
pub(crate) use windows::{
    back as back_window, front_to_back, last_front, move_to as move_window, note_front,
    players as player_windows, recent as recent_window, step as step_window,
};

use crate::api::{self, Invocation, Target};
use crate::audio::{self, AudioEngine};
use crate::block::Saving;
use crate::cast::{
    self, AppPairings, AppPlaysPairings, AppRoonServers, Casting, Certificates, HlsOnly, Known,
    Looker, Pairings, PlaysPairings, RoonServers,
};
use crate::equalizer::Presets;
use crate::files::{self, Folder};
use crate::frame_caches::FrameCaches;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::{PlayerWindow, follow_over_video_settings, save_place_on_quit};
use crate::progress::{self, Progress};
use crate::receiving::{self, Advertise, Receiving};
use crate::resources::Resources;
use crate::screens::{self, blackout};
use crate::settings::Settings;
use media::Source;
use media::nudge::Nudge;
use ui::fade::Fades;
use ui::motion;
use ui::theme::{Look, UiFont, pick_ui_font, refresh_system_colors};

/// Starts the app inside gpui, and opens the first window.
///
/// - `settings` are the settings from the folder of the app.
/// - `sources` are the files and streams to open, in a window of their own. If
///   there are none and no windows come back, the settings decide whether an
///   empty window opens.
/// - `opened` receives the URLs that the system asks the app to open.
/// - `listener` is the socket for requests from the command line and from
///   other processes of Plays. It is `None` if this process does not own the
///   socket.
pub fn run(
    cx: &mut App,
    settings: Settings,
    mut sources: Vec<Source>,
    mut opened: UnboundedReceiver<Vec<String>>,
    listener: Option<api::socket::Listener>,
) {
    cx.set_global(Folder::app());
    set_up(
        cx,
        settings,
        AudioEngine::start,
        cast::protocols,
        receiving::on_the_network,
    );
    motion::follow_system(cx);
    awake::watch(cx);
    FrameCaches::follow_pressure(cx);
    icon::follow(cx);
    media_session::start(cx);
    updates::start(cx);
    blackout::watch(|window| PlayerWindowHandle::of(window).is_some(), cx);
    screens::watch(cx);
    screens::refresh_rate::watch(cx);
    // Another app may be the default player since the last launch.
    (default_player::System::get(cx).follow)(cx);

    // Launched from Finder with files, they wait here already.
    while let Ok(urls) = opened.try_recv() {
        sources.extend(urls.iter().filter_map(|url| from_system(url)));
    }
    open_at_launch(sources, cx);
    save_place_on_quit(cx);
    open_from_system(cx, opened);
    if let Some(path) = api::socket::path() {
        api::socket::serve(path, listener, cx);
    }

    // Progress is noted as the app quits before casts stop, while each
    // knows where its device is.
    keep_progress(cx);
    stop_casts_on_quit(cx);
    quit_with_last_window(cx);
    menu_bar_icon::follow_dock(cx);
    cx.activate(true);
}

/// The windows as Plays launches: those open when it ended, and one of their
/// own for `sources`, in front, if it was given any. With neither, an empty
/// one, as Settings say (`empty_window_at_launch`).
fn open_at_launch(sources: Vec<Source>, cx: &mut App) {
    let back = session::bring_back(cx);
    let window = match &back {
        Some(back) if sources.is_empty() => Ok(back.front),
        Some(back) => PlayerWindow::to_open_in(back.front, Some(true), cx),
        None if sources.is_empty() && !cx.global::<Settings>().empty_window_at_launch => return,
        None => PlayerWindow::open_first_window(cx),
    };
    let window = window.expect("opening the first window");
    if let Some(back) = back {
        back.go_full_screen(window, cx);
    }
    if !sources.is_empty() {
        window
            .update(cx, |player_window, _, cx| {
                player_window.open_sources(sources, cx)
            })
            .ok();
    }
}

/// Closing the last player window quits, even if the Settings window is
/// still open, as Settings say (`quit_with_last_window`). Closing any other
/// window, as Settings, About, a playlist or a console, leaves it running,
/// also with no player window open, as when Plays launches with none.
fn quit_with_last_window(cx: &mut App) {
    let players_open = Rc::new(Cell::new(api::front_window(cx).is_some()));
    let opened = Rc::clone(&players_open);
    cx.observe_new::<PlayerWindow>(move |_, window, _| {
        if window.is_some() {
            opened.set(true);
        }
    })
    .detach();
    cx.on_window_closed(move |cx| {
        let were_open = players_open.replace(api::front_window(cx).is_some());
        if were_open && !players_open.get() && cx.global::<Settings>().quit_with_last_window {
            cx.quit();
        }
    })
    .detach();
}

/// Opens a new window if no player window is open.
///
/// Call this when the user opens the running app again from the Dock or
/// Finder.
pub fn reopened(cx: &mut App) {
    if api::front_window(cx).is_none() {
        api::dispatch(Invocation::new("window.new"), cx);
    }
}

/// What every window needs: `settings`, the audio engine, which `audio`
/// starts, casting with `protocols` (those Settings have on), receiving
/// casts as Settings say, advertised by `advertise`, the UI font and
/// colors, and the commands, their keys and the menus.
fn set_up(
    cx: &mut App,
    settings: Settings,
    audio: fn(&mut App),
    protocols: fn(Known) -> Vec<Looker>,
    advertise: fn() -> Advertise,
) {
    let gamma = settings.gamma();
    cx.set_global(settings);
    // Set up again, its windows wait on the same, and share the same.
    cx.default_global::<Nudge>();
    cx.default_global::<FrameCaches>();
    let text_system = cx.text_system().clone();
    let resources = cx.default_global::<Resources>();
    resources.gamma.set(gamma);
    resources.media.fonts = Some(text_system);
    let folder = Folder::of(cx);
    cx.set_global(Progress::load(&folder));
    cx.set_global(Presets::load(&folder));
    // Speakers are paired with as TVs are.
    let keys = cast::pairings::system_keys(cast::pairings::SERVICE);
    let pairings = Pairings::load(&folder, keys);
    let pairings = Arc::new(pairings.saved_by(files::Saver::of(cx)));
    cx.set_global(AppPairings(Arc::clone(&pairings)));
    let keys = cast::pairings::system_keys(cast::plays_pairings::SERVICE);
    let plays = PlaysPairings::load(&folder, keys);
    let plays = Arc::new(plays.saved_by(files::Saver::of(cx)));
    cx.set_global(AppPlaysPairings(Arc::clone(&plays)));
    let keys = cast::pairings::system_keys(cast::roon_servers::SERVICE);
    let roon = RoonServers::load(&folder, keys);
    let roon = Arc::new(roon.saved_by(files::Saver::of(cx)));
    cx.set_global(AppRoonServers(Arc::clone(&roon)));
    audio(cx);
    serve_audio(cx);
    let certificates = Certificates::load(&folder).saved_by(files::Saver::of(cx));
    let known = Known {
        pairings,
        certificates: Arc::new(certificates),
        plays,
        roon,
        hls_only: Arc::new(HlsOnly::load(&folder)),
    };
    cx.set_global(Casting::new(protocols(known)));
    Casting::watch(cx);
    let keys = cast::pairings::system_keys(cast::plays_pairings::SERVICE);
    let kept = receiving::Kept::load(&folder, keys).saved_by(files::Saver::of(cx));
    Receiving::set_up(kept, advertise(), cx);
    let font = pick_ui_font(cx);
    cx.set_global(UiFont(font.clone()));
    crate::block::CastTypesetter::set(font, cx);
    refresh_system_colors(cx);
    follow_look(cx);

    windows::number(cx);
    crate::api::register(cx);
    menus::register(cx);
    keymap::bind_keys(cx);
    keymap::watch_hotkeys(cx);
    changes::watch(cx);
    follow_over_video_settings(cx);
    Fades::UI.set(cx);
}

/// What the audio engine asks of the windows: the one in front asks for
/// the PIN an output wants, and each lets go of an output picked no
/// longer.
fn serve_audio(cx: &mut App) {
    cx.set_global(audio::Windows {
        ask_for_pin: Rc::new(|device, asks, start, cx| {
            api::in_window_later(Target::default(), cx, move |player_window, _, cx| {
                player_window.pair_output(device, asks, start, cx);
            });
        }),
        unpick: Rc::new(|id, cx| {
            for window in cx.windows().into_iter().filter_map(PlayerWindowHandle::of) {
                let _ = window.update(cx, |player_window, _, cx| {
                    player_window.stop_using_output(id, cx)
                });
            }
        }),
        speaker_asks: Rc::new(now_playing::asked),
    });
}

/// The theme looks as Settings → Appearance has it, now and whenever
/// they change.
fn follow_look(cx: &mut App) {
    fn look_as_set(cx: &mut App) {
        let settings = cx.global::<Settings>();
        Look {
            mode: settings.theme,
            panels: settings.panels,
        }
        .set(cx);
    }
    look_as_set(cx);
    cx.observe_global::<Settings>(look_as_set).detach();
}

/// Sets up the app for a `#[gpui::test]`.
///
/// The settings are the defaults and are never saved. Audio is silent, there
/// are no devices to cast to, nothing fades, and the computer can sleep. There
/// is a menu bar on every system, unless the test sets [`MenuBar`] first.
#[cfg(test)]
pub fn set_up_for_tests(cx: &mut App) {
    if !cx.has_global::<MenuBar>() {
        cx.set_global(MenuBar(true));
    }
    set_up(
        cx,
        Settings::default(),
        AudioEngine::start_silent,
        |_| Vec::new(),
        receiving::nowhere,
    );
    // Shown and hidden at once, but in tests of fading, which set them.
    Fades::NONE.set(cx);
}

/// Save where every open file is, and the open windows (`session`), every
/// `progress::SAVE_EVERY` and as the app quits.
fn keep_progress(cx: &mut App) {
    fn note_all(saving: Saving, cx: &mut App) {
        let notes: Vec<progress::Note> = cx
            .windows()
            .into_iter()
            .filter_map(PlayerWindowHandle::of)
            .filter_map(|window| window.read(cx).ok().map(|w| w.progress(cx)))
            .flatten()
            .collect();
        progress::note(notes, true, cx);
        session::note(saving, cx);
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(progress::SAVE_EVERY).await;
            if cx.update(|cx| note_all(Saving::Running, cx)).is_err() {
                break;
            }
        }
    })
    .detach();
    // Files waiting to be written are written now: the app won't wait.
    cx.on_app_quit(|cx| {
        note_all(Saving::Quitting, cx);
        files::write_waiting(cx);
        async {}
    })
    .detach();
}

/// Devices cast to stop as the app quits, rather than wait on a stream
/// server that's gone; the app waits a moment for them.
fn stop_casts_on_quit(cx: &mut App) {
    cx.on_app_quit(|cx| {
        let stopping = futures::future::join_all(stop_all_casts(cx));
        async move {
            stopping.await;
        }
    })
    .detach();
}

/// Stop every device cast to from the windows open, handing back the
/// tasks stopping them and those stopping devices cast to from windows
/// closed before.
pub(crate) fn stop_all_casts(cx: &mut App) -> Vec<gpui::Task<()>> {
    let mut stopping: Vec<_> = cx
        .windows()
        .into_iter()
        .filter_map(PlayerWindowHandle::of)
        .filter_map(|window| window.update(cx, |w, _, cx| w.stop_casts(cx)).ok())
        .flatten()
        .collect();
    stopping.extend(cast::Stopping::take(cx));
    stopping
}

/// Open what the system sends, files from Finder and links, in the
/// player window in front (`app.open`).
fn open_from_system(cx: &mut App, mut opened: UnboundedReceiver<Vec<String>>) {
    cx.spawn(async move |cx| {
        while let Some(urls) = opened.next().await {
            let urls: Vec<String> = (urls.into_iter())
                .filter(|url| from_system(url).is_some())
                .collect();
            if urls.is_empty() {
                continue;
            }
            let open = Invocation::new("app.open").with_args(json!({"urls": urls}));
            cx.update(|cx| api::dispatch(open, cx)).ok();
        }
    })
    .detach();
}

/// The file or the stream that the system sent as `url`.
fn from_system(url: &str) -> Option<Source> {
    let source = Source::from_open_url(url);
    if source.is_none() {
        log::warn!("can't open a URL the system sent");
    }
    source
}

#[cfg(test)]
#[path = "tests/quit.rs"]
mod tests;
