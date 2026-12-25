//! Whether a video's enhancement layer is worth composing, from its first
//! picture: what a cast is planned by, before any of it is sent.

use ffmpeg::format::context::Input;
use ffmpeg::{Packet, Rational, frame};
use ffmpeg_next as ffmpeg;

use decoders::Opening;

use crate::{Composer, Found, Layers};

/// Packets read at most for the first picture of both layers.
const MOST_READ: usize = 256;

/// Whether the enhancement layer of `input`'s video `stream` adds to its
/// base layer, as the RPU of its first picture says (`Composer::adds`): a
/// full enhancement layer (FEL) does, a minimal one (MEL) adds nothing.
/// False where it has no enhancement layer, one that isn't there after
/// all, or one this doesn't compose. Reads `input` from its start where
/// the video has an enhancement layer, and goes back there.
pub fn adds_to(input: &mut Input, stream: usize) -> bool {
    let Some((base, layer)) = first_pictures(input, stream) else {
        return false;
    };
    // The RPU comes with the base layer in one track, with the
    // enhancement layer in two.
    Composer::of(&base)
        .or_else(|| Composer::of(&layer))
        .is_some_and(|composer| composer.adds())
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
    for _ in 0..MOST_READ {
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
