//! The measuring of how loud the files of a block are, in the background.
//!
//! A block that plays every file at the same loudness needs to know it for the
//! file that plays, and for the next one, which is opened ahead. The tags of
//! many files state it. Only the others are measured here, once.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{AppContext as _, Context};

use super::{Block, sync};
use media::loudness::{self, Measured};
use media::{Player, Source};

/// The sound of a player whose loudness isn't known.
#[derive(Clone, PartialEq, Debug)]
struct Unmeasured {
    source: Source,
    /// The track that plays, and the file and stream it's of.
    track: usize,
    path: PathBuf,
    stream: usize,
}

impl Unmeasured {
    /// What to measure for `player`, if it needs to know it.
    fn of(player: &Player) -> Option<Self> {
        if !player.effects().same_loudness {
            return None;
        }
        let info = player.info()?;
        // Read whole, a stream would take as long as it plays.
        let Source::File(file) = player.source() else {
            return None;
        };
        if info.loudness().is_some() {
            return None;
        }
        let track = info.audio_track?;
        let (path, stream, _) = sync::stream_of(file, &info, track)?;
        Some(Self {
            source: player.source().clone(),
            track,
            path,
            stream,
        })
    }
}

/// A sound that is measured, or was, with nothing found. The work stops when
/// this value is dropped.
pub(super) struct Measuring {
    of: Unmeasured,
    stop: Arc<AtomicBool>,
}

impl Drop for Measuring {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Block {
    /// Measure the loudness of the file that plays, and of the one opened
    /// ahead, where they need it and don't know it; or stop, where they no
    /// longer do. What another Plays says it is isn't measured.
    pub(super) fn follow_loudness(&mut self, cx: &mut Context<Self>) {
        let player = self.playback.local();
        if player.is_known()
            && let Some(sent) = self.sent_loudness.take()
        {
            let source = player.source().clone();
            self.playback.set_measured(&source, sent);
        }
        let ahead = self.playback.next().map(|(_, player, _)| player);
        let wanted: Vec<Unmeasured> = [Some(self.playback.local()), ahead]
            .into_iter()
            .flatten()
            .filter_map(Unmeasured::of)
            .collect();
        self.measuring.retain(|known| wanted.contains(&known.of));
        for of in wanted {
            if self.measuring.iter().all(|known| known.of != of) {
                self.measure(of, cx);
            }
        }
    }

    fn measure(&mut self, of: Unmeasured, cx: &mut Context<Self>) {
        let stop = Arc::new(AtomicBool::new(false));
        self.measuring.push(Measuring {
            of: of.clone(),
            stop: stop.clone(),
        });
        let (path, stream) = (of.path.clone(), of.stream);
        let measured = {
            let stop = stop.clone();
            cx.background_spawn(async move { loudness::measure(&path, stream, &stop) })
        };
        cx.spawn(async move |this, cx| {
            let measured = measured.await;
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let loudness = match measured {
                Ok(Some(loudness)) => loudness,
                Ok(None) => return log::debug!("{} is silent", of.source),
                Err(err) => return log::warn!("{}: can't measure its sound: {err:#}", of.source),
            };
            // Closed meanwhile, there's no one to tell.
            let _ = this.update(cx, |block, cx| {
                let track = of.track;
                block.now_measured(&of.source, Measured { track, loudness }, cx);
            });
        })
        .detach();
    }

    /// `source` was `measured`: the device it casts to is told too.
    pub(super) fn now_measured(
        &mut self,
        source: &Source,
        measured: Measured,
        cx: &mut Context<Self>,
    ) {
        self.playback.set_measured(source, measured);
        if self.playback.local().source() == source {
            self.send_cast_effects(cx);
        }
        if self.playback.next_source() == Some(source) {
            self.playback.give_next_again();
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "tests/loudness.rs"]
pub(super) mod tests;
