//! The state that the telemetry window shows, and the lines of text for it.
//!
//! [`read`] reads the state of the app as [`Facts`], and [`sections`] turns it
//! into lines under headings.

use std::sync::Arc;
use std::time::{Duration, Instant};

use decoders::pool::{Admission, Policy, Stats};
use gpui::App;
use stream_server::Load;

use super::process::{self, Usage};
use crate::audio::AudioEngine;
use crate::cast::Casting;
use crate::resources::Resources;
use media::frame_cache::FrameCache;
use media::player::PlaybackStats;

/// The number of bytes in a mebibyte.
pub const MIB: u64 = 1024 * 1024;

/// The state of the app at one moment.
#[derive(Clone, Debug)]
pub struct Facts {
    pub usage: Usage,
    /// The average number of CPU cores that were busy since the last reading,
    /// for the process and for its decoder processes. `None` for the first
    /// reading.
    pub cpu: Option<(f64, f64)>,
    /// The time since Plays started. `None` until [`started`](super::started)
    /// is called.
    pub uptime: Option<Duration>,
    /// The frame caches, in the order of their first players.
    pub caches: Vec<Cache>,
    pub pool: Pool,
    pub players: Vec<Player>,
    pub windows: Windows,
    /// The audio outputs, with the output of the app first. Each has the place
    /// where its sound goes, and the number of players that it mixes.
    pub outputs: Vec<(String, usize)>,
    /// The blocks that cast. Each has the title of the block, and the name and
    /// protocol of the device.
    pub casts: Vec<(String, String)>,
    pub server: Load,
}

/// The state of a frame cache.
#[derive(Clone, Debug, PartialEq)]
pub struct Cache {
    /// The name of the file of its first player.
    pub file: String,
    /// The number of players that share it.
    pub players: usize,
    /// The number of frames in it.
    pub frames: usize,
    /// The size of its frames, in bytes.
    pub used: usize,
    /// The largest size that it can have, in bytes.
    pub bound: usize,
}

/// The pool of hardware decoders that players share.
#[derive(Clone, Copy, Debug)]
pub struct Pool {
    pub policy: Policy,
    /// The number of decoders that work now.
    pub at_work: usize,
    /// The number of unused decoders that the pool keeps for reuse.
    pub kept: usize,
    /// The number of background packets that decode now.
    pub background: usize,
    /// The number of background packets that wait for capacity.
    pub waiting: usize,
    pub stats: Stats,
    /// The part of the capacity of the hardware that playback takes now, from
    /// 0 to 1.
    pub playing: f64,
}

/// The player of a block.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub name: String,
    pub decoding: Decoding,
    pub stats: PlaybackStats,
    /// Whether prefetching decodes now. `None` until prefetching starts.
    pub prefetch: Option<bool>,
    /// The state of previews: whether their thread runs, and whether it holds
    /// a decoder. `None` until previews start.
    pub preview: Option<(bool, bool)>,
}

/// How a player decodes its video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoding {
    /// There is no video, or the file has not opened yet.
    Nothing,
    /// On the GPU, through the API with this name.
    Gpu(&'static str),
    Cpu,
}

/// The numbers of open windows and blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Windows {
    pub players: usize,
    pub blocks: usize,
    /// The number of all windows, including Settings and the telemetry window.
    pub all: usize,
}

/// A number that the telemetry window keeps a graph of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Memory,
    DecoderMemory,
    Cpu,
    CacheBytes,
    Decoders,
}

impl Kept {
    /// All numbers with a graph, in the order in which the window stores them.
    pub const ALL: [Self; 5] = [
        Self::Memory,
        Self::DecoderMemory,
        Self::Cpu,
        Self::CacheBytes,
        Self::Decoders,
    ];

    /// Returns `value` as text, with the unit of this number.
    pub fn shown(self, value: f64) -> String {
        match self {
            Self::Memory | Self::DecoderMemory | Self::CacheBytes => bytes(value as u64),
            Self::Cpu => cores(value),
            Self::Decoders => format!("{value}"),
        }
    }
}

impl Facts {
    /// Returns the current value of `kept`, or `None` if it is not known.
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

/// Reads the state of the app.
///
/// `usage` is the current use of the process, and `before` is the use at the
/// last reading, to calculate the CPU use.
pub fn read(usage: Usage, before: Option<&Usage>, cx: &App) -> Facts {
    let blocks = crate::player_window::all::blocks(cx);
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
    let pool = &Resources::of(cx).media.decoders;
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

/// A line of the window: a label, a value, and the number whose graph it
/// shows, if there is one.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub label: String,
    pub value: String,
    pub kept: Option<Kept>,
}

/// A heading with its lines.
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

/// Returns the lines for `facts`, under one heading for each part of the app.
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

/// Returns a size as text in B, KiB, MiB or GiB, with at most one decimal.
pub fn bytes(bytes: u64) -> String {
    let units = [("GiB", 1024 * MIB), ("MiB", MIB), ("KiB", 1024)];
    match units.into_iter().find(|&(_, size)| bytes >= size) {
        Some((unit, size)) => format!("{} {unit}", decimals(bytes as f64 / size as f64, 1)),
        None => format!("{bytes} B"),
    }
}

/// Returns a number of busy cores as a percentage of one core, as Activity
/// Monitor shows it.
pub fn cores(cores: f64) -> String {
    format!("{}%", (cores * 100.0).round())
}

/// A time to the millisecond.
fn milliseconds(time: Duration) -> String {
    format!("{} ms", time.as_millis())
}

/// Returns a time as text in its two largest units, such as hours and minutes.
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
