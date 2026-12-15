use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// How far from where it's said a line can be placed and still be read
/// with it, in seconds.
const WITH_IT: f64 = 0.2;

/// Lines placed wrong are worse than none placed: any script, off by a
/// frame rate and an offset, is put back where it's said, or left as it is
/// where there's no telling, as there's none for lines evenly spaced.
#[hegel::test]
fn any_script_off_by_a_frame_rate_and_an_offset_is_put_back_or_left(tc: TestCase) {
    let lengths = tc.draw(
        gs::vecs(gs::floats::<f64>().min_value(0.5).max_value(6.0))
            .min_size(100)
            .max_size(300),
    );
    let gaps = tc.draw(
        gs::vecs(gs::floats::<f64>().min_value(0.3).max_value(15.0))
            .min_size(1)
            .max_size(50),
    );
    let speeds = speeds();
    let speed = speeds[tc.draw(gs::integers::<usize>().max_value(speeds.len() - 1))];
    let offset = tc.draw(
        gs::floats::<f64>()
            .min_value(-MAX_SUBTITLE_DELAY)
            .max_value(MAX_SUBTITLE_DELAY),
    );
    let mut at = 1.0;
    let lines: Vec<(f64, f64)> = lengths
        .iter()
        .zip(gaps.iter().cycle())
        .map(|(length, gap)| {
            let line = (at, at + length);
            at += length + gap;
            line
        })
        .collect();
    let fit = Fit { speed, offset };
    let end = lines
        .iter()
        .map(|&(_, end)| fit.place(end))
        .fold(0.0, f64::max);
    let mut scores = vec![0.0f32; ((end + 60.0) / FRAME) as usize];
    for &(start, end) in &lines {
        let frames = scores.len();
        let frame = |time: f64| ((time / FRAME).max(0.0) as usize).min(frames);
        scores[frame(fit.place(start))..frame(fit.place(end))].fill(1.0);
    }

    let found = match super::fit(&lines, &Speech { scores }) {
        Ok(found) => found,
        Err(Unfit::NoMatch) => return,
        Err(unfit) => panic!("{unfit:?}"),
    };
    for &(start, end) in &lines {
        for time in [start, end] {
            let off = (found.place(time) - fit.place(time)).abs();
            assert!(off <= WITH_IT, "{time} off by {off}: {found:?} for {fit:?}");
        }
    }
}
