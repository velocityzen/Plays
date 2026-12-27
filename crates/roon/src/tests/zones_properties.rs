use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Whatever level is asked for, the value set is one it takes, and nearly
/// that level.
#[hegel::test]
fn a_level_set_is_heard_back_to_the_step(tc: TestCase) {
    let min = tc.draw(gs::integers::<i32>().min_value(-100).max_value(50));
    let steps = tc.draw(gs::integers::<i32>().min_value(1).max_value(200));
    let step = tc.draw(gs::sampled_from(vec![0.5, 1.0, 2.0]));
    let scale = Scale {
        value: 0.0,
        min: min.into(),
        max: f64::from(min) + f64::from(steps) * step,
        step,
    };
    let level = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0));
    let value = scale.value_at(level);
    assert!(scale.min <= value && value <= scale.max);
    let heard = Scale { value, ..scale }.level();
    let within = step / (scale.max - scale.min) / 2.0 + 1e-3;
    assert!(f64::from((heard - level).abs()) <= within);
}
