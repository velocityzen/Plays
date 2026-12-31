//! The stream that a clip is a part of, as the clip reads it.
//!
//! The media crate knows who still has the packets of a stream, and the stream
//! server makes the clip. This module gives the one to the other.

use ffmpeg_next::Packet;
use ffmpeg_safe::StreamSetup;
use media::Player;
use media::decoder::{Part, PartSource, unlisted_file};
use stream_server::{ClipSource, ClipStream, StreamPackets};

/// The stream that `player` plays, to read a part of it again, and the time on
/// its timeline at which the player's position 0 is. Or why there's none.
pub(super) fn stream(player: &Player) -> Result<(ClipSource, f64), String> {
    let part = player.part_source().ok_or_else(|| {
        let why = if player.info().is_none() {
            "Not open yet"
        } else {
            "This live stream isn't recorded, so no part of it can be saved"
        };
        why.to_owned()
    })?;
    let start = part.start();
    Ok((clip_stream(part).into(), start))
}

fn clip_stream(source: PartSource) -> ClipStream {
    ClipStream::new(unlisted_file, move |stopped| {
        match source.open(move || stopped()) {
            Ok(part) => Ok(Box::new(Again(part))),
            // The whole of it has an address too, which can be long.
            Err(err) => Err(format!(
                "the stream didn't open a second time: {}",
                err.root_cause()
            )),
        }
    })
}

/// A stream that is open again.
struct Again(Part);

impl StreamPackets for Again {
    fn streams(&self) -> Vec<StreamSetup> {
        self.0.streams().to_vec()
    }

    fn video(&self) -> Option<usize> {
        self.0.video()
    }

    fn seek(&mut self, early: f64, from: f64) -> Result<(), String> {
        self.0.seek(early, from).map_err(|err| format!("{err:#}"))
    }

    fn read(&mut self) -> Result<Option<Packet>, String> {
        self.0.read().map_err(|err| format!("{err:#}"))
    }
}

#[cfg(test)]
#[path = "tests/clip_stream.rs"]
mod tests;
