//! Finds out whether the enhancement layer of a video changes the picture.

use ffmpeg::format::context::Input;
use ffmpeg::{Packet, Rational, frame};
use ffmpeg_next as ffmpeg;

use decoders::Opening;

use crate::{Composer, Found, Layers};

/// Packets read at most for the first picture of both layers.
const MAX_READ: usize = 256;

/// Returns `true` if the enhancement layer of a video changes the picture.
///
/// `stream` is the index of the video in `input`. The answer comes from the RPU
/// of the first picture, as in [`Composer::changes_picture`]. The result is
/// `false` if there is no enhancement layer, or if this crate cannot compose
/// it.
///
/// If the video has an enhancement layer, the function reads packets from the
/// start of `input`, and then seeks to the start again.
pub fn changes_picture(input: &mut Input, stream: usize) -> bool {
    let Some((base, layer)) = first_pictures(input, stream) else {
        return false;
    };
    // The RPU comes with the base layer in one track, with the
    // enhancement layer in two.
    Composer::of(&base)
        .or_else(|| Composer::of(&layer))
        .is_some_and(|composer| composer.changes_picture())
}

/// The first picture of `input`'s video `stream`, and of its enhancement
/// layer, each decoded alone.
fn first_pictures(input: &mut Input, stream: usize) -> Option<(frame::Video, frame::Video)> {
    let (mut layers, from) = Layers::of_input(input, stream, 1.0 / 24.0, 1)?;
    let video = input.stream(stream)?;
    let time_base = video.time_base();
    let (mut decoder, _) = decoders::open(
        &video.parameters(),
        Opening {
            hardware: false,
            threads: &|_| 1,
            set_up: &|_| {},
        },
    )
    .ok()?;
    input.seek(0, ..).ok()?;
    let read = read_first(input, stream, &mut decoder, &mut layers, from, time_base);
    let _ = input.seek(0, ..);
    read
}

/// The first picture of the video `stream` of `input`, decoded alone by
/// `decoder`, and of its enhancement layer, from `layers`; the layer's
/// packets moved out of the time base `from` into the video's `time_base`,
/// where it has a track of its own.
fn read_first(
    input: &mut Input,
    stream: usize,
    decoder: &mut ffmpeg::decoder::Video,
    layers: &mut Layers,
    from: Rational,
    time_base: Rational,
) -> Option<(frame::Video, frame::Video)> {
    let mut first: Option<frame::Video> = None;
    let mut packet = Packet::empty();
    for _ in 0..MAX_READ {
        packet.read(input).ok()?;
        let index = packet.stream();
        if index == stream {
            if first.is_none() {
                // Its first picture alone, without waiting for those after.
                decoder.send_packet(&packet).ok()?;
                decoder.send_eof().ok()?;
                let mut picture = frame::Video::empty();
                decoder.receive_frame(&mut picture).ok()?;
                first = Some(picture);
            }
            if layers.stream.is_none() {
                layers.hold(&packet);
            }
        } else if Some(index) == layers.stream {
            packet.rescale_ts(from, time_base);
            layers.hold(&packet);
        }
        let Some(picture) = &first else {
            continue;
        };
        match layers.take(picture.timestamp().or(picture.pts())?) {
            Found::Frame(layer) => return Some((first?, layer)),
            Found::Missing => return None,
            Found::Later => {}
        }
    }
    None
}

#[cfg(test)]
#[path = "tests/probe.rs"]
mod tests;
