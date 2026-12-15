//! Dolby Vision profile 7's two layers composed before the video is
//! encoded, as the player composes them (the `enhancement` crate): the
//! enhancement layer's packets held as they're read, from a track of its
//! own or out of the video's, and decoded once the base layer's frames
//! come for them from their own decoder's thread, each frame composed with
//! its own.

use std::collections::VecDeque;
use std::thread;

use enhancement::{Composing, Found, Layers, Stream};
use ffmpeg::format::context::Input;
use ffmpeg::{Packet, Rational, codec, frame};
use ffmpeg_next as ffmpeg;

use crate::job::EPSILON;

/// Frames of the base layer that wait for their enhancement layer at most,
/// past which the oldest goes as it is.
const MOST_WAITING: usize = 16;

pub(super) struct Composed {
    layers: Layers,
    composing: Composing,
    /// The time base of the enhancement layer's own track, where it has
    /// one, which its packets are moved out of into the base layer's.
    layer_time_base: Option<Rational>,
    time_base: Rational,
    /// The base layer's frames, in order, waiting for theirs.
    waiting: VecDeque<frame::Video>,
    /// A frame failed to compose, which is said once.
    failed: bool,
}

impl Composed {
    /// The composing of `input`'s video `stream`, whose frames come at
    /// `frame_rate` (25 a second where it's none), where its enhancement
    /// layer can be decoded.
    pub(super) fn of(input: &Input, stream: usize, frame_rate: Option<Rational>) -> Option<Self> {
        let frame_duration = frame_rate
            .filter(|rate| rate.numerator() > 0 && rate.denominator() > 0)
            .map_or(1.0 / 25.0, |rate| f64::from(rate.invert()));
        let streams: Vec<(usize, codec::Parameters, Rational)> = input
            .streams()
            .map(|s| (s.index(), s.parameters(), s.time_base()))
            .collect();
        let views: Vec<Stream> = streams
            .iter()
            .map(|(index, parameters, time_base)| Stream {
                index: *index,
                parameters,
                time_base: *time_base,
            })
            .collect();
        let base = *views.iter().find(|view| view.index == stream)?;
        // Most often a quarter of the base layer: as many threads as one
        // HD video takes.
        let threads = thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 6));
        let layers = Layers::of(base, frame_duration, &views, threads)?;
        let layer_time_base = layers
            .stream
            .and_then(|index| views.iter().find(|view| view.index == index))
            .map(|view| view.time_base);
        Some(Self {
            layers,
            composing: Composing::default(),
            layer_time_base,
            time_base: base.time_base,
            waiting: VecDeque::new(),
            failed: false,
        })
    }

    /// Keep what `packet`, of the stream `index`, has of the enhancement
    /// layer of the video `video`.
    pub(super) fn read(&mut self, packet: &Packet, index: usize, video: usize) {
        match self.layers.stream {
            Some(layer) if layer == index => {
                let mut packet = packet.clone();
                if let Some(from) = self.layer_time_base {
                    packet.rescale_ts(from, self.time_base);
                }
                self.layers.hold(&packet);
            }
            None if index == video => self.layers.hold(packet),
            _ => {}
        }
    }

    /// The frames of `decoded`, the base layer's in order, that are ready:
    /// each composed with its enhancement layer, or as it is where that's
    /// missing, or the frame shows before `from` seconds and is never
    /// encoded. With `end`, every frame waiting.
    pub(super) fn compose(
        &mut self,
        decoded: Vec<frame::Video>,
        end: bool,
        from: f64,
    ) -> Vec<frame::Video> {
        self.waiting.extend(decoded);
        if end {
            self.layers.finish();
        }
        let mut ready = Vec::new();
        while let Some(base) = self.waiting.front() {
            let Some(time) = base.timestamp().or(base.pts()) else {
                ready.extend(self.waiting.pop_front());
                continue;
            };
            let layer = match self.layers.take(time) {
                Found::Frame(layer) => Some(layer),
                Found::Later if self.waiting.len() <= MOST_WAITING => break,
                Found::Later | Found::Missing => None,
            };
            let Some(base) = self.waiting.pop_front() else {
                break;
            };
            let shown = time as f64 * f64::from(self.time_base);
            ready.push(match layer {
                Some(layer) if shown >= from - EPSILON => self.composed(base, &layer),
                _ => base,
            });
        }
        ready
    }

    /// `base` composed with `layer`, else as it is, which is said once.
    fn composed(&mut self, base: frame::Video, layer: &frame::Video) -> frame::Video {
        // The RPU comes with the base layer in one track, with the
        // enhancement layer in two.
        let composer = match self.composing.of(&base) {
            Some(composer) => composer,
            None => match self.composing.of(layer) {
                Some(composer) => composer,
                None => return base,
            },
        };
        let mut out = frame::Video::empty();
        match composer.compose(&base, layer, &mut out) {
            Ok(()) => out,
            Err(err) => {
                if !std::mem::replace(&mut self.failed, true) {
                    log::warn!("Dolby Vision's base layer alone: {err:#}");
                }
                base
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/composed.rs"]
mod tests;
