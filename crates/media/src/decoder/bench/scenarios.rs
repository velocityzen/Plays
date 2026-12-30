//! Benchmarks for MM-1479 that drive players as blocks do: several blocks
//! paused on one file or playing it, the seek bar's previews, a storm of
//! seeks, and playback beside decoding in the background. Each runs under the
//! decoder pool policies and frame cache sharings it compares.
//!
//! Ignored, so the suite leaves them out. Run them one at a time:
//!
//! ```text
//! cargo test --bin plays scenario_ -- --ignored --nocapture --test-threads=1
//! ```

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use decoders::pool::{Admission, Policy, Pool};
use serde_json::json;

use super::bench::usage::Watched;
use super::bench::{
    AV1_4K, AV1_8K60, AVC_4K30_LONG_GOP, Clip, HEVC_4K60, HEVC10_4K60, HEVC10_1080P, median,
    path_of, percentile, record,
};
use super::preview::{self, Previewed};
use crate::frame_cache::{self, Growth, Sharing};
use crate::player::{Player, PlayerOptions};
use crate::source::Source;
use crate::time::Seconds;

const MB: f64 = 1024.0 * 1024.0;
/// The 4K60 AVC clip, as a name for this file.
const AVC_4K60_FAST: Clip = super::bench::AVC_4K60;

fn options(prefetch: bool, autoplay: bool, previews: bool) -> PlayerOptions {
    PlayerOptions {
        hardware_decoding: true,
        prefetch,
        previews,
        ..crate::tests::options(autoplay, false)
    }
}

fn open(path: &Path, prefetch: bool, autoplay: bool, previews: bool) -> Player {
    Player::open(
        Source::File(path.to_path_buf()),
        None,
        options(prefetch, autoplay, previews),
    )
}

/// Tick `players` as the app's frames would, till `done` or `most` has
/// passed: whether it was done.
fn tick_until(
    players: &mut [Player],
    most: Duration,
    mut done: impl FnMut(&mut [Player]) -> bool,
) -> bool {
    let start = Instant::now();
    while start.elapsed() < most {
        for player in players.iter_mut() {
            player.tick();
        }
        if done(players) {
            return true;
        }
        thread::sleep(Duration::from_millis(2));
    }
    false
}

/// Whether `player` shows a frame where it was sent.
fn landed(player: &Player) -> bool {
    !player.is_buffering() && player.seeking_to().is_none() && player.frame().is_some()
}

/// The pool of the players this thread opens.
fn pool() -> Arc<Pool> {
    crate::testing::resources().decoders
}

/// Run each setup afresh: the pool drained and counted from nothing.
fn set_up(sharing: Sharing, policy: Policy) {
    frame_cache::hooks::set_sharing(sharing);
    pool().set_policy(policy);
    pool().drain();
    pool().reset_stats();
}

/// The peak footprint of this process and its decoder processes, in all,
/// sampled while `run` runs, over what they took before.
fn peak_while<T>(watched: &Arc<Watched>, run: impl FnOnce() -> T) -> (T, f64, usize) {
    let (own, theirs, _) = watched.footprint();
    let before = own + theirs;
    let stop = Arc::new(AtomicBool::new(false));
    let sampler = {
        let (watched, stop) = (watched.clone(), stop.clone());
        thread::spawn(move || {
            let (mut peak, mut processes) = (0u64, 0usize);
            while !stop.load(Ordering::Relaxed) {
                let (own, theirs, count) = watched.footprint();
                peak = peak.max(own + theirs);
                processes = processes.max(count);
                thread::sleep(Duration::from_millis(50));
            }
            (peak, processes)
        })
    };
    let result = run();
    stop.store(true, Ordering::Relaxed);
    let (peak, processes) = sampler.join().unwrap();
    (result, peak.saturating_sub(before) as f64 / MB, processes)
}

/// Those of `clips` present, of those `PLAYS_BENCH_CLIPS` names, if it
/// names any.
fn clips(clips: &[Clip]) -> Vec<(Clip, PathBuf)> {
    let named = std::env::var("PLAYS_BENCH_CLIPS").unwrap_or_default();
    clips
        .iter()
        .filter(|clip| named.is_empty() || named.split(',').any(|name| name == clip.name))
        .filter_map(|&clip| path_of(clip).map(|path| (clip, path)))
        .collect()
}

fn pool_json() -> serde_json::Value {
    let stats = pool().stats();
    json!({
        "opened": stats.opened,
        "reused": stats.reused,
        "closed": stats.closed,
        "close_waited_ms": stats.close_waited.as_secs_f64() * 1000.0,
        "expired": stats.expired,
        "peak_open": stats.peak_open,
        "peak_idle": stats.peak_idle,
        "admission_waits": stats.admission_waits,
        "admission_waited_ms": stats.admission_waited.as_secs_f64() * 1000.0,
    })
}

/// How many times each setup runs: `PLAYS_BENCH_REPEAT`, 1 if unsaid.
fn repeats() -> usize {
    std::env::var("PLAYS_BENCH_REPEAT")
        .ok()
        .and_then(|said| said.parse().ok())
        .unwrap_or(1)
}

/// Four blocks paused on one file: three a few frames apart and one far
/// off ("near"), or all far apart ("apart"). How long they take to land
/// and to fill the cache around where they are, how many frames they
/// decode for it, how many of the 21 frames around each block step at
/// once, what they keep and what it all takes in memory: the cache apart
/// or shared, decoders pooled or not.
#[test]
#[ignore = "a benchmark"]
fn scenario_blocks_on_one_file() {
    let layouts: [(&str, [f64; 4]); 2] = [
        ("near", [10.0, 10.05, 10.1, 40.0]),
        ("apart", [10.0, 20.0, 30.0, 40.0]),
    ];
    let half = Sharing {
        shared: true,
        growth: Growth::HALF,
    };
    let setups = [
        ("apart/none", Sharing::APART, Policy::NONE),
        ("shared/none", Sharing::SHARED, Policy::NONE),
        ("shared/pooled", Sharing::SHARED, Policy::POOLED),
        ("shared-half/pooled", half, Policy::POOLED),
    ];
    let watched = Arc::new(Watched::now());
    println!(
        "{:<18} {:<6} {:<19} {:>7} {:>7} {:>6} {:>5} {:>7} {:>7} {:>7} {:>6} {:>6}",
        "clip",
        "spots",
        "setup",
        "land ms",
        "fill ms",
        "frames",
        "steps",
        "kept MB",
        "bnd MB",
        "peak MB",
        "opened",
        "reused"
    );
    for (clip, path) in clips(&[HEVC_4K60, HEVC10_4K60, AVC_4K30_LONG_GOP]) {
        for (layout, spots) in layouts {
            for _ in 0..repeats() {
                for (setup, sharing, policy) in setups {
                    blocks_on_one_file(
                        &watched, clip, &path, layout, spots, setup, sharing, policy,
                    );
                }
            }
        }
    }
    set_up(Sharing::APART, Policy::NONE);
}

#[expect(clippy::too_many_arguments)]
fn blocks_on_one_file(
    watched: &Arc<Watched>,
    clip: Clip,
    path: &Path,
    layout: &str,
    spots: [f64; 4],
    setup: &str,
    sharing: Sharing,
    policy: Policy,
) {
    set_up(sharing, policy);
    let ((land, fill, filled, frames, steps, used, bound), peak, _) = peak_while(watched, || {
        let start = Instant::now();
        let mut players: Vec<Player> = spots
            .iter()
            .map(|_| open(path, true, false, false))
            .collect();
        tick_until(&mut players, Duration::from_secs(20), |players| {
            players.iter().all(landed)
        });
        for (player, &spot) in players.iter_mut().zip(&spots) {
            player.seek(Seconds(spot));
        }
        tick_until(&mut players, Duration::from_secs(20), |players| {
            players.iter().all(landed)
        });
        let land = start.elapsed();
        let mut done = vec![None; players.len()];
        let filled = tick_until(&mut players, Duration::from_secs(60), |players| {
            for (done, player) in done.iter_mut().zip(players.iter()) {
                if done.is_none() && player.prefetched() {
                    *done = Some(start.elapsed() - land);
                }
            }
            done.iter().all(Option::is_some)
        });
        let fill = start.elapsed() - land;
        if std::env::var_os("PLAYS_BENCH_EACH").is_some() {
            let each: Vec<_> = done
                .iter()
                .map(|done| {
                    done.map_or(f64::NAN, |done| done.as_secs_f64() * 1000.0)
                        .round()
                })
                .collect();
            println!("  each done ms: {each:?}");
        }
        let mut seen = HashSet::new();
        let (mut frames, mut used, mut bound, mut steps) = (0, 0, 0, 0);
        for (player, &spot) in players.iter().zip(&spots) {
            let fps = player
                .info()
                .and_then(|info| info.frame_rate)
                .unwrap_or(30.0);
            steps += (-10..=10)
                .filter(|&k| player.caches(spot + (f64::from(k) + 0.5) / fps))
                .count();
            let Some(cache) = player.frame_cache() else {
                continue;
            };
            if seen.insert(Arc::as_ptr(&cache)) {
                frames += cache.taken();
                let (u, b) = cache.usage();
                used += u;
                bound += b;
            }
        }
        drop(players);
        (land, fill, filled, frames, steps, used, bound)
    });
    let land_ms = land.as_secs_f64() * 1000.0;
    let fill_ms = fill.as_secs_f64() * 1000.0;
    let stats = pool().stats();
    println!(
        "{:<18} {layout:<6} {setup:<19} {land_ms:>7.0} {fill_ms:>7.0} {frames:>6} {steps:>5} {:>7.0} {:>7.0} {peak:>7.0} {:>6} {:>6}{}",
        clip.name,
        used as f64 / MB,
        bound as f64 / MB,
        stats.opened,
        stats.reused,
        if filled { "" } else { " (not filled)" },
    );
    record(
        "scenario_blocks_on_one_file",
        json!({
            "clip": clip.name,
            "spots": layout,
            "setup": setup,
            "land_ms": land_ms,
            "fill_ms": fill_ms,
            "filled": filled,
            "frames_decoded": frames,
            "steps_kept": steps,
            "kept_mb": used as f64 / MB,
            "bound_mb": bound as f64 / MB,
            "peak_mb": peak,
            "pool": pool_json(),
        }),
    );
    pool().drain();
    thread::sleep(Duration::from_millis(300));
}

/// The seek bar's previews of a block paused and filled around where it
/// is: how long each spot takes to show its frame, near the playhead
/// (kept in the cache) and far from it (not), with previews decoding
/// their own or looking in the cache first.
#[test]
#[ignore = "a benchmark"]
fn scenario_preview_sweep() {
    let paused_at = 10.0;
    let far: Vec<f64> = (0..10).map(|k| 20.0 + 2.3 * f64::from(k)).collect();
    println!(
        "{:<20} {:<7} {:>6} {:>9} {:>9} {:>6} {:>9} {:>9} {:>7}",
        "clip", "cache", "near", "near p50", "near p90", "far", "far p50", "far p90", "cached"
    );
    for (clip, path) in clips(&[HEVC_4K60, HEVC10_4K60, AV1_4K, AVC_4K30_LONG_GOP]) {
        for from_cache in [false, true] {
            set_up(Sharing::SHARED, Policy::NONE);
            preview::hooks::set_from_cache(from_cache);
            let mut players = vec![open(&path, true, false, true)];
            tick_until(&mut players, Duration::from_secs(20), |p| landed(&p[0]));
            players[0].seek(Seconds(paused_at));
            tick_until(&mut players, Duration::from_secs(20), |p| landed(&p[0]));
            tick_until(&mut players, Duration::from_secs(60), |p| p[0].prefetched());
            let player = &mut players[0];
            // Spots in the cache: a frame apart around the playhead.
            let frame = 1.0 / 60.0;
            let near: Vec<f64> = (-12..=12)
                .map(|k| paused_at + f64::from(k) * frame + frame / 2.0)
                .filter(|&time| player.caches(time))
                .take(10)
                .collect();
            let Some(thread) = player.preview_thread().filter(|_| player.has_previews()) else {
                eprintln!("{}: no previews", clip.name);
                continue;
            };
            let mut sweep = |spots: &[f64]| -> Vec<f64> {
                spots
                    .iter()
                    .filter_map(|&time| {
                        let start = Instant::now();
                        loop {
                            match player.preview_at(time) {
                                Previewed::Exact(_) => {
                                    return Some(start.elapsed().as_secs_f64() * 1000.0);
                                }
                                Previewed::Nothing => return None,
                                Previewed::Coming | Previewed::Near(_) | Previewed::Far(_) => {}
                            }
                            if start.elapsed() > Duration::from_secs(10) {
                                return None;
                            }
                            thread::sleep(Duration::from_micros(500));
                        }
                    })
                    .collect()
            };
            let mut near_ms = sweep(&near);
            let mut far_ms = sweep(&far);
            let cached = thread.cached();
            println!(
                "{:<20} {:<7} {:>6} {:>9.1} {:>9.1} {:>6} {:>9.1} {:>9.1} {cached:>7}",
                clip.name,
                if from_cache { "first" } else { "off" },
                near_ms.len(),
                median(&mut near_ms),
                percentile(&mut near_ms, 0.9),
                far_ms.len(),
                median(&mut far_ms),
                percentile(&mut far_ms, 0.9),
            );
            record(
                "scenario_preview_sweep",
                json!({
                    "clip": clip.name,
                    "from_cache": from_cache,
                    "near_spots": near_ms.len(),
                    "near_ms": near_ms,
                    "far_ms": far_ms,
                    "cached": cached,
                    "starts": thread.starts(),
                }),
            );
            drop(players);
            thread::sleep(Duration::from_millis(300));
        }
    }
    preview::hooks::set_from_cache(false);
    set_up(Sharing::APART, Policy::NONE);
}

/// How the preview kept up with a pointer that moved along the seek bar and
/// then stopped.
struct Swept {
    /// From the first spot to the first picture, in milliseconds.
    first_ms: Option<f64>,
    /// How many different pictures showed while it moved.
    pictures: usize,
    /// The longest time one picture stayed while it moved, or none showed.
    stale_ms: f64,
    /// How far the picture was from the pointer as it moved, in seconds.
    off: Vec<f64>,
    /// From where it stopped to a picture made for that spot, near or
    /// exact.
    near_ms: Option<f64>,
    /// From where it stopped to the frame there.
    exact_ms: Option<f64>,
}

/// Move over `spots` as the app's frames do, one each 120th of a second,
/// then rest on the last, `player` going on meanwhile.
fn sweep_bar(player: &mut Player, spots: &[f64]) -> Swept {
    let frame = Duration::from_secs_f64(1.0 / 120.0);
    let start = Instant::now();
    let ms = |since: Instant| since.elapsed().as_secs_f64() * 1000.0;
    let mut swept = Swept {
        first_ms: None,
        pictures: 0,
        stale_ms: 0.0,
        off: Vec::new(),
        near_ms: None,
        exact_ms: None,
    };
    let mut drawn: Option<f64> = None;
    let mut since = start;
    for (index, &spot) in spots.iter().enumerate() {
        thread::sleep((start + frame * index as u32).saturating_duration_since(Instant::now()));
        player.tick();
        // As the seek bar draws them.
        let shown = match player.preview_at(spot) {
            Previewed::Near(shown) | Previewed::Exact(shown) => Some(shown),
            Previewed::Far(shown) => drawn.map(|_| shown),
            Previewed::Coming | Previewed::Nothing => None,
        };
        if let Some(shown) = shown
            && drawn != Some(shown.time)
        {
            swept.first_ms.get_or_insert(ms(start));
            swept.stale_ms = swept.stale_ms.max(ms(since));
            swept.pictures += 1;
            since = Instant::now();
            drawn = Some(shown.time);
        }
        if let Some(time) = drawn {
            swept.off.push((time - spot).abs());
        }
    }
    swept.stale_ms = swept.stale_ms.max(ms(since));
    let stopped = Instant::now();
    let last = spots[spots.len() - 1];
    while stopped.elapsed() < Duration::from_secs(20) {
        player.tick();
        match player.preview_at(last) {
            Previewed::Near(_) => {
                swept.near_ms.get_or_insert(ms(stopped));
            }
            Previewed::Exact(_) => {
                swept.near_ms.get_or_insert(ms(stopped));
                swept.exact_ms = Some(ms(stopped));
                break;
            }
            Previewed::Nothing => break,
            Previewed::Coming | Previewed::Far(_) => {}
        }
        swept.first_ms = swept.first_ms.or(swept.near_ms.map(|_| ms(start)));
        thread::sleep(Duration::from_millis(1));
    }
    swept
}

/// The seek bar's previews under a pointer that moves along the bar, a
/// thousand points wide, and stops: with nothing open yet ("cold"), again
/// elsewhere ("warm"), and back over the same way ("back").
#[test]
#[ignore = "a benchmark"]
fn scenario_preview_moves() {
    println!(
        "{:<18} {:<8} {:<5} {:>8} {:>5} {:>9} {:>8} {:>8} {:>9}",
        "clip", "playing", "way", "first ms", "pics", "stale ms", "off s", "near ms", "exact ms"
    );
    let shown = |ms: Option<f64>| ms.map_or("-".to_owned(), |ms| format!("{ms:.0}"));
    for (clip, path) in clips(&[
        HEVC10_1080P,
        AVC_4K30_LONG_GOP,
        HEVC_4K60,
        HEVC10_4K60,
        AV1_4K,
    ]) {
        for playing in [false, true] {
            set_up(Sharing::SHARED, crate::POLICY);
            preview::hooks::set_from_cache(true);
            let mut players = vec![open(&path, false, playing, true)];
            tick_until(&mut players, Duration::from_secs(20), |p| landed(&p[0]));
            let duration = players[0].duration().expect("a file's");
            let has_previews = players[0].has_previews();
            let Some(thread) = players[0].preview_thread().filter(|_| has_previews) else {
                eprintln!("{}: no previews", clip.name);
                continue;
            };
            // 180 points in a second and a half, as a hand moves.
            let way = |from: f64, to: f64| -> Vec<f64> {
                (0..180)
                    .map(|k| {
                        let along = from + (to - from) * f64::from(k) / 179.0;
                        (along * 1000.0).round() / 1000.0 * duration
                    })
                    .collect()
            };
            for (name, spots) in [
                ("cold", way(0.3, 0.45)),
                ("warm", way(0.55, 0.8)),
                ("back", way(0.8, 0.6)),
            ] {
                let mut swept = sweep_bar(&mut players[0], &spots);
                let off = median(&mut swept.off);
                println!(
                    "{:<18} {:<8} {:<5} {:>8} {:>5} {:>9.0} {:>8.2} {:>8} {:>9}",
                    clip.name,
                    playing,
                    name,
                    shown(swept.first_ms),
                    swept.pictures,
                    swept.stale_ms,
                    off,
                    shown(swept.near_ms),
                    shown(swept.exact_ms),
                );
                record(
                    "scenario_preview_moves",
                    json!({
                        "clip": clip.name,
                        "playing": playing,
                        "way": name,
                        "first_ms": swept.first_ms,
                        "pictures": swept.pictures,
                        "stale_ms": swept.stale_ms,
                        "off": off,
                        "near_ms": swept.near_ms,
                        "exact_ms": swept.exact_ms,
                        "starts": thread.starts(),
                    }),
                );
            }
            drop(players);
            thread::sleep(Duration::from_millis(300));
        }
    }
    preview::hooks::set_from_cache(false);
    set_up(Sharing::APART, Policy::NONE);
}

/// A block paused and sent to spot after spot, as a user clicking along
/// the seek bar does: how long each seek takes to land, and what the pool
/// does meanwhile, under each policy.
#[test]
#[ignore = "a benchmark"]
fn scenario_seek_storm() {
    let setups = [
        ("none", Policy::NONE),
        ("close-apart", Policy::CLOSE_APART),
        ("pooled", Policy::POOLED),
    ];
    println!(
        "{:<20} {:<12} {:>8} {:>8} {:>8} {:>6} {:>6} {:>6} {:>9}",
        "clip", "policy", "p50 ms", "p90 ms", "max ms", "opened", "reused", "closed", "waited ms"
    );
    for (clip, path) in clips(&[HEVC_4K60, AVC_4K30_LONG_GOP, HEVC10_4K60, AV1_4K]) {
        for (name, policy) in setups {
            set_up(Sharing::APART, policy);
            let mut players = vec![open(&path, false, false, false)];
            tick_until(&mut players, Duration::from_secs(20), |p| landed(&p[0]));
            let duration = players[0].duration().unwrap_or(60.0);
            let spots: Vec<f64> = (1..=16)
                .map(|k| (f64::from(k) * 0.618_034).fract() * (duration - 2.0).max(1.0))
                .collect();
            pool().reset_stats();
            let mut took = Vec::new();
            for &spot in &spots {
                let start = Instant::now();
                players[0].seek(Seconds(spot));
                if tick_until(&mut players, Duration::from_secs(20), |p| landed(&p[0])) {
                    took.push(start.elapsed().as_secs_f64() * 1000.0);
                }
            }
            let stats = pool().stats();
            let max = took.iter().copied().fold(0.0, f64::max);
            println!(
                "{:<20} {:<12} {:>8.1} {:>8.1} {max:>8.1} {:>6} {:>6} {:>6} {:>9.1}",
                clip.name,
                name,
                median(&mut took),
                percentile(&mut took, 0.9),
                stats.opened,
                stats.reused,
                stats.closed,
                stats.close_waited.as_secs_f64() * 1000.0,
            );
            record(
                "scenario_seek_storm",
                json!({
                    "clip": clip.name,
                    "policy": name,
                    "seeks_ms": took,
                    "pool": pool_json(),
                }),
            );
            drop(players);
            pool().drain();
            thread::sleep(Duration::from_millis(300));
        }
    }
    set_up(Sharing::APART, Policy::NONE);
}

/// Four blocks playing one file at once, from one spot ("together"), a
/// tenth of a second apart ("tenth"), or a second apart ("second"). How
/// many frames they show and drop, how late, how many they show following
/// another rather than decoding them, and what it takes in memory: the
/// cache apart, each block decoding its own, or shared, decoders pooled
/// or not. Half way, the block furthest on pauses, and the others take
/// over decoding: "stall" is how late the latest frame of the others is
/// at most from then on.
#[test]
#[ignore = "a benchmark"]
fn scenario_playing_blocks_on_one_file() {
    let layouts = [("together", 0.0), ("tenth", 0.1), ("second", 1.0)];
    let setups = [
        ("apart/none", Sharing::APART, Policy::NONE),
        ("shared/none", Sharing::SHARED, Policy::NONE),
        ("shared/pooled", Sharing::SHARED, Policy::POOLED),
    ];
    let watched = Arc::new(Watched::now());
    println!(
        "{:<18} {:<8} {:<14} {:>6} {:>7} {:>8} {:>6} {:>8} {:>8} {:>7} {:>6}",
        "clip",
        "spots",
        "setup",
        "shown",
        "dropped",
        "late p90",
        "stall",
        "followed",
        "peak MB",
        "opened",
        "reused"
    );
    for (clip, path) in clips(&[HEVC_4K60, HEVC10_4K60, AVC_4K30_LONG_GOP]) {
        for (layout, apart) in layouts {
            for _ in 0..repeats() {
                for (setup, sharing, policy) in setups {
                    set_up(sharing, policy);
                    let ((shown, dropped, late, stall, followed), peak, _) =
                        peak_while(&watched, || playing_blocks(&path, apart));
                    let stats = pool().stats();
                    println!(
                        "{:<18} {layout:<8} {setup:<14} {shown:>6} {dropped:>7} {late:>8.1} {stall:>6.0} {followed:>8} {peak:>8.0} {:>7} {:>6}",
                        clip.name, stats.opened, stats.reused,
                    );
                    record(
                        "scenario_playing_blocks_on_one_file",
                        json!({
                            "clip": clip.name,
                            "layout": layout,
                            "apart_s": apart,
                            "setup": setup,
                            "shown": shown,
                            "dropped": dropped,
                            "lateness_ms_p90": late,
                            "stall_ms": stall,
                            "followed": followed,
                            "peak_mb": peak,
                            "pool": pool_json(),
                        }),
                    );
                    thread::sleep(Duration::from_millis(500));
                }
            }
        }
    }
    set_up(Sharing::APART, Policy::NONE);
}

/// Four blocks of the file at `path` playing for 8 s, the first from 10 s
/// on and each next `apart` seconds after, the last pausing after 4 s: the
/// frames they show, those they drop, how late the latest are at the 90th
/// percentile in milliseconds, how late those of the first three are at
/// most after the last pauses, and how many they show following another.
fn playing_blocks(path: &Path, apart: f64) -> (u64, u64, f64, f64, u64) {
    let mut players: Vec<Player> = (0..4).map(|_| open(path, false, false, false)).collect();
    for (k, player) in players.iter_mut().enumerate() {
        player.seek(Seconds(10.0 + k as f64 * apart));
    }
    assert!(tick_until(&mut players, Duration::from_secs(20), |p| {
        p.iter().all(landed)
    }));
    for player in &mut players {
        player.play();
    }
    // Settled into playing before counting.
    tick_until(&mut players, Duration::from_secs(1), |_| false);
    let before: Vec<_> = players.iter().map(Player::stats).collect();
    let followed_before: u64 = players.iter().map(Player::followed).sum();
    let start = Instant::now();
    let mut lateness = Vec::new();
    let (mut paused, mut stall) = (false, 0.0f64);
    while start.elapsed().as_secs_f64() < 8.0 {
        if !paused && start.elapsed().as_secs_f64() >= 4.0 {
            players[3].pause();
            paused = true;
        }
        for (k, player) in players.iter_mut().enumerate() {
            player.tick();
            if let Some(late) = player.stats().lateness {
                lateness.push(late * 1000.0);
                if paused && k < 3 {
                    stall = stall.max(late * 1000.0);
                }
            }
        }
        thread::sleep(Duration::from_millis(4));
    }
    let after: Vec<_> = players.iter().map(Player::stats).collect();
    let shown = (0..4).map(|k| after[k].shown - before[k].shown).sum();
    let dropped = (0..4).map(|k| after[k].dropped - before[k].dropped).sum();
    let followed = players.iter().map(Player::followed).sum::<u64>() - followed_before;
    let late = percentile(&mut lateness, 0.9);
    (shown, dropped, late, stall, followed)
}

/// Blocks playing while three others, paused on another file, are sent
/// somewhere new every 700 ms and fill their caches there: how many of
/// the playing blocks' frames are dropped, and how much the paused ones
/// get done, as background decoding is let in freely, one packet at a
/// time, or as much as playback leaves room for.
#[test]
#[ignore = "a benchmark"]
fn scenario_playing_beside_background() {
    let admissions = [
        ("free", Admission::Free),
        ("cap1", Admission::Cap(1)),
        ("adaptive", Admission::Adaptive),
    ];
    let Some(background) = path_of(HEVC_4K60) else {
        return;
    };
    let seconds = 8.0;
    println!(
        "{:<20} {:>7} {:<9} {:>7} {:>8} {:>8} {:>9} {:>8}",
        "playing", "blocks", "admit", "shown", "dropped", "late ms", "bg frames", "waits"
    );
    for (clip, path) in clips(&[HEVC10_4K60, AV1_8K60]) {
        for playing in [1usize, 2] {
            for (name, admission) in admissions {
                set_up(
                    Sharing::APART,
                    Policy {
                        admission,
                        ..Policy::NONE
                    },
                );
                let mut players: Vec<Player> = (0..playing)
                    .map(|_| open(&path, false, true, false))
                    .collect();
                let paused = (0..3).map(|_| open(&background, true, false, false));
                players.extend(paused);
                tick_until(&mut players, Duration::from_secs(20), |p| {
                    p.iter().all(|player| player.frame().is_some())
                });
                // Settled into playing before counting.
                tick_until(&mut players, Duration::from_secs(1), |_| false);
                let before: Vec<_> = players.iter().map(Player::stats).collect();
                let taken_before: u64 = players[playing..]
                    .iter()
                    .filter_map(|p| p.frame_cache().map(|cache| cache.taken()))
                    .sum();
                pool().reset_stats();
                let start = Instant::now();
                let mut next_move = start;
                let mut moves = 0u32;
                let mut lateness = Vec::new();
                while start.elapsed().as_secs_f64() < seconds {
                    if Instant::now() >= next_move {
                        for (k, player) in players[playing..].iter_mut().enumerate() {
                            let at = 5.0 + ((f64::from(moves) * 3.0 + k as f64 * 11.0) % 50.0);
                            player.seek(Seconds(at));
                        }
                        moves += 1;
                        next_move += Duration::from_millis(700);
                    }
                    for player in players.iter_mut() {
                        player.tick();
                    }
                    for player in &players[..playing] {
                        if let Some(late) = player.stats().lateness {
                            lateness.push(late * 1000.0);
                        }
                    }
                    thread::sleep(Duration::from_millis(4));
                }
                let after: Vec<_> = players.iter().map(Player::stats).collect();
                let shown: u64 = (0..playing).map(|k| after[k].shown - before[k].shown).sum();
                let dropped: u64 = (0..playing)
                    .map(|k| after[k].dropped - before[k].dropped)
                    .sum();
                let taken: u64 = players[playing..]
                    .iter()
                    .filter_map(|p| p.frame_cache().map(|cache| cache.taken()))
                    .sum::<u64>()
                    - taken_before;
                let stats = pool().stats();
                let late = median(&mut lateness);
                println!(
                    "{:<20} {playing:>7} {name:<9} {shown:>7} {dropped:>8} {late:>8.1} {taken:>9} {:>8}",
                    clip.name, stats.admission_waits,
                );
                record(
                    "scenario_playing_beside_background",
                    json!({
                        "clip": clip.name,
                        "playing": playing,
                        "admission": name,
                        "seconds": seconds,
                        "shown": shown,
                        "dropped": dropped,
                        "lateness_ms_p50": late,
                        "lateness_ms_p90": percentile(&mut lateness, 0.9),
                        "background_frames": taken,
                        "pool": pool_json(),
                    }),
                );
                drop(players);
                thread::sleep(Duration::from_millis(500));
            }
        }
    }
    set_up(Sharing::APART, Policy::NONE);
}

/// A block playing, its speed going from 1× to 4× and back every 1.5 s,
/// as a user holding a fast-forward key in bursts does: at 4× a second
/// decoder (the twin) decodes every other run, let go of back at 1×. How
/// many frames are dropped, and what the pool does, under each policy.
#[test]
#[ignore = "a benchmark"]
fn scenario_speed_bursts() {
    let setups = [
        ("none", Policy::NONE),
        ("close-apart", Policy::CLOSE_APART),
        ("pooled", Policy::POOLED),
    ];
    let seconds = 9.0;
    println!(
        "{:<20} {:<12} {:>7} {:>8} {:>6} {:>6} {:>6} {:>9}",
        "clip", "policy", "shown", "dropped", "opened", "reused", "closed", "waited ms"
    );
    for (clip, path) in clips(&[HEVC_4K60, AVC_4K60_FAST, HEVC10_4K60]) {
        for _ in 0..repeats() {
            for (name, policy) in setups {
                set_up(Sharing::APART, policy);
                let mut players = vec![open(&path, false, true, false)];
                tick_until(&mut players, Duration::from_secs(20), |p| {
                    p[0].frame().is_some()
                });
                tick_until(&mut players, Duration::from_secs(1), |_| false);
                pool().reset_stats();
                let before = players[0].stats();
                let start = Instant::now();
                let mut next = start;
                let mut fast = false;
                while start.elapsed().as_secs_f64() < seconds {
                    if Instant::now() >= next {
                        fast = !fast;
                        players[0].set_speed(if fast { 4.0 } else { 1.0 });
                        next += Duration::from_millis(1500);
                    }
                    players[0].tick();
                    thread::sleep(Duration::from_millis(4));
                }
                let after = players[0].stats();
                let (shown, dropped) = (after.shown - before.shown, after.dropped - before.dropped);
                let stats = pool().stats();
                println!(
                    "{:<20} {name:<12} {shown:>7} {dropped:>8} {:>6} {:>6} {:>6} {:>9.1}",
                    clip.name,
                    stats.opened,
                    stats.reused,
                    stats.closed,
                    stats.close_waited.as_secs_f64() * 1000.0,
                );
                record(
                    "scenario_speed_bursts",
                    json!({
                        "clip": clip.name,
                        "policy": name,
                        "seconds": seconds,
                        "shown": shown,
                        "dropped": dropped,
                        "pool": pool_json(),
                    }),
                );
                drop(players);
                pool().drain();
                thread::sleep(Duration::from_millis(300));
            }
        }
    }
    set_up(Sharing::APART, Policy::NONE);
}
