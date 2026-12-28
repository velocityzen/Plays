use std::path::PathBuf;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::super::effects::tests::{play, playing};
use super::*;
use crate::progress;
use crate::testing::fixture;
use media::testing::made::media;

/// A tone of two seconds as FLAC, `decibels` below full scale, with `tags`.
pub(in crate::block::block) fn tone(name: &str, decibels: f32, tags: &[&str]) -> PathBuf {
    let level = 10.0f32.powf(-decibels / 20.0);
    let tone = format!("aevalsrc=exprs='{level}*sin(2*PI*1000*t)':s=48000:d=2");
    let mut args = vec!["-f", "lavfi", "-i", &tone, "-ac", "2"];
    for tag in tags {
        args.extend(["-metadata", tag]);
    }
    media(name, &args)
}

fn loudness(block: &Entity<Block>, cx: &VisualTestContext) -> Option<f32> {
    block.read_with(cx, |view, _| view.player().info()?.loudness())
}

/// How many sounds `block` measures, or measured with nothing found, once it
/// had the time to.
fn measuring(block: &Entity<Block>, cx: &mut VisualTestContext) -> usize {
    for _ in 0..3 {
        block.update(cx, |view, cx| view.background_tick(cx));
        cx.run_until_parked();
    }
    block.read_with(cx, |view, _| view.measuring.len())
}

fn same_loudness(block: &Entity<Block>, on: bool, cx: &mut VisualTestContext) {
    block.update(cx, |view, cx| view.turn_same_loudness(|_| on, cx));
}

#[gpui::test]
fn a_file_is_measured_once_its_loudness_matters(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(tone("loud-10.flac", 10.0, &[]), cx);
    assert_eq!(measuring(&block, &mut cx), 0);
    assert_eq!(loudness(&block, &cx), None, "no one asked");

    same_loudness(&block, true, &mut cx);
    assert_eq!(measuring(&block, &mut cx), 0, "done");
    // Stereo made of one channel has it at 3 decibels less in each.
    let found = loudness(&block, &cx).expect("measured");
    assert!((found + 13.0).abs() < 0.3, "{found}");

    // Kept with the file: known as it opens again, though nothing is measured
    // then.
    same_loudness(&block, false, &mut cx);
    let kept = block.read_with(&cx, |view, cx| view.progress(cx));
    let measured = kept.as_ref().unwrap().kept.measured.unwrap();
    assert_eq!((measured.track, measured.loudness), (0, found));
    cx.update(|_, cx| progress::note(kept, true, cx));
    play(&block, fixture("tone.m4a"), &mut cx);
    play(&block, tone("loud-10.flac", 10.0, &[]), &mut cx);
    assert_eq!(loudness(&block, &cx), Some(found));
    let again = block.read_with(&cx, |view, cx| view.progress(cx).unwrap().kept);
    assert_eq!(again.measured, Some(measured), "and still kept");
}

#[gpui::test]
fn a_file_whose_tags_say_its_loudness_isnt_measured(cx: &mut TestAppContext) {
    let path = tone("tagged-10.flac", 10.0, &["REPLAYGAIN_TRACK_GAIN=+2.00 dB"]);
    let (block, mut cx) = playing(path, cx);
    same_loudness(&block, true, &mut cx);
    assert_eq!(loudness(&block, &cx), Some(-20.0));
    assert_eq!(measuring(&block, &mut cx), 0);
    assert_eq!(loudness(&block, &cx), Some(-20.0));
    let kept = block.read_with(&cx, |view, cx| view.progress(cx).unwrap().kept);
    assert_eq!(kept.measured, None);
}

/// Nothing is found in a silent file, which isn't measured again and again.
#[gpui::test]
fn a_silent_file_is_measured_but_once(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(tone("silent-200.flac", 200.0, &[]), cx);
    same_loudness(&block, true, &mut cx);
    assert_eq!(measuring(&block, &mut cx), 1);
    let stop = block.read_with(&cx, |view, _| view.measuring[0].stop.clone());
    assert_eq!(measuring(&block, &mut cx), 1);
    block.read_with(&cx, |view, _| {
        assert!(Arc::ptr_eq(&view.measuring[0].stop, &stop), "the same one");
    });
    assert_eq!(loudness(&block, &cx), None);
    // Another file in its place is another matter.
    play(&block, fixture("tone.m4a"), &mut cx);
    assert_eq!(measuring(&block, &mut cx), 0);
    assert!(loudness(&block, &cx).is_some());
    assert!(stop.load(Ordering::Relaxed));
}

#[gpui::test]
fn turned_off_it_stops_measuring(cx: &mut TestAppContext) {
    let (block, mut cx) = playing(tone("stopped-10.flac", 10.0, &[]), cx);
    block.update(&mut cx, |view, cx| {
        view.turn_same_loudness(|_| true, cx);
        view.follow_loudness(cx);
        let stop = view.measuring[0].stop.clone();
        assert!(!stop.load(Ordering::Relaxed));
        view.turn_same_loudness(|_| false, cx);
        view.follow_loudness(cx);
        assert!(view.measuring.is_empty());
        assert!(stop.load(Ordering::Relaxed));
    });
    cx.run_until_parked();
    assert_eq!(loudness(&block, &cx), None);
}

/// A new block starts as Settings say, and a file turned off keeps that.
#[gpui::test]
fn new_blocks_have_the_same_loudness_if_settings_say_so(cx: &mut TestAppContext) {
    use crate::settings::{Save, Settings};

    let (block, mut cx) = playing(fixture("tone.m4a"), cx);
    let kept = |cx: &VisualTestContext| {
        block.read_with(cx, |view, cx| view.progress(cx).unwrap().kept.effects)
    };
    let is_on =
        |cx: &VisualTestContext| block.read_with(cx, |view, _| view.effects().same_loudness);
    let opened = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let source = Source::File(fixture("tone.m4a"));
            let block = Block::new(source, Vec::new(), false, None, cx);
            block.effects().same_loudness
        })
    };
    assert!(!opened(&mut cx));
    assert_eq!(kept(&cx), None);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.same_loudness = true));
    assert!(opened(&mut cx));
    assert!(!is_on(&cx), "one open already stays as it is");
    assert!(!kept(&cx).unwrap().same_loudness, "it's off for this file");
    let note = block.read_with(&cx, |view, cx| view.progress(cx));
    cx.update(|_, cx| progress::note(note, true, cx));
    assert!(!opened(&mut cx), "as it was in this file");
    // What's on in a block stays on in it, whatever Settings say.
    same_loudness(&block, true, &mut cx);
    assert_eq!(kept(&cx), None);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.same_loudness = false));
    assert!(kept(&cx).unwrap().same_loudness);
    play(&block, fixture("western-tags.wav"), &mut cx);
    assert!(is_on(&cx));
}
