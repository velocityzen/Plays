use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[test]
fn it_goes_there_in_even_steps_and_stays() {
    let mut ramp = Ramp::new(1.0);
    assert!(ramp.is_settled());
    ramp.go_to(2.0, 4);
    let on_its_way: Vec<f32> = (0..4).map(|_| ramp.next()).collect();
    assert_eq!(on_its_way, [1.25, 1.5, 1.75, 2.0]);
    assert!(ramp.is_settled());
    assert_eq!(ramp.next(), 2.0);
}

#[test]
fn told_the_same_again_it_goes_on_as_it_was() {
    let mut ramp = Ramp::new(0.0);
    ramp.go_to(1.0, 2);
    assert_eq!(ramp.next(), 0.5);
    ramp.go_to(1.0, 2);
    assert_eq!(ramp.next(), 1.0);
}

#[test]
fn told_in_no_steps_its_there_at_once() {
    let mut ramp = Ramp::new(0.0);
    ramp.go_to(1.0, 10);
    ramp.next();
    ramp.go_to(0.5, 0);
    assert!(ramp.is_settled());
    assert_eq!(ramp.next(), 0.5);
}

#[hegel::test]
fn wherever_it_was_going_it_ends_exactly_where_its_told_to(tc: TestCase) {
    let value = || gs::floats::<f32>().min_value(-8.0).max_value(8.0);
    let ways = tc.draw(
        gs::vecs(gs::tuples!(
            value(),
            gs::integers::<usize>().max_value(50),
            gs::integers::<usize>().max_value(60)
        ))
        .min_size(1)
        .max_size(8),
    );
    let mut ramp = Ramp::new(tc.draw(value()));
    let mut left = 0;
    for (target, steps, taken) in ways {
        let mut before = ramp.next();
        // On its way there already, it goes on as it was.
        left = if steps > 0 && target == ramp.target() {
            usize::saturating_sub(left, 1)
        } else {
            steps
        };
        ramp.go_to(target, steps);
        for _ in 0..taken {
            let next = ramp.next();
            // On its way and never past it, but for rounding.
            assert!((next - target).abs() <= (before - target).abs() + 1e-5);
            before = next;
        }
        left = left.saturating_sub(taken);
        assert_eq!(ramp.is_settled(), left == 0);
        if left == 0 {
            assert_eq!(ramp.next(), target);
        }
    }
}
