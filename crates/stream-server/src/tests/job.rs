use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use crate::CastRequest;
use crate::media;
use crate::plan::plan;
use crate::profile::{AudioCodec, Profile};
use crate::segments::Timeline;

/// The tone as AC-3 in `hls` segments (the profile's own by default), and
/// its ten segments.
pub(super) fn tone_in(hls: Option<Segments>) -> (Media, Timeline) {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/tone.m4a");
    let source = Source::File(path);
    let mut input = media::open(&source, Arc::default()).unwrap();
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
        kind: plan.segments(),
        info,
        plan,
        segment: 0.1,
        subtitle_delay: 0.0,
        hvcc: None,
        text: None,
    };
    (media, timeline)
}
