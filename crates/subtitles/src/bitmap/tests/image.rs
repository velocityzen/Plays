use super::*;

#[test]
fn a_picture_keeps_its_pixels_and_size() {
    let bgra: Vec<u8> = (0..24).collect();
    let image = Image::from_bgra(3, 2, bgra.clone()).unwrap();
    assert_eq!(image.size(), (3, 2));
    assert_eq!(image.bgra(), &bgra[..]);
    // Clones share it.
    let clone = image.clone();
    assert!(std::ptr::eq(clone.bgra(), image.bgra()));
}

#[test]
fn a_picture_needs_every_pixel_and_some() {
    assert!(Image::from_bgra(3, 2, vec![0; 23]).is_none());
    assert!(Image::from_bgra(3, 2, vec![0; 25]).is_none());
    assert!(Image::from_bgra(0, 2, Vec::new()).is_none());
    assert!(Image::from_bgra(3, 0, Vec::new()).is_none());
    assert!(Image::from_bgra(u32::MAX, u32::MAX, vec![0; 4]).is_none());
}
