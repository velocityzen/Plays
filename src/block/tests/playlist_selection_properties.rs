use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// What can be done to the rows picked: a click, alone, with ⌘ or with
/// ⇧, at a place, maybe past the rows; ↑ or ↓, with ⇧ or not; ⌘A;
/// Escape; or a row taken out.
#[derive(Clone, Copy, Debug)]
enum Act {
    Pick(usize),
    Toggle(usize),
    Stretch(usize),
    Step { down: bool, stretching: bool },
    All,
    Clear,
    TakeOut(usize),
}

fn act(tc: &TestCase, rows: usize) -> Act {
    let at = tc.draw(gs::integers::<usize>().max_value(rows + 1));
    match tc.draw(gs::integers::<u8>().max_value(6)) {
        0 => Act::Pick(at),
        1 => Act::Toggle(at),
        2 => Act::Stretch(at),
        3 => Act::Step {
            down: tc.draw(gs::booleans()),
            stretching: tc.draw(gs::booleans()),
        },
        4 => Act::All,
        5 => Act::Clear,
        _ => Act::TakeOut(at),
    }
}

/// Clicked, moved through, all picked, none and rows taken out, in any
/// order: only rows there are picked, in order, and the keys are at a row
/// there; one picked alone is the row the keys are at; a run picked with
/// ⇧ is unbroken and ends at it.
#[hegel::test]
fn rows_picked_are_rows_there_and_a_run_has_no_gaps(tc: TestCase) {
    let mut keys: Vec<u32> = (0..tc.draw(gs::integers::<u32>().max_value(8))).collect();
    let mut selection = Selection::default();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(12)) {
        let len = keys.len();
        let act = act(&tc, len);
        match act {
            Act::Pick(at) => selection.pick(&keys, at),
            Act::Toggle(at) => selection.toggle(&keys, at),
            Act::Stretch(at) => selection.stretch_to(&keys, at),
            Act::Step { down, stretching } => selection.step(&keys, down, stretching),
            Act::All => selection.pick_all(&keys),
            Act::Clear => selection.clear(),
            Act::TakeOut(at) if at < keys.len() => {
                keys.remove(at);
                selection.keep(&keys);
            }
            Act::TakeOut(_) => {}
        }
        let places = selection.places(&keys);
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{act:?}");
        assert!(places.iter().all(|&at| at < keys.len()), "{act:?}");
        let lead = selection.lead(&keys);
        assert!(lead.is_none_or(|lead| lead < keys.len()), "{act:?}");
        match act {
            Act::Pick(at) if at < len => {
                assert_eq!((places, lead), (vec![at], Some(at)));
            }
            Act::Step {
                stretching: false, ..
            } if len > 0 => {
                let lead = lead.expect("at a row");
                assert_eq!(places, [lead], "{act:?}");
            }
            Act::Stretch(at) if at < len => {
                assert_eq!(lead, Some(at));
                let run = places.first().zip(places.last());
                let (first, last) = run.expect("one picked at least");
                assert_eq!(places, (*first..=*last).collect::<Vec<_>>(), "unbroken");
                assert!(at == *first || at == *last, "ends at it: {places:?}");
            }
            Act::All => assert_eq!(places, (0..keys.len()).collect::<Vec<_>>()),
            Act::Clear => assert!(places.is_empty() && lead.is_none()),
            _ => {}
        }
    }
}

/// Whichever rows of any are taken out, the one picked next stays and is
/// the row after the last of them, else the nearest before it.
#[hegel::test]
fn the_row_picked_next_stays_and_is_nearest_after(tc: TestCase) {
    let len = tc.draw(gs::integers::<usize>().max_value(10));
    let places = gs::integers::<usize>().max_value(len.saturating_sub(1));
    let mut taken = tc.draw(gs::vecs(places).max_size(len));
    taken.retain(|&at| at < len);
    taken.sort_unstable();
    taken.dedup();
    let next = next_after(len, &taken);
    let stays = |at: usize| !taken.contains(&at);
    match (next, taken.last()) {
        (Some(next), Some(&last)) => {
            assert!(stays(next) && next < len, "{next} of {len}, {taken:?}");
            if next < last {
                assert_eq!(last + 1, len, "after none: {taken:?}");
                assert!((next + 1..last).all(|at| !stays(at)), "{taken:?}");
            } else {
                assert_eq!(next, last + 1);
            }
        }
        (None, Some(_)) => assert!((0..len).all(|at| !stays(at)), "{taken:?}"),
        (next, None) => assert_eq!(next, None),
    }
}
