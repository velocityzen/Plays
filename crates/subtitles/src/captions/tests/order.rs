use super::*;

/// What `ordered` gives as packets of `pictures` (when each shows, when
/// it's decoded, and its pairs) are pushed, then at their end.
fn given(
    ordered: &mut Ordered,
    pictures: &[(Option<i64>, Option<i64>, &[u8])],
) -> Vec<(i64, Vec<u8>)> {
    let mut given = Vec::new();
    for (pts, dts, pairs) in pictures {
        ordered.push((*pts, *dts), pairs, |pts, pairs| {
            given.push((pts, pairs.to_vec()))
        });
    }
    given
}

const PAIR: [u8; 3] = [0xFC, 0x94, 0x20];

#[test]
fn gives_pictures_pairs_in_the_order_they_show_once_none_can_come_before() {
    // I, P, B, B: decoded at 0, 1, 2, 3, showing at 1, 4, 2, 3.
    let pictures: [(Option<i64>, Option<i64>, &[u8]); 4] = [
        (Some(1), Some(0), &[0xFC, 1, 1]),
        (Some(4), Some(1), &[0xFC, 4, 4]),
        (Some(2), Some(2), &[0xFC, 2, 2]),
        (Some(3), Some(3), &[0xFC, 3, 3, 0xFC, 3, 4]),
    ];
    let mut ordered = Ordered::default();
    // The I's, once the P's decoded; the B's as they are.
    assert_eq!(given(&mut ordered, &pictures[..1]), []);
    assert_eq!(
        given(&mut ordered, &pictures[1..2]),
        [(1, vec![0xFC, 1, 1])]
    );
    assert_eq!(
        given(&mut ordered, &pictures[2..]),
        [(2, vec![0xFC, 2, 2]), (3, vec![0xFC, 3, 3, 0xFC, 3, 4])]
    );
    let mut rest = Vec::new();
    ordered.finish(|pts, pairs| rest.push((pts, pairs.to_vec())));
    assert_eq!(rest, [(4, vec![0xFC, 4, 4])]);
    ordered.finish(|_, _| panic!("given once"));
}

#[test]
fn pictures_showing_at_once_are_given_in_the_order_theyre_decoded() {
    let mut ordered = Ordered::default();
    let pictures: [(Option<i64>, Option<i64>, &[u8]); 3] = [
        (Some(1), Some(0), &[0xFC, 1, 1]),
        (Some(1), Some(0), &[0xFC, 2, 2]),
        (Some(2), Some(1), &PAIR),
    ];
    assert_eq!(
        given(&mut ordered, &pictures),
        [(1, vec![0xFC, 1, 1]), (1, vec![0xFC, 2, 2])]
    );
}

#[test]
fn a_picture_without_pairs_is_held_for_none() {
    let mut ordered = Ordered::default();
    let pictures: [(Option<i64>, Option<i64>, &[u8]); 3] = [
        (Some(2), Some(0), &PAIR),
        (Some(1), Some(1), &[]),
        (Some(3), Some(2), &[]),
    ];
    assert_eq!(given(&mut ordered, &pictures), [(2, PAIR.to_vec())]);
}

#[test]
fn without_decoding_times_holds_as_many_as_can_show_before_one() {
    let mut ordered = Ordered::default();
    // Shown at 16 down to 0: each given once 16 more are held.
    let pictures: Vec<(Option<i64>, Option<i64>, &[u8])> = (0..=16)
        .rev()
        .map(|pts| (Some(pts), None, &PAIR[..]))
        .collect();
    assert_eq!(given(&mut ordered, &pictures[..16]), []);
    assert_eq!(given(&mut ordered, &pictures[16..]), [(0, PAIR.to_vec())]);
    // Without either time, they show when they're decoded; without that,
    // they're dropped.
    let mut ordered = Ordered::default();
    let pictures: [(Option<i64>, Option<i64>, &[u8]); 2] =
        [(None, Some(5), &PAIR), (None, None, &PAIR)];
    assert_eq!(given(&mut ordered, &pictures), [(5, PAIR.to_vec())]);
    ordered.finish(|_, _| panic!("none held"));
}

#[test]
fn holds_a_pictures_first_32_pairs_and_drops_whats_held_when_cleared() {
    let pairs: Vec<u8> = (0..34 * 3).map(|byte| byte as u8).collect();
    let mut ordered = Ordered::default();
    // And whole pairs alone.
    assert_eq!(
        given(
            &mut ordered,
            &[
                (Some(0), Some(0), &pairs[..]),
                (Some(1), Some(1), &pairs[..4])
            ]
        ),
        [(0, pairs[..96].to_vec()), (1, pairs[..3].to_vec())]
    );
    assert_eq!(given(&mut ordered, &[(Some(3), Some(2), &PAIR[..])]), []);
    ordered.clear();
    ordered.finish(|_, _| panic!("dropped"));
}
