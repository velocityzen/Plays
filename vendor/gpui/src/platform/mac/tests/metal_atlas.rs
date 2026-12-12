use super::*;
use crate::{ImageId, RenderImageParams};

fn image(id: usize) -> AtlasKey {
    AtlasKey::Image(RenderImageParams {
        image_id: ImageId(id),
        frame_index: 0,
    })
}

/// `key`'s tile, built if it isn't in the atlas: whether it was.
fn tile(atlas: &MetalAtlas, key: &AtlasKey) -> (AtlasTile, bool) {
    let size = Size {
        width: DevicePixels(2),
        height: DevicePixels(2),
    };
    let mut built = false;
    let tile = atlas
        .get_or_insert_with(key, &mut || {
            built = true;
            Ok(Some((size, Cow::Owned(vec![0xff; 16]))))
        })
        .unwrap()
        .unwrap();
    (tile, built)
}

#[test]
fn an_image_removed_then_drawn_again_is_uploaded_again_and_its_texture_kept() {
    let Some(device) = Device::system_default() else {
        eprintln!("skipped: no Metal device");
        return;
    };
    let atlas = MetalAtlas::new(device);
    // Two images on one texture.
    let (first, _) = tile(&atlas, &image(1));
    let (second, _) = tile(&atlas, &image(2));
    assert_eq!(first.texture_id, second.texture_id);
    // One removed while the other's still on it, then drawn again.
    atlas.remove(&image(1));
    let (again, built) = tile(&atlas, &image(1));
    assert!(built);
    // The other removed, the texture it's drawn from is still there.
    atlas.remove(&image(2));
    let _ = atlas.metal_texture(again.texture_id);
    // Removed in turn, it's built again too.
    atlas.remove(&image(1));
    assert!(tile(&atlas, &image(1)).1);
}

#[test]
fn an_image_drawn_while_it_stays_is_looked_up_not_built() {
    let Some(device) = Device::system_default() else {
        eprintln!("skipped: no Metal device");
        return;
    };
    let atlas = MetalAtlas::new(device);
    let (first, built) = tile(&atlas, &image(1));
    assert!(built);
    let (again, built) = tile(&atlas, &image(1));
    assert!(!built);
    assert_eq!(
        (again.texture_id, again.tile_id),
        (first.texture_id, first.tile_id)
    );
    // Removing what isn't there does nothing.
    atlas.remove(&image(7));
    assert!(!tile(&atlas, &image(1)).1);
}
