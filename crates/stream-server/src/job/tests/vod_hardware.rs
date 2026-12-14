//! Segments made of video re-encoded, which needs a hardware encoder.

use std::path::PathBuf;

use ::subtitles::SubtitleStyle;
use decoders::pool::{Policy, Pool};

use super::*;
use crate::media::{self, MediaInfo, Source};
use crate::plan::VideoPlan;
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
    let mut input = media::open(&source, Arc::default()).unwrap();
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
    let cuts = crate::segments::cuts(&mut input, &info, &plan, 1.0, &source);
    let media = Media {
        source,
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
            skipped::skip(skipped::Need::Gpu, "nothing here decodes H.264 on a GPU");
            return;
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
