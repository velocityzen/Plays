use std::time::Duration;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Up to four seconds, in whole milliseconds.
fn millis(tc: &TestCase) -> u64 {
    tc.draw(gs::integers::<u64>().max_value(4000))
}

/// However it's paused, started, told how fast and how far to run, and its
/// time steps, a clock never goes back, and never runs past the last time
/// it was told to run to, but where it was past it already.
#[hegel::test]
fn however_it_is_told_to_run_it_never_goes_back_nor_past_how_far_it_was_told(tc: TestCase) {
    let time = Time::stepped(Instant::now());
    let clock = Clock::on(time.clone());
    let steps = tc.draw(gs::integers::<usize>().min_value(1).max_value(24));
    let (mut was, mut most) = (0.0, f64::INFINITY);
    for _ in 0..steps {
        match tc.draw(gs::integers::<u8>().max_value(6)) {
            0 => clock.pause(),
            1 => clock.start(),
            2 => clock.set_rate(tc.draw(gs::sampled_from(vec![0.25, 0.5, 1.0, 2.0, 4.0]))),
            6 => clock.try_set_pace(tc.draw(gs::sampled_from(vec![0.25, 1.0, 4.0]))),
            3 => {
                let until = Duration::from_millis(millis(&tc)).as_secs_f64();
                clock.run_until(Some(until));
                most = until.max(was);
            }
            4 => {
                clock.run_until(None);
                most = f64::INFINITY;
            }
            _ => time.step(Duration::from_millis(millis(&tc))),
        }
        let now = clock.now();
        assert!(now >= was - 1e-9, "back from {was} to {now}");
        assert!(now <= most + 1e-9, "at {now}, told {most}");
        was = now;
    }
}
