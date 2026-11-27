use super::*;

const fn tv(matrix: Matrix) -> YCbCr {
    YCbCr {
        matrix,
        full_range: false,
    }
}

const fn pc(matrix: Matrix) -> YCbCr {
    YCbCr {
        matrix,
        full_range: true,
    }
}

#[test]
fn a_ycbcr_matrix_names_its_range_and_matrix_in_any_case() {
    let named = [
        ("TV.601", tv(Matrix::Bt601)),
        ("PC.601", pc(Matrix::Bt601)),
        (" tv.709 ", tv(Matrix::Bt709)),
        ("Pc.709", pc(Matrix::Bt709)),
        ("TV.240M", tv(Matrix::Smpte240M)),
        ("pc.240m", pc(Matrix::Smpte240M)),
        ("TV.FCC", tv(Matrix::Fcc)),
        ("PC.fcc", pc(Matrix::Fcc)),
    ];
    for (value, encoding) in named {
        assert_eq!(YCbCr::named(value), Some(encoding), "{value}");
    }
    for value in [
        "None", "", "601", "TV.2020", "XV.601", "TV.601x", "TV 601", ".709",
    ] {
        assert_eq!(YCbCr::named(value), None, "{value}");
    }
}

#[test]
fn colors_are_carried_through_the_scripts_encoding_into_the_videos() {
    let (bt601, bt709) = (tv(Matrix::Bt601), tv(Matrix::Bt709));
    // Greys and their alpha stay as they are, colors drift.
    for grey in [0x0000_0000, 0xffff_ff80, 0x8080_80ff] {
        assert_eq!(bt601.carried(bt709, grey), grey, "{grey:08x}");
    }
    assert_eq!(bt601.carried(bt709, 0xff00_00ff), 0xff18_00ff);
    assert_eq!(bt601.carried(bt709, 0x00ff_0040), 0x00d8_0040);
    assert_eq!(bt601.carried(bt709, 0x2060_c0ff), 0x195f_c5ff);
    // TV codes decoded as the full range lift black and dim white, and
    // the other way about.
    let full = pc(Matrix::Bt709);
    assert_eq!(bt709.carried(full, 0x0000_00ff), 0x1010_10ff);
    assert_eq!(bt709.carried(full, 0xffff_ffff), 0xebeb_ebff);
    assert_eq!(full.carried(bt709, 0x2060_c0ff), 0x145c_c9ff);
    let others = [
        (tv(Matrix::Smpte240M), bt709, 0x2062_c2ff),
        (pc(Matrix::Fcc), pc(Matrix::Bt601), 0x1f5f_c0ff),
        (bt709, tv(Matrix::Bt2020), 0x2465_c3ff),
    ];
    for (script, video, carried) in others {
        assert_eq!(script.carried(video, 0x2060_c0ff), carried, "{script:?}");
    }
}

#[test]
fn colors_in_the_videos_own_encoding_are_as_written() {
    for encoding in [tv(Matrix::Bt601), pc(Matrix::Fcc), tv(Matrix::Bt2020)] {
        for color in [0xff00_00ff, 0x2060_c0ff, 0x0102_0304] {
            assert_eq!(encoding.carried(encoding, color), color);
        }
    }
}
