//! Plays: where a sprite's corners sample its picture, as a
//! `ContentTransform` says.

use super::*;

/// Where the point `at` of a sprite, in fractions of its width and height,
/// samples its picture, in fractions of the picture, as the shaders'
/// `content_position` finds it.
fn sampled(content: ContentTransform, [x, y]: [f32; 2]) -> [f32; 2] {
    let ContentTransform {
        origin,
        across,
        down,
    } = content;
    [
        origin[0] + x * across[0] + y * down[0],
        origin[1] + x * across[1] + y * down[1],
    ]
}

/// A sprite's four corners: top left, top right, bottom left, bottom
/// right.
const CORNERS: [[f32; 2]; 4] = [[0., 0.], [1., 0.], [0., 1.], [1., 1.]];

/// The identity samples each corner of the picture at the same corner of
/// the sprite, so it shows the whole picture as it is, and it's what a
/// sprite has unless it's given another.
#[test]
fn the_identity_shows_the_whole_picture_as_it_is_and_is_the_default() {
    for corner in CORNERS {
        assert_eq!(sampled(ContentTransform::IDENTITY, corner), corner);
    }
    assert_eq!(ContentTransform::default(), ContentTransform::IDENTITY);
}
