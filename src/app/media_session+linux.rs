//! The media controls of Linux desktops, through MPRIS.
//!
//! MPRIS is a D-Bus interface for media players. A player takes a name on the
//! session bus, and the desktop finds it there. The desktop shows the media of
//! the player, and sends it the media keys and the buttons of headphones.
//! Programs such as `playerctl` use the same interface.
//!
//! Plays is on the bus only while a file is open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use airplay::Artwork;
use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use gpui::{App, AppContext as _, Task};
use zbus::fdo::{self, RequestNameFlags};
use zbus::object_server::{InterfaceRef, SignalEmitter};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, Value};
use zbus::{Connection, connection};

use super::{Ask, Controls, Showing, Track};
use crate::files;
use media::tempo::{MAX_SPEED, MIN_SPEED};

/// The object that a media player has on the bus.
const PATH: &str = "/org/mpris/MediaPlayer2";
/// The name of Plays on the bus. A second process of Plays adds its number.
const NAME: &str = "org.mpris.MediaPlayer2.plays";
/// How far apart two positions are at most to be the same, in seconds.
const SAME_WITHIN: f64 = 0.5;
/// The track of a player that has none.
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";

/// The media controls, updated in the background.
struct Mpris {
    changes: UnboundedSender<Option<Showing>>,
    serving: Task<()>,
}

/// Returns the media controls of the desktop, which show nothing yet. They
/// send their commands to `asks`.
///
/// Without a session bus, there are no media controls.
pub fn controls(asks: UnboundedSender<Ask>, cx: &App) -> Box<dyn Controls> {
    let (changes, changed) = mpsc::unbounded();
    let serving = cx.background_spawn(async move {
        let served = async {
            let connection = connection::Builder::session()?;
            let covers = Covers::new(covers_folder());
            serve(connection, covers, changed, asks).await
        };
        if let Err(err) = served.await {
            log::info!("no media controls: {err}");
        }
    });
    Box::new(Mpris { changes, serving })
}

impl Controls for Mpris {
    fn show(&mut self, showing: Option<&Showing>) {
        // Sent to no one where there's no bus.
        let _ = self.changes.unbounded_send(showing.cloned());
    }

    fn close(self: Box<Self>) -> Task<()> {
        // It ends once there are no more changes to come.
        drop(self.changes);
        self.serving
    }
}

/// Serve a media player over `connection`, which shows each of `changes` as
/// it comes, until there are no more.
async fn serve(
    connection: connection::Builder<'_>,
    mut covers: Covers,
    mut changes: UnboundedReceiver<Option<Showing>>,
    asks: UnboundedSender<Ask>,
) -> zbus::Result<()> {
    let root = Root { asks: asks.clone() };
    let player = Player {
        showing: None,
        cover: None,
        asks,
    };
    let connection = connection
        .serve_at(PATH, root)?
        .serve_at(PATH, player)?
        .build()
        .await?;
    let player = connection
        .object_server()
        .interface::<_, Player>(PATH)
        .await?;
    let mut name = None;
    while let Some(mut showing) = changes.next().await {
        // Only the last of those that wait counts.
        while let Ok(later) = changes.try_recv() {
            showing = later;
        }
        let shows = showing.is_some();
        let cover = covers.keep(showing.as_ref().and_then(|now| now.now.artwork.as_ref()));
        change(&player, showing, cover).await?;
        match (shows, &name) {
            (true, None) => name = take_name(&connection).await?,
            (false, Some(taken)) => {
                connection.release_name(taken.as_str()).await?;
                name = None;
            }
            _ => {}
        }
    }
    connection.close().await
}

/// Take a name on the bus: the app's, or, where another process of Plays
/// has it, one with this process's number. None without a bus, as between
/// two processes that talk to each other alone.
async fn take_name(connection: &Connection) -> zbus::Result<Option<String>> {
    if !connection.is_bus() {
        return Ok(None);
    }
    let own = format!("{NAME}.instance{}", std::process::id());
    for name in [NAME, &own] {
        let flags = RequestNameFlags::DoNotQueue.into();
        match connection.request_name_with_flags(name, flags).await {
            Ok(_) => return Ok(Some(name.to_owned())),
            Err(zbus::Error::NameTaken) => {}
            Err(err) => return Err(err),
        }
    }
    Err(zbus::Error::NameTaken)
}

/// Have `player` show `showing` with the picture at `cover`, and tell those
/// who listen what changed.
async fn change(
    player: &InterfaceRef<Player>,
    showing: Option<Showing>,
    cover: Option<String>,
) -> zbus::Result<()> {
    let now = Instant::now();
    let before = {
        let mut player = player.get_mut().await;
        let before = Player {
            showing: player.showing.take(),
            cover: player.cover.take(),
            asks: player.asks.clone(),
        };
        player.showing = showing;
        player.cover = cover;
        before
    };
    let to = player.signal_emitter();
    let player = player.get().await;
    if player.playback_status() != before.playback_status() {
        player.playback_status_changed(to).await?;
    }
    if player.metadata() != before.metadata() {
        player.metadata_changed(to).await?;
    }
    if player.rate() != before.rate() {
        player.rate_changed(to).await?;
    }
    if player.volume() != before.volume() {
        player.volume_changed(to).await?;
    }
    if player.can_go_next() != before.can_go_next() {
        player.can_go_next_changed(to).await?;
    }
    if player.can_go_previous() != before.can_go_previous() {
        player.can_go_previous_changed(to).await?;
    }
    if player.can_play() != before.can_play() {
        player.can_play_changed(to).await?;
        player.can_pause_changed(to).await?;
    }
    if player.can_seek() != before.can_seek() {
        player.can_seek_changed(to).await?;
    }
    if player.jumped_from(&before, now) {
        Player::seeked(to, player.position_at(now)).await?;
    }
    Ok(())
}

/// The media player as an app.
struct Root {
    asks: UnboundedSender<Ask>,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        send(&self.asks, Ask::Raise);
    }

    fn quit(&self) {
        send(&self.asks, Ask::Quit);
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn identity(&self) -> &str {
        "Plays"
    }

    /// The name of the desktop file, without its extension.
    #[zbus(property(emits_changed_signal = "const"))]
    fn desktop_entry(&self) -> &str {
        "plays"
    }

    /// None: files open from the desktop in other ways.
    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

/// What the media player plays.
struct Player {
    showing: Option<Showing>,
    /// Where the picture of its cover is, as a URL.
    cover: Option<String>,
    asks: UnboundedSender<Ask>,
}

impl Player {
    /// Where it is at the time `now`, in microseconds.
    fn position_at(&self, now: Instant) -> i64 {
        let progress = (self.showing.as_ref()).and_then(|showing| showing.now.progress);
        progress.map_or(0, |progress| micros(progress.position_at(now)))
    }

    /// Whether it is somewhere else at the time `now` than `before` is by
    /// then, in the same file: it didn't get there by playing.
    fn jumped_from(&self, before: &Self, now: Instant) -> bool {
        let (Some(showing), Some(shown)) = (&self.showing, &before.showing) else {
            return false;
        };
        let (Some(at), Some(was)) = (showing.now.progress, shown.now.progress) else {
            return false;
        };
        let moved = at.position_at(now) - was.position_at(now);
        showing.track == shown.track && moved.abs() > SAME_WITHIN
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        send(&self.asks, Ask::Next);
    }

    fn previous(&self) {
        send(&self.asks, Ask::Previous);
    }

    fn pause(&self) {
        send(&self.asks, Ask::Pause);
    }

    fn play_pause(&self) {
        send(&self.asks, Ask::PlayPause);
    }

    fn stop(&self) {
        send(&self.asks, Ask::Pause);
    }

    fn play(&self) {
        send(&self.asks, Ask::Play);
    }

    /// Moves by `offset` microseconds.
    fn seek(&self, offset: i64) {
        if self.can_seek() {
            send(&self.asks, Ask::SeekBy(seconds(offset)));
        }
    }

    /// Goes to `position` microseconds in `track`. A track that no longer
    /// plays, or a position outside of it, changes nothing.
    fn set_position(&self, track: OwnedObjectPath, position: i64) {
        let Some(showing) = &self.showing else {
            return;
        };
        let length = showing.now.progress.map(|progress| progress.duration);
        if track.as_ref() != path_of(showing.track)
            || !length.is_some_and(|length| (0..=micros(length)).contains(&position))
        {
            return;
        }
        send(&self.asks, Ask::SeekTo(seconds(position)));
    }

    /// Fails: files open from the desktop in other ways.
    fn open_uri(&self, _uri: &str) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported(
            "Open a file or a URL with the command plays".into(),
        ))
    }

    /// The position changed, and not by playing.
    #[zbus(signal)]
    async fn seeked(to: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match &self.showing {
            None => "Stopped",
            Some(showing) if showing.now.playing => "Playing",
            Some(_) => "Paused",
        }
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        self.showing.as_ref().map_or(1.0, |showing| showing.speed)
    }

    #[zbus(property)]
    fn set_rate(&self, rate: f64) {
        send(&self.asks, Ask::SetSpeed(rate));
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<&str, Value<'_>> {
        let Some(showing) = &self.showing else {
            let none = ObjectPath::from_static_str_unchecked(NO_TRACK);
            return HashMap::from([("mpris:trackid", Value::from(none))]);
        };
        let now = &showing.now;
        let mut metadata = HashMap::from([
            ("mpris:trackid", Value::from(path_of(showing.track))),
            ("xesam:title", Value::from(now.title.as_str())),
        ]);
        if let Some(progress) = &now.progress {
            metadata.insert("mpris:length", Value::from(micros(progress.duration)));
        }
        if let Some(artist) = &now.artist {
            metadata.insert("xesam:artist", Value::from(vec![artist.as_str()]));
        }
        if let Some(album) = &now.album {
            metadata.insert("xesam:album", Value::from(album.as_str()));
        }
        if let Some(cover) = &self.cover {
            metadata.insert("mpris:artUrl", Value::from(cover.as_str()));
        }
        metadata
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.showing.as_ref().map_or(1.0, |showing| showing.volume)
    }

    #[zbus(property)]
    fn set_volume(&self, volume: f64) {
        send(&self.asks, Ask::SetVolume(volume));
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.position_at(Instant::now())
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn minimum_rate(&self) -> f64 {
        MIN_SPEED
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn maximum_rate(&self) -> f64 {
        MAX_SPEED
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        (self.showing.as_ref()).is_some_and(|showing| showing.beside.next)
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        (self.showing.as_ref()).is_some_and(|showing| showing.beside.previous)
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.showing.is_some()
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.showing.is_some()
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        (self.showing.as_ref()).is_some_and(|showing| showing.now.progress.is_some())
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

/// Send `ask`, unless Plays quits already.
fn send(asks: &UnboundedSender<Ask>, ask: Ask) {
    let _ = asks.unbounded_send(ask);
}

/// `seconds` in the microseconds that MPRIS counts in.
fn micros(seconds: f64) -> i64 {
    #[expect(clippy::cast_possible_truncation, reason = "a cast stops at the ends")]
    let micros = (seconds * 1e6).round() as i64;
    micros
}

/// `micros` microseconds in seconds.
fn seconds(micros: i64) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "exact for 285 years")]
    let micros = micros as f64;
    micros / 1e6
}

/// The name of `track` on the bus.
fn path_of(track: Track) -> ObjectPath<'static> {
    let path = format!("/plays/block/{}/file/{}", track.block, track.opening);
    ObjectPath::try_from(path).expect("an id has only letters and digits")
}

/// The folder for the picture of the cover: the one of this session of the
/// user, which goes with it, or else the cache folder.
fn covers_folder() -> Option<PathBuf> {
    dirs::runtime_dir()
        .or_else(dirs::cache_dir)
        .map(|folder| folder.join("plays"))
}

/// The picture of the cover, as a file: the desktop shows a cover by its URL.
struct Covers {
    folder: Option<PathBuf>,
    /// The cover in the file, and the file.
    kept: Option<(Artwork, PathBuf)>,
    /// Counts the files, as a desktop keeps the picture that it read from a
    /// URL before.
    count: u64,
}

impl Covers {
    /// Keeps no cover yet. Later ones go in `folder`.
    fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            kept: None,
            count: 0,
        }
    }

    /// Keep `artwork`, and nothing else, and return its URL.
    fn keep(&mut self, artwork: Option<&Artwork>) -> Option<String> {
        if self.kept.as_ref().map(|(artwork, _)| artwork) != artwork {
            self.let_go();
            self.kept = artwork.and_then(|artwork| Some((artwork.clone(), self.write(artwork)?)));
        }
        let (_, path) = self.kept.as_ref()?;
        url::Url::from_file_path(path).ok().map(String::from)
    }

    /// Write `artwork` to a file of its own.
    fn write(&mut self, artwork: &Artwork) -> Option<PathBuf> {
        self.count += 1;
        let extension = match artwork.kind {
            "image/png" => "png",
            _ => "jpg",
        };
        let name = format!("cover-{}-{}.{extension}", std::process::id(), self.count);
        let path = self.folder.as_ref()?.join(name);
        match files::write_whole(&path, &artwork.bytes) {
            Ok(()) => Some(path),
            Err(err) => {
                log::warn!("can't keep the cover in {}: {err}", path.display());
                None
            }
        }
    }

    /// Remove the file.
    fn let_go(&mut self) {
        if let Some((_, path)) = self.kept.take() {
            remove(&path);
        }
    }
}

impl Drop for Covers {
    fn drop(&mut self) {
        self.let_go();
    }
}

fn remove(path: &Path) {
    if let Err(err) = std::fs::remove_file(path) {
        log::debug!("can't remove {}: {err}", path.display());
    }
}

#[cfg(test)]
#[path = "tests/media_session+linux.rs"]
mod tests;
