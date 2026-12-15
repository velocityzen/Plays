use std::time::{Duration, Instant};

use super::*;

#[test]
fn numbers_read_as_people_write_them() {
    assert_eq!(bytes(0), "0 B");
    assert_eq!(bytes(1023), "1023 B");
    assert_eq!(bytes(1536), "1.5 KiB");
    assert_eq!(bytes(412 * MIB), "412 MiB");
    assert_eq!(bytes(1_288_490_189), "1.2 GiB");
    assert_eq!(cores(0.0), "0%");
    assert_eq!(cores(1.434), "143%");
    assert_eq!(uptime(Duration::from_secs(42)), "42 s");
    assert_eq!(uptime(Duration::from_secs(3 * 60 + 5)), "3 min 05 s");
    assert_eq!(
        uptime(Duration::from_secs(2 * 3600 + 7 * 60 + 9)),
        "2 h 07 min"
    );
}

fn facts() -> Facts {
    let at = Instant::now();
    let stats = PlaybackStats {
        shown_fps: 29.97,
        shown: 300,
        dropped: 2,
        lateness: None,
        queued_frames: 8,
        queued_audio: 0.5,
        read_ahead: 1.0,
    };
    Facts {
        usage: Usage {
            at,
            memory: 412 * MIB,
            cpu: Duration::from_secs(3),
            threads: 41,
            decoders: process::Decoders {
                count: 2,
                memory: 96 * MIB,
                cpu: Duration::from_secs(1),
            },
        },
        cpu: Some((1.434, 0.12)),
        uptime: Some(Duration::from_secs(185)),
        caches: vec![
            Cache {
                file: "clip.mp4".to_owned(),
                players: 2,
                frames: 120,
                used: 300 * MIB as usize,
                bound: 1024 * MIB as usize,
            },
            Cache {
                file: "tone.m4a".to_owned(),
                players: 1,
                frames: 0,
                used: 0,
                bound: 512 * MIB as usize,
            },
        ],
        pool: Pool {
            policy: Policy::POOLED,
            at_work: 2,
            kept: 1,
            background: 1,
            waiting: 3,
            stats: Stats {
                opened: 5,
                reused: 4,
                closed: 2,
                expired: 1,
                peak_open: 3,
                peak_idle: 1,
                close_waits: 1,
                close_waited: Duration::from_millis(12),
                admission_waits: 7,
                admission_waited: Duration::from_millis(40),
            },
            playing: 0.25,
        },
        players: vec![
            Player {
                name: "clip".to_owned(),
                decoding: Decoding::Gpu("VideoToolbox"),
                stats,
                prefetch: Some(true),
                preview: Some((true, true)),
            },
            Player {
                name: "clip 2".to_owned(),
                decoding: Decoding::Cpu,
                stats,
                prefetch: Some(false),
                preview: None,
            },
            Player {
                name: "tone".to_owned(),
                decoding: Decoding::Nothing,
                stats,
                prefetch: None,
                preview: Some((true, false)),
            },
        ],
        windows: Windows {
            players: 1,
            blocks: 3,
            all: 2,
        },
        outputs: vec![("Speakers · 48 kHz".to_owned(), 3)],
        casts: vec![("clip".to_owned(), "Living Room (Chromecast)".to_owned())],
        server: Load {
            casts: 1,
            connections: 2,
            jobs: 1,
        },
    }
}

/// The lines of the section titled `title`, each as its label and value.
fn lines_of(facts: &Facts, title: &str) -> Vec<(String, String)> {
    sections(facts)
        .into_iter()
        .find(|section| section.title == title)
        .expect(title)
        .lines
        .into_iter()
        .map(|line| (line.label, line.value))
        .collect()
}

fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    (pairs.iter())
        .map(|&(label, value)| (label.to_owned(), value.to_owned()))
        .collect()
}

#[test]
fn a_heading_for_each_part_of_the_app_in_turn() {
    let titles: Vec<_> = sections(&facts())
        .iter()
        .map(|section| section.title)
        .collect();
    assert_eq!(
        titles,
        [
            "Process",
            "Frame caches",
            "Decoder pool",
            "Background decoding",
            "Players",
            "Windows, audio, casting",
        ]
    );
}

#[test]
fn the_process_says_its_memory_cpu_threads_and_how_long_it_has_run() {
    let mut expected = vec![("Memory", "412 MiB")];
    if cfg!(target_os = "macos") {
        expected.push(("Decoder processes", "96 MiB · 2 processes"));
        expected.push(("CPU", "143% · decoders 12%"));
    } else {
        expected.push(("CPU", "143%"));
    }
    expected.extend([("Threads", "41"), ("Running for", "3 min 05 s")]);
    assert_eq!(lines_of(&facts(), "Process"), pairs(&expected));
}

#[test]
fn before_a_second_read_the_cpu_is_not_known_nor_is_the_time_run_without_a_start() {
    let facts = Facts {
        cpu: None,
        uptime: None,
        ..facts()
    };
    let lines = lines_of(&facts, "Process");
    assert!(
        lines.contains(&("CPU".to_owned(), "…".to_owned())),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|(label, _)| label == "Running for"),
        "{lines:?}"
    );
    assert_eq!(facts.kept(Kept::Cpu), None);
}

#[test]
fn each_frame_cache_says_what_it_keeps_of_what_it_may_and_all_of_them_together() {
    assert_eq!(
        lines_of(&facts(), "Frame caches"),
        pairs(&[
            ("All", "300 MiB in 2 caches"),
            ("clip.mp4", "300 MiB of 1 GiB · 120 frames · 2 players"),
            ("tone.m4a", "0 B of 512 MiB · 0 frames · 1 player"),
        ])
    );
    assert_eq!(facts().kept(Kept::CacheBytes), Some(300. * MIB as f64));
}

#[test]
fn the_pool_says_its_policy_what_it_holds_and_what_it_has_done() {
    assert_eq!(
        lines_of(&facts(), "Decoder pool"),
        pairs(&[
            ("Policy", "4 kept for 10 s · closed apart · background free"),
            ("On the GPU", "2 at work · 1 kept"),
            ("Done", "5 opened · 4 reused · 2 closed · 1 expired"),
            ("Peaks", "3 open · 1 kept"),
            ("Closing waited", "1 time · 12 ms"),
            ("Playback takes", "25% of the GPU"),
        ])
    );
    assert_eq!(facts().kept(Kept::Decoders), Some(3.));
}

#[test]
fn a_pool_that_keeps_none_says_so_and_how_it_lets_the_background_in() {
    let policy = |admission| Policy {
        admission,
        ..Policy::NONE
    };
    assert_eq!(
        policy_of(Policy::NONE),
        "none kept · closed in place · background free"
    );
    assert_eq!(
        policy_of(policy(Admission::Cap(2))),
        "none kept · closed in place · background 2 at most"
    );
    assert_eq!(
        policy_of(policy(Admission::Adaptive)),
        "none kept · closed in place · background adaptive"
    );
}

fn policy_of(policy: Policy) -> String {
    super::policy(policy)
}

#[test]
fn the_background_counts_what_prefetches_and_previews_and_the_packets_let_in() {
    assert_eq!(
        lines_of(&facts(), "Background decoding"),
        pairs(&[
            ("Prefetching", "1 decoding · 2 started"),
            ("Previews", "1 decoder open · 2 threads running"),
            ("Packets", "1 decoding · 3 waiting"),
            ("Waited for room", "7 times · 40 ms"),
        ])
    );
}

#[test]
fn each_player_says_how_it_decodes_and_how_it_plays() {
    assert_eq!(
        lines_of(&facts(), "Players"),
        pairs(&[
            ("clip", "VideoToolbox · 30 fps · 8 queued · 2 dropped"),
            ("clip 2", "CPU · 30 fps · 8 queued · 2 dropped"),
            ("tone", "no video · 30 fps · 8 queued · 2 dropped"),
        ])
    );
}

#[test]
fn with_no_file_open_there_are_no_players_caches_or_casts() {
    let facts = Facts {
        caches: Vec::new(),
        players: Vec::new(),
        casts: Vec::new(),
        server: Load::default(),
        ..facts()
    };
    assert_eq!(
        lines_of(&facts, "Players"),
        pairs(&[("None", "No file is open")])
    );
    assert_eq!(
        lines_of(&facts, "Frame caches"),
        pairs(&[("All", "0 B in 0 caches")])
    );
    let app = lines_of(&facts, "Windows, audio, casting");
    assert!(
        app.contains(&("Casting".to_owned(), "Nothing".to_owned())),
        "{app:?}"
    );
    assert!(
        app.contains(&(
            "Stream server".to_owned(),
            "0 casts · 0 connections · 0 jobs".to_owned()
        )),
        "{app:?}"
    );
}

#[test]
fn the_app_says_its_windows_where_each_output_plays_and_what_casts() {
    let facts = Facts {
        outputs: vec![
            ("Speakers · 48 kHz".to_owned(), 2),
            ("Headphones · 44.1 kHz".to_owned(), 1),
        ],
        ..facts()
    };
    assert_eq!(
        lines_of(&facts, "Windows, audio, casting"),
        pairs(&[
            ("Windows", "1 player window · 3 blocks · 2 in all"),
            ("Sound", "Speakers · 48 kHz · 2 players"),
            ("Sound of a device", "Headphones · 44.1 kHz · 1 player"),
            ("Casting", "clip to Living Room (Chromecast)"),
            ("Stream server", "1 cast · 2 connections · 1 job"),
        ])
    );
}

#[test]
fn the_numbers_kept_are_written_as_their_lines_write_them() {
    assert_eq!(Kept::Memory.shown(412. * MIB as f64), "412 MiB");
    assert_eq!(Kept::Cpu.shown(1.434), "143%");
    assert_eq!(Kept::Decoders.shown(3.), "3");
    let facts = facts();
    assert_eq!(facts.kept(Kept::Memory), Some(412. * MIB as f64));
    assert_eq!(facts.kept(Kept::DecoderMemory), Some(96. * MIB as f64));
    assert_eq!(facts.kept(Kept::Cpu), Some(1.434));
}
