use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::testing::broken_bytes;

/// The header of an index, as VobSub writes it.
const WHOLE: &[u8] = b"# VobSub index file, v7 (do not modify this line!)
size: 720x480
org: -12, 34
scale: 100%, 100%
alpha: 100%
smooth: OFF
fadein/out: 50, 50
align: OFF at LEFT TOP
time offset: 0
forced subs: ON
palette: 000000, 828282, 828282, 828282, 828282, 828282, 828282, ffffff
custom colors: ON, tridx: 1000, colors: 000000, ff0000, 00ff00, 0000ff
langidx: 0
";

/// A broken header says of each subpicture whether it shows, where, and in
/// which colors: opaque, or none at all.
#[hegel::test]
fn a_broken_index_places_and_colors_any_subpicture(tc: TestCase) {
    let whole = Index::of(WHOLE);
    assert!(whole.forced_only && whole.origin == (-12, 34) && whole.colors.is_some());
    let index = Index::of(&broken_bytes(&tc, WHOLE));
    assert!(index.shows(true));
    let at = gs::sampled_from(vec![i32::MIN, -1, 0, 719, i32::MAX]);
    let (x, y) = index.place((tc.draw(&at), tc.draw(&at)));
    let moved = |to: i32, by: i32| {
        if by < 0 {
            to < i32::MAX
        } else {
            to >= i32::MIN + by
        }
    };
    assert!(moved(x, index.origin.0) && moved(y, index.origin.1));
    let own = [1, 2, 3, 4];
    let palette = index.palette(&own);
    assert_eq!(palette.len(), 4);
    assert!(
        palette == own
            || palette
                .iter()
                .all(|&color| color == 0 || color >> 24 == 0xFF)
    );
}
