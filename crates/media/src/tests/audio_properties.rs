use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Sound of up to `peak`, as the chunks a decoder queues.
fn chunks(tc: &TestCase, peak: f32) -> Vec<Vec<f32>> {
    let sample = || gs::floats::<f32>().min_value(-peak).max_value(peak);
    let pattern = tc.draw(gs::vecs(sample()).min_size(1).max_size(32));
    let sizes = tc.draw(
        gs::vecs(gs::integers::<usize>().max_value(3000))
            .min_size(1)
            .max_size(6),
    );
    let mut samples = pattern.iter().copied().cycle();
    sizes
        .iter()
        .map(|frames| samples.by_ref().take(frames * SOURCE_CHANNELS).collect())
        .collect()
}

/// The sizes of the mixes, enough of them to hear `frames`.
fn mixes(tc: &TestCase, frames: usize) -> Vec<usize> {
    let sizes = tc.draw(
        gs::vecs(gs::integers::<usize>().min_value(1).max_value(1500))
            .min_size(1)
            .max_size(8),
    );
    let mut left = frames;
    let mut mixes = Vec::new();
    for size in sizes.into_iter().cycle() {
        if left == 0 {
            break;
        }
        mixes.push(size.min(left));
        left -= size.min(left);
    }
    mixes
}

/// A player of `chunks` in `mixer`, all queued, and how many frames that is.
fn playing(mixer: &Mixer, chunks: &[Vec<f32>]) -> (Arc<AudioSource>, usize) {
    let source = Arc::new(AudioSource::new(
        Arc::new(Clock::new()),
        Arc::new(AtomicU64::new(0)),
        mixer.sample_rate(),
        1.0,
    ));
    mixer.add_source(source.clone());
    source.playing.store(true, Ordering::Relaxed);
    let mut frames = 0;
    for samples in chunks {
        source.push(AudioChunk {
            pts: frames as f64 / 48_000.0,
            samples: samples.clone(),
            pos: 0,
            rate: 48_000,
            boosted: false,
        });
        frames += samples.len() / SOURCE_CHANNELS;
    }
    source.finish(0);
    (source, frames)
}

#[hegel::test]
fn up_to_full_volume_each_sample_is_exactly_it_times_the_volume(tc: TestCase) {
    let mixer = Mixer::detached(48_000);
    // Louder than full scale too, as some files decode to.
    let chunks = chunks(&tc, 3.0);
    let (source, frames) = playing(&mixer, &chunks);
    let volumes = tc.draw(
        gs::vecs(gs::floats::<f32>().min_value(0.0).max_value(1.0))
            .min_size(1)
            .max_size(4),
    );
    let mut sound = chunks.concat().into_iter();
    let mut volumes = volumes.iter().cycle();
    for size in mixes(&tc, frames + 100) {
        let volume = *volumes.next().unwrap();
        source.volume.store(volume);
        let mut mix = vec![0.0; size * SOURCE_CHANNELS];
        mixer.mix(&mut mix, 0.0, Instant::now());
        for sample in mix {
            assert_eq!(sample, 0.0 + sound.next().unwrap_or(0.0) * volume);
        }
    }
    assert_eq!(sound.next(), None, "all of it");
}

#[hegel::test]
fn at_any_volumes_and_speeds_its_heard_to_its_end_and_the_time_goes_on(tc: TestCase) {
    let mixer = Mixer::detached(48_000);
    let (source, frames) = playing(&mixer, &chunks(&tc, 3.0));
    let states = tc.draw(
        gs::vecs(gs::tuples!(
            gs::floats::<f32>().min_value(1.01).max_value(2.0),
            gs::sampled_from(vec![0.5, 1.0, 1.0, 1.5, 4.0])
        ))
        .min_size(1)
        .max_size(4),
    );
    let mut states = states.iter().cycle();
    let mut before = 0.0;
    for size in mixes(&tc, frames * 2 + 5000) {
        let &(volume, speed) = states.next().unwrap();
        source.volume.store(volume);
        source.speed.store(speed);
        let mut mix = vec![0.0; size * SOURCE_CHANNELS];
        mixer.mix(&mut mix, 0.0, Instant::now());
        for sample in mix {
            assert!((-1.0..=1.0).contains(&sample), "{sample}");
        }
        if let Some(pts) = source.queue.lock().read_pts() {
            // What it holds is counted at one speed, and is a 200th of a
            // second.
            assert!(pts >= before - 0.02, "{pts} after {before}");
            before = pts;
        }
    }
    // At half its speed at the slowest, all of it was heard by now.
    assert_eq!(source.queued(), (0, 0.0));
}
