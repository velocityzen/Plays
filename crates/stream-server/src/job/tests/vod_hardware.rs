//! Segments made of video re-encoded, which needs a hardware encoder.

use std::path::PathBuf;

use ::subtitles::SubtitleStyle;
use decoders::pool::{Policy, Pool};

use super::*;
use crate::media::{MediaInfo, Source};
use crate::plan::{Plan, VideoPlan};
use crate::profile::Segments;
use crate::subtitles::SubtitleSource;
use crate::testing::encodes_here;
use crate::{CastRequest, Profile, VideoCodec};

/// The fixture `name` cast as HLS in MPEG-TS, with the subtitles of its
/// track `subtitles` drawn in, if any, its video's decoders from `pool`.
fn re_encoded(name: &str, subtitles: Option<usize>, pool: &'static Pool) -> (Media, Arc<Cuts>) {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    let source = Source::File(path);
    let mut input = crate::media::Opener::default()
        .open(&source, Arc::default())
        .unwrap();
    let info = MediaInfo::read(&input, &source.location());
    let profile = Profile {
        hls: Some(Segments::Ts),
        ..Profile::default()
    };
    let request = CastRequest {
        subtitles: subtitles.map(SubtitleSource::Track),
        ..CastRequest::new(source.clone(), profile)
    };
    let plan = crate::plan::plan(&info, &request).unwrap();
    assert!(
        matches!(plan.video, Some(VideoPlan::Encode { .. })),
        "{name}"
    );
    let cuts = crate::segments::cuts(
        &mut input,
        &info,
        &plan,
        1.0,
        (&source, &Default::default()),
    );
    let media = Media {
        source,
        opener: Default::default(),
        kind: plan.segments(),
        info,
        plan,
        segment: 1.0,
        subtitle_delay: 0.0,
        subtitle_speed: 1.0,
        hvcc: None,
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: pool,
    };
    (media, cuts)
}

/// How many segments a job makes of all of `media`, here, to its end.
fn segments_of(media: &Media, cuts: &Cuts) -> usize {
    let mut made = 0;
    make_segments(media, cuts, 0, &Arc::default(), &mut |product| {
        made += usize::from(matches!(product, Product::Segment(..)));
        true
    })
    .unwrap();
    made
}

/// A pool of its own doing as `policy` says, apart from others'.
fn pool(policy: Policy) -> &'static Pool {
    Box::leak(Box::new(Pool::new(policy)))
}

/// Video re-encoded is decoded on the GPU where it can, with decoders from
/// the pool its media names, given back as its job ends: kept where the
/// pool keeps them, closed where it keeps none.
#[test]
fn decodes_video_it_re_encodes_with_decoders_of_its_pool_given_back_at_the_end() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    for (policy, kept) in [(Policy::POOLED, 1), (Policy::NONE, 0)] {
        let pool = pool(policy);
        let (media, cuts) = re_encoded("clip-dvdsub.mkv", Some(2), pool);
        assert!(segments_of(&media, &cuts) > 1);
        if pool.stats().opened == 0 {
            test_skipped::skip(
                test_skipped::Need::Gpu,
                "nothing here decodes H.264 on a GPU",
            );
            return;
        }
        // Closed, where the pool keeps it, only as it failed.
        if test_skipped::gpu_refused(policy.reuse && pool.stats().closed > 0) {
            continue;
        }
        assert_eq!(pool.stats().opened, 1, "{policy:?}");
        assert_eq!(pool.counts(), (0, kept), "{policy:?}");
    }
}

/// Video no GPU decodes is re-encoded all the same, decoded in software,
/// with no decoder of the pool's.
#[test]
fn decodes_video_the_gpu_cant_in_software() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let pool = pool(Policy::POOLED);
    let (media, cuts) = re_encoded("clip-odd-colors.mkv", None, pool);
    assert!(segments_of(&media, &cuts) > 0);
    assert_eq!(pool.stats().opened, 0, "none on the GPU");
    assert_eq!(pool.counts(), (0, 0));
}

/// Video re-encoded, as a ladder's versions are, cut at the keyframes a
/// copy of it is, shows in each segment the frames the copy's does,
/// whichever job makes it: one from the start, or one from that segment
/// after a seek. MP4 is cut at when its keyframes are decoded, and some
/// frames decoded before a keyframe show after that: they're in the
/// segment before, as the copy's are, in an MP4 whose times start at 0
/// and in one whose edit list starts them earlier, as `clip.mp4`'s does.
/// Where a keyframe has frames after it that show before it, as an open
/// GOP's do, those are in its segment, as the copy's are: FFmpeg seeks
/// such an MP4 to the keyframe before, which they're made from. A device
/// switching between versions gets each frame once.
#[test]
fn re_encoded_video_cut_at_copied_keyframes_shows_what_the_copy_does() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    crate::init();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.mp4");
    let ts = Profile {
        files: Vec::new(),
        hls: Some(Segments::Ts),
        ..Profile::default()
    };
    shows_as_copied(fixture, 1.0, &ts);
    if let Some(sample) = crate::tests::ignored("embeddedmov_textexcerpt.mp4") {
        shows_as_copied(sample, 6.0, &ts);
    }
    if let Some(sample) = crate::tests::ignored("4K60p.mov")
        && encodes_here(VideoCodec::Hevc, true)
    {
        let hevc = Profile {
            video: vec![VideoCodec::H264, VideoCodec::Hevc],
            max_size: Some(crate::UHD),
            max_bit_depth: 10,
            hdr: vec![crate::Hdr::Hlg],
            ..ts
        };
        shows_as_copied(sample, 2.0, &hevc);
    }
}

/// That segments 0 and 1 of the video at `path`, cut at its keyframes
/// into segments `segment` long, show the same frames copied and
/// re-encoded, by a job from the start and by one from segment 1: as the
/// lightest version of the ladder, or as it is where it has none.
fn shows_as_copied(path: PathBuf, segment: f64, profile: &Profile) {
    let source = Source::File(path);
    let name = source.location();
    let mut input = crate::media::Opener::default()
        .open(&source, Arc::default())
        .unwrap();
    let info = MediaInfo::read(&input, &name);
    let request = CastRequest::new(source.clone(), profile.clone());
    let copied = crate::plan::plan(&info, &request).unwrap();
    assert!(
        matches!(copied.video, Some(VideoPlan::Copy { .. })),
        "{name}"
    );
    let timeline = crate::segments::timeline(&mut input, &info, &copied, segment).unwrap();
    assert!(timeline.keyframes.is_some(), "{name}");
    assert!(timeline.len() >= 2, "{name}");
    let cut = (timeline.start(1) * 1000.0).round() as i64;
    let re_encoded = crate::plan::ladder(&info, &request, &copied)
        .pop()
        .unwrap_or_else(|| {
            let mut re_encoded = copied.clone();
            crate::plan::re_encode_video(&mut re_encoded, &info, &request).unwrap();
            re_encoded
        });
    assert!(
        matches!(re_encoded.video, Some(VideoPlan::Encode { .. })),
        "{name}"
    );
    let cuts = Cuts::whole(timeline);
    let media = |plan: Plan| Media {
        source: source.clone(),
        opener: Default::default(),
        kind: plan.segments(),
        info: info.clone(),
        plan,
        segment,
        subtitle_delay: 0.0,
        subtitle_speed: 1.0,
        hvcc: None,
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: decoders::pool::keeping_none(),
    };
    // When the video of segments 0 and 1 shows, as made from `from`.
    let shown = |media: &Media, from: usize| {
        let mut made = BTreeMap::new();
        make_segments(media, &cuts, from, &Arc::default(), &mut |product| {
            if let Product::Segment(segment, bytes) = product {
                let mut times: Vec<i64> = (crate::job::tests::video_in(&bytes).iter())
                    .map(|(time, _, _)| (time * 1000.0).round() as i64)
                    .collect();
                times.sort_unstable();
                made.insert(segment, times);
            }
            !made.contains_key(&1)
        })
        .unwrap();
        made
    };
    let copy = shown(&media(copied), 0);
    let re_encoded = media(re_encoded);
    let (whole, after) = (shown(&re_encoded, 0), shown(&re_encoded, 1));
    assert!(
        copy[&0].last().is_some_and(|last| *last >= cut),
        "{name}: frames shown after the cut, decoded before it"
    );
    assert_eq!(whole[&0], copy[&0], "{name}");
    assert_eq!(whole[&1], copy[&1], "{name}");
    assert_eq!(after[&1], copy[&1], "{name}");
}

/// `media` made as `plan` says: another version of it. Its subtitles are
/// bitmaps, which have no text drawn in.
fn as_planned(media: &Media, plan: Plan) -> Media {
    assert!(media.text.is_none());
    Media {
        source: media.source.clone(),
        opener: Default::default(),
        info: media.info.clone(),
        kind: plan.segments(),
        plan,
        segment: media.segment,
        subtitle_delay: media.subtitle_delay,
        subtitle_speed: media.subtitle_speed,
        hvcc: media.hvcc.clone(),
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: media.decoders,
    }
}

/// When the frames each of `made`'s segments, MPEG-TS, show, in
/// milliseconds: none, in one past where the media ends.
fn frames_of(made: &BTreeMap<usize, Vec<u8>>) -> BTreeMap<usize, Vec<i64>> {
    (made.iter())
        .filter(|(_, bytes)| !bytes.is_empty())
        .map(|(segment, bytes)| {
            let mut times: Vec<i64> = (crate::job::tests::video_in(bytes).iter())
                .map(|(time, _, _)| (time * 1000.0).round() as i64)
                .collect();
            times.sort_unstable();
            (*segment, times)
        })
        .collect()
}

/// What a job made of a version: its segments, and why it wasn't made,
/// where it wasn't.
type Made = (BTreeMap<usize, Vec<u8>>, Option<Error>);

/// What one job makes of the versions `media` has from where `from`
/// says.
fn made_by_one_job(media: &[&Media], from: &[usize], cuts: &Cuts) -> Vec<Made> {
    let mut made: Vec<_> = media.iter().map(|_| (BTreeMap::new(), None)).collect();
    let stops: Vec<AtomicBool> = media.iter().map(|_| AtomicBool::new(false)).collect();
    let mut delivers: Vec<_> = (made.iter_mut())
        .map(|(segments, failed)| {
            move |product| match product {
                Product::Segment(segment, bytes) => {
                    segments.insert(segment, bytes);
                    true
                }
                Product::Failed(err) => {
                    *failed = Some(err);
                    false
                }
                Product::Init(_) => true,
            }
        })
        .collect();
    let mut makings: Vec<Making<'_>> = (media.iter().zip(from).zip(&stops).zip(&mut delivers))
        .map(|(((media, from), stop), deliver)| Making {
            media,
            from: *from,
            stop,
            deliver,
        })
        .collect();
    make_versions(cuts, &Arc::default(), &mut makings).unwrap();
    drop(makings);
    drop(delivers);
    made
}

/// Two versions of video re-encoded, its subtitles drawn into each, one
/// smaller, made by one job, the smaller from a later segment as a version
/// the device moved from is: the source is decoded once, with one decoder
/// of the pool where the GPU decodes it, and each version shows in each
/// segment the frames a job of its own does.
#[test]
fn versions_one_job_makes_share_its_decode_and_show_what_their_own_jobs_do() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let pool = pool(Policy::NONE);
    let (media, cuts) = re_encoded("clip-dvdsub.mkv", Some(2), pool);
    let count = cuts.known().timeline.len();
    assert!(count >= 3, "{count}");
    let mut plan = media.plan.clone();
    if let Some(VideoPlan::Encode { width, height, .. }) = &mut plan.video {
        (*width, *height) = ((*width / 2) & !1, (*height / 2) & !1);
    }
    let smaller = as_planned(&media, plan);
    let both = made_by_one_job(&[&media, &smaller], &[0, 1], &cuts);
    let opened = pool.stats().opened;
    for (made, failed) in &both {
        assert!(failed.is_none(), "{failed:?}");
        assert!(!made.is_empty());
    }
    assert_eq!(
        both[0].0.keys().copied().collect::<Vec<_>>(),
        (0..count).collect::<Vec<_>>()
    );
    assert_eq!(
        both[1].0.keys().copied().collect::<Vec<_>>(),
        (1..count).collect::<Vec<_>>()
    );
    let alone = |media: &Media, from: usize| made_by_one_job(&[media], &[from], &cuts).remove(0).0;
    assert_eq!(frames_of(&both[0].0), frames_of(&alone(&media, 0)));
    assert_eq!(frames_of(&both[1].0), frames_of(&alone(&smaller, 1)));
    if opened == 0 {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    assert_eq!(opened, 1, "one decode for both");
}

/// A version whose video is decoded otherwise than the one a job makes
/// first, as one deinterlaced, isn't made with it, and is told so; the
/// first is made all the same.
#[test]
fn a_version_decoded_otherwise_is_not_made_with_another() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let (media, cuts) = re_encoded("clip-dvdsub.mkv", Some(2), decoders::pool::keeping_none());
    let mut plan = media.plan.clone();
    plan.filters.deinterlace = !plan.filters.deinterlace;
    let deinterlaced = as_planned(&media, plan);
    let both = made_by_one_job(&[&media, &deinterlaced], &[0, 1], &cuts);
    let (made, failed) = &both[1];
    assert!(made.is_empty());
    let failed = failed.as_ref().expect("told it isn't made");
    assert!(failed.to_string().contains("decoded otherwise"), "{failed}");
    assert!(both[0].1.is_none());
    let count = cuts.known().timeline.len();
    assert_eq!(both[0].0.len(), count, "the first made all the same");
}
