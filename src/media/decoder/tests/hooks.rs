use std::time::{Duration, Instant};

use super::*;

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
    unhooked.making_apart();
    Hooks::decoding(&unhooked);
    unhooked.all_queued();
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

#[cfg(target_os = "macos")]
#[test]
fn without_a_tests_hooks_a_conversion_gives_what_it_gave() {
    let unhooked = Unhooked;
    assert_eq!(unhooked.converted(anyhow::Ok(1)).unwrap(), 1);
    let failed = unhooked.converted::<()>(Err(anyhow::anyhow!("no surface")));
    assert_eq!(failed.unwrap_err().to_string(), "no surface");
}
