//! Plays: a view into a picture that covers a sphere around the viewer, or a
//! part of one, as in 360° video, in place of the picture as it is (see
//! `Window::paint_video` and `Window::paint_image_in_sphere`).

use super::Scene;
use crate::ContentTransform;

/// Plays: how a picture is mapped on the sphere around the viewer, as the
/// shaders number it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(C)]
pub enum SphereMapping {
    /// Not at all: the picture is drawn as it is.
    #[default]
    Flat = 0,
    /// Longitude goes across and latitude goes down.
    Equirectangular = 1,
    /// Six faces of a cube, three across and two down: right, left and up,
    /// then down, front and back.
    CubeMap = 2,
    /// The circle of a fisheye lens, as far from its middle as the angle.
    Fisheye = 3,
}

/// Plays: a flat view out of the middle of a sphere that a picture covers,
/// laid out as the shaders read it.
///
/// Directions are the picture's own: x to its right, y down, and z to its
/// middle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct SphereView {
    /// The direction in the middle of the view, 1 long.
    pub forward: [f32; 4],
    /// What the direction gains from the middle to the right edge.
    pub across: [f32; 4],
    /// What it gains from the middle to the bottom edge.
    pub down: [f32; 4],
    /// Which part of the sphere the picture covers. For `Equirectangular`,
    /// its left, top, width and height in fractions of the whole sphere. For
    /// `CubeMap`, how much of a face is left within its padding, across and
    /// down. For `Fisheye`, the angle at the edge of the circle in radians,
    /// then the circle's radius in fractions of the picture, across and down.
    pub covers: [f32; 4],
    /// How the picture is mapped.
    pub mapping: SphereMapping,
    /// Fills it up to a multiple of 16 bytes, as WGSL lays it out.
    pub pad: [u32; 3],
}

const _: () = assert!(std::mem::size_of::<SphereView>() == 80);

/// Plays: what a video frame or an image shows in its bounds: a part of it as
/// it is, or a view into the sphere that part covers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Content {
    /// The view into the sphere, if it's mapped on one.
    pub sphere: SphereView,
    /// The part of the picture, and turned or mirrored how.
    pub part: ContentTransform,
    /// Fills it up to a multiple of 16 bytes, as WGSL lays it out.
    pub pad: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<Content>() == 112);

impl Content {
    /// Whether it's a view into a sphere.
    pub fn is_sphere(&self) -> bool {
        self.sphere.mapping != SphereMapping::Flat
    }

    /// What the bounds' corners are, for a vertex shader: where they sample
    /// the picture, or, for a view into a sphere, where they are in the view,
    /// which the fragment shader takes from there.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    pub(crate) fn corners(&self) -> ContentTransform {
        if self.is_sphere() {
            ContentTransform::IDENTITY
        } else {
            self.part
        }
    }
}

impl From<ContentTransform> for Content {
    /// The part as it is, flat.
    fn from(part: ContentTransform) -> Self {
        Self {
            part,
            ..Self::default()
        }
    }
}

impl Scene {
    /// Add `content`, a view into a sphere, for images to be drawn with,
    /// numbered from 1, as their `sphere`s name it.
    pub(crate) fn push_sphere(&mut self, content: Content) -> u32 {
        self.spheres.push(content);
        self.spheres.len() as u32
    }
}

#[cfg(test)]
#[path = "tests/sphere_view.rs"]
mod tests;
