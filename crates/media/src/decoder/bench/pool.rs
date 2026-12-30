//! Benchmarks for MM-1479: research on a pool of hardware decoders and
//! one frame cache per file. They measure what a pool would trade: what
//! opening, closing and reusing a hardware decoder costs, how many
//! decoders decode at once before the hardware saturates, what each one
//! holds in memory, and how decoding in the background slows playback.
//!
//! Ignored, so the suite leaves them out. Run them one at a time:
//!
//! ```text
//! cargo test --bin plays bench_ -- --ignored --nocapture --test-threads=1
//! ```
//!
//! Each reads clips from `ignore/`, skips those absent, prints a table and
//! appends its results as JSON lines to `target/bench/decoder-pool.jsonl`.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use ffmpeg::{Packet, codec, frame};
use ffmpeg_next as ffmpeg;
use serde_json::{Value, json};

use super::demux::packet_time;
use super::video::open_video;

/// A clip to decode: a name for the tables, and its path in `ignore/`.
#[derive(Clone, Copy)]
pub(super) struct Clip {
    pub(super) name: &'static str,
    pub(super) path: &'static str,
}

pub(super) const AVC_4K60: Clip = Clip {
    name: "avc-4k60",
    path: "bench/Test Jellyfin 4K AVC 40M.mp4",
};
pub(super) const HEVC_4K60: Clip = Clip {
    name: "hevc-4k60",
    path: "bench/Test Jellyfin 4K HEVC 8bit 40M.mp4",
};
pub(super) const AVC_4K30_LONG_GOP: Clip = Clip {
    name: "avc-4k30-long-gop",
    path: "bench/bbb_sunflower_2160p_30fps_normal.mp4",
};
pub(super) const HEVC10_4K60: Clip = Clip {
    name: "hevc10-4k60-cra",
    path: "4K60p.mov",
};
pub(super) const HEVC10_1080P: Clip = Clip {
    name: "hevc10-1080p24",
    path: "Neon Genesis Evangelion 01.mkv",
};
pub(super) const AV1_4K: Clip = Clip {
    name: "av1-4k24",
    path: "Awaken AV1 DV Sample.mkv",
};
pub(super) const AV1_8K60: Clip = Clip {
    name: "av1-8k60",
    path: "Deepest Blacks 12K HDR 60fps ⧹ Dolby Vision [a_kza3_ubQ4].mkv",
};

const ALL: [Clip; 7] = [
    AVC_4K60,
    HEVC_4K60,
    AVC_4K30_LONG_GOP,
    HEVC10_4K60,
    HEVC10_1080P,
    AV1_4K,
    AV1_8K60,
];

/// A clip's video stream, and packets of it read into memory from a
/// keyframe, so reading the file times nothing.
#[derive(Clone)]
pub(super) struct Loaded {
    pub(super) name: &'static str,
    pub(super) parameters: codec::Parameters,
    pub(super) time_base: ffmpeg::Rational,
    pub(super) fps: f64,
    pub(super) packets: Vec<Packet>,
}

pub(super) fn path_of(clip: Clip) -> Option<PathBuf> {
    let path = crate::testing::root().join("ignore").join(clip.path);
    if path.exists() {
        Some(path)
    } else {
        eprintln!("skipped {}: {} is absent", clip.name, path.display());
        None
    }
}

/// `count` packets of `clip`'s video, from the first keyframe at or after
/// `from` seconds.
pub(super) fn load(clip: Clip, from: f64, count: usize) -> Option<Loaded> {
    let path = path_of(clip)?;
    let mut input = ffmpeg_safe::input_file(&path).ok()?;
    let (index, parameters, time_base, fps) = {
        let stream = input.streams().best(ffmpeg::media::Type::Video)?;
        let rate = stream.avg_frame_rate();
        let fps = if rate.denominator() != 0 && rate.numerator() != 0 {
            f64::from(rate)
        } else {
            25.0
        };
        let parameters = stream.parameters().clone();
        (stream.index(), parameters, stream.time_base(), fps)
    };
    if from > 0.0 {
        let at = (from * 1e6) as i64;
        input.seek(at, ..at).ok()?;
    }
    let mut packets = Vec::with_capacity(count);
    for (stream, packet) in input.packets() {
        if stream.index() != index || (packets.is_empty() && !packet.is_key()) {
            continue;
        }
        packets.push(packet);
        if packets.len() == count {
            break;
        }
    }
    Some(Loaded {
        name: clip.name,
        parameters,
        time_base,
        fps,
        packets,
    })
}

/// What decoding packets made.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Decoded {
    pub(super) frames: usize,
    /// How many of them were in GPU memory.
    pub(super) on_gpu: usize,
    pub(super) first: Option<Duration>,
    pub(super) took: Duration,
    pub(super) errors: usize,
}

/// Take every frame the decoder has ready.
fn receive(
    decoder: &mut ffmpeg::decoder::Video,
    frame: &mut frame::Video,
    out: &mut Decoded,
    started: Instant,
) {
    while decoder.receive_frame(frame).is_ok() {
        out.frames += 1;
        if decoders::is_hardware_frame(frame) {
            out.on_gpu += 1;
        }
        out.first.get_or_insert_with(|| started.elapsed());
    }
}

/// Give the decoder one packet, taking the frames it makes.
pub(super) fn send(
    decoder: &mut ffmpeg::decoder::Video,
    packet: &Packet,
    frame: &mut frame::Video,
    out: &mut Decoded,
    started: Instant,
) {
    loop {
        match decoder.send_packet(packet) {
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                receive(decoder, frame, out, started);
            }
            Err(_) => {
                out.errors += 1;
                break;
            }
            Ok(()) => break,
        }
    }
    receive(decoder, frame, out, started);
}

/// Decode `packets`, then drain the decoder; it is flushed after, to
/// decode again from a keyframe.
pub(super) fn decode(decoder: &mut ffmpeg::decoder::Video, packets: &[Packet]) -> Decoded {
    let started = Instant::now();
    let mut frame = frame::Video::empty();
    let mut out = Decoded::default();
    for packet in packets {
        send(decoder, packet, &mut frame, &mut out, started);
    }
    let _ = decoder.send_eof();
    receive(decoder, &mut frame, &mut out, started);
    decoder.flush();
    out.took = started.elapsed();
    out
}

/// Decode packets till the first frame comes out.
fn decode_to_first(decoder: &mut ffmpeg::decoder::Video, packets: &[Packet]) -> Decoded {
    let started = Instant::now();
    let mut frame = frame::Video::empty();
    let mut out = Decoded::default();
    for packet in packets {
        send(decoder, packet, &mut frame, &mut out, started);
        if out.frames > 0 {
            break;
        }
    }
    if out.frames == 0 {
        let _ = decoder.send_eof();
        receive(decoder, &mut frame, &mut out, started);
    }
    out.took = started.elapsed();
    out
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

pub(super) fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

pub(super) fn percentile(values: &mut [f64], p: f64) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    values.sort_by(f64::total_cmp);
    let at = ((values.len() - 1) as f64 * p).round() as usize;
    values[at]
}

/// Append `record` to the results, tagged with the bench's name.
pub(super) fn record(bench: &str, mut record: Value) {
    let folder = crate::testing::root().join("target/bench");
    fs::create_dir_all(&folder).unwrap();
    record["bench"] = json!(bench);
    let mut load = [0f64; 3];
    // SAFETY: the array holds the three averages asked for.
    unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    record["load"] = json!(load[0]);
    record["at"] = json!(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    );
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("decoder-pool.jsonl"))
        .unwrap();
    writeln!(file, "{record}").unwrap();
}

/// Open a decoder, on the GPU if `hardware`; whether it is.
pub(super) fn open(loaded: &Loaded, hardware: bool) -> (ffmpeg::decoder::Video, bool) {
    let pool = crate::testing::resources().decoders;
    let devices = hardware.then(|| pool.devices());
    let (decoder, on) = open_video(&loaded.parameters, devices).unwrap();
    (decoder, on.is_some())
}

/// Opening, first frame, closing and reusing a decoder, per codec: what a
/// pool saves by keeping one open. The first open in the process creates
/// the VideoToolbox device as well, timed apart.
#[test]
#[ignore = "a benchmark"]
fn bench_open_close_reuse() {
    const TRIES: usize = 12;
    let mut device = None;
    println!(
        "{:<20} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>9}",
        "clip", "open", "first", "close", "flush", "reopen", "frame", "gpu"
    );
    for clip in ALL {
        let Some(loaded) = load(clip, 0.0, 90) else {
            continue;
        };
        if device.is_none() {
            let started = Instant::now();
            let (mut decoder, _) = open(&loaded, true);
            decode_to_first(&mut decoder, &loaded.packets);
            device = Some(ms(started.elapsed()));
            println!(
                "first open in the process, with the device: {:.1} ms",
                device.unwrap()
            );
        }
        let (mut opens, mut firsts, mut closes, mut flushes, mut reopens, mut frames) =
            (vec![], vec![], vec![], vec![], vec![], vec![]);
        let mut gpu = true;
        for _ in 0..TRIES {
            let started = Instant::now();
            let (mut decoder, on) = open(&loaded, true);
            opens.push(ms(started.elapsed()));
            let first = decode_to_first(&mut decoder, &loaded.packets);
            firsts.push(ms(first.took));
            gpu &= on && first.on_gpu > 0;
            // Reused: flushed, decoding again from the keyframe.
            decoder.flush();
            let again = decode_to_first(&mut decoder, &loaded.packets);
            flushes.push(ms(again.took));
            // Every frame, one after another, as playback decodes them.
            decoder.flush();
            let all = decode(&mut decoder, &loaded.packets);
            frames.push(ms(all.took) / all.frames.max(1) as f64);
            let started = Instant::now();
            drop(decoder);
            closes.push(ms(started.elapsed()));
            // Opened again in its place, as at an open GOP's keyframe.
            let started = Instant::now();
            let (mut decoder, _) = open(&loaded, true);
            decode_to_first(&mut decoder, &loaded.packets);
            reopens.push(ms(started.elapsed()));
        }
        let row = json!({
            "clip": loaded.name,
            "open_ms": median(&mut opens),
            "first_frame_ms": median(&mut firsts),
            "close_ms": median(&mut closes),
            "flush_first_frame_ms": median(&mut flushes),
            "reopen_first_frame_ms": median(&mut reopens),
            "frame_ms": median(&mut frames),
            "gpu": gpu,
            "device_ms": device,
        });
        println!(
            "{:<20} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>9}",
            loaded.name,
            row["open_ms"].as_f64().unwrap(),
            row["first_frame_ms"].as_f64().unwrap(),
            row["close_ms"].as_f64().unwrap(),
            row["flush_first_frame_ms"].as_f64().unwrap(),
            row["reopen_first_frame_ms"].as_f64().unwrap(),
            row["frame_ms"].as_f64().unwrap(),
            gpu,
        );
        record("open_close_reuse", row);
    }
}

/// Decode `loaded` on `count` decoders at once, each on a thread of its
/// own, every one of them all of its packets: frames a second in all, and
/// the slowest decoder's.
fn at_once(loaded: &Loaded, count: usize, hardware: bool, rounds: usize) -> (f64, f64, usize) {
    let barrier = Arc::new(Barrier::new(count + 1));
    let threads: Vec<_> = (0..count)
        .map(|_| {
            let loaded = loaded.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                let (mut decoder, _) = open(&loaded, hardware);
                // Warm: its session made, as a pooled decoder's is.
                decode_to_first(&mut decoder, &loaded.packets);
                decoder.flush();
                barrier.wait();
                let mut all = Decoded::default();
                let started = Instant::now();
                for _ in 0..rounds {
                    let one = decode(&mut decoder, &loaded.packets);
                    all.frames += one.frames;
                    all.on_gpu += one.on_gpu;
                }
                (all, started.elapsed())
            })
        })
        .collect();
    barrier.wait();
    let started = Instant::now();
    let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    let wall = started.elapsed().as_secs_f64();
    let frames: usize = results.iter().map(|(d, _)| d.frames).sum();
    let on_gpu: usize = results.iter().map(|(d, _)| d.on_gpu).sum();
    let slowest = results
        .iter()
        .map(|(d, took)| d.frames as f64 / took.as_secs_f64())
        .fold(f64::INFINITY, f64::min);
    (frames as f64 / wall, slowest, on_gpu)
}

/// How many decoders decode at once before the hardware saturates: frames
/// a second in all, and each, with 1 to 16 decoders, on the GPU and in
/// software.
#[test]
#[ignore = "a benchmark"]
fn bench_scaling() {
    let clips = [
        AVC_4K60,
        HEVC_4K60,
        HEVC10_4K60,
        HEVC10_1080P,
        AV1_4K,
        AV1_8K60,
    ];
    println!(
        "{:<18} {:>4} {:>5} {:>10} {:>10} {:>10}",
        "clip", "on", "n", "fps total", "fps each", "x real"
    );
    for clip in clips {
        let count = if clip.name == AV1_8K60.name { 60 } else { 120 };
        let Some(loaded) = load(clip, 0.0, count) else {
            continue;
        };
        for hardware in [true, false] {
            let counts: &[usize] = if hardware {
                &[1, 2, 3, 4, 6, 8, 12, 16]
            } else {
                &[1, 2, 4]
            };
            for &n in counts {
                let rounds = if hardware { 2 } else { 1 };
                let (total, slowest, on_gpu) = at_once(&loaded, n, hardware, rounds);
                let real = total / loaded.fps;
                println!(
                    "{:<18} {:>4} {:>5} {:>10.1} {:>10.1} {:>10.2}",
                    loaded.name,
                    if hardware { "gpu" } else { "cpu" },
                    n,
                    total,
                    slowest,
                    real
                );
                record(
                    "scaling",
                    json!({
                        "clip": loaded.name,
                        "hardware": hardware,
                        "decoders": n,
                        "fps_total": total,
                        "fps_slowest": slowest,
                        "realtime_streams": real,
                        "frames_on_gpu": on_gpu,
                        "fps": loaded.fps,
                    }),
                );
            }
        }
    }
}

/// How many decoders can be open at once, and what each holds: decoders
/// opened one after another and kept, each having decoded a frame, up to
/// 48, with the memory of this process and of VideoToolbox's decoder
/// processes started for it.
#[test]
#[ignore = "a benchmark"]
fn bench_sessions() {
    // The decoder processes started for this one stay between clips.
    let watched = usage::Watched::now();
    for clip in [HEVC_4K60, AVC_4K60, AV1_4K, HEVC10_1080P, AV1_8K60] {
        let Some(loaded) = load(clip, 0.0, 30) else {
            continue;
        };
        let base = watched.footprint();
        println!(
            "{}: before, {:.0} MB here, {:.0} MB in {} decoder processes",
            loaded.name,
            base.0 as f64 / 1e6,
            base.1 as f64 / 1e6,
            base.2
        );
        println!(
            "{:>4} {:>9} {:>6} {:>10} {:>12} {:>6}",
            "n", "open ms", "gpu", "own MB", "decoders MB", "procs"
        );
        let mut decoders = Vec::new();
        for n in 1..=32 {
            let started = Instant::now();
            let (mut decoder, on) = open(&loaded, true);
            let first = decode_to_first(&mut decoder, &loaded.packets);
            let took = ms(started.elapsed());
            let gpu = on && first.on_gpu > 0;
            decoders.push(decoder);
            // Let the decoder processes settle their accounts.
            thread::sleep(Duration::from_millis(50));
            let (own, theirs, processes) = watched.footprint();
            if n <= 8 || n % 4 == 0 || !gpu {
                println!(
                    "{:>4} {:>9.1} {:>6} {:>10.0} {:>12.0} {:>6}",
                    n,
                    took,
                    gpu,
                    (own as f64 - base.0 as f64) / 1e6,
                    (theirs as f64 - base.1 as f64) / 1e6,
                    processes
                );
            }
            record(
                "sessions",
                json!({
                    "clip": loaded.name,
                    "decoders": n,
                    "open_first_ms": took,
                    "gpu": gpu,
                    "own_bytes": own as i64 - base.0 as i64,
                    "decoder_bytes": theirs as i64 - base.1 as i64,
                    "decoder_processes": processes,
                }),
            );
            if !gpu {
                println!("decoder {n} decodes in software: stopped");
                break;
            }
        }
        let started = Instant::now();
        drop(decoders);
        println!("closing them all: {:.1} ms", ms(started.elapsed()));
        thread::sleep(Duration::from_millis(500));
    }
}

/// How the background slows playback, and what the background gets: a
/// player decoding `playing` at its frame rate, three frames queued at
/// most, as at 4K, while `background` decoders decode `other` as fast
/// as they can, from a keyframe again and again, as prefetching does.
/// `policy` says when the background decodes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Policy {
    /// Whenever it likes.
    Free,
    /// Only while the player's queue is full.
    Yield,
    /// One background decoder at a time.
    One,
}

struct Played {
    late: usize,
    frames: usize,
    worst_late_ms: f64,
    decode_p50_ms: f64,
    decode_p99_ms: f64,
    background_fps: f64,
}

/// Frames the player queues at most.
const QUEUE: usize = 3;

/// Decode `other` over and over in the background, as `policy` says, till
/// `stop`, starting with the player at `barrier`: the frames a second it
/// decoded. `queued` says how many frames the player has queued, and
/// `decoding` is held by the one background decoder decoding at a time.
fn decode_behind(
    other: &Loaded,
    policy: Policy,
    stop: &AtomicBool,
    queued: &AtomicUsize,
    decoding: &parking_lot::Mutex<()>,
    barrier: &Barrier,
) -> f64 {
    let (mut decoder, _) = open(other, true);
    decode_to_first(&mut decoder, &other.packets);
    decoder.flush();
    barrier.wait();
    let started = Instant::now();
    let mut frames = 0;
    let mut frame = frame::Video::empty();
    let mut out = Decoded::default();
    while !stop.load(Ordering::Relaxed) {
        for packet in &other.packets {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            if policy == Policy::Yield {
                while queued.load(Ordering::Relaxed) < QUEUE && !stop.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_micros(500));
                }
            }
            let _one = (policy == Policy::One).then(|| decoding.lock());
            send(&mut decoder, packet, &mut frame, &mut out, started);
        }
        let _ = decoder.send_eof();
        while decoder.receive_frame(&mut frame).is_ok() {
            out.frames += 1;
        }
        decoder.flush();
        frames = out.frames;
    }
    frames as f64 / started.elapsed().as_secs_f64()
}

fn contend(playing: &Loaded, other: &Loaded, background: usize, policy: Policy) -> Played {
    let stop = Arc::new(AtomicBool::new(false));
    // How many frames the player has queued.
    let queued = Arc::new(AtomicUsize::new(0));
    let decoding = Arc::new(parking_lot::Mutex::new(()));
    let barrier = Arc::new(Barrier::new(background + 1));
    let workers: Vec<_> = (0..background)
        .map(|_| {
            let (other, stop, queued, decoding, barrier) = (
                other.clone(),
                stop.clone(),
                queued.clone(),
                decoding.clone(),
                barrier.clone(),
            );
            thread::spawn(move || {
                decode_behind(&other, policy, &stop, &queued, &decoding, &barrier)
            })
        })
        .collect();
    let (mut decoder, _) = open(playing, true);
    decode_to_first(&mut decoder, &playing.packets);
    decoder.flush();
    barrier.wait();
    let interval = Duration::from_secs_f64(1.0 / playing.fps);
    let mut frame = frame::Video::empty();
    let mut produced: Vec<Instant> = Vec::new();
    let mut decode_ms = Vec::new();
    let mut start: Option<Instant> = None;
    let due = |start: Instant, i: usize| start + interval * i as u32;
    let taken = |start: Option<Instant>, produced: &[Instant]| -> usize {
        // Frames shown by now, each at its time.
        start.map_or(0, |start| {
            let now = Instant::now();
            (0..produced.len())
                .take_while(|&i| due(start, i) <= now)
                .count()
        })
    };
    for packet in &playing.packets {
        // Wait for room in the queue.
        loop {
            let shown = taken(start, &produced);
            let held = produced.len() - shown;
            queued.store(held, Ordering::Relaxed);
            if held < QUEUE {
                break;
            }
            let next = due(start.unwrap(), shown);
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        let sent = Instant::now();
        let mut out = Decoded::default();
        send(&mut decoder, packet, &mut frame, &mut out, sent);
        for _ in 0..out.frames {
            produced.push(Instant::now());
        }
        if out.frames > 0 {
            decode_ms.push(ms(sent.elapsed()));
        }
        if start.is_none() && produced.len() >= QUEUE {
            start = Some(produced[QUEUE - 1]);
        }
    }
    stop.store(true, Ordering::Relaxed);
    let background_fps: f64 = workers.into_iter().map(|w| w.join().unwrap()).sum();
    let start = start.unwrap();
    let mut late = 0;
    let mut worst = 0.0f64;
    for (i, at) in produced.iter().enumerate() {
        let due = due(start, i);
        if *at > due {
            late += 1;
            worst = worst.max(ms(at.duration_since(due)));
        }
    }
    Played {
        late,
        frames: produced.len(),
        worst_late_ms: worst,
        decode_p50_ms: median(&mut decode_ms.clone()),
        decode_p99_ms: percentile(&mut decode_ms, 0.99),
        background_fps,
    }
}

/// Playback against background decoding on the same hardware: how many
/// frames come out late with 0 to 8 background decoders, under each
/// policy of when the background decodes.
#[test]
#[ignore = "a benchmark"]
fn bench_contention() {
    let pairs = [
        (HEVC_4K60, HEVC_4K60),
        (AVC_4K60, AVC_4K60),
        (AV1_4K, HEVC_4K60),
        (AV1_8K60, AV1_8K60),
    ];
    println!(
        "{:<12} {:<12} {:>3} {:<6} {:>6} {:>8} {:>8} {:>8} {:>10}",
        "playing", "background", "n", "policy", "late", "worst", "p50", "p99", "bg fps"
    );
    for (playing, other) in pairs {
        let seconds = if playing.name == AV1_8K60.name {
            4.0
        } else {
            6.0
        };
        let Some(mut playing) = load(playing, 0.0, (60.0 * seconds) as usize) else {
            continue;
        };
        playing.packets.truncate((playing.fps * seconds) as usize);
        let Some(other) = load(other, 2.0, 120) else {
            continue;
        };
        for background in [0, 1, 2, 4, 8] {
            let policies: &[Policy] = if background == 0 {
                &[Policy::Free]
            } else {
                &[Policy::Free, Policy::Yield, Policy::One]
            };
            for &policy in policies {
                let played = contend(&playing, &other, background, policy);
                println!(
                    "{:<12} {:<12} {:>3} {:<6} {:>6} {:>8.1} {:>8.2} {:>8.2} {:>10.1}",
                    playing.name,
                    other.name,
                    background,
                    format!("{policy:?}"),
                    format!("{}/{}", played.late, played.frames),
                    played.worst_late_ms,
                    played.decode_p50_ms,
                    played.decode_p99_ms,
                    played.background_fps
                );
                record(
                    "contention",
                    json!({
                        "playing": playing.name,
                        "background_clip": other.name,
                        "background": background,
                        "policy": format!("{policy:?}"),
                        "late": played.late,
                        "frames": played.frames,
                        "worst_late_ms": played.worst_late_ms,
                        "decode_p50_ms": played.decode_p50_ms,
                        "decode_p99_ms": played.decode_p99_ms,
                        "background_fps": played.background_fps,
                    }),
                );
            }
        }
    }
}

/// Seeks: decoding from the keyframe before a spot to its frame on a
/// decoder kept and flushed, against one opened anew for each, as a
/// task given a decoder from a pool or opening its own.
#[test]
#[ignore = "a benchmark"]
fn bench_seek_reuse() {
    const SEEKS: usize = 30;
    println!(
        "{:<20} {:>10} {:>10} {:>10} {:>8}",
        "clip", "kept ms", "opened ms", "saved %", "frames"
    );
    for clip in [HEVC_4K60, AVC_4K60, AVC_4K30_LONG_GOP, HEVC10_4K60, AV1_4K] {
        let Some(path) = path_of(clip) else {
            continue;
        };
        let mut input = ffmpeg_safe::input_file(&path).unwrap();
        let (index, parameters, time_base, duration) = {
            let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
            (
                stream.index(),
                stream.parameters().clone(),
                f64::from(stream.time_base()),
                input.duration() as f64 / 1e6,
            )
        };
        let span = duration.min(120.0) - 1.0;
        // The same spots for both, spread over the clip.
        let spots: Vec<f64> = (0..SEEKS)
            .map(|i| ((i * 7919) % 1000) as f64 / 1000.0 * span)
            .collect();
        let mut packets_to = |spot: f64| -> Vec<Packet> {
            let at = (spot * 1e6) as i64;
            input.seek(at, ..at).unwrap();
            let mut packets = Vec::new();
            for (stream, packet) in input.packets() {
                if stream.index() != index || (packets.is_empty() && !packet.is_key()) {
                    continue;
                }
                let time = packet_time(&packet, time_base).unwrap_or(0.0);
                let key = packet.is_key();
                packets.push(packet);
                if time >= spot && !(key && packets.len() == 1 && time > spot + 0.5) {
                    break;
                }
            }
            packets
        };
        let loaded = Loaded {
            name: clip.name,
            parameters,
            time_base: ffmpeg::Rational::new(1, 1),
            fps: 0.0,
            packets: Vec::new(),
        };
        let runs: Vec<Vec<Packet>> = spots.iter().map(|&spot| packets_to(spot)).collect();
        let (mut kept, _) = open(&loaded, true);
        decode_to_first(&mut kept, &runs[0]);
        let (mut kept_ms, mut opened_ms, mut frames) = (vec![], vec![], vec![]);
        for run in &runs {
            let started = Instant::now();
            kept.flush();
            let out = decode(&mut kept, run);
            kept_ms.push(ms(started.elapsed()));
            frames.push(out.frames as f64);
            let started = Instant::now();
            let (mut fresh, _) = open(&loaded, true);
            decode(&mut fresh, run);
            drop(fresh);
            opened_ms.push(ms(started.elapsed()));
        }
        let (k, o) = (median(&mut kept_ms), median(&mut opened_ms));
        println!(
            "{:<20} {:>10.1} {:>10.1} {:>10.1} {:>8.0}",
            clip.name,
            k,
            o,
            (o - k) / o * 100.0,
            median(&mut frames)
        );
        record(
            "seek_reuse",
            json!({
                "clip": clip.name,
                "kept_ms": k,
                "opened_ms": o,
                "frames": median(&mut frames),
            }),
        );
    }
}

/// What this process and the VideoToolbox decoder processes started for
/// it hold.
pub(super) mod usage {
    use super::HashSet;
    use std::ffi::{c_int, c_void};
    use std::mem::{MaybeUninit, size_of};

    const DECODER: &str = "VTDecoderXPCService";
    const FOOTPRINT: usize = 7;
    const ACCOUNT_V6: c_int = 6;

    #[repr(C)]
    struct Account {
        uuid: [u8; 16],
        counts: [u64; 56],
    }

    unsafe extern "C" {
        fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
    }

    pub struct Watched {
        pid: i32,
        responsible: i32,
        before: HashSet<i32>,
    }

    impl Watched {
        /// This process, the decoder processes running now another's.
        pub fn now() -> Self {
            let pid = std::process::id() as i32;
            Self {
                pid,
                // SAFETY: a plain question of the system.
                responsible: unsafe { responsibility_get_pid_responsible_for_pid(pid) },
                before: decoders().into_iter().collect(),
            }
        }

        /// The footprint of this process, and of its decoder processes in
        /// all, with how many there are.
        pub fn footprint(&self) -> (u64, u64, usize) {
            let own = account(self.pid).map_or(0, |a| a.counts[FOOTPRINT]);
            let mut theirs = 0;
            let mut processes = 0;
            for pid in decoders() {
                // SAFETY: as above.
                let responsible = unsafe { responsibility_get_pid_responsible_for_pid(pid) };
                if self.before.contains(&pid)
                    || responsible <= 0
                    || (responsible != self.pid && responsible != self.responsible)
                {
                    continue;
                }
                if let Some(account) = account(pid) {
                    theirs += account.counts[FOOTPRINT];
                    processes += 1;
                }
            }
            (own, theirs, processes)
        }
    }

    fn decoders() -> Vec<i32> {
        pids()
            .into_iter()
            .filter(|&pid| name_of(pid).as_deref() == Some(DECODER))
            .collect()
    }

    fn pids() -> Vec<i32> {
        // SAFETY: with no buffer, the call says how many there are.
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        let Ok(count) = usize::try_from(count) else {
            return Vec::new();
        };
        let mut pids = vec![0; count + 64];
        let Ok(bytes) = c_int::try_from(pids.len() * size_of::<c_int>()) else {
            return Vec::new();
        };
        // SAFETY: the buffer holds `bytes` bytes of ids.
        let listed = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
        pids.truncate(usize::try_from(listed).unwrap_or(0));
        pids
    }

    fn name_of(pid: i32) -> Option<String> {
        let mut name = [0u8; 256];
        // SAFETY: the buffer holds as many bytes as it's said to.
        let length =
            unsafe { libc::proc_name(pid, name.as_mut_ptr().cast::<c_void>(), name.len() as u32) };
        let length = usize::try_from(length).ok().filter(|&length| length > 0)?;
        Some(String::from_utf8_lossy(&name[..length]).into_owned())
    }

    fn account(pid: i32) -> Option<Account> {
        let mut account = MaybeUninit::<Account>::zeroed();
        // SAFETY: the account is as big as the sixth flavor's.
        let failed = unsafe {
            libc::proc_pid_rusage(
                pid,
                ACCOUNT_V6,
                account.as_mut_ptr().cast::<libc::rusage_info_t>(),
            )
        };
        // SAFETY: zeroed, then filled in where the call succeeded.
        (failed == 0).then(|| unsafe { account.assume_init() })
    }
}

/// Whether draining a decoder to its end before a flush costs its next
/// first frame what opening it anew does: the first frame, from a
/// keyframe mid-clip, on a decoder opened anew, flushed mid-run, and
/// flushed after its frames were drained to the end.
#[test]
#[ignore = "a benchmark"]
fn bench_drain_then_flush() {
    const TRIES: usize = 15;
    println!(
        "{:<20} {:>8} {:>10} {:>10}",
        "clip", "fresh", "flushed", "drained"
    );
    for clip in [HEVC_4K60, AVC_4K60, AVC_4K30_LONG_GOP, AV1_4K, HEVC10_1080P] {
        let Some(loaded) = load(clip, 3.0, 40) else {
            continue;
        };
        let (mut fresh, mut flushed, mut drained) = (vec![], vec![], vec![]);
        for _ in 0..TRIES {
            let (mut decoder, _) = open(&loaded, true);
            fresh.push(ms(decode_to_first(&mut decoder, &loaded.packets).took));
            decoder.flush();
            flushed.push(ms(decode_to_first(&mut decoder, &loaded.packets).took));
            decoder.flush();
            decode(&mut decoder, &loaded.packets);
            drained.push(ms(decode_to_first(&mut decoder, &loaded.packets).took));
        }
        let (f, fl, d) = (
            median(&mut fresh),
            median(&mut flushed),
            median(&mut drained),
        );
        println!("{:<20} {:>8.2} {:>10.2} {:>10.2}", clip.name, f, fl, d);
        record(
            "drain_then_flush",
            json!({"clip": clip.name, "fresh_ms": f, "flushed_ms": fl, "drained_ms": d}),
        );
    }
}

/// What a decoder opened anew takes to its first frame with no other
/// open, with an idle one of the same stream open, and with one of
/// another codec open: whether one kept warm makes the next cheaper.
#[test]
#[ignore = "a benchmark"]
fn bench_open_beside_another() {
    const TRIES: usize = 15;
    println!(
        "{:<20} {:>8} {:>10} {:>10}",
        "clip", "alone", "same open", "other open"
    );
    let Some(other) = load(AV1_4K, 0.0, 20) else {
        return;
    };
    for clip in [HEVC_4K60, AVC_4K60, AVC_4K30_LONG_GOP, HEVC10_1080P] {
        let Some(loaded) = load(clip, 3.0, 40) else {
            continue;
        };
        let first = |loaded: &Loaded| {
            let started = Instant::now();
            let (mut decoder, _) = open(loaded, true);
            decode_to_first(&mut decoder, &loaded.packets);
            let took = ms(started.elapsed());
            drop(decoder);
            took
        };
        let (mut alone, mut same, mut beside) = (vec![], vec![], vec![]);
        for _ in 0..TRIES {
            alone.push(first(&loaded));
            thread::sleep(Duration::from_millis(30));
            let (mut kept, _) = open(&loaded, true);
            decode_to_first(&mut kept, &loaded.packets);
            same.push(first(&loaded));
            drop(kept);
            thread::sleep(Duration::from_millis(30));
            let (mut kept, _) = open(&other, true);
            decode_to_first(&mut kept, &other.packets);
            beside.push(first(&loaded));
            drop(kept);
            thread::sleep(Duration::from_millis(30));
        }
        let (a, s, b) = (median(&mut alone), median(&mut same), median(&mut beside));
        println!("{:<20} {:>8.2} {:>10.2} {:>10.2}", clip.name, a, s, b);
        record(
            "open_beside_another",
            json!({"clip": clip.name, "alone_ms": a, "same_open_ms": s, "other_open_ms": b}),
        );
    }
}

/// How fast the hardware cools once its last decoder closes: a decoder
/// opened anew, to its first frame, a while after the last one closed.
#[test]
#[ignore = "a benchmark"]
fn bench_cooling() {
    const TRIES: usize = 9;
    let Some(loaded) = load(HEVC_4K60, 3.0, 40) else {
        return;
    };
    let first = || {
        let started = Instant::now();
        let (mut decoder, _) = open(&loaded, true);
        decode_to_first(&mut decoder, &loaded.packets);
        let took = ms(started.elapsed());
        drop(decoder);
        took
    };
    println!("{:>10} {:>10}", "idle ms", "first ms");
    for idle in [0u64, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000] {
        let mut took = Vec::new();
        for _ in 0..TRIES {
            first();
            thread::sleep(Duration::from_millis(idle));
            took.push(first());
        }
        let m = median(&mut took);
        println!("{idle:>10} {m:>10.2}");
        record(
            "cooling",
            json!({"clip": loaded.name, "idle_ms": idle, "first_ms": m}),
        );
    }
}

/// A decoder opened again in place of another, as at an open GOP's
/// keyframe: what the thread waits to the new one's first frame when the
/// old is closed first, as now; closed after; and closed on another
/// thread.
#[test]
#[ignore = "a benchmark"]
fn bench_reopen_order() {
    const TRIES: usize = 15;
    println!(
        "{:<20} {:>12} {:>12} {:>12} {:>10}",
        "clip", "close first", "close after", "close apart", "flushed"
    );
    for clip in [
        HEVC_4K60,
        AVC_4K60,
        AVC_4K30_LONG_GOP,
        AV1_4K,
        HEVC10_1080P,
        AV1_8K60,
    ] {
        let Some(loaded) = load(clip, 3.0, 40) else {
            continue;
        };
        let warm = |loaded: &Loaded| {
            let (mut decoder, _) = open(loaded, true);
            decode_to_first(&mut decoder, &loaded.packets);
            decoder
        };
        let (mut first, mut after, mut apart, mut flushed) = (vec![], vec![], vec![], vec![]);
        for _ in 0..TRIES {
            let old = warm(&loaded);
            thread::sleep(Duration::from_millis(20));
            let started = Instant::now();
            drop(old);
            let (mut new, _) = open(&loaded, true);
            decode_to_first(&mut new, &loaded.packets);
            first.push(ms(started.elapsed()));
            drop(new);

            let old = warm(&loaded);
            thread::sleep(Duration::from_millis(20));
            let started = Instant::now();
            let (mut new, _) = open(&loaded, true);
            decode_to_first(&mut new, &loaded.packets);
            after.push(ms(started.elapsed()));
            drop(old);
            drop(new);

            let old = warm(&loaded);
            thread::sleep(Duration::from_millis(20));
            let started = Instant::now();
            let closing = thread::spawn(move || drop(old));
            let (mut new, _) = open(&loaded, true);
            decode_to_first(&mut new, &loaded.packets);
            apart.push(ms(started.elapsed()));
            closing.join().unwrap();

            thread::sleep(Duration::from_millis(20));
            let started = Instant::now();
            new.flush();
            decode_to_first(&mut new, &loaded.packets);
            flushed.push(ms(started.elapsed()));
            drop(new);
        }
        let row = json!({
            "clip": clip.name,
            "close_first_ms": median(&mut first),
            "close_after_ms": median(&mut after),
            "close_apart_ms": median(&mut apart),
            "flushed_ms": median(&mut flushed),
        });
        println!(
            "{:<20} {:>12.2} {:>12.2} {:>12.2} {:>10.2}",
            clip.name,
            row["close_first_ms"].as_f64().unwrap(),
            row["close_after_ms"].as_f64().unwrap(),
            row["close_apart_ms"].as_f64().unwrap(),
            row["flushed_ms"].as_f64().unwrap()
        );
        record("reopen_order", row);
    }
}

/// The CPU time this process took so far, its threads' all together.
fn cpu_time() -> Duration {
    // SAFETY: zeroed is a valid `rusage`, filled in by the call.
    let usage = unsafe {
        let mut usage = std::mem::zeroed::<libc::rusage>();
        libc::getrusage(libc::RUSAGE_SELF, &raw mut usage);
        usage
    };
    let time = |time: libc::timeval| {
        Duration::from_secs(time.tv_sec.unsigned_abs())
            + Duration::from_micros(u64::try_from(time.tv_usec).unwrap_or(0))
    };
    time(usage.ru_utime) + time(usage.ru_stime)
}

/// Decoding `loaded` as the stream server does to re-encode it, on the GPU
/// as it does now if `gpu`, frames copied back to memory, else in software
/// as it did; the frames and how long it took, its wall and CPU time.
fn decode_for_streaming(loaded: &Loaded, gpu: bool) -> (usize, Duration, Duration) {
    let threads = thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
    let mut frame = frame::Video::empty();
    let mut frames = 0;
    let (start, cpu) = (Instant::now(), cpu_time());
    if gpu {
        let pool = decoders::pool::Pool::new(decoders::pool::Policy::NONE);
        let setup = decoders::Setup {
            time_base: loaded.time_base,
            frame_rate: loaded.fps,
            threads: decoders::Threads::of(&loaded.parameters, threads),
            set_up: |_| {},
        };
        let mut decoder = decoders::Decoder::open(&pool, &loaded.parameters, true, setup).unwrap();
        assert!(decoder.hardware().is_some(), "{} on the GPU", loaded.name);
        for packet in &loaded.packets {
            decoder.send(packet);
            while decoder.receive_in_memory(&mut frame) {
                frames += 1;
            }
        }
        decoder.send_eof();
        while decoder.receive_in_memory(&mut frame) {
            frames += 1;
        }
    } else {
        let opening = decoders::Opening {
            devices: None,
            threads: &|_| threads,
            set_up: &|_| {},
        };
        let (mut decoder, _) = decoders::open(&loaded.parameters, opening).unwrap();
        for packet in &loaded.packets {
            let _ = decoder.send_packet(packet);
            while decoder.receive_frame(&mut frame).is_ok() {
                frames += 1;
            }
        }
        let _ = decoder.send_eof();
        while decoder.receive_frame(&mut frame).is_ok() {
            frames += 1;
        }
    }
    (frames, start.elapsed(), cpu_time().saturating_sub(cpu))
}

/// Decoding to re-encode for a cast, on the GPU with frames copied back as
/// the stream server does now, against in software on 2 to 8 threads as
/// it did: frames a second, and the CPU each frame takes in this process
/// (VideoToolbox's own processes aside).
#[test]
#[ignore = "a benchmark"]
fn bench_stream_decoding() {
    let clips = [
        AVC_4K60,
        HEVC_4K60,
        AVC_4K30_LONG_GOP,
        HEVC10_4K60,
        HEVC10_1080P,
        AV1_4K,
    ];
    println!(
        "{:<18} {:>4} {:>7} {:>9} {:>11} {:>7}",
        "clip", "on", "frames", "fps", "cpu ms/frm", "cores"
    );
    for clip in clips {
        let Some(loaded) = load(clip, 0.0, 240) else {
            continue;
        };
        for gpu in [true, false] {
            let mut walls = Vec::new();
            let mut cpus = Vec::new();
            let mut frames = 0;
            for _ in 0..3 {
                let (count, wall, cpu) = decode_for_streaming(&loaded, gpu);
                frames = count;
                walls.push(wall.as_secs_f64());
                cpus.push(cpu.as_secs_f64());
            }
            let (wall, cpu) = (median(&mut walls), median(&mut cpus));
            let fps = frames as f64 / wall;
            let per_frame = cpu * 1e3 / frames as f64;
            println!(
                "{:<18} {:>4} {:>7} {:>9.1} {:>11.2} {:>7.2}",
                loaded.name,
                if gpu { "gpu" } else { "cpu" },
                frames,
                fps,
                per_frame,
                cpu / wall
            );
            record(
                "stream_decoding",
                json!({
                    "clip": loaded.name,
                    "hardware": gpu,
                    "frames": frames,
                    "fps": fps,
                    "cpu_ms_per_frame": per_frame,
                    "cores": cpu / wall,
                    "source_fps": loaded.fps,
                }),
            );
        }
    }
}
