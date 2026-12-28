use effects::Bands;
use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{RATE, ROUNDED, assert_alike, encoded};
use super::*;

/// Sound with any number of channels, cut anywhere into frames, comes out of
/// the encoder as the effects make it of the whole, all of it, and never past
/// full scale.
#[hegel::test(test_cases = 60)]
fn sound_is_the_same_however_it_is_cut(tc: TestCase) {
    let channels = tc.draw(gs::integers::<u16>().min_value(1).max_value(MAX_CHANNELS));
    let frames = tc.draw(gs::integers::<usize>().min_value(1).max_value(12_000));
    let pattern = tc.draw(
        gs::vecs(gs::floats::<f32>().min_value(-1.0).max_value(1.0))
            .min_size(1)
            .max_size(50),
    );
    let parts = tc.draw(
        gs::vecs(gs::integers::<usize>().min_value(1).max_value(6000))
            .min_size(1)
            .max_size(6),
    );
    let effects = SoundEffects {
        dialogue_boost: false,
        shape: Shape {
            loudness: tc.draw(gs::floats::<f32>().min_value(0.1).max_value(4.0)),
            night_mode: tc.draw(gs::booleans()),
            bands: Bands::default().with_gain(
                tc.draw(gs::integers::<usize>().max_value(9)),
                tc.draw(gs::floats::<f32>().min_value(-12.0).max_value(12.0)),
            ),
            too_loud: true,
            ..Shape::default()
        },
    };
    let sound: Vec<f32> = (0..frames * usize::from(channels))
        .map(|i| pattern[i % pattern.len()])
        .collect();
    let mut expected = Vec::new();
    let mut whole = chain(channels, RATE).expect("so many channels");
    whole.pass(&sound, &effects.shape, &mut expected);
    whole.end(&mut expected);
    assert_eq!(expected.len(), sound.len());
    let layout = layout(usize::from(channels));
    let (made, times) = encoded(
        &sound,
        (layout, channels),
        Some(effects),
        &parts,
        (0.0, 0.0),
    );
    assert_alike(&made, &expected, ROUNDED);
    assert_eq!(times[0], 0);
    assert!(made.iter().all(|sample| (-1.0..=1.0).contains(sample)));
}
