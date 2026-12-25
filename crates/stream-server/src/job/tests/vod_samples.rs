//! Segments of files put in `ignore/`.

use std::path::Path;
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::VideoCodec;
use crate::job::tests::copied_in;
use crate::media::{MediaInfo, Source};
use crate::plan::VideoPlan;
use crate::profile::Segments;

/// `path`'s video, of `codec`, copied into `kind`'s segments, and its cuts,
/// each about `segment` seconds.
fn copied(path: &Path, codec: VideoCodec, kind: Segments, segment: f64) -> (Media, Arc<Cuts>) {
    let mut media = copied_in("clip-no-duration.mkv", segment);
    media.source = Source::File(path.to_path_buf());
    let mut input = (media.opener.open(&media.source, Arc::default())).unwrap();
    media.info = MediaInfo::read(&input, &media.source.location());
    media.kind = kind;
    media.plan.delivery = crate::plan::Delivery::Hls(kind);
    media.plan.video = Some(VideoPlan::Copy {
        stream: 0,
        codec,
        dolby_vision: false,
    });
    let cuts = crate::segments::cuts(
        &mut input,
        &media.info,
        &media.plan,
        segment,
        (&media.source, &Default::default()),
    );
    (media, cuts)
}

/// Segments `from` to `last` as a job from there makes them, each opening
/// alone.
fn made(media: &Media, cuts: &Cuts, from: usize, last: usize) -> Vec<Vec<u8>> {
    let (mut init, mut made) = (Vec::new(), Vec::new());
    make_segments(media, cuts, from, &Arc::default(), &mut |product| {
        match product {
            Product::Init(bytes) => init = bytes.to_vec(),
            Product::Segment(segment, bytes) => {
                made.push([&init[..], &bytes].concat());
                return segment < last;
            }
            Product::Failed(err) => panic!("{err}"),
        }
        true
    })
    .unwrap_or_else(|err| panic!("from {from}: {err}"));
    made
}

/// When each packet of `segment` shows and is decoded, in milliseconds.
fn times(segment: &[u8]) -> Vec<(i64, i64)> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "stream-server-times-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, segment).unwrap();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let times = (input.packets())
        .map(|(stream, packet)| {
            let ms = |at: i64| (at as f64 * f64::from(stream.time_base()) * 1000.0).round() as i64;
            let shows = ms(packet.pts().expect("it says when it shows"));
            (shows, packet.dts().map_or(shows, ms))
        })
        .collect();
    std::fs::remove_file(&path).ok();
    times
}

/// Segments 0 to 4 of `path`, made by a job from the start and by one from
/// each: their pictures show at the same times, and each is decoded after
/// the one before, across segments too, whichever job made them.
fn alike_wherever_a_job_starts(path: &Path, codec: VideoCodec, kind: Segments, segment: f64) {
    let (media, cuts) = copied(path, codec, kind, segment);
    let all: Vec<_> = (made(&media, &cuts, 0, 4).iter())
        .map(|segment| times(segment))
        .collect();
    assert_eq!(all.len(), 5);
    for from in 0..5 {
        let alone = times(&made(&media, &cuts, from, from)[0]);
        let shows = |times: &[(i64, i64)]| times.iter().map(|(pts, _)| *pts).collect::<Vec<_>>();
        assert_eq!(shows(&alone), shows(&all[from]), "{kind:?} from {from}");
        let before = from
            .checked_sub(1)
            .map(|before| *all[before].last().unwrap());
        let after = all.get(from + 1).map(|after| after[0]);
        let decoded: Vec<i64> = (before.iter().chain(&alone).chain(&after))
            .map(|(_, dts)| *dts)
            .collect();
        assert!(
            decoded.is_sorted_by(|a, b| a < b),
            "{kind:?} from {from}: {decoded:?}"
        );
        assert!(alone.iter().all(|(pts, dts)| dts <= pts), "{alone:?}");
    }
}

/// Matroska keeps no decoding times, and FFmpeg finds none for the first
/// pictures after a seek: a film whose keyframes show after pictures decoded
/// after them is cut alike wherever a job starts.
#[test]
fn a_film_in_matroska_with_open_gops_is_cut_alike_wherever_a_job_starts() {
    let Some(path) = crate::tests::ignored("DV FEL Power Rangers Credits Test.mkv") else {
        return;
    };
    for kind in [Segments::Ts, Segments::Fmp4] {
        alike_wherever_a_job_starts(&path, VideoCodec::Hevc, kind, 2.0);
    }
}

/// So is MPEG-2 with them, as a DVD's: FFmpeg has its first keyframe decoded
/// as it shows, after the pictures shown before it.
#[test]
fn mpeg_2_in_matroska_with_open_gops_is_cut_alike_wherever_a_job_starts() {
    let Some(sample) = crate::tests::ignored("subtitles/scte20.ts") else {
        return;
    };
    let path = std::env::temp_dir().join(format!("stream-server-mpeg2-{}.mkv", std::process::id()));
    let made = crate::testing::ffmpeg()
        .args(["-loglevel", "error", "-y", "-i"])
        .arg(sample)
        .args(["-map", "0:v", "-c", "copy"])
        .arg(&path)
        .status()
        .expect("ffmpeg puts it in Matroska");
    assert!(made.success());
    alike_wherever_a_job_starts(&path, VideoCodec::Mpeg2, Segments::Ts, 1.0);
    std::fs::remove_file(&path).ok();
}
