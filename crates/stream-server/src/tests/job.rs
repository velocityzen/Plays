use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::CastRequest;
use crate::plan::plan;
use crate::profile::{AudioCodec, Profile};
use crate::segments::Timeline;

/// The tone as AC-3 in `hls` segments (the profile's own by default), and
/// its ten segments.
pub(super) fn tone_in(hls: Option<Segments>) -> (Media, Timeline) {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/tone.m4a");
    let source = Source::File(path);
    let mut input = crate::media::Opener::default()
        .open(&source, Arc::default())
        .unwrap();
    let info = MediaInfo::read(&input, &source.location());
    let mut profile = Profile {
        files: Vec::new(),
        audio: vec![AudioCodec::Ac3],
        ..Profile::default()
    };
    profile.hls = hls.or(profile.hls);
    let plan = plan(&info, &CastRequest::new(source.clone(), profile)).unwrap();
    let timeline = crate::segments::timeline(&mut input, &info, &plan, 0.1).unwrap();
    assert_eq!(timeline.len(), 10);
    let media = Media {
        source,
        opener: Default::default(),
        kind: plan.segments(),
        info,
        plan,
        segment: 0.1,
        subtitle_delay: 0.0,
        subtitle_speed: 1.0,
        hvcc: None,
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: decoders::pool::keeping_none(),
    };
    (media, timeline)
}

/// `name` in the fixtures, its video copied into MPEG-TS segments
/// `segment` long, taken to last 12 s.
pub(super) fn copied_in(name: &str, segment: f64) -> Media {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    let source = Source::File(path);
    let input = crate::media::Opener::default()
        .open(&source, Arc::default())
        .unwrap();
    let mut info = MediaInfo::read(&input, &source.location());
    info.duration = Some(12.0);
    let plan = crate::plan::Plan {
        delivery: crate::plan::Delivery::Hls(Segments::Ts),
        video: Some(crate::plan::VideoPlan::Copy {
            stream: 0,
            codec: crate::VideoCodec::H264,
            dolby_vision: false,
        }),
        audio: None,
        subtitles: None,
        audio_delay: 0.0,
        effects: None,
        adjustments: None,
        tone: ::hdr::ToneMapping::default(),
        filters: filters::Filters::default(),
    };
    Media {
        source,
        opener: Default::default(),
        kind: Segments::Ts,
        info,
        plan,
        segment,
        subtitle_delay: 0.0,
        subtitle_speed: 1.0,
        hvcc: None,
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: decoders::pool::keeping_none(),
    }
}

/// A stream's packets: when each shows, in seconds, whether it's a
/// keyframe, and its size.
pub(super) type Packets = Vec<(f64, bool, usize)>;

/// The video packets in MPEG-TS `segment`, in the order they're in, when
/// each shows less the muxer's offset.
pub(super) fn video_in(segment: &[u8]) -> Packets {
    packets_in(segment, ffmpeg::media::Type::Video)
}

/// Its sound's, as `video_in` has its video's.
pub(super) fn sound_in(segment: &[u8]) -> Packets {
    packets_in(segment, ffmpeg::media::Type::Audio)
}

fn packets_in(segment: &[u8], medium: ffmpeg::media::Type) -> Packets {
    if segment.is_empty() {
        return Vec::new();
    }
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "stream-server-video-{}-{}.ts",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, segment).unwrap();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let packets = input
        .packets()
        .filter(|(stream, _)| stream.parameters().medium() == medium)
        .filter_map(|(stream, packet)| {
            let time = packet.pts()? as f64 * f64::from(stream.time_base());
            Some((time - crate::mux::OFFSET, packet.is_key(), packet.size()))
        })
        .collect();
    std::fs::remove_file(&path).ok();
    packets
}

/// One waiting with time left by the clock is woken as it's rung.
#[test]
fn a_wait_with_time_left_is_woken_as_its_rung() {
    let clock = Clock::stepped(Instant::now());
    let deadline = clock.now() + WAIT;
    let (waiting, changed) = (std::sync::Mutex::new(false), Condvar::new());
    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            let mut state = network::lock(&waiting);
            *state = true;
            changed.notify_all();
            wait_until(&changed, state, (deadline, &clock), "late").is_ok()
        });
        let mut state = network::lock(&waiting);
        while !*state {
            state = sync::wait(&changed, state);
        }
        // Waiting, as it let go of the lock: stepped short of the deadline.
        clock.step(WAIT - Duration::from_millis(1));
        changed.notify_all();
        drop(state);
        assert!(waiter.join().unwrap());
    });
}

/// One whose deadline is past by the clock fails as it says, waiting
/// for nothing, though the system's time hasn't passed.
#[test]
fn a_wait_past_its_deadline_fails() {
    let clock = Clock::stepped(Instant::now());
    let deadline = clock.now() + WAIT;
    let (state, changed) = (std::sync::Mutex::new(()), Condvar::new());
    clock.step(WAIT);
    let late = wait_until(&changed, network::lock(&state), (deadline, &clock), "late");
    assert_eq!(
        late.err().map(|err| err.to_string()).as_deref(),
        Some("late")
    );
}
