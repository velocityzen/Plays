//! Wherever the pointer went before, the picture where it rests is of the
//! frame there.

use std::sync::LazyLock;

use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{ByHand, frame};
use super::*;

/// A clip, how long it is in seconds, and each of its frames, 25 a second,
/// decoded one after another.
struct Clip {
    name: &'static str,
    end: f64,
    frames: Vec<Vec<u8>>,
}

impl Clip {
    fn new(name: &'static str, end: f64) -> Self {
        let mut by_hand = ByHand::new(name, end, false);
        let frames = (0..(end * 25.0) as usize)
            .map(|index| pixels(&by_hand.rest(middle(index))))
            .collect();
        Self { name, end, frames }
    }
}

/// One keyframe for all of it, and one a second.
static CLIPS: LazyLock<[Clip; 2]> = LazyLock::new(|| {
    [
        Clip::new("clip-one-key.mp4", 6.0),
        Clip::new("clip-no-duration.mkv", 12.0),
    ]
});

/// Halfway through frame `index`, in seconds.
fn middle(index: usize) -> f64 {
    (index as f64 + 0.5) / 25.0
}

fn pixels(thumbnail: &Thumbnail) -> Vec<u8> {
    thumbnail.image.as_bytes(0).unwrap().to_vec()
}

#[hegel::test]
fn wherever_the_pointer_went_it_rests_on_the_frame_there(tc: TestCase) {
    let clip = &CLIPS[tc.draw(gs::integers::<usize>().max_value(1))];
    let mut by_hand = ByHand::new(clip.name, clip.end, false);
    let spots = gs::integers::<usize>().max_value(clip.frames.len() - 1);
    for _ in 0..tc.draw(gs::integers::<usize>().min_value(1).max_value(8)) {
        let index = tc.draw(&spots);
        if tc.draw(gs::booleans()) {
            by_hand.pass(middle(index));
            continue;
        }
        let shown = by_hand.rest(middle(index));
        assert_eq!(frame(&shown), index as i64);
        assert!(
            pixels(&shown) == clip.frames[index],
            "frame {index} differs"
        );
    }
}
