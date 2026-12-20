//! Copied records of samples put in `ignore/`.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::*;
use crate::media::{MediaInfo, Source};
use crate::plan;
use crate::profile::{Profile, Segments};
use crate::server::CastRequest;

/// A copied HEVC record whose samples alone carry its parameter sets is
/// given its first keyframe's for fragmented MP4, and not for MPEG-TS,
/// whose samples carry them.
#[test]
fn completes_a_copied_record_for_fragmented_mp4_alone() {
    let Some(path) = crate::tests::ignored("DV8_TEST.mp4") else {
        return;
    };
    let source = Source::File(path);
    let profile = |segments| Profile {
        files: Vec::new(),
        hls: Some(segments),
        video: vec![crate::VideoCodec::Hevc],
        max_size: Some(crate::UHD),
        max_bit_depth: 10,
        hdr: vec![crate::Hdr::Hdr10],
        ..Profile::default()
    };
    for (segments, completed) in [(Segments::Fmp4, true), (Segments::Ts, false)] {
        let mut input = crate::media::Opener::default()
            .open(&source, Arc::new(AtomicBool::new(false)))
            .unwrap();
        let info = MediaInfo::read(&input, &source.location());
        let request = CastRequest::new(source.clone(), profile(segments));
        let plan = plan::plan(&info, &request).unwrap();
        assert!(
            matches!(plan.video, Some(VideoPlan::Copy { .. })),
            "{segments:?}"
        );
        let record = of_copied(&mut input, &plan);
        assert_eq!(record.is_some(), completed, "{segments:?}");
        assert!(record.is_none_or(|record| !lacks_parameter_sets(&record)));
    }
}
