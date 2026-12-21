//! Files put in `ignore/`.

use super::tests::{deblocking, deinterlacing, filtered, gpu_here};
use super::*;
use crate::tests::reference::{blockiness, comb, values};
use ffmpeg_next::{codec, media};
use std::path::PathBuf;
use test_skipped::Need;

/// The frames of a sample of broadcast video, interlaced, top field first,
/// MPEG-2 at 1.5 Mbit/s, from `ignore/subtitles`, skipped where they
/// aren't there.
fn broadcast() -> Option<Vec<frame::Video>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ignore/subtitles/scte20.ts");
    if !path.exists() {
        test_skipped::skip(Need::Assets, "ignore/subtitles/scte20.ts isn't there");
        return None;
    }
    let _ = ffmpeg_safe::init();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let stream = input.streams().best(media::Type::Video).unwrap();
    let index = stream.index();
    let mut decoder = codec::context::Context::from_parameters(stream.parameters())
        .unwrap()
        .decoder()
        .video()
        .unwrap();
    let mut frames = Vec::new();
    let mut frame = frame::Video::empty();
    for (stream, packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        let _ = decoder.send_packet(&packet);
        while decoder.receive_frame(&mut frame).is_ok() {
            frames.push(layout::reference(&frame).unwrap());
        }
    }
    let _ = decoder.send_eof();
    while decoder.receive_frame(&mut frame).is_ok() {
        frames.push(layout::reference(&frame).unwrap());
    }
    Some(frames)
}

/// Where broadcast video combs as things move between its fields, the
/// frames made of its fields mostly don't (in this sample, nine in ten
/// pixels don't): still detail, thin lines of captions, combs as it is.
/// Each frame keeps its field's rows as they were.
#[test]
fn broadcast_video_deinterlaced_combs_far_less() {
    if !gpu_here() {
        return;
    }
    let Some(frames) = broadcast() else {
        return;
    };
    assert!(frames.len() > 150);
    assert!(
        frames
            .iter()
            .all(|frame| layout::fields(frame) == Some(true))
    );
    let out = filtered(deinterlacing(Deblock::Off), &frames);
    assert_eq!(out.len(), 2 * frames.len());
    let (mut combed, mut still) = (0usize, 0usize);
    for (at, made) in out.iter().enumerate() {
        let kept = usize::from(made.second);
        let made = &values(&made.frame)[0];
        let frame = &values(&frames[at / 2])[0];
        let before = &values(&frames[(at / 2).saturating_sub(1)])[0];
        let rows = |parity| (0..frame.height).filter(move |y| y % 2 == parity);
        assert!(
            rows(kept).all(|y| made.row(y) == frame.row(y)),
            "its field's rows"
        );
        for y in rows(1 - kept).filter(|&y| y > 0 && y + 1 < frame.height) {
            for x in 0..frame.width as i32 {
                let y = y as i32;
                let moving = (frame.at(x, y, 0) - before.at(x, y, 0)).abs() >= 20;
                if moving && comb(frame, x, y) >= 40 {
                    combed += 1;
                    still += usize::from(comb(made, x, y) >= 40);
                }
            }
        }
    }
    assert!(combed > 300, "the sample combs where it moves: {combed}");
    assert!(still * 5 < combed, "{still} of {combed} still comb");
}

/// Broadcast video deblocked is less blocky, its blocks' edges less of a
/// step than the steps inside them; strongly, more of it is changed than
/// lightly, and yet less than half.
#[test]
fn broadcast_video_deblocked_is_less_blocky() {
    if !gpu_here() {
        return;
    }
    let Some(frames) = broadcast() else {
        return;
    };
    let frames = &frames[..40];
    let blocky = |frames: &mut dyn Iterator<Item = &frame::Video>| {
        let (sum, count) = frames.fold((0.0, 0), |(sum, count), frame| {
            (sum + blockiness(&values(frame)[0]), count + 1)
        });
        sum / f64::from(count)
    };
    let before = blocky(&mut frames.iter());
    assert!(before > 1.1, "the sample is blocky: {before:.3}");
    let changed = |out: &[Filtered]| {
        let (mut changed, mut all) = (0usize, 0usize);
        for (made, frame) in out.iter().zip(frames) {
            let (made, frame) = (&values(&made.frame)[0], &values(frame)[0]);
            changed += (made.data.iter().zip(&frame.data))
                .filter(|(a, b)| a != b)
                .count();
            all += frame.data.len();
        }
        changed as f64 / all as f64
    };
    let light = filtered(deblocking(Deblock::Light), frames);
    let strong = filtered(deblocking(Deblock::Strong), frames);
    for (out, deblock) in [(&light, Deblock::Light), (&strong, Deblock::Strong)] {
        let after = blocky(&mut out.iter().map(|made| &made.frame));
        assert!(
            after < 1.0,
            "{deblock:?}: blockiness {before:.3} to {after:.3}"
        );
    }
    let (light, strong) = (changed(&light), changed(&strong));
    assert!(
        light < strong && strong < 0.5,
        "changed: {light:.3}, {strong:.3}"
    );
}
