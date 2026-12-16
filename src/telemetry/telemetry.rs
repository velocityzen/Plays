//! What the telemetry window shows, read from the app at once (`Facts`),
//! and the lines it shows it in, under headings (`sections`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use decoders::pool::{Admission, Policy, Stats};
use gpui::App;
use stream_server::Load;

use super::process::{self, Usage};
use crate::audio::AudioEngine;
use crate::cast::Casting;
use crate::media::decoder::pool;
use crate::media::frame_cache::FrameCache;
use crate::media::player::PlaybackStats;

/// Bytes in a mebibyte.
pub const MIB: u64 = 1024 * 1024;

/// The app's state, read at once.
#[derive(Clone, Debug)]
pub struct Facts {
    pub usage: Usage,
    /// The cores the process kept busy since the read before, and its
    /// decoder processes; none for the first read.
    pub cpu: Option<(f64, f64)>,
    /// How long Plays has run.
    pub uptime: Option<Duration>,
    /// Each frame cache, in the order its players are.
    pub caches: Vec<Cache>,
    pub pool: Pool,
    pub players: Vec<Player>,
    pub windows: Windows,
    /// Each audio output, the app's first: where its sound goes, and how
    /// many players it mixes.
    pub outputs: Vec<(String, usize)>,
    /// Each block casting: its name, and the device's, with its protocol.
    pub casts: Vec<(String, String)>,
    pub server: Load,
}

/// A frame cache: the name of the file of its first player, how many
/// players share it, the frames it keeps, and the bytes they take and
/// may take.
#[derive(Clone, Debug, PartialEq)]
pub struct Cache {
    pub file: String,
    pub players: usize,
    pub frames: usize,
    pub used: usize,
    pub bound: usize,
}

/// The pool of decoders on the GPU.
#[derive(Clone, Copy, Debug)]
pub struct Pool {
    pub policy: Policy,
    /// Decoders at work, and kept for the next task.
    pub at_work: usize,
    pub kept: usize,
    /// Background packets decoding, and waiting for room.
    pub background: usize,
    pub waiting: usize,
    pub stats: Stats,
    /// The part of the hardware playback takes now.
    pub playing: f64,
}

/// A block's player.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub name: String,
    pub decoding: Decoding,
    pub stats: PlaybackStats,
    /// Its prefetching: none till started, else whether it decodes now.
    pub prefetch: Option<bool>,
    /// Its previews: none till started, else whether its thread runs, and
    /// whether it holds a decoder.
    pub preview: Option<(bool, bool)>,
}

/// How a player decodes its video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoding {
    /// Not known yet, or there's none.
    Nothing,
    /// On the GPU, through the API named.
    Gpu(&'static str),
    Cpu,
}

/// The windows open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Windows {
    pub players: usize,
    pub blocks: usize,
    /// Every window, Settings and this one among them.
    pub all: usize,
}

/// The numbers kept for their graphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Memory,
    DecoderMemory,
    Cpu,
    CacheBytes,
    Decoders,
}

impl Kept {
    pub const ALL: [Self; 5] = [
        Self::Memory,
        Self::DecoderMemory,
        Self::Cpu,
        Self::CacheBytes,
        Self::Decoders,
    ];

    /// One of its values, as it's written.
    pub fn shown(self, value: f64) -> String {
        match self {
            Self::Memory | Self::DecoderMemory | Self::CacheBytes => bytes(value as u64),
            Self::Cpu => cores(value),
            Self::Decoders => format!("{value}"),
        }
    }
}

impl Facts {
    /// What `kept` is now; none where it isn't known.
    pub fn kept(&self, kept: Kept) -> Option<f64> {
        match kept {
            Kept::Memory => Some(self.usage.memory as f64),
            Kept::DecoderMemory => Some(self.usage.decoders.memory as f64),
            Kept::Cpu => self.cpu.map(|(own, _)| own),
            Kept::CacheBytes => {
                Some(self.caches.iter().map(|cache| cache.used).sum::<usize>() as f64)
            }
            Kept::Decoders => Some((self.pool.at_work + self.pool.kept) as f64),
        }
    }
}

/// The app's state now, with the process's `usage`, and the usage read
/// before it to tell the CPU's use by.
pub fn read(usage: Usage, before: Option<&Usage>, cx: &App) -> Facts {
    let blocks = crate::player_window::all::views(cx);
    let mut caches: Vec<(Arc<FrameCache>, Cache)> = Vec::new();
    let mut players = Vec::new();
    let mut casts = Vec::new();
    for block in &blocks {
        let block = block.read(cx);
        let player = block.player();
        let name = block.header_title().to_string();
        let Some(cache) = player.frame_cache() else {
            continue;
        };
        if !caches.iter().any(|(kept, _)| Arc::ptr_eq(kept, &cache)) {
            let (used, bound) = cache.usage();
            let file = player.source().name();
            let (players, frames) = (cache.players(), cache.len());
            caches.push((
                cache,
                Cache {
                    file,
                    players,
                    frames,
                    used,
                    bound,
                },
            ));
        }
        let (prefetch, preview) = player.background();
        let decoding = match player.info() {
            Some(info) if info.has_video => info.hardware.map_or(Decoding::Cpu, Decoding::Gpu),
            _ => Decoding::Nothing,
        };
        if let Some(device) = block.casting() {
            casts.push((
                name.clone(),
                format!("{} ({})", device.name, device.kind.name()),
            ));
        }
        players.push(Player {
            name,
            decoding,
            stats: player.stats(),
            prefetch,
            preview,
        });
    }
    let pool = pool::global();
    let (at_work, kept) = pool.counts();
    let cpu = before.and_then(|before| {
        let own = process::cores((before.at, before.cpu), (usage.at, usage.cpu))?;
        let theirs = process::cores(
            (before.at, before.decoders.cpu),
            (usage.at, usage.decoders.cpu),
        )?;
        Some((own, theirs))
    });
    Facts {
        usage,
        cpu,
        uptime: super::STARTED
            .get()
            .map(|started| usage.at.saturating_duration_since(*started)),
        caches: caches.into_iter().map(|(_, cache)| cache).collect(),
        pool: Pool {
            policy: pool.policy(),
            at_work,
            kept,
            background: pool.background(),
            waiting: pool.waiting(),
            stats: pool.stats(),
            playing: pool.playing_share(Instant::now()),
        },
        players,
        windows: Windows {
            players: crate::app::player_windows(cx).len(),
            blocks: blocks.len(),
            all: cx.windows().len(),
        },
        outputs: AudioEngine::outputs(cx),
        casts,
        server: Casting::load(cx),
    }
}

/// A line: what it's about, what's known, and the number kept for its
/// graph, if one is.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub label: String,
    pub value: String,
    pub kept: Option<Kept>,
}

/// A group of lines under its heading.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: &'static str,
    pub lines: Vec<Line>,
}

fn line(label: impl Into<String>, value: impl Into<String>) -> Line {
    Line {
        label: label.into(),
        value: value.into(),
        kept: None,
    }
}

fn graphed(label: &str, value: String, kept: Kept) -> Line {
    Line {
        kept: Some(kept),
        ..line(label, value)
    }
}

/// `count` of `one`, or of `many`: "1 frame", "2 frames".
fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The lines of `facts`, under a heading for each part of the app.
pub fn sections(facts: &Facts) -> Vec<Section> {
    vec![
        Section {
            title: "Process",
            lines: process_lines(facts),
        },
        Section {
            title: "Frame caches",
            lines: cache_lines(facts),
        },
        Section {
            title: "Decoder pool",
            lines: pool_lines(&facts.pool),
        },
        Section {
            title: "Background decoding",
            lines: background_lines(facts),
        },
        Section {
            title: "Players",
            lines: player_lines(&facts.players),
        },
        Section {
            title: "Windows, audio, casting",
            lines: app_lines(facts),
        },
    ]
}

fn process_lines(facts: &Facts) -> Vec<Line> {
    let usage = &facts.usage;
    let mut lines = vec![graphed("Memory", bytes(usage.memory), Kept::Memory)];
    if cfg!(target_os = "macos") {
        let decoders = &usage.decoders;
        lines.push(graphed(
            "Decoder processes",
            format!(
                "{} · {}",
                bytes(decoders.memory),
                counted(decoders.count, "process", "processes")
            ),
            Kept::DecoderMemory,
        ));
    }
    let cpu = match facts.cpu {
        Some((own, theirs)) if cfg!(target_os = "macos") => {
            format!("{} · decoders {}", cores(own), cores(theirs))
        }
        Some((own, _)) => cores(own),
        None => "…".to_owned(),
    };
    lines.push(graphed("CPU", cpu, Kept::Cpu));
    lines.push(line("Threads", usage.threads.to_string()));
    if let Some(uptime) = facts.uptime {
        lines.push(line("Running for", self::uptime(uptime)));
    }
    lines
}

fn cache_lines(facts: &Facts) -> Vec<Line> {
    let used: usize = facts.caches.iter().map(|cache| cache.used).sum();
    let all = format!(
        "{} in {}",
        bytes(used as u64),
        counted(facts.caches.len(), "cache", "caches")
    );
    let mut lines = vec![graphed("All", all, Kept::CacheBytes)];
    lines.extend(facts.caches.iter().map(|cache| {
        line(
            cache.file.clone(),
            format!(
                "{} of {} · {} · {}",
                bytes(cache.used as u64),
                bytes(cache.bound as u64),
                counted(cache.frames, "frame", "frames"),
                counted(cache.players, "player", "players")
            ),
        )
    }));
    lines
}

fn pool_lines(pool: &Pool) -> Vec<Line> {
    let stats = &pool.stats;
    vec![
        line("Policy", policy(pool.policy)),
        graphed(
            "On the GPU",
            format!("{} at work · {} kept", pool.at_work, pool.kept),
            Kept::Decoders,
        ),
        line(
            "Done",
            format!(
                "{} opened · {} reused · {} closed · {} expired",
                stats.opened, stats.reused, stats.closed, stats.expired
            ),
        ),
        line(
            "Peaks",
            format!("{} open · {} kept", stats.peak_open, stats.peak_idle),
        ),
        line(
            "Closing waited",
            format!(
                "{} · {}",
                counted(stats.close_waits as usize, "time", "times"),
                milliseconds(stats.close_waited)
            ),
        ),
        line(
            "Playback takes",
            format!("{}% of the GPU", (pool.playing * 100.).round()),
        ),
    ]
}

fn background_lines(facts: &Facts) -> Vec<Line> {
    let players = &facts.players;
    let prefetching = players.iter().filter_map(|player| player.prefetch);
    let previews = players.iter().filter_map(|player| player.preview);
    let pool = &facts.pool;
    vec![
        line(
            "Prefetching",
            format!(
                "{} decoding · {} started",
                prefetching.clone().filter(|&busy| busy).count(),
                prefetching.count()
            ),
        ),
        line(
            "Previews",
            format!(
                "{} · {} running",
                counted(
                    previews.clone().filter(|&(_, open)| open).count(),
                    "decoder open",
                    "decoders open"
                ),
                counted(
                    previews.filter(|&(running, _)| running).count(),
                    "thread",
                    "threads"
                )
            ),
        ),
        line(
            "Packets",
            format!("{} decoding · {} waiting", pool.background, pool.waiting),
        ),
        line(
            "Waited for room",
            format!(
                "{} · {}",
                counted(pool.stats.admission_waits as usize, "time", "times"),
                milliseconds(pool.stats.admission_waited)
            ),
        ),
    ]
}

fn player_lines(players: &[Player]) -> Vec<Line> {
    if players.is_empty() {
        return vec![line("None", "No file is open")];
    }
    players
        .iter()
        .map(|player| {
            let decoding = match player.decoding {
                Decoding::Nothing => "no video",
                Decoding::Gpu(api) => api,
                Decoding::Cpu => "CPU",
            };
            let stats = &player.stats;
            line(
                player.name.clone(),
                format!(
                    "{decoding} · {} fps · {} queued · {} dropped",
                    stats.shown_fps.round(),
                    stats.queued_frames,
                    stats.dropped
                ),
            )
        })
        .collect()
}

fn app_lines(facts: &Facts) -> Vec<Line> {
    let windows = &facts.windows;
    let mut lines = vec![line(
        "Windows",
        format!(
            "{} · {} · {} in all",
            counted(windows.players, "player window", "player windows"),
            counted(windows.blocks, "block", "blocks"),
            windows.all
        ),
    )];
    lines.extend(facts.outputs.iter().enumerate().map(|(at, (to, players))| {
        let label = if at == 0 {
            "Sound"
        } else {
            "Sound of a device"
        };
        line(
            label,
            format!("{to} · {}", counted(*players, "player", "players")),
        )
    }));
    if facts.casts.is_empty() {
        lines.push(line("Casting", "Nothing"));
    }
    lines.extend(
        (facts.casts.iter()).map(|(block, device)| line("Casting", format!("{block} to {device}"))),
    );
    let server = &facts.server;
    lines.push(line(
        "Stream server",
        format!(
            "{} · {} · {}",
            counted(server.casts, "cast", "casts"),
            counted(server.connections, "connection", "connections"),
            counted(server.jobs, "job", "jobs")
        ),
    ));
    lines
}

/// What a pool's policy has it do.
fn policy(policy: Policy) -> String {
    let admission = match policy.admission {
        Admission::Free => "background free".to_owned(),
        Admission::Cap(most) => format!("background {most} at most"),
        Admission::Adaptive => "background adaptive".to_owned(),
    };
    let closing = if policy.close_apart {
        "closed apart"
    } else {
        "closed in place"
    };
    if policy.reuse {
        format!(
            "{} kept for {} s · {closing} · {admission}",
            policy.idle_max,
            policy.idle_ttl.as_secs()
        )
    } else {
        format!("none kept · {closing} · {admission}")
    }
}

/// `value` with up to `places` decimals, and none it doesn't need.
fn decimals(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// A size in bytes, in the largest of B, KiB, MiB and GiB it is one of,
/// to a tenth.
pub fn bytes(bytes: u64) -> String {
    let units = [("GiB", 1024 * MIB), ("MiB", MIB), ("KiB", 1024)];
    match units.into_iter().find(|&(_, size)| bytes >= size) {
        Some((unit, size)) => format!("{} {unit}", decimals(bytes as f64 / size as f64, 1)),
        None => format!("{bytes} B"),
    }
}

/// Cores kept busy, as a percentage of one, as Activity Monitor has it.
pub fn cores(cores: f64) -> String {
    format!("{}%", (cores * 100.0).round())
}

/// A time to the millisecond.
fn milliseconds(time: Duration) -> String {
    format!("{} ms", time.as_millis())
}

/// How long Plays has run, in its two largest units.
pub fn uptime(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours} h {minutes:02} min")
    } else if minutes > 0 {
        format!("{minutes} min {seconds:02} s")
    } else {
        format!("{seconds} s")
    }
}

#[cfg(test)]
#[path = "tests/telemetry.rs"]
mod tests;
