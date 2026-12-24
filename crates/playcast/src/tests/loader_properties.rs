use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::speed::Speed;
use crate::testing::{Answer, Decoder, Film, Served};

/// Whatever bytes a second a film takes from one part to the next, and
/// wherever it's sought to, it plays to its end from there: once it plays
/// it never waits, what its decoder reads next is always there, and each
/// byte is fetched once.
#[hegel::test(test_cases = 40)]
fn a_film_of_any_rates_plays_to_its_end(tc: TestCase) {
    let part = gs::tuples!(
        gs::integers::<u32>().min_value(10).max_value(80),
        gs::integers::<u32>().min_value(40).max_value(400),
    );
    let parts: Vec<(f64, u64)> = tc
        .draw(gs::vecs(part).min_size(1).max_size(4))
        .into_iter()
        .map(|(seconds, rate)| (f64::from(seconds), u64::from(seconds * rate) * 1_000))
        .collect();
    let film = Film::of(&parts);
    let (duration, whole) = (film.duration(), film.bytes());
    let to = tc.draw(gs::integers::<u32>().max_value(90));
    let to = duration * f64::from(to) / 100.0;

    let served = Served::start();
    served.answer("film.mkv", Answer::media(whole as usize));
    let mut now = Instant::now();
    let set = Set {
        speed: Speed::Unlimited,
        cut: false,
    };
    let mut loader = Loader::new(
        Client::default(),
        served.url("film.mkv"),
        Start::Seconds(to),
        1.0,
        Some(duration),
        set,
        now,
    );
    let buffer = loader.buffer();
    let seeks = u64::from(to > 0.0);
    let mut decoder = Decoder::start(&buffer, film, seeks, to);
    let from = now;
    let mut plays = false;
    for _ in 0..200_000 {
        let next = loader.turn(now);
        let playback = loader.playback();
        assert_eq!(playback.failed, None);
        if playback.ended(now) {
            break;
        }
        assert!(
            !(plays && playback.playhead.waiting),
            "it waits at {:?}",
            playback.playhead
        );
        plays |= !playback.playhead.waiting;
        let decoded = decoder.go_on(&buffer, playback.position(now));
        assert!(
            !plays || buffer.wanted().is_none(),
            "{:?} isn't there at {:?}",
            buffer.wanted(),
            playback.playhead
        );
        match next {
            Next::Now => {}
            _ if decoded => {}
            Next::At(at) => now = now.max(at).min(now + Duration::from_millis(100)),
            Next::Told => now += Duration::from_millis(100),
        }
    }
    let playback = loader.playback();
    assert!(playback.ended(now), "{:?}", playback.playhead);
    let took = (now - from).as_secs_f64();
    assert!((took - (duration - to)).abs() < 1.0, "{took} s from {to}");
    let fetched: u64 = playback.fetches.iter().map(|fetched| fetched.bytes).sum();
    // The first tells what it is: more of it may come than is kept, and
    // it's let go of for a seek.
    let twice = 64 * 1024 + 16 * 1024 * 1024 * seeks;
    assert!(fetched <= whole + twice, "{fetched} of {whole}");
}
