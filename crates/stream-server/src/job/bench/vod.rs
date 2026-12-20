//! Benchmarks of a job, ignored, so the suite leaves them out.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ::subtitles::SubtitleStyle;

use super::*;
use crate::media::{MediaInfo, Source};
use crate::plan::VideoPlan;
use crate::profile::Segments;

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

/// Re-encoding for a cast, end to end, as a job makes its first minute's
/// segments of a 4K clip in `ignore/`: how much faster than real time, and
/// the CPU each second of video takes in this process (VideoToolbox's own
/// processes aside). Run it with:
///
/// ```text
/// cargo test -p stream-server bench_reencoding -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a benchmark"]
fn bench_reencoding() {
    use crate::{CastRequest, Profile, VideoCodec};
    let clips = [
        (
            "hevc-4k60",
            "bench/Test Jellyfin 4K HEVC 8bit 40M.mp4",
            VideoCodec::H264,
        ),
        (
            "avc-4k60",
            "bench/Test Jellyfin 4K AVC 40M.mp4",
            VideoCodec::Hevc,
        ),
        (
            "avc-4k30",
            "bench/bbb_sunflower_2160p_30fps_normal.mp4",
            VideoCodec::Hevc,
        ),
        ("hevc10-4k60", "4K60p.mov", VideoCodec::H264),
    ];
    println!(
        "{:<12} {:>6} {:>4} {:>8} {:>9} {:>10}",
        "clip", "to", "on", "video s", "x real", "cpu s/s"
    );
    // On macOS, converted by the GPU's pass, then on the CPU as before it.
    let ways: &[bool] = if cfg!(target_os = "macos") {
        &[false, true]
    } else {
        &[true]
    };
    for ((name, path, to), &on_cpu) in clips
        .into_iter()
        .flat_map(|clip| ways.iter().map(move |way| (clip, way)))
    {
        crate::encode::ON_CPU.set(on_cpu);
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../ignore")
            .join(path);
        if !path.exists() {
            eprintln!("skipped {name}: {} is absent", path.display());
            continue;
        }
        crate::init();
        let source = Source::File(path);
        let mut input = crate::media::Opener::default()
            .open(&source, Arc::default())
            .unwrap();
        let mut info = MediaInfo::read(&input, &source.location());
        info.find_enhancements(&mut input);
        let profile = Profile {
            video: vec![to],
            hls: Some(Segments::Ts),
            ..Profile::default()
        };
        let plan = crate::plan::plan(&info, &CastRequest::new(source.clone(), profile)).unwrap();
        assert!(
            matches!(plan.video, Some(VideoPlan::Encode { .. })),
            "{name}"
        );
        let opener = crate::media::Opener::default();
        let cuts = crate::segments::cuts(&mut input, &info, &plan, 6.0, (&source, &opener));
        drop(input);
        let media = Media {
            source,
            opener,
            kind: plan.segments(),
            info,
            plan,
            segment: 6.0,
            subtitle_delay: 0.0,
            subtitle_speed: 1.0,
            hvcc: None,
            text: None,
            subtitle_style: SubtitleStyle::default(),
            decoders: decoders::pool::keeping_none(),
        };
        let mut made = 0;
        let (start, cpu) = (Instant::now(), cpu_time());
        make_segments(&media, &cuts, 0, &Arc::default(), &mut |product| {
            if let Product::Segment(..) = product {
                made += 1;
            }
            made < 10
        })
        .unwrap();
        let (wall, cpu) = (
            start.elapsed().as_secs_f64(),
            (cpu_time() - cpu).as_secs_f64(),
        );
        let timeline = cuts.known().timeline;
        let video = timeline.starts.get(made).copied().unwrap_or(timeline.end) - timeline.starts[0];
        println!(
            "{name:<12} {:>6} {:>4} {video:>8.1} {:>9.2} {:>10.2}",
            format!("{to:?}"),
            if on_cpu { "cpu" } else { "gpu" },
            video / wall,
            cpu / video
        );
    }
}
