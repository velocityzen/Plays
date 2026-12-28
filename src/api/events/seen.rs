//! Snapshots of the app, and the events for the differences between two of
//! them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Value, json};

use super::Event;
use crate::id::Id;
use crate::settings::OverVideo;
use media::Effects;

/// The names of the kinds of tracks, in the order of [`BlockSeen::tracks`].
/// Events use these names.
pub const TRACKS: [&str; 3] = ["video", "audio", "subtitles"];

/// How far short of its frame's number a frame's own time, multiplied
/// back by the frame rate, may fall: a millionth of a frame.
const FRAME_SLACK: f64 = 1e-6;

/// A snapshot of the app, with the state that events report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// The connected audio outputs, in the form that `output.ls` returns.
    pub outputs: Value,
    /// The place where the sound of the app goes, in the form that `output.ls`
    /// returns.
    pub route: Value,
    /// The devices found to cast to, in the form that `cast.ls` returns.
    pub devices: Value,
    /// The player windows, in the order that ⌥⌘1 to ⌥⌘9 number them.
    pub windows: Vec<WindowSeen>,
    /// The player window in front.
    pub front: Option<Id>,
}

/// A snapshot of a player window.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowSeen {
    pub id: Id,
    pub label: Option<String>,
    /// The title in the title bar: the label of the window, or else the title
    /// of its active block. An empty window without a label shows the name of
    /// the app.
    pub title: String,
    pub full_screen: bool,
    /// Whether the window shows only its video.
    pub video_only: bool,
    /// The panels that the window shows over its videos. New blocks start with
    /// this value.
    pub over_video: OverVideo,
    /// The blocks in the order of the grid. Those that float come last.
    pub blocks: Vec<BlockSeen>,
    /// The layout that the user made by hand, in the form that
    /// `window.inspect` returns.
    ///
    /// `None` while the blocks are in rows, with the number of columns from
    /// Settings.
    pub arranged: Option<Value>,
    /// The blocks that float over the others and their places, from the lowest
    /// to the highest, in the form that `window.inspect` returns.
    pub floating: Vec<Value>,
    /// The block that fills the grid, if there is one.
    pub maximized: Option<Id>,
    /// The active block, which is the block that gets the keys.
    pub active: Option<Id>,
}

/// A snapshot of a block and of its playback.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockSeen {
    pub id: Id,
    pub label: Option<String>,
    /// The title in the header of the block: its label, or else the title of
    /// what it plays.
    pub title: String,
    /// A counter of the files that opened in the block. It changes when
    /// another file replaces the current one.
    pub opening: u64,
    /// The title, the file or URL, and the duration of what the block plays.
    /// `None` until the file has opened.
    pub opened: Option<Value>,
    /// The reason that the file did not open, or that it stopped playing.
    pub failed: Option<String>,
    /// Whether the block plays, and its position has moved since it was set to
    /// play. While it casts, this is whether the device plays.
    pub playing: bool,
    /// Whether the block played to its end and stopped there.
    pub ended: bool,
    /// A counter of the seeks, here or on the device that the block casts to.
    pub seeks: u64,
    /// The target of the last seek, in seconds.
    pub sought: f64,
    pub position: f64,
    pub duration: Option<f64>,
    /// The number of video frames in a second. `None` for sound without video.
    pub frame_rate: Option<f64>,
    /// The volume in percent, from 0 to 200.
    pub volume: f64,
    pub muted: bool,
    /// The playback speed. Normal speed is 1.
    pub speed: f64,
    /// The numbers of the selected tracks, in the order of [`TRACKS`]. Each
    /// number counts the tracks of its kind, from 1.
    pub tracks: [Option<usize>; 3],
    /// Whether the subtitles show only their forced events, such as
    /// translations of signs.
    pub forced_subtitles: bool,
    /// The number of the current chapter, from 1.
    pub chapter: Option<usize>,
    /// The device that the block casts to.
    pub casting: Option<Value>,
    pub picture_in_picture: bool,
    /// Whether the block floats over the others in its window. The window sets
    /// this field.
    pub floats: bool,
    /// Whether the file starts again at its end.
    pub looping: bool,
    /// Points A and B of the A-B loop, in seconds. Each is `None` if it is not
    /// set.
    pub ab_loop: (Option<f64>, Option<f64>),
    /// Whether the A-B loop is on.
    pub ab_loops: bool,
    /// Whether the block shows interlaced video as one frame for each field.
    pub deinterlace: bool,
    /// The sound effects that are on.
    pub effects: Effects,
    /// Whether the block shows its console, which lists details of the file
    /// and the playback, over the picture.
    pub console: bool,
    /// Whether the console window of the block is open.
    pub console_window: bool,
    /// Whether the equalizer window of the block is open.
    pub equalizer_window: bool,
    /// The files that the block plays one after another, in the form that
    /// `block.playlist.ls` returns.
    pub playlist: Arc<Value>,
    /// Whether the block has a playlist, and not only the one file that it
    /// plays.
    pub in_playlist: bool,
    /// Whether the playlist window of the block is open.
    pub playlist_window: bool,
    /// The panels that the block shows over its video.
    pub over_video: OverVideo,
}

/// The types of the events for panels that show or hide, in pairs of `[on,
/// off]`.
///
/// The first pair is for all panels together. Its events come when the first
/// panel shows and when the last one hides. The other pairs are for each
/// panel, in the order of `Panel::ALL`.
pub type PanelEvents = [[&'static str; 2]; 5];

/// The events for the panels in Settings, which apply to every window.
pub const APP_PANELS: PanelEvents = [
    ["app.ui.on", "app.ui.off"],
    ["app.controls.on", "app.controls.off"],
    ["app.top_bar.on", "app.top_bar.off"],
    ["app.track_switcher.on", "app.track_switcher.off"],
    ["app.notes.on", "app.notes.off"],
];

/// The events for the panels of a window.
pub const WINDOW_PANELS: PanelEvents = [
    ["window.ui.on", "window.ui.off"],
    ["window.controls.on", "window.controls.off"],
    ["window.top_bar.on", "window.top_bar.off"],
    ["window.track_switcher.on", "window.track_switcher.off"],
    ["window.notes.on", "window.notes.off"],
];

/// The events for the panels of a block.
pub const BLOCK_PANELS: PanelEvents = [
    ["block.ui.on", "block.ui.off"],
    ["block.controls.on", "block.controls.off"],
    ["block.top_bar.on", "block.top_bar.off"],
    ["block.track_switcher.on", "block.track_switcher.off"],
    ["block.notes.on", "block.notes.off"],
];

/// Returns the types from `kinds` for the panels that are different in `old`
/// and `new`.
pub fn panels_switched(old: OverVideo, new: OverVideo, kinds: &PanelEvents) -> Vec<&'static str> {
    let shown = old.shown().into_iter().zip(new.shown());
    std::iter::once((old.any(), new.any()))
        .chain(shown)
        .zip(kinds)
        .filter_map(|((was, is), &kind)| switched(was, is, kind))
        .collect()
}

/// Returns the event type for a feature that was turned on or off, or `None`
/// if it did not change.
pub fn switched(was: bool, is: bool, [on, off]: [&'static str; 2]) -> Option<&'static str> {
    (was != is).then_some(if is { on } else { off })
}

/// The event types for the sound effects that were turned on or off.
fn effects_switched(was: Effects, is: Effects) -> impl Iterator<Item = &'static str> {
    let night_mode = ["block.audio.night_mode.on", "block.audio.night_mode.off"];
    let dialogue_boost = [
        "block.audio.dialogue_boost.on",
        "block.audio.dialogue_boost.off",
    ];
    let same_loudness = [
        "block.audio.same_loudness.on",
        "block.audio.same_loudness.off",
    ];
    let equalizer = ["block.audio.equalizer.on", "block.audio.equalizer.off"];
    let skip_silence = [
        "block.audio.skip_silence.on",
        "block.audio.skip_silence.off",
    ];
    [
        switched(was.night_mode, is.night_mode, night_mode),
        switched(was.dialogue_boost, is.dialogue_boost, dialogue_boost),
        switched(was.same_loudness, is.same_loudness, same_loudness),
        switched(was.equalizer.on, is.equalizer.on, equalizer),
        switched(was.skip_silence, is.skip_silence, skip_silence),
    ]
    .into_iter()
    .flatten()
}

impl BlockSeen {
    /// Returns the position `time` in the form that events use. See
    /// [`playhead`].
    pub fn playhead(&self, time: f64) -> Value {
        playhead(time, self.duration, self.frame_rate)
    }
}

/// Returns a position in the form that events use, as `{position, time,
/// frame}`.
///
/// - `position` is the part of the file before `time`, from 0 to 1. It is null
///   if the duration is not known, as in a live stream.
/// - `time` is in seconds.
/// - `frame` is the number of the frame at that time, from 0. It is null
///   without a frame rate, as in sound without video.
pub fn playhead(time: f64, duration: Option<f64>, frame_rate: Option<f64>) -> Value {
    let position = duration
        .filter(|&duration| duration > 0.0)
        .map(|duration| (time / duration).clamp(0.0, 1.0));
    let frame = frame_rate
        .filter(|&fps| fps > 0.0)
        .map(|fps| frame_at(time, fps));
    json!({"position": position, "time": time, "frame": frame})
}

/// Returns the number of the frame at `time` seconds, from 0. `fps` is the
/// number of frames in a second.
///
/// For a time before the start, it returns 0.
pub fn frame_at(time: f64, fps: f64) -> u64 {
    (time * fps + FRAME_SLACK).floor() as u64
}

/// Returns the events for the differences between two snapshots, in the order
/// in which to send them.
///
/// The events of the app come first, and then the windows that opened. After
/// that come the changes in each window: its own, then its blocks, its layout,
/// and how the blocks play. The windows that closed follow, and the window in
/// front comes last.
///
/// Changes of a position are not included. They are sent separately, at most
/// once a second.
pub fn changes(old: &Seen, new: &Seen) -> Vec<Event> {
    let mut events = Vec::new();
    if old.outputs != new.outputs {
        events.push(Event::app(
            "output.devices_changed",
            json!({"outputs": new.outputs}),
        ));
    }
    if old.route != new.route {
        events.push(Event::app(
            "output.route_changed",
            json!({"route": new.route}),
        ));
    }
    if old.devices != new.devices {
        events.push(Event::app(
            "cast.devices_changed",
            json!({"devices": new.devices}),
        ));
    }
    // Where each block was, to tell one moved from one closed.
    let was: HashMap<Id, (&WindowSeen, &BlockSeen)> = old
        .windows
        .iter()
        .flat_map(|window| {
            window
                .blocks
                .iter()
                .map(move |block| (block.id, (window, block)))
        })
        .collect();
    let is: HashSet<Id> = new
        .windows
        .iter()
        .flat_map(|window| window.blocks.iter().map(|block| block.id))
        .collect();
    let before = |id: Id| old.windows.iter().find(|window| window.id == id);
    for window in &new.windows {
        if before(window.id).is_none() {
            events.push(Event::of_window(
                "window.created",
                window,
                json!({"label": window.label}),
            ));
        }
    }
    for window in &new.windows {
        window_changes(before(window.id), window, &was, &is, &mut events);
    }
    for window in &old.windows {
        if new.windows.iter().any(|open| open.id == window.id) {
            continue;
        }
        for block in window.blocks.iter().filter(|block| !is.contains(&block.id)) {
            events.push(Event::block("block.closed", window, block, json!({})));
        }
        events.push(Event::of_window("window.closed", window, json!({})));
    }
    if old.front != new.front {
        let front = new
            .windows
            .iter()
            .find(|window| Some(window.id) == new.front);
        let mut event = Event::app(
            "window.active_changed",
            json!({
                "window_id": new.front.map(|id| id.to_string()),
                "window_title": front.map(|window| &window.title),
            }),
        );
        event.reach.windows.extend(new.front);
        events.push(event);
    }
    events
}

/// What changed in `window`, `before` as it was (none if it just
/// opened): its label and full screen; the blocks that came, from nowhere or
/// from elsewhere in `was`, and those gone, not to elsewhere in `is`; its
/// layout and the block keys go to; then how each block plays.
fn window_changes(
    before: Option<&WindowSeen>,
    window: &WindowSeen,
    was: &HashMap<Id, (&WindowSeen, &BlockSeen)>,
    is: &HashSet<Id>,
    events: &mut Vec<Event>,
) {
    // One just opened is as its `window.created` said.
    let opened = WindowSeen {
        full_screen: false,
        blocks: Vec::new(),
        arranged: None,
        floating: Vec::new(),
        maximized: None,
        active: None,
        ..window.clone()
    };
    let before = before.unwrap_or(&opened);
    window_switched(before, window, events);
    let olds: Vec<_> = window
        .blocks
        .iter()
        .map(|block| came(block, window, was, events))
        .collect();
    for block in before.blocks.iter().filter(|block| !is.contains(&block.id)) {
        events.push(Event::block("block.closed", window, block, json!({})));
    }
    layout_changes(before, window, events);
    for (block, old) in window.blocks.iter().zip(olds) {
        block_changes(old, block, window, events);
    }
}

/// `window`'s label, and what it switched on or off, against `before`.
fn window_switched(before: &WindowSeen, window: &WindowSeen, events: &mut Vec<Event>) {
    if before.label != window.label {
        events.push(Event::of_window(
            "window.label_changed",
            window,
            json!({"label": window.label}),
        ));
    }
    let full_screen = ["window.full_screen.on", "window.full_screen.off"];
    let video_only = ["window.video_only.on", "window.video_only.off"];
    let panels = panels_switched(before.over_video, window.over_video, &WINDOW_PANELS);
    let switches = switched(before.full_screen, window.full_screen, full_screen)
        .into_iter()
        .chain(switched(before.video_only, window.video_only, video_only))
        .chain(panels);
    events.extend(switches.map(|kind| Event::window(kind, window, json!({}))));
}

/// `block`, in `window`, as it was in `was`: none, and it's said to be
/// created, if it wasn't anywhere; said to have moved, if it was in
/// another window.
fn came<'a>(
    block: &BlockSeen,
    window: &WindowSeen,
    was: &HashMap<Id, (&WindowSeen, &'a BlockSeen)>,
    events: &mut Vec<Event>,
) -> Option<&'a BlockSeen> {
    let Some(&(from, old)) = was.get(&block.id) else {
        events.push(Event::block(
            "block.created",
            window,
            block,
            json!({"label": block.label}),
        ));
        return None;
    };
    if from.id != window.id {
        let mut moved = Event::block(
            "block.moved",
            window,
            block,
            json!({
                "from_window_id": from.id.to_string(),
                "from_window_title": from.title,
            }),
        );
        moved.reach.windows.push(from.id);
        events.push(moved);
    }
    Some(old)
}

/// `window`'s layout, and the block keys go to, against `before`.
fn layout_changes(before: &WindowSeen, window: &WindowSeen, events: &mut Vec<Event>) {
    let ids = |window: &WindowSeen| {
        window
            .blocks
            .iter()
            .map(|block| block.id)
            .collect::<Vec<_>>()
    };
    let blocks = ids(window);
    if ids(before) != blocks
        || before.arranged != window.arranged
        || before.floating != window.floating
        || before.maximized != window.maximized
    {
        let blocks: Vec<String> = blocks.iter().map(Id::to_string).collect();
        events.push(Event::window(
            "window.layout_changed",
            window,
            json!({
                "blocks": blocks,
                "arranged": window.arranged,
                "floating": window.floating,
                "maximized": window.maximized.map(|id| id.to_string()),
            }),
        ));
    }
    if before.active != window.active {
        let active = window
            .blocks
            .iter()
            .find(|block| Some(block.id) == window.active);
        events.push(Event::window(
            "block.active_changed",
            window,
            json!({
                "block_id": window.active.map(|id| id.to_string()),
                "block_title": active.map(|block| &block.title),
            }),
        ));
    }
}

/// What changed in `block`, in `window`, `old` as it was (none if it's
/// new): its label, the device it casts to, the file opening or failing,
/// then how that file plays.
fn block_changes(
    old: Option<&BlockSeen>,
    block: &BlockSeen,
    window: &WindowSeen,
    events: &mut Vec<Event>,
) {
    let mut tell = |kind, payload| events.push(Event::block(kind, window, block, payload));
    if let Some(old) = old
        && old.label != block.label
    {
        tell("block.label_changed", json!({"label": block.label}));
    }
    if let Some(old) = old {
        let console = ["block.console.on", "block.console.off"];
        let console_window = ["block.console.window.on", "block.console.window.off"];
        let equalizer_window = [
            "block.audio.equalizer.window.on",
            "block.audio.equalizer.window.off",
        ];
        let playlist_window = ["block.playlist.window.on", "block.playlist.window.off"];
        let looping = ["block.playback.loop.on", "block.playback.loop.off"];
        let ab_loops = ["block.playback.ab_loop.on", "block.playback.ab_loop.off"];
        let deinterlace = ["block.video.deinterlace.on", "block.video.deinterlace.off"];
        let float = ["block.float.on", "block.float.off"];
        let switches = panels_switched(old.over_video, block.over_video, &BLOCK_PANELS)
            .into_iter()
            .chain(switched(old.floats, block.floats, float))
            .chain(switched(old.console, block.console, console))
            .chain(switched(
                old.console_window,
                block.console_window,
                console_window,
            ))
            .chain(switched(
                old.equalizer_window,
                block.equalizer_window,
                equalizer_window,
            ))
            .chain(switched(
                old.playlist_window,
                block.playlist_window,
                playlist_window,
            ))
            .chain(switched(old.looping, block.looping, looping))
            .chain(switched(old.ab_loops, block.ab_loops, ab_loops))
            .chain(switched(old.deinterlace, block.deinterlace, deinterlace))
            .chain(effects_switched(old.effects, block.effects));
        for kind in switches {
            tell(kind, json!({}));
        }
        let [bands_were, bands] = [old, block].map(|seen| seen.effects.equalizer.bands);
        if bands_were != bands {
            tell("block.audio.equalizer_changed", json!({"bands": bands}));
        }
        if old.ab_loop != block.ab_loop {
            let (a, b) = block.ab_loop;
            tell("block.playback.ab_loop_changed", json!({"a": a, "b": b}));
        }
        // A block's own file alone is no playlist to tell of.
        if (old.in_playlist || block.in_playlist) && old.playlist != block.playlist {
            tell("block.playlist.changed", Value::clone(&block.playlist));
        }
    }
    // A cast goes on from one file to the next.
    let cast = old.and_then(|old| old.casting.as_ref());
    if cast != block.casting.as_ref() {
        if let Some(device) = cast {
            tell("cast.ended", json!({"device": device}));
        }
        if let Some(device) = &block.casting {
            tell("cast.started", json!({"device": device}));
        }
    }
    // As it was with this file, if it was this file.
    let file = old.filter(|old| old.opening == block.opening);
    if let Some(opened) = &block.opened
        && file.is_none_or(|old| old.opened.is_none())
    {
        tell("block.playback.opened", opened.clone());
    }
    if let Some(error) = &block.failed
        && file.is_none_or(|old| old.failed.is_none())
    {
        // Once it has opened, it couldn't play on.
        let kind = if block.opened.is_some() {
            "block.playback.failed"
        } else {
            "block.playback.open_failed"
        };
        tell(kind, json!({"error": error}));
    }
    if block.opened.is_some() {
        playing_changes(file.filter(|old| old.opened.is_some()), block, &mut tell);
    }
    let picture_in_picture = [
        "block.picture_in_picture.on",
        "block.picture_in_picture.off",
    ];
    let was = old.is_some_and(|old| old.picture_in_picture);
    if let Some(kind) = switched(was, block.picture_in_picture, picture_in_picture) {
        tell(kind, json!({}));
    }
}

/// How the file `block` has open plays now, against `old` (none if it just
/// opened, which starts out paused, as its `block.playback.opened` says the rest).
fn playing_changes(
    old: Option<&BlockSeen>,
    block: &BlockSeen,
    tell: &mut impl FnMut(&'static str, Value),
) {
    let opened = BlockSeen {
        playing: false,
        ended: false,
        ..block.clone()
    };
    let old = old.unwrap_or(&opened);
    if old.seeks != block.seeks {
        tell("block.playback.seeked", block.playhead(block.sought));
    }
    // Ended, it doesn't play, though a look may find it ended before the
    // player stops itself, as a busy machine's may: its stopping then is
    // the end already told, not a pause.
    let was_playing = old.playing && !old.ended;
    let playing = block.playing && !block.ended;
    if block.ended && !old.ended {
        tell("block.playback.ended", block.playhead(block.position));
    } else if was_playing != playing {
        let kind = if playing {
            "block.playback.playing"
        } else {
            "block.playback.paused"
        };
        tell(kind, block.playhead(block.position));
    }
    if old.volume != block.volume {
        tell(
            "block.audio.volume_changed",
            json!({"volume": block.volume}),
        );
    }
    if old.speed != block.speed {
        tell(
            "block.playback.speed_changed",
            json!({"speed": block.speed}),
        );
    }
    if let Some(kind) = switched(
        old.muted,
        block.muted,
        ["block.audio.mute.on", "block.audio.mute.off"],
    ) {
        tell(kind, json!({}));
    }
    for ((kind, was), track) in TRACKS.iter().zip(old.tracks).zip(block.tracks) {
        if was != track {
            tell(
                "block.playback.track_changed",
                json!({"kind": kind, "track": track}),
            );
        }
    }
    let [.., subtitles_were] = old.tracks;
    let [.., subtitles] = block.tracks;
    let shown = ["block.subtitles.on", "block.subtitles.off"];
    if let Some(kind) = switched(subtitles_were.is_some(), subtitles.is_some(), shown) {
        tell(kind, json!({}));
    }
    let forced = ["block.subtitles.forced.on", "block.subtitles.forced.off"];
    if let Some(kind) = switched(old.forced_subtitles, block.forced_subtitles, forced) {
        tell(kind, json!({}));
    }
    if old.chapter != block.chapter {
        tell(
            "block.playback.chapter_changed",
            json!({"chapter": block.chapter}),
        );
    }
}

#[cfg(test)]
#[path = "tests/seen.rs"]
mod tests;
