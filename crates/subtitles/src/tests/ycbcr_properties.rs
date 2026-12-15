use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::composite]
fn encoding(tc: &TestCase) -> YCbCr {
    YCbCr {
        matrix: tc.draw(gs::sampled_from(vec![
            Matrix::Bt601,
            Matrix::Bt709,
            Matrix::Smpte240M,
            Matrix::Fcc,
            Matrix::Bt2020,
        ])),
        full_range: tc.draw(gs::booleans()),
    }
}

#[hegel::test]
fn a_colour_carried_keeps_its_alpha_and_is_itself_in_the_same_encoding(tc: TestCase) {
    let (script, video) = (tc.draw(encoding()), tc.draw(encoding()));
    let color = tc.draw(gs::integers::<u32>());
    assert_eq!(script.carried(script, color), color);
    assert_eq!(script.carried(video, color) & 0xFF, color & 0xFF);
}

#[hegel::test]
fn a_colour_encoded_decodes_to_itself_but_for_rounding(tc: TestCase) {
    let encoding = tc.draw(encoding());
    let rgb = tc.draw(gs::arrays::<_, u8, 3>(gs::integers::<u8>()));
    let back = encoding.decoded(encoding.encoded(rgb));
    // Each code is rounded, so off by half of one at most: in R'G'B',
    // half of 255 over luma's range for Y, and half of 255 over chroma's
    // for Cb and Cr, as much as each channel takes of them; then the
    // channel is rounded again.
    let (kr, kb) = encoding.matrix.weights();
    let (_, luma, chroma) = encoding.levels();
    let (y, c) = (127.5 / luma, 127.5 / chroma);
    let kg = 1.0 - kr - kb;
    let takes = [
        2.0 * (1.0 - kr),
        (2.0 * kr * (1.0 - kr) + 2.0 * kb * (1.0 - kb)) / kg,
        2.0 * (1.0 - kb),
    ];
    for ((back, was), takes) in back.into_iter().zip(rgb).zip(takes) {
        let most = (y + takes * c + 0.5).floor();
        assert!(
            f32::from(back.abs_diff(was)) <= most,
            "{rgb:?} as {back}, {most}"
        );
    }
}

#[hegel::test]
fn a_matrix_is_named_by_its_range_and_number_in_any_case(tc: TestCase) {
    let (name, matrix) = tc.draw(gs::sampled_from(NAMES.to_vec()));
    let full_range = tc.draw(gs::booleans());
    let range = if full_range { "PC" } else { "TV" };
    let written: String = format!(" {range}.{name} ")
        .chars()
        .map(|c| {
            if tc.draw(gs::booleans()) {
                c.to_ascii_lowercase()
            } else {
                c.to_ascii_uppercase()
            }
        })
        .collect();
    assert_eq!(YCbCr::named(&written), Some(YCbCr { matrix, full_range }));
    assert_eq!(YCbCr::named(&format!("{range}.{name}x")), None);
    assert_eq!(YCbCr::named(name), None);
}
