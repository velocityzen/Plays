use super::*;

/// A device at `level`, not muted, with the block at `block`.
fn at(level: f32, block: f32) -> Loudness {
    Loudness::new(level, false, block)
}

/// Where it's set for the block at `block`, given levels as they are.
fn set(loudness: &mut Loudness, block: f32) -> Option<f32> {
    let level = loudness.set(block, |level| level)?;
    Some((level * 1000.0).round() / 1000.0)
}

#[test]
fn above_full_the_block_leaves_the_device_where_full_does() {
    let mut loud = at(0.4, 1.5);
    assert_eq!(set(&mut loud, 1.0), None, "as loud as it was");
    assert_eq!(set(&mut loud, 2.0), None);
    assert_eq!(set(&mut loud, 0.5), Some(0.2));
    assert_eq!(set(&mut loud, 1.75), Some(0.4));
}

#[test]
fn the_blocks_volume_scales_the_devices() {
    let mut half = at(0.3, 0.5);
    assert_eq!(set(&mut half, 0.5), None, "where it was, when cast");
    assert_eq!(set(&mut half, 1.0), Some(0.6));
    assert_eq!(set(&mut half, 0.0), Some(0.0));
    let mut loud = at(0.8, 0.5);
    assert_eq!(set(&mut loud, 0.5), None);
    assert_eq!(set(&mut loud, 0.6), Some(0.6), "never louder than it goes");
    assert_eq!(
        set(&mut at(0.3, 0.0), 0.5),
        Some(0.15),
        "a silent block leaves the device where it is"
    );
}

#[test]
fn turned_on_the_device_the_blocks_scales_that() {
    let mut loudness = at(0.3, 0.5);
    loudness.heard(0.4, false);
    assert_eq!(set(&mut loudness, 1.0), Some(0.8));
    loudness.heard(0.801, false);
    assert_eq!(set(&mut loudness, 0.5), Some(0.4), "as it was set");
    loudness.heard(0.9, false);
    assert_eq!(set(&mut loudness, 0.9), None, "there already");
}

/// What a device says of where it was set comes late, after it was set on
/// from there: not turned by anyone.
#[test]
fn what_it_says_late_isnt_taken_for_its_being_turned() {
    let mut loudness = at(0.5, 1.0);
    for block in [0.8, 0.6, 0.4] {
        set(&mut loudness, block);
    }
    loudness.heard(0.5, false);
    loudness.heard(0.4, false);
    assert_eq!(set(&mut loudness, 0.9), Some(0.45));
    for late in [0.3, 0.2, 0.45] {
        loudness.heard(late, false);
    }
    assert_eq!(set(&mut loudness, 1.0), Some(0.5));
    // Heard there by then, it's turned back to where it was before.
    loudness.heard(0.5, false);
    loudness.heard(0.2, false);
    assert_eq!(set(&mut loudness, 0.5), Some(0.1));
}

#[test]
fn a_device_of_few_levels_is_set_only_to_another() {
    let tenths = |level: f32| (level * 10.0).round() / 10.0;
    let mut loudness = at(0.5, 1.0);
    assert_eq!(loudness.set(0.98, tenths), None);
    assert_eq!(loudness.set(0.8, tenths), Some(0.4));
    assert_eq!(loudness.set(1.0, tenths), Some(0.5), "as it was");
}

#[test]
fn its_told_to_be_muted_only_where_it_isnt() {
    let mut loudness = at(0.5, 1.0);
    assert!(!loudness.mute(false));
    assert!(loudness.mute(true));
    loudness.heard(0.5, false);
    assert!(!loudness.mute(true), "said late, from before");
    loudness.heard(0.5, true);
    loudness.heard(0.5, false);
    assert!(loudness.mute(true), "unmuted there since");
}
