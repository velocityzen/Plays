//! Plays: views into spheres, how contents hold them, and the scene's list
//! of them.

use super::*;

fn view() -> Content {
    Content {
        sphere: SphereView {
            forward: [0., 0., 1., 0.],
            mapping: SphereMapping::Fisheye,
            ..SphereView::default()
        },
        part: ContentTransform {
            down: [0., 0.5],
            ..ContentTransform::IDENTITY
        },
        ..Content::default()
    }
}

/// A part of a picture is flat, and its corners are the part's. A view into
/// a sphere's corners are the view's own, its part left to the shader.
#[test]
fn a_views_corners_are_its_own_and_a_flat_parts_the_parts() {
    let part = view().part;
    let flat = Content::from(part);
    assert!(!flat.is_sphere());
    assert_eq!(flat.part, part);
    assert!(view().is_sphere());
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    {
        assert_eq!(flat.corners(), part);
        assert_eq!(view().corners(), ContentTransform::IDENTITY);
    }
    assert_eq!(Content::default().part, ContentTransform::IDENTITY);
}

/// The scene numbers its views from 1, and has none once it's cleared.
#[test]
fn the_scene_numbers_views_from_one_until_its_cleared() {
    let mut scene = Scene::default();
    assert_eq!(scene.push_sphere(view()), 1);
    assert_eq!(scene.push_sphere(Content::default()), 2);
    assert_eq!(scene.spheres, [view(), Content::default()]);
    scene.clear();
    assert!(scene.spheres.is_empty());
}

/// A replayed image takes its view along, numbered as the new scene numbers
/// it, and one with none stays with none.
#[test]
fn a_replayed_image_takes_its_view_along() {
    use crate::test::sphere_image::{self, LOOKS};

    let atlas = crate::platform::TestAtlas::new();
    let painted = sphere_image::scene(&atlas, &LOOKS[1]);
    assert_eq!(painted.polychrome_sprites[0].sphere, 2);
    let mut scene = Scene::default();
    let mut flat = painted.polychrome_sprites[0].clone();
    flat.sphere = 0;
    scene.insert_primitive(flat);
    for number in [1, 2] {
        scene.replay(0..painted.paint_operations.len(), &painted);
        assert_eq!(scene.polychrome_sprites[number].sphere, number as u32);
        assert_eq!(scene.spheres[number - 1], painted.spheres[1]);
    }
    assert_eq!(scene.polychrome_sprites[0].sphere, 0);
    assert_eq!(scene.spheres.len(), 2);
}
