//! A 180° video put in `ignore/`.

use super::super::open::open_best_video;
use super::super::tests::decoding;
use super::super::{Decoders, open_input};
use super::*;
use crate::certificates::Certificates;
use crate::clock::Time;
use crate::source::Source;
use crate::sphere::{Projection, Sphere};

#[test]
fn a_video_with_a_mesh_for_each_eye_opens_as_the_left_one_of_180_degrees() {
    let Some(path) = crate::testing::ignored("360/videojs-vr/video_180.mp4") else {
        return;
    };
    let source = Source::File(path);
    let input = open_input(&source, &Certificates::default(), None, || false).unwrap();
    let options = decoding(None, false);
    let mut decoders = Decoders::new(
        &input,
        options.clone(),
        &source,
        crate::frame_cache::Place::of_its_own(),
    );
    let cover = open_best_video(&input, &mut decoders, &options, (&source, &Time::System));
    assert!(cover.is_none());
    let video = decoders.video.expect("video");
    let says = video.immersive;
    assert_eq!(says.projection(), Projection::Half);
    // Its lens shows 207.5° from side to side.
    let covers = [0.2118, 0., 0.5763, 1.];
    let expected = Spherical {
        projection: SphericalProjection::Equirectangular { covers },
        turned: [0.; 3],
    };
    assert_eq!(says.spherical, Some(expected));

    let size = (1920., 1440.);
    let sphere = Sphere::new(None, &says, size).expect("a sphere");
    assert_eq!(sphere.eye(), [0., 0., 0.5, 1.]);
    // The choice of 180° is the same, and it can still be shown flat.
    let half = Sphere::new(Some(Projection::Half), &says, size);
    assert_eq!(half, Some(sphere));
    assert_eq!(Sphere::new(Some(Projection::Flat), &says, size), None);
}
