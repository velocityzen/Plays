use super::*;

#[track_caller]
fn near_sides(seen: &[[f32; 4]], expected: &[[f32; 4]]) {
    assert!(
        seen.len() == expected.len()
            && (seen.iter().flatten())
                .zip(expected.iter().flatten())
                .all(|(seen, expected)| (seen - expected).abs() < 0.01),
        "{seen:?}, not {expected:?}"
    );
}

#[test]
fn bitmaps_drawn_into_a_picture_alone_rise_as_on_a_block_with_no_controls() {
    let style = |position| SubtitleStyle {
        position,
        ..SubtitleStyle::default()
    };
    // A line at the very bottom, across the middle half: its top a tenth
    // up, then as high as the setting has its bottom.
    let low = [0.25, 0.9, 0.5, 0.1];
    let top_of = |position| raise_bitmaps(&[low], &style(position))[0];
    near_sides(&[top_of(0.04)], &[[0.25, 0.86, 0.5, 0.1]]);
    near_sides(&[top_of(0.25)], &[[0.25, 0.65, 0.5, 0.1]]);
    near_sides(
        &[top_of(0.0)],
        &[[0.25, 0.9 - MIN_BOTTOM / LAYOUT_HEIGHT, 0.5, 0.1]],
    );
    // As high as the setting goes, however high it's said to be.
    near_sides(&[top_of(5.0)], &[[0.25, 0.5, 0.5, 0.1]]);

    // A sign at the top, and a line low but above the setting's height,
    // stay where they're put.
    let (sign, high) = ([0.25, 0.05, 0.5, 0.1], [0.25, 0.7, 0.5, 0.1]);
    near_sides(&raise_bitmaps(&[sign, high], &style(0.04)), &[sign, high]);
    // A sign at the top stays where it's put as a line at the bottom rises.
    near_sides(
        &raise_bitmaps(&[sign, low], &style(0.25)),
        &[sign, [0.25, 0.65, 0.5, 0.1]],
    );
    assert!(raise_bitmaps(&[], &style(0.4)).is_empty());
}
