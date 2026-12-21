use super::*;

/// Stereo goes to the output's channels: mixed into one, as it is into
/// two, and the rest silent.
#[test]
fn stereo_goes_to_the_outputs_channels() {
    let mut one = [0.0f32];
    mix(&mut one, [0.5, -0.25]);
    assert_eq!(one, [0.125]);
    let mut two = [0.0f32; 2];
    mix(&mut two, [0.5, -0.25]);
    assert_eq!(two, [0.5, -0.25]);
    let mut six = [1i16; 6];
    mix(&mut six, [0.5, -0.5]);
    assert_eq!(six, [16384, -16384, 0, 0, 0, 0]);
    let mut eight_bit = [0u8; 2];
    mix(&mut eight_bit, [0.0, 1.0]);
    assert_eq!(eight_bit, [128, 255]);
    mix::<f32>(&mut [], [0.5, 0.5]);
}
