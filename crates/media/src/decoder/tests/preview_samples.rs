//! Files put in `ignore/`.

use super::tests::{exact, previewing_with, size};
use super::*;

#[test]
fn a_big_picture_is_made_small() {
    let Some(path) = crate::testing::ignored("4K60p.mov") else {
        return;
    };
    let (_preview, previewing) = previewing_with(&path, 10.0, true, (IDLE, Time::System));
    let thumbnail = exact(&previewing, 1.0);
    let (width, height) = size(&thumbnail.image);
    assert!(
        (i64::from(LONG_SIDE) - i64::from(width)).abs() <= 2 && height < width,
        "{width}x{height}"
    );
}
