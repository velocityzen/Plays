use super::*;

#[test]
fn showing_a_frame_again_takes_its_keyframe_the_frames_it_refers_to_and_its_own() {
    let ms = Duration::from_millis;
    let mut spent = Spent::default();
    // In decode order: a keyframe, a frame referred to, one between them
    // referred to by none, the next, then the next keyframe.
    spent.note(Some(0.0), true, true, ms(10));
    spent.note(Some(0.08), false, true, ms(4));
    spent.note(Some(0.04), false, false, ms(3));
    spent.note(Some(0.12), false, true, ms(5));
    spent.note(None, false, true, ms(1));
    spent.note(Some(1.0), true, true, ms(9));
    spent.note(Some(1.04), false, true, ms(2));
    let to = |time| spent.to(time, 0.02);
    assert_eq!(to(0.0), Some(ms(10)));
    assert_eq!(to(0.08), Some(ms(14)));
    assert_eq!(to(0.04), Some(ms(17)));
    assert_eq!(to(0.12), Some(ms(19)), "not the one referred to by none");
    assert_eq!(to(1.0), Some(ms(9)), "from the next keyframe");
    assert_eq!(to(1.04), Some(ms(11)));
    assert_eq!(to(0.13), Some(ms(19)), "the nearest");
    assert_eq!(to(0.5), None);

    // Decoded again, as after a seek, the latest; the earliest let go of.
    spent.note(Some(0.0), true, true, ms(20));
    assert_eq!(spent.to(0.0, 0.02), Some(ms(20)));
    for frame in 0..SPENT_KEPT {
        spent.note(Some(2.0 + frame as f64), false, true, ms(1));
    }
    assert_eq!(spent.to(1.04, 0.02), None);
}
