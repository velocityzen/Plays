//! Playing a block in Picture in Picture (`crate::pip`). The window it came
//! from may not be drawing (gpui stops while it is covered or minimized),
//! so a pump of its own moves the player along and hands over each frame as
//! it is due, with the subtitles showing laid out for it; and what the
//! Picture in Picture window's buttons ask for comes back here.

use std::iter;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use futures::future::{self, Either};
use gpui::{Bounds, Context, Point, Task, Window};
use serde_json::{Value, json};
use subtitles::render::Places;
use subtitles::{CueContent, Showing};

use super::block::PictureInPicture;
use super::block_view::{BlockView, BlockViewEvent};
use crate::media::Picture;
use crate::media::framing::Framing;
use crate::pip::{self, Pip, PipEvent, Playback, Subtitles};
use crate::settings::{Settings, SubtitleStyle};
use crate::time::Seconds;
use crate::ui;
use crate::ui::theme::Theme;

/// The least the pump waits for the next frame, due or not.
const PUMP_LEAST: Duration = Duration::from_millis(2);
/// How often it looks while playing with no frame decoded yet.
const PUMP_WAITING: Duration = Duration::from_millis(10);
/// How long it waits, at most, with no frame to come: paused, or with no
/// picture that moves. Enough to keep the window's place and its buttons
/// up to date; what its buttons ask for wakes it at once.
const PUMP_IDLE: Duration = Duration::from_millis(100);
/// How long AVKit gets to be ready to open the window.
const START_WITHIN: Duration = Duration::from_secs(3);

/// A block in Picture in Picture, from asking for it until it closes.
pub(super) struct PipSession {
    pip: Pip,
    /// Its window is open; the block only says where the video is.
    pub(super) started: bool,
    asked_at: Instant,
    /// What the subtitles handed over were laid out for.
    laid_out: Option<Layout>,
    /// Where their lines that collide went.
    places: Places,
    _pump: Task<()>,
}

/// The cues showing, how they look, and the frames they go on: how big
/// they are decoded, how the block frames them, and their size.
struct Layout {
    /// Held, so none is let go of while laid out and another made where it
    /// was taken for it.
    cues: Showing,
    style: SubtitleStyle,
    picture: (u32, u32),
    framing: Framing,
    size: (u32, u32),
}

impl BlockView {
    /// Whether the video is in the Picture in Picture window.
    pub fn in_picture_in_picture(&self) -> bool {
        self.pip.as_ref().is_some_and(|session| session.started)
    }

    /// Open Picture in Picture for its block, as the block asked
    /// (`BlockEvent::PictureInPicture`), unless it's open or opening.
    /// Where it can't, the block says so.
    pub(super) fn open_picture_in_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pip.is_some() {
            return;
        }
        let live = self.block.read(cx).player().is_live();
        let bounds = self
            .picture_bounds
            .get()
            .unwrap_or_else(|| Bounds::new(Point::default(), window.viewport_size()));
        let (events, mut received) = unbounded();
        let pip = match Pip::new(window, bounds, live, events) {
            Ok(pip) => pip,
            Err(err) => {
                log::warn!("Picture in Picture: {err:#}");
                self.failed_to_open(COULD_NOT_OPEN.into(), cx);
                return;
            }
        };
        let pump = cx.spawn_in(window, async move |this, cx| {
            let mut wait = PUMP_LEAST;
            loop {
                let timer = cx.background_executor().timer(wait);
                // A button pressed in its window is seen to at once.
                let pressed = match future::select(timer, received.next()).await {
                    Either::Left(_) => None,
                    Either::Right((Some(event), _)) => Some(event),
                    Either::Right((None, _)) => break,
                };
                let next = this.update_in(cx, |this, window, cx| {
                    let more = iter::from_fn(|| received.try_recv().ok());
                    for event in pressed.into_iter().chain(more) {
                        this.on_pip_event(event, window, cx);
                    }
                    this.pump_pip(window, cx)
                });
                match next {
                    Ok(Some(next)) => wait = next,
                    _ => break,
                }
            }
        });
        self.pip = Some(PipSession {
            pip,
            started: false,
            asked_at: ui::now(cx),
            laid_out: None,
            places: Places::default(),
            _pump: pump,
        });
        self.tell_picture_in_picture(cx);
        self.pump_pip(window, cx);
    }

    /// Picture in Picture couldn't open, as its block says: `why`.
    fn failed_to_open(&mut self, why: String, cx: &mut Context<Self>) {
        self.close_picture_in_picture(cx);
        self.block.update(cx, |block, cx| {
            block.set_picture_in_picture(PictureInPicture::Closed, cx);
            block.note(why, cx);
        });
    }

    /// Move the player along, hand over the frame due now, and keep the
    /// window's buttons up to date. How long to wait before the next time,
    /// if there is one.
    fn pump_pip(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Duration> {
        self.pip.as_ref()?;
        self.background_tick(cx);
        let block = self.block.read(cx);
        let player = block.player();
        let (frame, cues, framing) = (player.frame(), player.subtitles(), block.framing());
        let live = player.is_live();
        // Where it plays, here or on the device its sound is cast to.
        let playing = block.is_playing();
        let playback = Playback {
            playing,
            position: block.position(),
            duration: block.duration().filter(|_| !live),
        };
        let wait = pump_wait(playing, player.has_video(), player.until_next_frame());
        self.show_cues(cues);
        let session = self.pip.as_mut()?;
        if session.started {
            session.pip.follow_window();
        }
        // Shown as the block shows it: turned, cropped and shaped.
        let shown = frame.as_ref().zip(framing);
        if let Some((frame, framing)) = &shown {
            self.lay_out_subtitles(frame, framing, window, cx);
        }
        let session = self.pip.as_mut()?;
        if let Some((frame, framing)) = &shown {
            session.pip.show(frame, framing);
        }
        session.pip.update(playback);
        if !session.pip.start_when_possible()
            && ui::now(cx).saturating_duration_since(session.asked_at) > START_WITHIN
        {
            let (shown, system) = (session.pip.has_shown(), pip::system());
            log::warn!(
                "Picture in Picture never became possible on {system}, a frame shown: {shown}"
            );
            self.failed_to_open(never_ready(shown, &system), cx);
            return None;
        }
        Some(wait)
    }

    /// Hand the subtitles showing over, laid out for frames like `frame`
    /// framed so, when they or what they go on change.
    fn lay_out_subtitles(
        &mut self,
        frame: &Picture,
        framing: &Framing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &self.pip else {
            return;
        };
        let picture = frame.size();
        let shown = if framing.orientation().sideways() {
            (picture.1, picture.0)
        } else {
            picture
        };
        let style = &cx.global::<Settings>().subtitles;
        let size = session.pip.subtitle_size(shown, framing);
        // Looked at as it is, made anew only when something changed; its
        // lines keep their places while only what shows does.
        let fits = session.laid_out.as_ref().is_some_and(|laid| {
            laid.picture == picture
                && laid.framing == *framing
                && laid.size == size
                && laid.style == *style
        });
        let shows = session
            .laid_out
            .as_ref()
            .is_some_and(|laid| same_cues(&laid.cues, &self.cues));
        if fits && shows {
            return;
        }
        let mut places = match self.pip.as_mut() {
            Some(session) if fits => std::mem::take(&mut session.places),
            _ => Places::default(),
        };
        let layout = Layout {
            cues: self.cues.clone(),
            style: style.clone(),
            picture,
            framing: *framing,
            size,
        };
        let font = Theme::get(window, cx).font;
        let fonts = cx.text_system().clone();
        let Some(session) = &mut self.pip else {
            return;
        };
        // Its lines that collide go where `places` had them if they still
        // can be.
        let subtitles = (!layout.cues.is_empty()).then(|| Subtitles {
            size,
            cues: &layout.cues,
            style: &layout.style,
            font: &font,
            framing: &layout.framing,
            places: &mut places,
            text_system: window.text_system(),
            fonts,
        });
        session.pip.set_subtitles(subtitles);
        session.laid_out = Some(layout);
        session.places = places;
    }

    pub(crate) fn on_pip_event(
        &mut self,
        event: PipEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        log::debug!("Picture in Picture: {event:?}");
        match event {
            // Its buttons run the block's commands as its own do, driving
            // a cast with it.
            PipEvent::SetPlaying(true) => self.send("block.playback.play", Value::Null, cx),
            PipEvent::SetPlaying(false) => self.send("block.playback.pause", Value::Null, cx),
            // As far as its button says, from where the block is: it shows
            // them for a file, which has an end, never a live stream.
            PipEvent::Skip(Seconds(seconds)) => {
                let time = (self.block.read(cx).position() + seconds).max(0.);
                self.send("block.playback.seek", json!({ "time": time }), cx);
            }
            PipEvent::Started => {
                if let Some(session) = &mut self.pip {
                    session.started = true;
                    session.pip.set_layer_visible(false);
                }
                self.tell_picture_in_picture(cx);
            }
            PipEvent::Stopped => {
                let shown = self.pip.as_ref().is_some_and(|session| session.started);
                self.close_picture_in_picture(cx);
                // Closed from its own window while this one is full screen:
                // the video plays on here, in a Space of its own, out of
                // sight, so go back to it.
                if shown && window.is_fullscreen() {
                    bring_back(window, cx);
                }
            }
            PipEvent::Failed(why) => {
                log::warn!("Picture in Picture couldn't start: {why}");
                self.failed_to_open(COULD_NOT_OPEN.into(), cx);
            }
            PipEvent::Restore => bring_back(window, cx),
        }
        cx.notify();
    }
}

/// What a block says where Picture in Picture didn't open.
const COULD_NOT_OPEN: &str = "Picture in Picture couldn't open";

/// What a block says where AVKit never got ready to open the window on
/// `system`: with a frame in the layer, as it wants, the system can't show
/// what Plays decodes itself there (`pip::supported`).
fn never_ready(shown: bool, system: &str) -> String {
    if shown {
        format!("{system} can't show Plays' video in Picture in Picture")
    } else {
        COULD_NOT_OPEN.into()
    }
}

/// How long the pump waits before looking again: until the next frame is
/// due while one is, a little while one is being decoded, and long while
/// paused or with no picture that moves (a song's cover).
fn pump_wait(playing: bool, moving_picture: bool, next_frame: Option<Duration>) -> Duration {
    match (playing && moving_picture, next_frame) {
        (false, _) => PUMP_IDLE,
        (true, Some(due)) => due.clamp(PUMP_LEAST, PUMP_IDLE),
        (true, None) => PUMP_WAITING,
    }
}

/// Bring the block's window forward, and with it its Space when it is full
/// screen in one. Plays is often not the app in front then, as Picture in
/// Picture floats over every app and Space, and a window of an app behind
/// can't come forward alone: the app comes first.
fn bring_back(window: &mut Window, cx: &mut Context<BlockView>) {
    cx.activate(true);
    window.activate_window();
    cx.emit(BlockViewEvent::Activate);
}

/// Whether `laid` are the cues `showing`, each the very one.
fn same_cues(laid: &[Arc<CueContent>], showing: &[Arc<CueContent>]) -> bool {
    laid.len() == showing.len() && laid.iter().zip(showing).all(|(a, b)| Arc::ptr_eq(a, b))
}

#[cfg(test)]
#[path = "tests/pip.rs"]
mod tests;
