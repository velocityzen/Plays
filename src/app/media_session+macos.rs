//! Now Playing on macOS, and the commands that it sends: from the media keys,
//! from headphones, and from its own buttons.
//!
//! Control Center, the menu bar and the lock screen show Now Playing. macOS
//! decides which app it shows and which app gets the media keys. In general,
//! this is the app that started to play last.

use std::ptr::NonNull;

use airplay::Artwork;
use block2::RcBlock;
use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Task};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread as _, Message};
use objc2_app_kit::NSImage;
use objc2_foundation::{NSData, NSDictionary, NSNumber, NSString};
use objc2_media_player::{
    MPChangePlaybackPositionCommandEvent, MPMediaItemArtwork, MPMediaItemPropertyAlbumTitle,
    MPMediaItemPropertyArtist, MPMediaItemPropertyArtwork, MPMediaItemPropertyPlaybackDuration,
    MPMediaItemPropertyTitle, MPNowPlayingInfoCenter, MPNowPlayingInfoMediaType,
    MPNowPlayingInfoPropertyDefaultPlaybackRate, MPNowPlayingInfoPropertyElapsedPlaybackTime,
    MPNowPlayingInfoPropertyIsLiveStream, MPNowPlayingInfoPropertyMediaType,
    MPNowPlayingInfoPropertyPlaybackRate, MPNowPlayingPlaybackState, MPRemoteCommand,
    MPRemoteCommandCenter, MPRemoteCommandEvent, MPRemoteCommandHandlerStatus,
};
use std::time::Instant;

use super::{Ask, Controls, Kind, Showing};

/// Now Playing, from the first media that it shows on: an app that answers
/// the media keys before it plays anything can take them from another.
struct NowPlaying {
    asks: UnboundedSender<Ask>,
    remote: Option<Remote>,
    /// The cover shown now, as macOS takes it.
    cover: Option<(Artwork, Retained<MPMediaItemArtwork>)>,
}

/// Returns Now Playing, which shows nothing yet. It sends its commands to
/// `asks`.
pub fn controls(asks: UnboundedSender<Ask>, _cx: &App) -> Box<dyn Controls> {
    Box::new(NowPlaying {
        asks,
        remote: None,
        cover: None,
    })
}

impl Controls for NowPlaying {
    fn show(&mut self, showing: Option<&Showing>) {
        // SAFETY: the center is the app's one, there as long as it runs.
        let center = unsafe { MPNowPlayingInfoCenter::defaultCenter() };
        let Some(showing) = showing else {
            self.cover = None;
            if let Some(remote) = &self.remote {
                remote.allow(None);
            }
            // SAFETY: no info says that nothing plays.
            unsafe {
                center.setNowPlayingInfo(None);
                center.setPlaybackState(MPNowPlayingPlaybackState::Stopped);
            }
            return;
        };
        let info = info(showing, self.cover_of(showing).as_deref(), Instant::now());
        // SAFETY: each value of `info` has the type that its key asks for.
        unsafe {
            center.setNowPlayingInfo(Some(&info));
            center.setPlaybackState(match showing.now.playing {
                true => MPNowPlayingPlaybackState::Playing,
                false => MPNowPlayingPlaybackState::Paused,
            });
        }
        self.remote
            .get_or_insert_with(|| Remote::new(&self.asks))
            .allow(Some(showing));
    }

    fn close(mut self: Box<Self>) -> Task<()> {
        if self.remote.is_some() {
            self.show(None);
        }
        Task::ready(())
    }
}

impl NowPlaying {
    /// The cover of `showing` as macOS takes it, made once for each cover.
    fn cover_of(&mut self, showing: &Showing) -> Option<Retained<MPMediaItemArtwork>> {
        let artwork = showing.now.artwork.as_ref()?;
        match &self.cover {
            Some((made_of, cover)) if made_of == artwork => Some(cover.clone()),
            _ => {
                let made = cover(artwork)?;
                self.cover = Some((artwork.clone(), made.clone()));
                Some(made)
            }
        }
    }
}

/// `artwork` as macOS takes a cover, or none if AppKit can't read it.
fn cover(artwork: &Artwork) -> Option<Retained<MPMediaItemArtwork>> {
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&artwork.bytes))?;
    let size = image.size();
    // A broken file can come to an image all the same, of no size.
    if size.width <= 0.0 || size.height <= 0.0 {
        return None;
    }
    let draw = RcBlock::new(move |_size| NonNull::from(&*image));
    // SAFETY: the block hands out the image it holds, so the pointer is good
    // as long as the block, which the artwork keeps. macOS calls it on any
    // thread, and nothing changes the image after this.
    Some(unsafe {
        MPMediaItemArtwork::initWithBoundsSize_requestHandler(
            MPMediaItemArtwork::alloc(),
            size,
            &draw,
        )
    })
}

/// What Now Playing shows of `showing` at the time `now`, with `cover`.
fn info(
    showing: &Showing,
    cover: Option<&MPMediaItemArtwork>,
    now: Instant,
) -> Retained<NSDictionary<NSString, AnyObject>> {
    let mut entries: Vec<(&NSString, Retained<AnyObject>)> = Vec::new();
    let mut put = |key: &'static NSString, value: Retained<AnyObject>| entries.push((key, value));
    let playing = &showing.now;
    // SAFETY: the keys are constants of the framework, there as long as the
    // process.
    unsafe {
        put(MPMediaItemPropertyTitle, text(&playing.title));
        if let Some(artist) = &playing.artist {
            put(MPMediaItemPropertyArtist, text(artist));
        }
        if let Some(album) = &playing.album {
            put(MPMediaItemPropertyAlbumTitle, text(album));
        }
        if let Some(cover) = cover {
            put(MPMediaItemPropertyArtwork, any(cover.retain()));
        }
        let kind = match showing.kind {
            Kind::Sound => MPNowPlayingInfoMediaType::Audio,
            Kind::Video => MPNowPlayingInfoMediaType::Video,
        };
        put(
            MPNowPlayingInfoPropertyMediaType,
            any(NSNumber::new_usize(kind.0)),
        );
        put(
            MPNowPlayingInfoPropertyIsLiveStream,
            any(NSNumber::new_bool(showing.live)),
        );
        put(
            MPNowPlayingInfoPropertyDefaultPlaybackRate,
            number(showing.speed),
        );
        let rate = match playing.playing {
            true => showing.speed,
            false => 0.0,
        };
        put(MPNowPlayingInfoPropertyPlaybackRate, number(rate));
        if let Some(progress) = &playing.progress {
            put(
                MPNowPlayingInfoPropertyElapsedPlaybackTime,
                number(progress.position_at(now)),
            );
            put(
                MPMediaItemPropertyPlaybackDuration,
                number(progress.duration),
            );
        }
    }
    let (keys, values): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
    NSDictionary::from_retained_objects(&keys, &values)
}

fn text(text: &str) -> Retained<AnyObject> {
    any(NSString::from_str(text))
}

fn number(number: f64) -> Retained<AnyObject> {
    any(NSNumber::new_f64(number))
}

/// `object`, as a dictionary of anything holds it.
fn any<T: Message>(object: Retained<T>) -> Retained<AnyObject> {
    // SAFETY: each Objective-C object is one, and this drops only what's
    // known of its class.
    unsafe { Retained::cast_unchecked(object) }
}

/// The commands that Plays answers.
struct Remote(Retained<MPRemoteCommandCenter>);

impl Remote {
    /// Sends each command to `asks`, from now on.
    fn new(asks: &UnboundedSender<Ask>) -> Self {
        // SAFETY: the center and its commands are the app's own, there as
        // long as it runs.
        let center = unsafe { MPRemoteCommandCenter::sharedCommandCenter() };
        // SAFETY: as above.
        let commands = unsafe {
            [
                (center.togglePlayPauseCommand(), Ask::PlayPause),
                (center.playCommand(), Ask::Play),
                (center.pauseCommand(), Ask::Pause),
                (center.stopCommand(), Ask::Pause),
                (center.nextTrackCommand(), Ask::Next),
                (center.previousTrackCommand(), Ask::Previous),
            ]
        };
        for (command, ask) in commands {
            answer(&command, asks, move |_| Some(ask));
        }
        // SAFETY: as above.
        let position = unsafe { center.changePlaybackPositionCommand() };
        answer(&position, asks, |event| {
            let event = event.downcast_ref::<MPChangePlaybackPositionCommandEvent>()?;
            // SAFETY: it only reads the event.
            Some(Ask::SeekTo(unsafe { event.positionTime() }))
        });
        Self(center)
    }

    /// Lets the system send the commands that `showing` can carry out. For
    /// nothing shown, there are none.
    fn allow(&self, showing: Option<&Showing>) {
        let shows = showing.is_some();
        let beside = showing.map(|showing| showing.beside).unwrap_or_default();
        let seeks = showing.is_some_and(|showing| showing.now.progress.is_some());
        let center = &self.0;
        // SAFETY: the commands are the app's own, there as long as it runs.
        unsafe {
            center.togglePlayPauseCommand().setEnabled(shows);
            center.playCommand().setEnabled(shows);
            center.pauseCommand().setEnabled(shows);
            center.stopCommand().setEnabled(shows);
            center.nextTrackCommand().setEnabled(beside.next);
            center.previousTrackCommand().setEnabled(beside.previous);
            center.changePlaybackPositionCommand().setEnabled(seeks);
        }
    }
}

/// Have `command` send what `ask` makes of it to `asks`.
fn answer(
    command: &MPRemoteCommand,
    asks: &UnboundedSender<Ask>,
    ask: impl Fn(&MPRemoteCommandEvent) -> Option<Ask> + 'static,
) {
    let asks = asks.clone();
    let handler = RcBlock::new(move |event: NonNull<MPRemoteCommandEvent>| {
        // SAFETY: macOS hands in the event, there through the call.
        let event = unsafe { event.as_ref() };
        match ask(event) {
            Some(ask) if asks.unbounded_send(ask).is_ok() => MPRemoteCommandHandlerStatus::Success,
            _ => MPRemoteCommandHandlerStatus::CommandFailed,
        }
    });
    // SAFETY: the block holds only the channel, which any thread can send
    // to. The command keeps it as long as the app runs.
    unsafe { command.addTargetWithHandler(&handler) };
}

#[cfg(test)]
#[path = "tests/media_session+macos.rs"]
mod tests;
