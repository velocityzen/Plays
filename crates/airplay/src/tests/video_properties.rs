use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Whatever ranges it says it loaded, in any order, over each other or
/// not, it's loaded on from where it is as far as each second after is in
/// one of them; and none if the first isn't.
#[hegel::test]
fn its_loaded_on_as_far_as_each_second_is_in_a_range(tc: TestCase) {
    let second = || gs::integers::<i32>().min_value(0).max_value(30);
    let length = gs::integers::<i32>().min_value(-5).max_value(15);
    let ranges = tc.draw(gs::vecs(gs::tuples!(second(), length)).max_size(8));
    let position = tc.draw(second());

    let said = ranges
        .iter()
        .map(|&(start, length)| {
            let mut range = Dictionary::new();
            range.insert("start".into(), f64::from(start).into());
            range.insert("duration".into(), f64::from(length).into());
            Value::Dictionary(range)
        })
        .collect();
    let mut info = Dictionary::new();
    info.insert("loadedTimeRanges".into(), Value::Array(said));

    let loaded = |second: i32| {
        ranges
            .iter()
            .any(|&(start, length)| (start..start + length).contains(&second))
    };
    let to = (position..)
        .find(|&second| !loaded(second))
        .expect("an end");
    assert_eq!(
        loaded_from(f64::from(position), &info, number),
        (to > position).then_some(f64::from(to))
    );
}
