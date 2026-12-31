//! The menu bar.
//!
//! Its items are commands (`crate::api`) with their titles and keys. An item
//! has a check mark if the state of its command is on. It is enabled if the
//! API says that the command can run, which is checked when the menu opens.
//!
//! The menus are built again when the keymap changes. After any other change
//! in the app (`super::changes`), they compare what they show with the new
//! state. They are built again only if it is different. There is no regular
//! check.
//!
//! The menus exist only on a system that shows a menu bar ([`MenuBar`]).

use std::collections::BTreeMap;

use gpui::{App, Global, Menu, MenuItem, SystemMenuType};
use serde_json::{Value, json};

use super::menu_bar_icon::{self, Playing};
use super::player_windows;
use crate::api::commands::{block, output, pick_command, pick_track, playback, video, window};
use crate::api::{self, Invocation, Run, Source, Spec, Target, front_window};
use crate::audio::AudioEngine;
use crate::audio::output_kind;
use crate::audio::outputs::{self, Output, SYSTEM_DEFAULT};
use crate::block::cast_to;
use crate::cast::{Casting, Device, Holds, Protocol, Shows};
use crate::player_window::PlayerWindowHandle;
use crate::recents;
use crate::screens::{self, Screen};
use crate::settings::fields::{DEBANDINGS, DEBLOCKINGS, FITS, TONE_MAPPINGS, UPSCALINGS};
use crate::settings::{AudioDevice, Settings};
use media::framing::{ASPECT_RATIOS, CROPS, Ratio};
use media::hdr::ColorFormat;
use media::output::DeviceInfo;
use media::sphere::Projection;
use media::tempo::{SPEEDS, speed_text};
use media::tracks::TrackKind;

/// Whether the system shows a menu bar.
///
/// macOS does. On Linux, gpui stores the menus but nothing shows them, so
/// Plays does not build them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuBar(pub bool);

impl Global for MenuBar {}

impl MenuBar {
    /// The value for the current system.
    pub const SYSTEM: Self = Self(cfg!(target_os = "macos"));

    /// Whether there's one, as the app has it, else as the system does.
    fn shown(cx: &App) -> bool {
        cx.try_global::<Self>().copied().unwrap_or(Self::SYSTEM).0
    }
}

/// Set the menu bar as things are now, if there's one.
pub(super) fn set_menus(cx: &mut App) {
    if !MenuBar::shown(cx) {
        return;
    }
    let now = MenuState::now(cx);
    show(now, cx);
}

/// Set the menu bar, and the menus of Plays' icons there and in the Dock,
/// from `state`, which is kept as what they show.
fn show(state: MenuState, cx: &mut App) {
    cx.set_status_item(menu_bar_icon::item(&state));
    cx.set_dock_menu(menu_bar_icon::dock_menu(&state));
    cx.set_global(state);
    let menus = menus(cx);
    cx.set_menus(menus);
}

/// The menu bar, as it shows things (as they are, before it's set).
fn menus(cx: &mut App) -> Vec<Menu> {
    let state = cx
        .try_global::<MenuState>()
        .cloned()
        .unwrap_or_else(|| MenuState::now(cx));
    let devices = &state.outputs;
    let picked: Option<AudioDevice> = state.read("output.set_device");
    let own: Option<AudioDevice> = state.read("output.set_block_device");
    let outputs = output_menu(devices, picked.as_ref(), &state);
    // As the block's menu says: not while it casts.
    let follows = state.follows.as_ref().filter(|_| state.casting.is_none());
    let block_outputs = block_output_menu(devices, own.as_ref(), follows);
    vec![
        plays_menu(&state),
        file_menu(&state),
        playback_menu(&state),
        video_menu(&state),
        audio_menu(outputs, block_outputs, &state),
        subtitles_menu(&state),
        interface_menu(&state),
        window_menu(&state),
        #[cfg(debug_assertions)]
        developer_menu(&state),
        help_menu(&state),
    ]
}

/// The command `id`, where this system runs it.
///
/// # Panics
///
/// In a debug build, where `id` is no command on any system: a menu that
/// names it would leave it out, or show the id, with no word.
fn offered(id: &str) -> Option<&'static Spec> {
    let spec = api::find(id);
    debug_assert!(
        spec.is_some() || api::defined(id).is_some(),
        "a menu names {id}, which no command is"
    );
    spec
}

/// The item for `id`: its command's title, checked when it's on.
fn item(id: &'static str, state: &MenuState) -> MenuItem {
    let title = offered(id).map_or(id, |spec| spec.title);
    MenuItem::action(title, Run::command(id)).checked(state.is_on(id))
}

/// Items for `ids`, a separator for each empty one; none for a command
/// this system hasn't, as Picture in Picture before macOS 26.
pub(super) fn items(ids: &[&'static str], state: &MenuState) -> Vec<MenuItem> {
    ids.iter()
        .filter_map(|&id| match id {
            "" => Some(MenuItem::separator()),
            id => offered(id).map(|_| item(id, state)),
        })
        .collect()
}

/// The app's own menu: Install Command Line Tool where Plays can, on
/// macOS.
fn plays_menu(state: &MenuState) -> Menu {
    let mut items = items(
        &[
            "app.about",
            "app.check_for_updates",
            "",
            "app.settings.open",
            "cli.install",
        ],
        state,
    );
    items.extend([
        MenuItem::separator(),
        MenuItem::os_submenu("Services", SystemMenuType::Services),
        MenuItem::separator(),
        item("app.quit", state),
    ]);
    Menu {
        name: "Plays".into(),
        items,
    }
}

/// Tools for working on Plays itself, in debug builds only.
#[cfg(debug_assertions)]
fn developer_menu(state: &MenuState) -> Menu {
    Menu {
        name: "Developer".into(),
        items: items(
            &[
                "app.show_components",
                "app.telemetry.toggle",
                "app.caches.clear",
            ],
            state,
        ),
    }
}

/// Sponsoring Plays, and its repository, each opened in the browser; last,
/// as macOS has it.
fn help_menu(state: &MenuState) -> Menu {
    Menu {
        name: "Help".into(),
        items: items(&["app.sponsor", "app.open_repository"], state),
    }
}

/// Opening and closing files and windows, and what played lately.
fn file_menu(state: &MenuState) -> Menu {
    let mut items = items(&["window.open_files", "window.open_url"], state);
    items.extend(recent_menu(state).map(MenuItem::submenu));
    items.extend(self::items(
        &[
            "",
            "block.close",
            "block.close_others",
            "block.close_all",
            "window.close",
            "",
            "block.copy_path",
            "block.copy_time",
        ],
        state,
    ));
    Menu {
        name: "File".into(),
        items,
    }
}

/// The files and streams played lately, the latest first, to open in the
/// window in front (`OpenRecent`), each by its name, with where it is
/// (`recents::shown`) where two share one; and Clear Recent Files. None
/// without any.
pub(super) fn recent_menu(state: &MenuState) -> Option<Menu> {
    let files = &state.recent_files;
    let named: Vec<(String, Option<String>)> =
        files.iter().map(|file| recents::shown(file)).collect();
    let shared = |name: &str| named.iter().filter(|(other, _)| other == name).count() > 1;
    let mut items: Vec<MenuItem> = files
        .iter()
        .zip(&named)
        .map(|(file, (name, place))| {
            let title = match place {
                Some(place) if shared(name) => format!("{name} — {place}"),
                _ => name.clone(),
            };
            MenuItem::action(title, OpenRecent(file.clone()))
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    items.extend([MenuItem::separator(), item("app.clear_recent_files", state)]);
    Some(Menu {
        name: "Open Recent".into(),
        items,
    })
}

/// Playing the block in front, its chapters, and every block.
fn playback_menu(state: &MenuState) -> Menu {
    let mut menu = items(
        &[
            "block.playback.play_pause",
            "block.playback.restart",
            "block.playback.go_live",
            "block.playback.loop.toggle",
            "block.playback.ab_loop.toggle",
            "block.playback.ab_loop.set_a",
            "block.playback.ab_loop.set_b",
            "block.playback.ab_loop.clear",
            "block.playback.save_clip",
        ],
        state,
    );
    menu.push(MenuItem::submenu(speed_menu(
        state.state("block.playback.set_speed"),
        state,
    )));
    menu.extend(items(
        &[
            "",
            "block.playback.next_frame",
            "block.playback.previous_frame",
            "block.playback.next_chapter",
            "block.playback.previous_chapter",
            "block.playback.seek_forward",
            "block.playback.seek_backward",
            "block.playback.previous_file",
            "block.playback.next_file",
            "",
            "block.playlist.window.toggle",
            "block.playlist.add",
            "block.playlist.save",
        ],
        state,
    ));
    menu.extend(
        chapter_menu(&state.chapters, state.state("block.playback.go_to_chapter"))
            .map(MenuItem::submenu),
    );
    menu.extend(items(
        &[
            "",
            "app.playback.play_pause",
            "app.playback.play",
            "app.playback.pause",
            "app.playback.restart",
            "app.playback.go_live",
            "app.playback.seek_forward",
            "app.playback.seek_backward",
            "app.playback.next_frame",
            "app.playback.previous_frame",
            "block.playback.sync_all",
        ],
        state,
    ));
    Menu {
        name: "Playback".into(),
        items: menu,
    }
}

/// How far the block in front zooms into its picture, and where.
fn zoom_menu(state: &MenuState) -> Menu {
    Menu {
        name: "Zoom".into(),
        items: items(
            &[
                "block.video.zoom_in",
                "block.video.zoom_out",
                "block.video.reset_zoom",
                "",
                "block.video.look_left",
                "block.video.look_right",
                "block.video.look_up",
                "block.video.look_down",
                "block.video.look_to_front",
            ],
            state,
        ),
    }
}

/// The window and its screen, and the block in front's picture.
fn video_menu(state: &MenuState) -> Menu {
    let mut menu = items(
        &[
            "window.full_screen.toggle",
            "window.match_video_size",
            "block.picture_in_picture.toggle",
            "window.float_on_top.toggle",
            "window.float_on_top_while_playing.toggle",
        ],
        state,
    );
    menu.push(MenuItem::submenu(screen_menu(state)));
    menu.extend(items(
        &["", "block.video.next_track", "block.video.previous_track"],
        state,
    ));
    menu.extend(state.track_menu(TrackKind::Video));
    menu.extend(items(
        &[
            "",
            "block.video.rotate_right",
            "block.video.rotate_left",
            "block.video.flip_horizontally",
            "block.video.flip_vertically",
            "",
        ],
        state,
    ));
    menu.extend([
        MenuItem::submenu(aspect_menu(
            state.state("block.video.set_aspect_ratio"),
            state,
        )),
        MenuItem::submenu(crop_menu(state.state("block.video.set_crop"), state)),
        MenuItem::submenu(projection_menu(
            state.state("block.video.set_projection"),
            state,
        )),
        MenuItem::submenu(color_format_menu(
            state.state("block.video.set_color_format"),
            state,
        )),
    ]);
    menu.extend(fit_items(state.state("block.fit")));
    menu.push(MenuItem::submenu(zoom_menu(state)));
    menu.extend(items(&["", "block.video.reset_picture", ""], state));
    menu.push(MenuItem::submenu(upscaling_menu(
        state.state("block.video.set_upscaling"),
        state,
    )));
    menu.extend(items(&["block.video.deinterlace.toggle"], state));
    menu.push(MenuItem::submenu(deblocking_menu(
        state.state("block.video.set_deblocking"),
        state,
    )));
    menu.push(MenuItem::submenu(debanding_menu(
        state.state("block.video.set_debanding"),
        state,
    )));
    menu.push(MenuItem::submenu(tone_menu(
        state.state("block.video.set_tone_mapping"),
        state,
    )));
    menu.extend(items(
        &[
            "",
            "block.video.take_screenshot",
            "block.video.copy_screenshot",
            "",
            "block.console.toggle",
            "block.console.window.toggle",
        ],
        state,
    ));
    Menu {
        name: "Video".into(),
        items: menu,
    }
}

/// The window in front showing video only, then the panels over the
/// video, all at once or each: over the block in front, each block in the
/// window in front, and every block in every window.
fn interface_menu(state: &MenuState) -> Menu {
    Menu {
        name: "Interface".into(),
        items: items(
            &[
                "window.video_only.toggle",
                "",
                "block.ui.toggle",
                "block.controls.toggle",
                "block.top_bar.toggle",
                "block.track_switcher.toggle",
                "block.notes.toggle",
                "",
                "window.ui.toggle",
                "window.controls.toggle",
                "window.top_bar.toggle",
                "window.track_switcher.toggle",
                "window.notes.toggle",
                "",
                "app.ui.toggle",
                "app.controls.toggle",
                "app.top_bar.toggle",
                "app.track_switcher.toggle",
                "app.notes.toggle",
            ],
            state,
        ),
    }
}

/// The sound of the block in front and every block, and where it plays.
fn audio_menu(outputs: Menu, block_outputs: Menu, state: &MenuState) -> Menu {
    let mut menu = items(
        &[
            "block.audio.volume_up",
            "block.audio.volume_down",
            "block.audio.mute.toggle",
            "",
            "block.audio.next_track",
            "block.audio.previous_track",
        ],
        state,
    );
    menu.extend(state.track_menu(TrackKind::Audio));
    menu.extend(items(
        &[
            "",
            "block.audio.earlier",
            "block.audio.later",
            "block.audio.reset_delay",
            "",
            "block.audio.night_mode.toggle",
            "block.audio.dialogue_boost.toggle",
            "block.audio.same_loudness.toggle",
            "block.audio.skip_silence.toggle",
            "block.audio.equalizer.toggle",
            "block.audio.equalizer.window.toggle",
            "",
            "app.audio.volume_up",
            "app.audio.volume_down",
            "app.audio.mute.toggle",
            "",
        ],
        state,
    ));
    menu.extend([MenuItem::submenu(outputs), MenuItem::submenu(block_outputs)]);
    Menu {
        name: "Audio".into(),
        items: menu,
    }
}

/// The subtitles of the block in front.
fn subtitles_menu(state: &MenuState) -> Menu {
    let mut menu = items(
        &[
            "block.subtitles.toggle",
            "block.subtitles.next_track",
            "block.subtitles.previous_track",
        ],
        state,
    );
    menu.extend(state.track_menu(TrackKind::Subtitle));
    menu.extend(items(
        &[
            "",
            "block.subtitles.bigger",
            "block.subtitles.smaller",
            "block.subtitles.up",
            "block.subtitles.down",
            "",
            "block.subtitles.earlier",
            "block.subtitles.later",
            "block.subtitles.reset_delay",
            "block.subtitles.sync",
        ],
        state,
    ));
    Menu {
        name: "Subtitles".into(),
        items: menu,
    }
}

/// The tracks of a kind of the block in front, `tracks`, by what the
/// tracks menu calls them, the one playing, `picked` (from 1), checked;
/// for subtitles, Off first, checked while none show. Last, for sound and
/// subtitles where the block has a picture, `pictured`, Add File… to add
/// another file's, as the block's own tracks menu has. None for a file
/// with none and none to add.
fn track_menu(kind: TrackKind, tracks: &[String], picked: &Value, pictured: bool) -> Option<Menu> {
    let (name, off, add) = match kind {
        TrackKind::Video => ("Video Track", None, None),
        TrackKind::Audio => ("Audio Track", None, Some("block.audio.add_file")),
        TrackKind::Subtitle => (
            "Subtitle Track",
            Some("Off"),
            Some("block.subtitles.add_file"),
        ),
    };
    let add = add.filter(|_| pictured);
    (!tracks.is_empty() || add.is_some()).then(|| Menu {
        name: name.into(),
        items: off
            .map(|off| MenuItem::action(off, pick_track(kind, None)).checked(picked.is_null()))
            .into_iter()
            .chain(tracks.iter().enumerate().map(|(at, label)| {
                let number = at + 1;
                MenuItem::action(label.clone(), pick_track(kind, Some(number)))
                    .checked(*picked == json!(number))
            }))
            .chain(add.into_iter().flat_map(|add| {
                [
                    MenuItem::separator(),
                    MenuItem::action("Add File…", Run::command(add)),
                ]
            }))
            .collect(),
    })
}

/// Opening, naming and closing windows; maximizing, naming and moving the
/// block in front, going from block to block in the window in front and back,
/// and moving them about; and going from window to window and back, and
/// numbering them. Named so, macOS adds its own window items to it.
fn window_menu(state: &MenuState) -> Menu {
    let mut items = items(
        &[
            "window.command_palette",
            "window.go_to",
            "",
            "window.new",
            "window.rename",
            "window.close_others",
            "",
            "block.zoom",
            "block.float.toggle",
            "block.rename",
            "block.move_to_new_window",
        ],
        state,
    );
    items.extend(place_menu(state).map(MenuItem::submenu));
    items.extend(other_window_menu(state).map(MenuItem::submenu));
    items.extend(self::items(
        &[
            "",
            "block.focus.left",
            "block.focus.right",
            "block.focus.up",
            "block.focus.down",
            "block.focus.previous",
            "block.focus.next",
            "block.back",
            "block.recent",
            "",
            "block.move.left",
            "block.move.right",
            "block.move.up",
            "block.move.down",
            "",
            // ⌥⌘1 to ⌥⌘9 go to a window by its number; macOS lists the
            // windows below.
            "window.next",
            "window.previous",
            "window.back",
            "window.recent",
            "",
            "window.move.backward",
            "window.move.forward",
        ],
        state,
    ));
    items.extend(number_menu(state).map(MenuItem::submenu));
    Menu {
        name: "Window".into(),
        items,
    }
}

/// A number for each player window, the one in front's checked, to give
/// it that number instead; none for a window alone.
fn number_menu(state: &MenuState) -> Option<Menu> {
    let front = state.state("window.move").as_u64();
    (state.windows > 1).then(|| Menu {
        name: title("window.move").into(),
        items: (1..=state.windows)
            .map(|number| {
                let checked = front == u64::try_from(number).ok();
                MenuItem::action(number.to_string(), window::move_to(number)).checked(checked)
            })
            .collect(),
    })
}

/// A place for each block in the grid of the window in front, the block in
/// front's checked, to put it there instead; none for a block alone there.
fn place_menu(state: &MenuState) -> Option<Menu> {
    let front = state.state("block.move").as_u64();
    (state.places > 1).then(|| Menu {
        name: title("block.move").into(),
        items: (1..=state.places)
            .map(|place| {
                let checked = front == u64::try_from(place).ok();
                MenuItem::action(place.to_string(), block::move_to(place)).checked(checked)
            })
            .collect(),
    })
}

/// Each other player window, by its label or number, to move the block in
/// front to; none without one or the other.
fn other_window_menu(state: &MenuState) -> Option<Menu> {
    (state.places > 0 && !state.others.is_empty()).then(|| Menu {
        name: title("block.move_to_window").into(),
        items: state
            .others
            .iter()
            .map(|(name, title)| MenuItem::action(title.clone(), block::move_to_window(name)))
            .collect(),
    })
}

/// The action of an item in File → Open Recent, with the address of the file
/// or stream.
///
/// It opens the file like the command `app.open`. If the user holds ⌘ during
/// the click, it adds the file to the front window instead. This is
/// independent of the setting for several files, and ⌘ in the palette "Go to…"
/// does the same.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = plays, no_json)]
pub struct OpenRecent(pub String);

/// Open the recent files clicked in File → Open Recent.
pub(super) fn register(cx: &mut App) {
    cx.on_action(open_recent);
    menu_bar_icon::register(cx);
}

fn open_recent(open: &OpenRecent, cx: &mut App) {
    let file = open.0.clone();
    // Once the window the item went to is done with it, so it can say
    // which keys it last heard.
    cx.defer(move |cx| {
        let mut args = json!({"urls": [file]});
        // Added to the window, whatever Settings say.
        if command_held(cx) {
            args["several_files"] = json!("together");
            args["new_window"] = json!(false);
        }
        let invocation = Invocation::new("app.open")
            .with_args(args)
            .from(Source::Action);
        api::dispatch(invocation, cx);
        // Picked in the menu of one of Plays' icons, another app is in front.
        cx.defer(|cx| cx.activate(true));
    });
}

/// Whether ⌘ (Ctrl but on macOS) is held as a menu's item is clicked: as
/// AppKit says, as the menu bar has the keys while it's open; where it
/// can't say, off the main thread, as in tests, as the window in front
/// last heard.
fn command_held(cx: &mut App) -> bool {
    command_held_now().unwrap_or_else(|| {
        cx.active_window()
            .and_then(|window| window.update(cx, |_, window, _| window.modifiers()).ok())
            .is_some_and(|modifiers| modifiers.secondary())
    })
}

#[cfg(target_os = "macos")]
fn command_held_now() -> Option<bool> {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags};
    objc2::MainThreadMarker::new()?;
    Some(NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Command))
}

/// AppKit's alone to say.
#[cfg(not(target_os = "macos"))]
fn command_held_now() -> Option<bool> {
    None
}

/// What the menus show of the app: besides this computer's outputs,
/// Video → Output Device and Audio → Output Device show the screens, the
/// one the window in front is on, the devices that show video, the
/// speakers, and the one the block in front casts to; Playback → Chapters
/// lists the block in front's chapters; and what each command changes,
/// for the window and block in front, checks its items.
#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct MenuState {
    screens: Vec<Screen>,
    front: Option<u32>,
    devices: Vec<Device>,
    /// Those for the block in front: none when it has no sound.
    speakers: Vec<Device>,
    casting: Option<Device>,
    /// The speakers of the screen the window in front follows, if any.
    follows: Option<AudioDevice>,
    /// The output devices connected, as the audio engine lists them.
    pub(super) outputs: Vec<DeviceInfo>,
    /// The block in front's chapters, by name.
    chapters: Vec<String>,
    /// The block in front's video, audio and subtitle tracks, as the
    /// tracks menu calls them.
    tracks: [Vec<String>; 3],
    /// Whether the block in front has a picture, to add another file's
    /// sound or subtitles to.
    pictured: bool,
    /// How many player windows are open, each a number to move one to.
    windows: usize,
    /// How many places the grid of the window in front has for the block in
    /// front; none with no block.
    places: usize,
    /// The other player windows, to move the block in front to: the API's
    /// name for each, and its label, else its number, to show.
    others: Vec<(String, String)>,
    /// The state of each command that has one, as it is for the window
    /// and block in front.
    states: BTreeMap<&'static str, Value>,
    /// The addresses of the files and streams played lately, the latest
    /// first.
    recent_files: Vec<String>,
    /// Whether Plays has its icon in the menu bar.
    pub(super) menu_bar_icon: bool,
    /// What the block in front plays, for the menus of Plays' icons there
    /// and in the Dock.
    pub(super) playing: Option<Playing>,
}

impl Global for MenuState {}

/// The kinds of track, in the order `MenuState::tracks` has them.
const TRACK_KINDS: [TrackKind; 3] = [TrackKind::Video, TrackKind::Audio, TrackKind::Subtitle];

impl MenuState {
    fn now(cx: &mut App) -> Self {
        let window = front_window(cx);
        let (front, casting, follows, holds, chapters, (tracks, pictured), places) = window
            .and_then(|handle| {
                handle
                    .update(cx, |player_window, window, cx| {
                        (
                            screens::of(window, cx),
                            player_window.active_casting(cx),
                            player_window.screen_sound().cloned(),
                            player_window.active_holds(cx),
                            player_window.active_chapters(cx).0,
                            (
                                TRACK_KINDS.map(|kind| player_window.active_tracks(kind, cx)),
                                player_window.active_has_video(cx),
                            ),
                            (player_window.active_player())
                                .map_or(0, |block| player_window.places_for(block.entity_id())),
                        )
                    })
                    .ok()
            })
            .unwrap_or((
                None,
                None,
                None,
                Holds::Any,
                Vec::new(),
                Default::default(),
                0,
            ));
        let others = player_windows(cx)
            .into_iter()
            .enumerate()
            .filter(|(_, other)| window.is_none_or(|front| front.window_id() != other.window_id()))
            .filter_map(|(at, other)| {
                let player_window = PlayerWindowHandle::of(other)?.read(cx).ok()?;
                let title = player_window
                    .label()
                    .map_or_else(|| format!("Window {}", at + 1), str::to_owned);
                Some((player_window.id().to_string(), title))
            })
            .collect();
        let (devices, speakers) = Casting::devices_for(cx, holds)
            .into_iter()
            .partition(|device| device.shows == Shows::Video);
        let playing = window.and_then(|window| {
            let window = window.read(cx).ok()?;
            let block = window.active_player()?;
            Some(Playing::of(window.id().to_string(), block.read(cx)))
        });
        let states = api::all()
            .filter(|spec| spec.state.is_some())
            .map(|spec| {
                let state = api::state(spec.id, &Target::default(), cx);
                (spec.id, state.unwrap_or(Value::Null))
            })
            .collect();
        Self {
            // As last looked at: asking the system is slow on X11, and this
            // is made as the mouse goes between blocks.
            screens: screens::connected(cx),
            front,
            devices,
            speakers,
            casting,
            follows,
            outputs: AudioEngine::devices(cx).to_vec(),
            chapters,
            tracks,
            pictured,
            windows: player_windows(cx).len(),
            places,
            others,
            states,
            recent_files: recents::FILES.list(cx),
            menu_bar_icon: cx.global::<Settings>().in_menu_bar(),
            playing,
        }
    }

    /// The submenu of the block in front's tracks of `kind`, if it has
    /// any, the one playing checked as its Pick command's state says.
    fn track_menu(&self, kind: TrackKind) -> Option<MenuItem> {
        let at = TRACK_KINDS.iter().position(|&k| k == kind)?;
        let picked = self.state(pick_command(kind));
        track_menu(kind, &self.tracks[at], picked, self.pictured).map(MenuItem::submenu)
    }

    /// The state of `command`, null for none.
    pub(super) fn state(&self, command: &str) -> &Value {
        self.states.get(command).unwrap_or(&Value::Null)
    }

    /// Whether `command` is on: its state is true.
    fn is_on(&self, command: &str) -> bool {
        *self.state(command) == Value::Bool(true)
    }

    /// The state of `command`, as `T`: the default where it has none.
    ///
    /// # Panics
    ///
    /// In a debug build, where its state isn't a `T`: the menu would show
    /// it as none with no word.
    fn read<T: serde::de::DeserializeOwned + Default>(&self, command: &str) -> T {
        let state = self.state(command);
        if state.is_null() {
            return T::default();
        }
        let read = serde_json::from_value(state.clone());
        debug_assert!(
            read.is_ok(),
            "{command}'s state isn't as its menu reads it: {}",
            read.as_ref()
                .err()
                .map(ToString::to_string)
                .unwrap_or_default()
        );
        read.unwrap_or_default()
    }
}

/// Set the menus again if what they show changed, as something tells of
/// a change (`super::changes`). Not without a menu bar.
pub(super) fn look_again(cx: &mut App) {
    if !MenuBar::shown(cx) {
        return;
    }
    #[cfg(test)]
    {
        cx.default_global::<Looked>().0 += 1;
    }
    let now = MenuState::now(cx);
    if cx.try_global::<MenuState>() != Some(&now) {
        show(now, cx);
    }
}

/// For tests: how often the menus have looked at what they show.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Looked(pub usize);

#[cfg(test)]
impl Global for Looked {}

/// The block in front's chapters, the one it's in, `chapter` (from 1),
/// checked; none for a file without.
fn chapter_menu(chapters: &[String], chapter: &Value) -> Option<Menu> {
    (!chapters.is_empty()).then(|| Menu {
        name: "Chapters".into(),
        items: chapters
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let number = index + 1;
                MenuItem::action(name.clone(), playback::go_to_chapter(number))
                    .checked(*chapter == json!(number))
            })
            .collect(),
    })
}

/// The aspect ratios, the block in front's, `aspect` (by name, null as the
/// file is), checked; then Next and Previous Aspect Ratio.
fn aspect_menu(aspect: &Value, state: &MenuState) -> Menu {
    Menu {
        name: title("block.video.set_aspect_ratio").into(),
        items: [(None, "Original")]
            .into_iter()
            .chain(ASPECT_RATIOS.map(|r| (Some(r), r.name)))
            .map(|(ratio, name)| {
                MenuItem::action(name, video::set_aspect_ratio(ratio))
                    .checked(*aspect == named(ratio))
            })
            .chain(items(
                &[
                    "",
                    "block.video.next_aspect_ratio",
                    "block.video.previous_aspect_ratio",
                ],
                state,
            ))
            .collect(),
    }
}

/// The ways to scale the picture up, the block in front's, `upscaling` (by
/// key), checked; then Next and Previous Upscaling.
fn upscaling_menu(upscaling: &Value, state: &MenuState) -> Menu {
    Menu {
        name: title("block.video.set_upscaling").into(),
        items: UPSCALINGS
            .into_iter()
            .map(|(each, name)| {
                MenuItem::action(name, video::set_upscaling(each))
                    .checked(upscaling.as_str() == Some(each.key()))
            })
            .chain(items(
                &[
                    "",
                    "block.video.next_upscaling",
                    "block.video.previous_upscaling",
                ],
                state,
            ))
            .collect(),
    }
}

/// The ways to deblock, the block in front's, `deblocking` (by key),
/// checked; then Next and Previous Deblocking.
fn deblocking_menu(deblocking: &Value, state: &MenuState) -> Menu {
    Menu {
        name: title("block.video.set_deblocking").into(),
        items: DEBLOCKINGS
            .into_iter()
            .map(|(each, name)| {
                MenuItem::action(name, video::set_deblocking(each))
                    .checked(deblocking.as_str() == Some(each.key()))
            })
            .chain(items(
                &[
                    "",
                    "block.video.next_deblocking",
                    "block.video.previous_deblocking",
                ],
                state,
            ))
            .collect(),
    }
}

/// The ways to deband, the block in front's, `debanding` (by key),
/// checked; then Next and Previous Debanding.
fn debanding_menu(debanding: &Value, state: &MenuState) -> Menu {
    Menu {
        name: title("block.video.set_debanding").into(),
        items: DEBANDINGS
            .into_iter()
            .map(|(each, name)| {
                MenuItem::action(name, video::set_debanding(each))
                    .checked(debanding.as_str() == Some(each.key()))
            })
            .chain(items(
                &[
                    "",
                    "block.video.next_debanding",
                    "block.video.previous_debanding",
                ],
                state,
            ))
            .collect(),
    }
}

/// The ways to tone map HDR, the block in front's, `tone` (by key),
/// checked: Auto, the video's own curves, then Plays'; then Next and Previous
/// Tone Mapping.
fn tone_menu(tone: &Value, state: &MenuState) -> Menu {
    Menu {
        name: title("block.video.set_tone_mapping").into(),
        items: (TONE_MAPPINGS.into_iter())
            .map(|(each, name)| {
                MenuItem::action(name, video::set_tone_mapping(each))
                    .checked(tone.as_str() == Some(each.key()))
            })
            .chain(items(
                &[
                    "",
                    "block.video.next_tone_mapping",
                    "block.video.previous_tone_mapping",
                ],
                state,
            ))
            .collect(),
    }
}

/// The speeds, the block in front's, `speed`, checked; then Faster,
/// Slower and Normal Speed.
fn speed_menu(speed: &Value, state: &MenuState) -> Menu {
    Menu {
        name: title("block.playback.set_speed").into(),
        items: SPEEDS
            .into_iter()
            .map(|each| {
                MenuItem::action(speed_text(each), playback::set_speed(each))
                    .checked(speed.as_f64() == Some(each))
            })
            .chain(items(
                &[
                    "",
                    "block.playback.faster",
                    "block.playback.slower",
                    "block.playback.normal_speed",
                ],
                state,
            ))
            .collect(),
    }
}

/// The crops, the block in front's, `crop` (by name, null for none),
/// checked; then Next and Previous Crop.
fn crop_menu(crop: &Value, state: &MenuState) -> Menu {
    Menu {
        name: title("block.video.set_crop").into(),
        items: [(None, "None")]
            .into_iter()
            .chain(CROPS.map(|r| (Some(r), r.name)))
            .map(|(ratio, name)| {
                MenuItem::action(name, video::set_crop(ratio)).checked(*crop == named(ratio))
            })
            .chain(items(
                &["", "block.video.next_crop", "block.video.previous_crop"],
                state,
            ))
            .collect(),
    }
}

/// The projections of 360° video, the block in front's, `projection` (by
/// key), checked; then Next and Previous Projection.
fn projection_menu(projection: &Value, state: &MenuState) -> Menu {
    Menu {
        name: title("block.video.set_projection").into(),
        items: [(None, "Auto")]
            .into_iter()
            .chain(Projection::ALL.map(|each| (Some(each), each.name())))
            .map(|(each, name)| {
                MenuItem::action(name, video::set_projection(each))
                    .checked(projection.as_str() == each.map(Projection::key))
            })
            .chain(items(
                &[
                    "",
                    "block.video.next_projection",
                    "block.video.previous_projection",
                ],
                state,
            ))
            .collect(),
    }
}

/// The color formats a video can be read as, the block in front's, `colors`
/// (by key), checked; then Next and Previous Color Format.
fn color_format_menu(colors: &Value, state: &MenuState) -> Menu {
    Menu {
        name: title("block.video.set_color_format").into(),
        items: [(None, "Auto")]
            .into_iter()
            .chain(ColorFormat::ALL.map(|each| (Some(each), each.name())))
            .map(|(each, name)| {
                MenuItem::action(name, video::set_color_format(each))
                    .checked(colors.as_str() == each.map(ColorFormat::key))
            })
            .chain(items(
                &[
                    "",
                    "block.video.next_color_format",
                    "block.video.previous_color_format",
                ],
                state,
            ))
            .collect(),
    }
}

/// Fit and Fill, the block in front's, `fit` (by key), checked.
fn fit_items(fit: &Value) -> impl Iterator<Item = MenuItem> + use<'_> {
    FITS.into_iter().map(|(each, name)| {
        MenuItem::action(name, video::set_fit(each)).checked(fit.as_str() == Some(each.key()))
    })
}

/// A ratio as its command's state says it: by name, or null.
fn named(ratio: Option<Ratio>) -> Value {
    json!(ratio.map(|ratio| ratio.name))
}

/// The title of `command`.
fn title(command: &'static str) -> &'static str {
    api::find(command).map_or(command, |spec| spec.title)
}

/// Every screen, the one the window in front is on checked, then the
/// devices that show video, the one the block in front casts to checked
/// instead (a speaker it casts to leaves its picture here). Picking a
/// screen shows the window there, full screen; picking a device casts the
/// block in front to it.
fn screen_menu(outputs: &MenuState) -> Menu {
    let casting = outputs
        .casting
        .as_ref()
        .filter(|device| device.shows == Shows::Video);
    let mut items: Vec<MenuItem> = outputs
        .screens
        .iter()
        .map(|screen| {
            MenuItem::action(screen.name.clone(), window::show_on_screen(screen.id))
                .checked(casting.is_none() && outputs.front == Some(screen.id))
        })
        .collect();
    let devices = outputs::devices(outputs.devices.clone(), casting);
    if !devices.is_empty() {
        items.push(MenuItem::separator());
    }
    let names: Vec<&str> = (outputs.screens.iter().map(|screen| screen.name.as_str()))
        .chain(devices.iter().map(|device| device.name.as_str()))
        .collect();
    let titles: Vec<String> = devices
        .iter()
        .map(|device| told_apart(&device.name, Some(device.kind.name()), &names))
        .collect();
    items.extend(devices.into_iter().zip(titles).map(|(device, title)| {
        let checked = casting.is_some_and(|casting| casting.is(&device));
        MenuItem::action(title, cast_to(Some(&device))).checked(checked)
    }));
    Menu {
        name: "Output Device".into(),
        items,
    }
}

/// What an item for a device called `name` is titled, among items called
/// `names` (its own too): its name, with the protocol it's reached by,
/// `kind`, after it where another item has the same name. So a device
/// found by two protocols, as a speaker with AirPlay and DLNA, shows as
/// two; screens and this computer's outputs, reached by none, keep their
/// names.
fn told_apart(name: &str, kind: Option<&str>, names: &[&str]) -> String {
    let shared = names.iter().filter(|&&other| other == name).count() > 1;
    match kind {
        Some(kind) if shared => format!("{name} ({kind})"),
        _ => name.to_owned(),
    }
}

/// The system's default and every output connected, with the one picked
/// checked; one picked that isn't connected is listed too, as it is still
/// what the sound waits for. Then the speakers, and the device the block in
/// front casts to, checked instead: picking one casts the block in front to
/// it.
fn output_menu(devices: &[DeviceInfo], picked: Option<&AudioDevice>, outputs: &MenuState) -> Menu {
    let casting = outputs.casting.as_ref();
    let here = casting.is_none();
    // What it casts to plays its sound.
    let speakers = outputs::devices(outputs.speakers.clone(), casting);
    let names: Vec<&str> = (devices.iter().map(|device| device.name.as_str()))
        .chain(speakers.iter().map(|device| device.name.as_str()))
        .collect();
    let speaker_titles: Vec<String> = speakers
        .iter()
        .map(|device| told_apart(&device.name, Some(device.kind.name()), &names))
        .collect();
    let mut items = vec![
        MenuItem::action(SYSTEM_DEFAULT, output::set_device(None))
            .checked(here && picked.is_none()),
        MenuItem::separator(),
    ];
    items.extend(
        outputs::outputs(devices, picked, None)
            .iter()
            .map(|listed| {
                MenuItem::action(
                    output_title(listed, &names),
                    output::set_device(Some(&listed.device)),
                )
                .checked(here && listed.checked)
            }),
    );
    if !speakers.is_empty() {
        items.push(MenuItem::separator());
    }
    items.extend(
        speakers
            .into_iter()
            .zip(speaker_titles)
            .map(|(device, title)| {
                let checked = casting.is_some_and(|casting| casting.is(&device));
                MenuItem::action(title, cast_to(Some(&device))).checked(checked)
            }),
    );
    Menu {
        name: "Output Device".into(),
        items,
    }
}

/// The app's output, checked unless the block in front plays through a
/// device of its own or the speakers its window `follows`, then every
/// output connected, its own checked, or else those speakers, saying so;
/// its own is listed too while it isn't connected, as its sound waits for
/// it. Picking one picks it for the block, those speakers too.
fn block_output_menu(
    devices: &[DeviceInfo],
    own: Option<&AudioDevice>,
    follows: Option<&AudioDevice>,
) -> Menu {
    let listed = outputs::outputs(devices, own, follows);
    let mut items = vec![
        MenuItem::action(output::SAME_AS_APP, output::set_block_device(None))
            .checked(own.is_none() && follows.is_none()),
        MenuItem::separator(),
    ];
    let names: Vec<&str> = devices.iter().map(|device| device.name.as_str()).collect();
    items.extend(listed.iter().map(|listed| {
        let device = Some(&listed.device);
        MenuItem::action(
            output_title(listed, &names),
            output::set_block_device(device),
        )
        .checked(listed.checked)
    }));
    Menu {
        name: "Block Output Device".into(),
        items,
    }
}

/// What an item for output `listed` is titled, among items called `names`:
/// its name, and what it says of itself, or the protocol it's reached by
/// where it's told apart.
fn output_title(listed: &Output, names: &[&str]) -> String {
    let name = &listed.device.name;
    match listed.note() {
        Some(note) => format!("{name} ({note})"),
        None => told_apart(
            name,
            output_kind(&listed.device.id).map(Protocol::name),
            names,
        ),
    }
}

#[cfg(test)]
#[path = "tests/menus.rs"]
mod tests;
