//! Plays: the textures of Dolby Vision's squeezes into a screen's gamut.

use foreign_types::ForeignType;
use hdr::{Gamut, Primaries};

use super::*;

/// A squeeze from the gamut level 9 numbers `index` into a screen of
/// `screen`'s primaries, made anew.
fn squeeze(index: u8, screen: Primaries) -> Arc<GamutSqueeze> {
    let from = Gamut::of_level9(index, [[0; 2]; 3]).expect("numbered primaries");
    Arc::new(GamutSqueeze::new(from, screen).expect("a squeeze"))
}

/// The texels of `texture`, `size` of two floats each, by rows.
fn texels(texture: &metal::TextureRef, (width, height): (usize, usize)) -> Vec<[f32; 2]> {
    let mut read = vec![[0.; 2]; width * height];
    texture.get_bytes(
        read.as_mut_ptr().cast(),
        (width * size_of::<[f32; 2]>()) as u64,
        metal::MTLRegion::new_2d(0, 0, width as u64, height as u64),
        0,
    );
    read
}

#[test]
fn a_squeezes_texture_holds_its_table_made_once() {
    let Some(device) = metal::Device::system_default() else {
        return;
    };
    let mut gamuts = Gamuts::new(&device);
    let squeeze = squeeze(2, Primaries::Bt709);
    let texture = gamuts.texture(&device, Some(&squeeze));
    assert_eq!(
        (texture.width(), texture.height()),
        (HUES as u64, INTENSITIES as u64)
    );
    assert_eq!(texels(&texture, (HUES, INTENSITIES)), squeeze.table());
    let again = gamuts.texture(&device, Some(&squeeze));
    assert_eq!(again.as_ptr(), texture.as_ptr());
}

#[test]
fn without_a_squeeze_its_one_texel_of_none() {
    let Some(device) = metal::Device::system_default() else {
        return;
    };
    let mut gamuts = Gamuts::new(&device);
    let none = gamuts.texture(&device, None);
    assert_eq!((none.width(), none.height()), (1, 1));
    assert_eq!(texels(&none, (1, 1)), [[0.; 2]]);
    assert_eq!(gamuts.texture(&device, None).as_ptr(), none.as_ptr());
}

#[test]
fn the_textures_of_the_squeezes_drawn_longest_ago_are_let_go() {
    let Some(device) = metal::Device::system_default() else {
        return;
    };
    let mut gamuts = Gamuts::new(&device);
    let squeezes = [
        squeeze(2, Primaries::Bt709),
        squeeze(2, Primaries::DisplayP3),
        squeeze(0, Primaries::Bt709),
        squeeze(6, Primaries::Bt709),
        squeeze(6, Primaries::DisplayP3),
    ];
    let textures: Vec<_> = (squeezes.iter())
        .map(|squeeze| gamuts.texture(&device, Some(squeeze)).as_ptr())
        .collect();
    // The last four are kept, and the first let go, then made again.
    for (squeeze, texture) in squeezes[1..].iter().zip(&textures[1..]) {
        assert_eq!(gamuts.texture(&device, Some(squeeze)).as_ptr(), *texture);
    }
    let kept = |squeeze: &Arc<GamutSqueeze>| {
        (gamuts.kept.iter()).any(|(kept, _)| Arc::ptr_eq(kept, squeeze))
    };
    assert!(!kept(&squeezes[0]));
    assert_eq!(gamuts.kept.len(), KEPT);
    let first = gamuts.texture(&device, Some(&squeezes[0]));
    assert_eq!(texels(&first, (HUES, INTENSITIES)), squeezes[0].table());
    assert_eq!(gamuts.kept.len(), KEPT);
}
