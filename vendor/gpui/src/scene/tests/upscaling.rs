//! Plays: how `Upscaling` numbers each way of scaling up.

use super::*;

/// A picture is scaled up smoothly, as gpui draws it, unless it's given
/// another way, and each way is numbered as the shaders read it.
#[test]
fn smooth_is_the_default_and_each_way_is_numbered_as_the_shaders_read_it() {
    assert_eq!(Upscaling::default(), Upscaling::Smooth);
    let numbers = [Upscaling::Smooth, Upscaling::Sharp, Upscaling::Nearest].map(|way| way as u32);
    assert_eq!(numbers, [0, 1, 2]);
}
