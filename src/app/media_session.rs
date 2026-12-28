//! What the system shows about the media that plays, and its media keys.
//!
//! macOS shows the media in Now Playing, which is in Control Center and in the
//! menu bar. Linux desktops show it in their media controls, which find Plays
//! through MPRIS, a D-Bus interface for media players.
//!
//! The system shows the focused block of the front player window. If no file
//! is open there, it shows the focused block of the next window behind it.
//!
//! The media keys, the buttons of headphones and the media controls of the
//! system all send their commands here. The block that the system shows
//! carries them out ([`asked`]).
//!
//! The information is checked each time something in the app changes
//! (`changes`). The system counts the time by itself.

use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver};
use gpui::{App, Entity, Global, Task};
use serde_json::{Value, json};

use super::now_playing;
use super::windows::front_to_back;
use crate::api::{self, Invocation, Source};
use crate::block::Block;
use crate::id::Id;
use crate::player_window::PlayerWindowHandle;
use airplay::NowPlaying;
use media::MAX_VOLUME;
use media::tempo::{MAX_SPEED, MIN_SPEED};

/// The media that the system shows.
#[derive(Clone, Debug)]
pub struct Showing {
    /// The file. Each file that opens has another one.
    pub track: Track,
    /// The tags, the cover and the progress.
    pub now: NowPlaying,
    /// Whether the media has a picture.
    pub kind: Kind,
    /// Whether the media is a live stream.
    pub live: bool,
    /// The files that the commands for the next and the previous file can go
    /// to.
    pub beside: Beside,
    /// The playback speed, also during a pause. The value 1.0 is normal speed.
    pub speed: f64,
    /// The volume. 1 is the volume of the file.
    pub volume: f64,
}

/// A file that is open in a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    /// The id of the block.
    pub block: Id,
    /// The number of files that opened in the block before this one.
    pub opening: u64,
}

/// The kind of the media.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sound,
    Video,
}

/// Whether there is a file before the current file, and one after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Beside {
    pub previous: bool,
    pub next: bool,
}

impl Showing {
    /// Describes the media in `block`.
    ///
    /// Returns `None` until the contents of the file are known.
    fn of(block: &Block) -> Option<Self> {
        let info = block.player().info();
        Some(Self {
            track: Track::of(block),
            now: now_playing::described(block)?,
            kind: match info.as_ref().is_some_and(|info| info.has_video) {
                true => Kind::Video,
                false => Kind::Sound,
            },
            live: block.player().is_live(),
            beside: Beside {
                previous: block.has_beside(-1),
                next: block.has_beside(1),
            },
            speed: block.speed(),
            volume: match block.is_muted() {
                true => 0.0,
                false => f64::from(block.player().volume()),
            },
        })
    }

    /// Whether the system shows it already by showing `other`: where it is
    /// goes on by itself.
    fn goes_as(&self, other: &Self) -> bool {
        self.track == other.track
            && self.kind == other.kind
            && self.live == other.live
            && self.beside == other.beside
            && self.speed == other.speed
            && self.volume == other.volume
            && self.now.goes_as(&other.now)
    }
}

impl Track {
    fn of(block: &Block) -> Self {
        Self {
            block: block.id(),
            opening: block.openings(),
        }
    }
}

/// A command from the system.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum Ask {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    /// Go to this position, in seconds.
    SeekTo(f64),
    /// Move by this number of seconds. A negative number moves back.
    SeekBy(f64),
    /// Set the volume, where 1 is the volume of the file.
    SetVolume(f64),
    /// Set the playback speed. The value 0 pauses.
    SetSpeed(f64),
    /// Bring the window of the media to the front.
    Raise,
    Quit,
}

/// The media controls of the system.
pub(super) trait Controls {
    /// Shows `showing`, or nothing.
    fn show(&mut self, showing: Option<&Showing>);

    /// Removes Plays from the media controls. The app waits a moment for the
    /// task when it quits.
    fn close(self: Box<Self>) -> Task<()>;
}

/// The media controls of the system, and what they show now.
struct MediaSession {
    controls: Box<dyn Controls>,
    shown: Option<Showing>,
}

impl Global for MediaSession {}

/// Starts to show the media in the media controls of the system, and to carry
/// out their commands.
pub(super) fn start(cx: &mut App) {
    let (asks, asking) = mpsc::unbounded();
    start_with(platform::controls(asks, cx), asking, cx);
}

/// Show what plays with `controls`, and carry out what comes from `asking`,
/// from now on.
fn start_with(controls: Box<dyn Controls>, mut asking: UnboundedReceiver<Ask>, cx: &mut App) {
    cx.set_global(MediaSession {
        controls,
        shown: None,
    });
    look(cx);
    cx.spawn(async move |cx| {
        while let Some(ask) = asking.next().await {
            if cx.update(|cx| asked(ask, cx)).is_err() {
                return;
            }
        }
    })
    .detach();
    cx.on_app_quit(|cx| match cx.has_global::<MediaSession>() {
        true => cx.remove_global::<MediaSession>().controls.close(),
        false => Task::ready(()),
    })
    .detach();
}

/// Show what plays now, if it isn't what the system shows.
pub(super) fn look(cx: &mut App) {
    let Some(session) = cx.try_global::<MediaSession>() else {
        return;
    };
    let showing = match shown_block(cx) {
        None => None,
        Some((_, block)) => {
            let block = block.read(cx);
            let showing = Showing::of(block);
            // Another file opens in the same block: the one before shows
            // until this one is known, as an app that shows nothing for a
            // moment can lose the media keys to another.
            let shown = session.shown.as_ref().map(|shown| shown.track.block);
            if showing.is_none() && shown == Some(block.id()) {
                return;
            }
            showing
        }
    };
    let same = match (&session.shown, &showing) {
        (Some(shown), Some(showing)) => showing.goes_as(shown),
        (shown, showing) => shown.is_none() && showing.is_none(),
    };
    if same {
        return;
    }
    let session = cx.global_mut::<MediaSession>();
    session.controls.show(showing.as_ref());
    session.shown = showing;
}

/// The block the system shows, and its window: the focused one of the
/// player window in front, or, where that has none that can play, of the
/// next behind it.
fn shown_block(cx: &App) -> Option<(PlayerWindowHandle, Entity<Block>)> {
    let behind = front_to_back(cx)
        .into_iter()
        .filter_map(PlayerWindowHandle::of);
    (api::front_window(cx).into_iter())
        .chain(behind)
        .find_map(|window| {
            let block = window.read(cx).ok()?.active_player()?;
            let playable = {
                let block = block.read(cx);
                block.casting().is_some() || block.player().error().is_none()
            };
            playable.then_some((window, block))
        })
}

/// The system asks for `ask`: the block it shows does it, as the command it
/// names, from the system.
fn asked(ask: Ask, cx: &mut App) {
    let Some((window, block)) = shown_block(cx) else {
        log::debug!("media keys: asked for {ask:?} with nothing open");
        return;
    };
    let Ok(window) = window.read(cx).map(|window| window.id()) else {
        return;
    };
    let shown = block.read(cx);
    let Some((name, args)) = run_for(ask, shown.position()) else {
        return;
    };
    let mut invocation = Invocation::new(name).with_args(args).from(Source::System);
    if name != "app.quit" {
        invocation = invocation.in_window(window.to_string());
    }
    if name.starts_with("block.") {
        invocation = invocation.on_block(shown.id().to_string());
    }
    if let Err(err) = api::run(invocation, cx) {
        log::info!("media keys: {name}: {err}");
    }
}

/// The command that does what the system asks for, with its arguments, for
/// a block `position` seconds in; none for a number that is none.
fn run_for(ask: Ask, position: f64) -> Option<(&'static str, Value)> {
    if let Ask::SeekTo(number)
    | Ask::SeekBy(number)
    | Ask::SetVolume(number)
    | Ask::SetSpeed(number) = ask
        && !number.is_finite()
    {
        return None;
    }
    let plain = |name| Some((name, Value::Null));
    let with = |name, key: &str, number: f64| Some((name, json!({ key: number })));
    match ask {
        Ask::PlayPause => plain("block.playback.play_pause"),
        Ask::Play => plain("block.playback.play"),
        Ask::Pause => plain("block.playback.pause"),
        Ask::Next => plain("block.playback.next_file"),
        Ask::Previous => plain("block.playback.previous_file"),
        Ask::SeekTo(time) => with("block.playback.seek", "time", time.max(0.0)),
        Ask::SeekBy(by) => with("block.playback.seek", "time", (position + by).max(0.0)),
        Ask::SetVolume(volume) => with(
            "block.audio.set_volume",
            "volume",
            volume.clamp(0.0, f64::from(MAX_VOLUME)) * 100.0,
        ),
        Ask::SetSpeed(speed) if speed <= 0.0 => plain("block.playback.pause"),
        Ask::SetSpeed(speed) => with(
            "block.playback.set_speed",
            "speed",
            speed.clamp(MIN_SPEED, MAX_SPEED),
        ),
        Ask::Raise => plain("window.focus"),
        Ask::Quit => plain("app.quit"),
    }
}

/// Now Playing and the remote commands of the MediaPlayer framework.
#[cfg(target_os = "macos")]
#[path = "media_session+macos.rs"]
mod platform;

/// MPRIS, over D-Bus.
#[cfg(target_os = "linux")]
#[path = "media_session+linux.rs"]
mod platform;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use futures::channel::mpsc::UnboundedSender;
    use gpui::{App, Task};

    use super::{Ask, Controls, Showing};

    /// This system has no media controls that Plays supports.
    struct Nowhere;

    impl Controls for Nowhere {
        fn show(&mut self, _showing: Option<&Showing>) {}

        fn close(self: Box<Self>) -> Task<()> {
            Task::ready(())
        }
    }

    /// Returns media controls that show nothing.
    pub fn controls(_asks: UnboundedSender<Ask>, _cx: &App) -> Box<dyn Controls> {
        Box::new(Nowhere)
    }
}

#[cfg(test)]
#[path = "tests/media_session.rs"]
mod tests;
