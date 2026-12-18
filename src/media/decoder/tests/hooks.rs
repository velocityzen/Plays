use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ffmpeg::Packet;
use ffmpeg_next as ffmpeg;

use super::*;
use crate::media::decoder::demux::Landing;
use crate::media::decoder::demux::hooks::SEEKS_FAIL;
use crate::media::decoder::{HELD_KNOWN, PANICS_IN_DEMUX};
use crate::testing::Gate;

/// A feed whose seeks go, with nothing to read.
struct Empty;

impl Feed for Empty {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        Err(ffmpeg::Error::Eof)
    }

    fn seek_before(&mut self, _target: i64, _by: Option<usize>) -> Result<(), ffmpeg::Error> {
        Ok(())
    }

    fn seek_after(&mut self, _target: i64) -> Result<(), ffmpeg::Error> {
        Ok(())
    }

    fn ends_before(&self, _index: usize, _seconds: f64) -> bool {
        false
    }

    fn go_live(&mut self, _first: Option<(usize, f64)>, _name: &str) -> Landing {
        Landing::default()
    }
}

#[test]
fn without_a_tests_hooks_decoding_keeps_none_of_their_fields_and_nothing_slows_or_fails_it() {
    assert_eq!(size_of::<Unhooked>(), 0);
    let unhooked = Unhooked;
    assert_eq!(unhooked.decoding_takes(), Duration::ZERO);
    // On a time that never moves on, each would wait for ever if it took
    // any of it.
    let time = Time::stepped(Instant::now());
    unhooked.take(&time, Duration::from_secs(1));
    unhooked.converting(&time);
    unhooked.twin_decoding(&time);
    unhooked.picking(&time);
    // Its search for the files beside its file is no work a test waits for.
    unhooked.looking_for_files();
    unhooked.looking_here();
    assert!(crate::testing::Work::current().is_none());
    unhooked.making_apart();
    Hooks::decoding(&unhooked);
    unhooked.sound_queued();
    unhooked.all_queued();
    unhooked.up();
    unhooked.down();
}

#[test]
fn without_a_tests_hooks_a_file_named_to_fail_or_held_is_demuxed_as_any_other() {
    let unhooked = Unhooked;
    unhooked.demuxing(&format!("{PANICS_IN_DEMUX}.mp4"));
    let mut fed = unhooked.fed(Empty, &format!("{SEEKS_FAIL}.mkv"));
    assert!(fed.seek_before(0, None).is_ok());
    assert!(fed.seek_after(0).is_ok());
    // Held at a gate never opened, it would wait for ever if it passed.
    let path = PathBuf::from("/held-known-without-hooks.mkv");
    let gate = Arc::new(Gate::default());
    (HELD_KNOWN.lock().unwrap()).push((path.clone(), gate));
    unhooked.known(&Source::File(path));
}

#[test]
fn without_a_tests_hooks_previewing_keeps_none_of_their_fields_and_nothing_slows_it() {
    let unhooked = Unhooked;
    // On a time that never moves on, it would wait for ever if it took
    // any of it.
    let time = Time::stepped(Instant::now());
    PreviewHooks::decoding(&unhooked, &time);
    unhooked.shown(1, &Previewed::Nothing);
    unhooked.read(Some(1.0));
    unhooked.seeking();
}

#[test]
fn without_a_tests_hooks_prefetching_is_never_held() {
    let unhooked = Unhooked;
    PrefetchHooks::decoding(&unhooked);
    PrefetchHooks::idle(&unhooked, Some(1));
    unhooked.wanting();
}

#[cfg(target_os = "macos")]
#[test]
fn without_a_tests_hooks_a_conversion_gives_what_it_gave() {
    let unhooked = Unhooked;
    assert_eq!(unhooked.converted(anyhow::Ok(1)).unwrap(), 1);
    let failed = unhooked.converted::<()>(Err(anyhow::anyhow!("no surface")));
    assert_eq!(failed.unwrap_err().to_string(), "no surface");
}
