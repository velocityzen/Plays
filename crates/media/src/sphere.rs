//! Looks around in 360° and 180° video.
//!
//! The picture of such a video covers a sphere around the viewer, or a part of
//! it. A block shows a flat view out of the middle of the sphere, in one
//! direction. The GPU finds the pixels of the view while it draws them, so a
//! turn of the view shows immediately, also during a pause.
//!
//! A [`Sphere`] says how a picture is mapped on the sphere. It comes from the
//! file, or from a [`Projection`] that the user chose. A [`Facing`] is the
//! direction of the view. [`Sphere::view`] makes the [`SphereView`] from them,
//! which the shaders of gpui read. [`sampled`] does the same work as the
//! shaders, for a screenshot.
//!
//! Directions in a picture go to its right (x), down (y), and to its middle
//! (z).

use std::f32::consts::{PI, TAU};

use ffmpeg_next::codec;
use ffmpeg_safe::{Spherical, SphericalProjection, Stereo};
use gpui::{SphereMapping, SphereView};

use crate::Orientation;
use crate::zoom::Zoom;

/// The angle that a view without a zoom shows along its longer side, in
/// degrees.
pub const WIDEST: f32 = 100.;

/// The width of a view by its height, where nothing else gives it a shape.
const SHAPE: f32 = 16. / 9.;

/// The angle that the circle of a fisheye lens covers, in degrees.
const FISHEYE: f32 = 180.;

/// How a video covers the sphere around the viewer, as the user can choose
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Projection {
    /// Not at all: the picture is flat.
    Flat,
    /// The whole sphere, with longitude across and latitude down.
    Full,
    /// The half in front of the viewer, in the same way.
    Half,
    /// Six faces of a cube, three across and two down.
    CubeMap,
    /// The half in front, as a fisheye lens shows it.
    Fisheye,
}

impl Projection {
    /// All projections, in the order of the menu.
    pub const ALL: [Self; 5] = [
        Self::Flat,
        Self::Full,
        Self::Half,
        Self::CubeMap,
        Self::Fisheye,
    ];

    /// Returns the name for the user, such as "360°".
    pub fn name(self) -> &'static str {
        match self {
            Self::Flat => "Off",
            Self::Full => "360°",
            Self::Half => "180°",
            Self::CubeMap => "Cube Map",
            Self::Fisheye => "Fisheye",
        }
    }

    /// Returns the name for commands and for the file that Plays saves it in.
    pub fn key(self) -> &'static str {
        match self {
            Self::Flat => "off",
            Self::Full => "360",
            Self::Half => "180",
            Self::CubeMap => "cube-map",
            Self::Fisheye => "fisheye",
        }
    }

    /// Returns the projection that [`key`](Self::key) names.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|each| each.key() == key)
    }

    /// Returns the projection after `current`, or the one before it if `back`
    /// is `true`.
    ///
    /// The order is a cycle. `None`, which is what the file says, comes
    /// between the last and the first.
    pub fn step(current: Option<Self>, back: bool) -> Option<Self> {
        let count = Self::ALL.len() + 1;
        let at = Self::place(current);
        let at = (if back { at + count - 1 } else { at + 1 }) % count;
        at.checked_sub(1).map(|at| Self::ALL[at])
    }

    /// Returns the position of `current` in a list that starts with `None` and
    /// continues with [`ALL`](Self::ALL).
    pub fn place(current: Option<Self>) -> usize {
        current
            .and_then(|current| Self::ALL.iter().position(|each| *each == current))
            .map_or(0, |at| at + 1)
    }
}

/// What a file says about its projection.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Immersive {
    /// How the picture is mapped on the sphere. `None` if the file does not
    /// say, or if the picture is flat.
    pub spherical: Option<Spherical>,
    /// How the pictures for the two eyes are packed. `None` if the file does
    /// not say.
    pub stereo: Option<Stereo>,
}

impl Immersive {
    /// Reads it from the parameters of a video stream.
    pub fn of(parameters: &codec::Parameters) -> Self {
        Self {
            spherical: Spherical::of(parameters),
            stereo: Stereo::of(parameters),
        }
    }

    /// Returns the projection that the file names, which is
    /// [`Projection::Flat`] if it names none.
    ///
    /// The lens for a 180° video often shows more than half of the sphere, so a
    /// picture that is closer to half of it than to all of it is
    /// [`Projection::Half`].
    pub fn projection(&self) -> Projection {
        match self.spherical.map(|spherical| spherical.projection) {
            None => Projection::Flat,
            Some(SphericalProjection::Equirectangular { covers }) if covers[2] >= 0.75 => {
                Projection::Full
            }
            Some(SphericalProjection::Equirectangular { .. }) => Projection::Half,
            Some(SphericalProjection::CubeMap { .. }) => Projection::CubeMap,
            Some(SphericalProjection::Fisheye) => Projection::Fisheye,
        }
    }
}

/// The direction that the user looks in, in degrees from the front of the
/// video.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facing {
    /// How far to the right, from -180 to 180.
    pub yaw: f32,
    /// How far up, from -90 to 90.
    pub pitch: f32,
}

/// A picture that is mapped on the sphere around the viewer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    mapping: SphereMapping,
    /// As `SphereView::covers`.
    covers: [f32; 4],
    /// The part of the frame, turned as its file says, that is the picture
    /// for one eye: its left, top, width and height in fractions of it.
    eye: [f32; 4],
    /// The width and height of that part, in pixels.
    size: (f32, f32),
    /// The degrees by which the sphere is turned: yaw to the right, pitch
    /// upwards and roll clockwise, as [`axes`] has them.
    turned: [f32; 3],
}

impl Sphere {
    /// Returns how a picture with the size `picture` is mapped.
    ///
    /// `choice` is what the user chose, or `None` for what the file says,
    /// which is `file`. The size is the one after the rotation that the file
    /// asks for. Returns `None` for a flat picture, and for one without a size.
    ///
    /// A video for two eyes shows the picture for the left eye. If the file
    /// does not say how the two are packed, the shape of the picture decides.
    pub fn new(choice: Option<Projection>, file: &Immersive, picture: (f32, f32)) -> Option<Self> {
        let named = file.projection();
        let projection = choice.unwrap_or(named);
        // The file knows more about its own projection than the choice says.
        let own = file.spherical.filter(|_| projection == named);
        // A file has yaw and roll the other way.
        let turned = own.map_or([0.; 3], |spherical| {
            let [yaw, pitch, roll] = spherical.turned;
            [-yaw, pitch, -roll]
        });
        let covers = match (projection, own.map(|own| own.projection)) {
            (_, Some(SphericalProjection::Equirectangular { covers })) => covers,
            (Projection::Half, _) => [0.25, 0., 0.5, 1.],
            _ => [0., 0., 1., 1.],
        };
        // The shape of the picture for one eye.
        let shape = match projection {
            Projection::Flat => return None,
            Projection::Full | Projection::Half => 2. * covers[2] / covers[3],
            Projection::CubeMap => 1.5,
            Projection::Fisheye => 1.,
        };
        let (width, height) = picture;
        if width <= 0. || height <= 0. {
            return None;
        }
        let stereo = (file.stereo).unwrap_or_else(|| packed(width / height / shape, projection));
        let eye = eye(stereo);
        let size = (width * eye[2], height * eye[3]);
        let padding = match own.map(|own| own.projection) {
            Some(SphericalProjection::CubeMap { padding }) => padding as f32,
            _ => 0.,
        };
        let (mapping, covers) = match projection {
            Projection::CubeMap => {
                let left = |face: f32| (1. - 2. * padding / face).clamp(0.1, 1.);
                let inner = [left(size.0 / 3.), left(size.1 / 2.)];
                (SphereMapping::CubeMap, [inner[0], inner[1], 0., 0.])
            }
            Projection::Fisheye => {
                let edge = FISHEYE.to_radians() / 2.;
                let radius = size.0.min(size.1) / 2.;
                let covers = [edge, radius / size.0, radius / size.1, 0.];
                (SphereMapping::Fisheye, covers)
            }
            _ => (SphereMapping::Equirectangular, covers),
        };
        Some(Self {
            mapping,
            covers,
            eye,
            size,
            turned,
        })
    }

    /// Returns the part of the frame that is the picture for one eye.
    ///
    /// It is the left, top, width and height in fractions of the frame, after
    /// the rotation that the file asks for.
    pub fn eye(&self) -> [f32; 4] {
        self.eye
    }

    /// Returns the width and height of the picture for one eye, in pixels.
    pub fn eye_size(&self) -> (f32, f32) {
        self.size
    }

    /// Returns the size of a view, where nothing else gives it one: as high as
    /// the picture for one eye, and 16:9.
    pub fn natural_size(&self) -> (f32, f32) {
        (self.size.1 * SHAPE, self.size.1)
    }

    /// Returns the view in the direction `facing`, at `zoom`, in an area with
    /// the size `shown`.
    ///
    /// `viewer` is how the user turned and mirrored the view.
    pub fn view(
        &self,
        facing: Facing,
        zoom: &Zoom,
        shown: (f32, f32),
        viewer: Orientation,
    ) -> SphereView {
        let (to_right, to_bottom) = reach(shown, zoom);
        // It can look past what the picture covers since the area changed.
        let facing = self.held(facing, zoom, shown, viewer);
        let [forward, right, down] = axes(facing.yaw, facing.pitch, 0.);
        let [yaw, pitch, roll] = self.turned;
        let picture = axes(yaw, pitch, roll);
        // As the picture has it: its axes are where the sphere is turned to.
        let within = |[x, y, z]: [f32; 3]| {
            let along = |axis: [f32; 3]| x * axis[0] + y * axis[1] + z * axis[2];
            [along(picture[1]), along(picture[2]), along(picture[0]), 0.]
        };
        let m = viewer.matrix();
        let side = |[a, b]: [f32; 2], reach: f32| {
            within(std::array::from_fn(|i| {
                (right[i] * a + down[i] * b) * reach
            }))
        };
        SphereView {
            forward: within(forward),
            across: side(m[0], to_right),
            down: side(m[1], to_bottom),
            covers: self.covers,
            mapping: self.mapping,
            pad: [0; 3],
        }
    }

    /// Returns `facing` after the picture moved `by` in an area with the size
    /// `shown`, as a drag moves it: what is in the middle goes along.
    ///
    /// The view stays within the part of the sphere that the picture covers.
    pub fn moved(
        &self,
        facing: Facing,
        by: (f32, f32),
        zoom: &Zoom,
        shown: (f32, f32),
        viewer: Orientation,
    ) -> Facing {
        let facing = self.held(facing, zoom, shown, viewer);
        let (to_right, to_bottom) = reach(shown, zoom);
        // Half of the view is as far as it reaches from its middle.
        let across = by.0 / (shown.0 / 2.).max(1.) * to_right;
        let down = by.1 / (shown.1 / 2.).max(1.) * to_bottom;
        let m = viewer.matrix();
        let right = m[0][0] * across + m[1][0] * down;
        let below = m[0][1] * across + m[1][1] * down;
        // Meridians come together towards the poles.
        let level = facing.pitch.to_radians().cos().max(0.2);
        // Less than a quarter round at a time, or it would come out at the other
        // edge of half a sphere.
        let across = (right / level).to_degrees().clamp(-89., 89.);
        let turned = Facing {
            yaw: facing.yaw - across,
            pitch: facing.pitch + below.to_degrees(),
        };
        self.held(turned, zoom, shown, viewer)
    }

    /// Returns `facing`, held so that the view stays within the part of the
    /// sphere that the picture covers.
    pub fn held(
        &self,
        facing: Facing,
        zoom: &Zoom,
        shown: (f32, f32),
        viewer: Orientation,
    ) -> Facing {
        let (mut across, mut down) = reach(shown, zoom);
        if viewer.is_sideways() {
            std::mem::swap(&mut across, &mut down);
        }
        let (across, down) = (across.atan().to_degrees(), down.atan().to_degrees());
        // From the middle of the picture: how far left, right, down and up it
        // goes, unless it goes all the way.
        let sides = match self.mapping {
            SphereMapping::Equirectangular if self.covers[2] < 1. => {
                let [left, top, width, height] = self.covers;
                Some([
                    (left - 0.5) * 360.,
                    (left + width - 0.5) * 360.,
                    (0.5 - top - height) * 180.,
                    (0.5 - top) * 180.,
                ])
            }
            SphereMapping::Fisheye => {
                let edge = self.covers[0].to_degrees();
                Some([-edge, edge, -edge, edge])
            }
            _ => None,
        };
        let [yaw, pitch, _] = self.turned;
        let Some([left, right, bottom, top]) = sides else {
            return Facing {
                yaw: around(facing.yaw),
                pitch: finite(facing.pitch).clamp(-90., 90.),
            };
        };
        let within = |at: f32, from: f32, to: f32, half: f32| {
            let (from, to) = (from + half, to - half);
            if from < to {
                at.clamp(from, to)
            } else {
                (from + to) / 2.
            }
        };
        Facing {
            yaw: around(yaw + within(around(facing.yaw - yaw), left, right, across)),
            pitch: (pitch + within(finite(facing.pitch) - pitch, bottom, top, down))
                .clamp(-90., 90.),
        }
    }

    /// Returns the width and height of a view with the shape of `shown`, at
    /// which it has all the detail of the picture in its middle.
    pub fn detailed_size(&self, zoom: &Zoom, shown: (f32, f32)) -> (f32, f32) {
        let (to_right, _) = reach(shown, zoom);
        // Pixels of the picture for each step of 1 to the side.
        let detail = match self.mapping {
            SphereMapping::CubeMap => self.size.0 / 3. * self.covers[0] / 2.,
            SphereMapping::Fisheye => self.size.0 * self.covers[1] / self.covers[0],
            _ => self.size.0 / (self.covers[2] * TAU),
        };
        let width = 2. * to_right * detail;
        (width, width * shown.1 / shown.0.max(1.))
    }
}

/// How the two eyes are packed in a picture whose shape is `ratio` times the
/// one for one eye, if its file doesn't say.
fn packed(ratio: f32, projection: Projection) -> Stereo {
    // The picture of one fisheye lens is often wider than its circle.
    let least = match projection {
        Projection::Fisheye => 1.9,
        _ => std::f32::consts::SQRT_2,
    };
    if ratio >= least {
        Stereo::SideBySide { swapped: false }
    } else if ratio <= 1. / least {
        Stereo::TopBottom { swapped: false }
    } else {
        Stereo::Mono
    }
}

/// The part of a frame that's the left eye's.
fn eye(stereo: Stereo) -> [f32; 4] {
    match stereo {
        Stereo::Mono => [0., 0., 1., 1.],
        Stereo::SideBySide { swapped } => [if swapped { 0.5 } else { 0. }, 0., 0.5, 1.],
        Stereo::TopBottom { swapped } => [0., if swapped { 0.5 } else { 0. }, 1., 0.5],
    }
}

/// How far a view in an area `shown` big reaches to its right and to its
/// bottom, a step of 1 in front of the viewer.
fn reach(shown: (f32, f32), zoom: &Zoom) -> (f32, f32) {
    let longer = shown.0.max(shown.1).max(1.);
    let reach = (WIDEST / 2.).to_radians().tan() / zoom.scale();
    (reach * shown.0 / longer, reach * shown.1 / longer)
}

/// The directions in front, to the right and down of what's turned `yaw` to
/// the right, then `pitch` up, then `roll` to its right, in degrees.
fn axes(yaw: f32, pitch: f32, roll: f32) -> [[f32; 3]; 3] {
    let [yaw, pitch, roll] = [yaw, pitch, roll].map(|angle| finite(angle).to_radians().sin_cos());
    let forward = [yaw.0 * pitch.1, -pitch.0, yaw.1 * pitch.1];
    let right = [yaw.1, 0., -yaw.0];
    let down = [yaw.0 * pitch.0, pitch.1, yaw.1 * pitch.0];
    let rolled = |a: f32, b: f32| std::array::from_fn(|i| right[i] * a + down[i] * b);
    [forward, rolled(roll.1, roll.0), rolled(-roll.0, roll.1)]
}

/// `angle` in degrees, from -180 to 180.
fn around(angle: f32) -> f32 {
    (finite(angle) + 180.).rem_euclid(360.) - 180.
}

/// `angle`, or none where it isn't a number.
fn finite(angle: f32) -> f32 {
    if angle.is_finite() { angle } else { 0. }
}

/// Where a point of a view samples the picture, in fractions of the picture
/// for one eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sampled {
    /// The point of the picture.
    pub position: [f32; 2],
    /// The point across the seam, where the two ends of the picture meet
    /// behind the viewer.
    pub beyond: [f32; 2],
    /// How much of the point across the seam mixes in, from 0 to 0.5.
    pub mixed: f32,
    /// Whether the picture covers this direction. The rest is black.
    pub shown: bool,
}

/// Returns where the point `unit` of `view` samples the picture, whose size is
/// `texels`.
///
/// The point is in fractions of the view, from its top left corner. The
/// shaders of gpui do the same (`shaders/sphere.metal` and
/// `shaders/sphere.wgsl`).
pub fn sampled(view: &SphereView, unit: [f32; 2], texels: [f32; 2]) -> Sampled {
    let off = unit.map(|part| part * 2. - 1.);
    let toward: [f32; 3] =
        std::array::from_fn(|i| view.forward[i] + off[0] * view.across[i] + off[1] * view.down[i]);
    let margin = texels.map(|texels| (1. / texels).min(0.25));
    let held = |at: [f32; 2]| {
        let along = |i: usize| at[i].clamp(margin[i], 1. - margin[i]);
        [along(0), along(1)]
    };
    let covered = |position: [f32; 2], shown: bool| Sampled {
        position,
        beyond: position,
        mixed: 0.,
        shown,
    };
    match view.mapping {
        SphereMapping::Flat => covered(unit, true),
        SphereMapping::Equirectangular => across_latitudes(view.covers, toward, margin),
        SphereMapping::CubeMap => {
            let (on_face, cell) = cube_point(toward);
            let faces = [3., 2.];
            let position = std::array::from_fn(|i| {
                let edge = (margin[i] * faces[i]).min(0.25);
                let within = 0.5 + 0.5 * on_face[i] * view.covers[i];
                (cell[i] + within.clamp(edge, 1. - edge)) / faces[i]
            });
            covered(position, true)
        }
        SphereMapping::Fisheye => {
            let [x, y, z] = toward;
            let aside = x.hypot(y);
            let reach = aside.atan2(z) / view.covers[0];
            let along = |i: usize| 0.5 + view.covers[1 + i] * reach * [x, y][i] / aside.max(1e-9);
            covered(held([along(0), along(1)]), reach <= 1.)
        }
    }
}

/// `sampled` for an equirectangular picture that `covers` a part of the
/// sphere.
fn across_latitudes(covers: [f32; 4], [x, y, z]: [f32; 3], margin: [f32; 2]) -> Sampled {
    let level = x.hypot(z);
    // Straight up or down, any longitude will do.
    let longitude = if level > 1e-6 { x.atan2(z) } else { 0. };
    let whole = [longitude / TAU + 0.5, y.atan2(level) / PI + 0.5];
    let at: [f32; 2] = std::array::from_fn(|i| (whole[i] - covers[i]) / covers[2 + i]);
    let is_past = |i: usize| covers[2 + i] < 1. && !(0. ..=1.).contains(&at[i]);
    let mixed = if covers[2] >= 1. {
        let edge = at[0].min(1. - at[0]);
        0.5 * (1. - edge / margin[0]).clamp(0., 1.)
    } else {
        0.
    };
    let held = |across: f32| {
        [
            across.clamp(margin[0], 1. - margin[0]),
            at[1].clamp(margin[1], 1. - margin[1]),
        ]
    };
    Sampled {
        position: held(at[0]),
        beyond: held(if at[0] < 0.5 { 1. } else { 0. }),
        mixed,
        shown: !is_past(0) && !is_past(1),
    }
}

/// Where a direction is on the face of a cube that it goes through, from -1
/// to 1 across and down it, and the face's column and row in the picture.
fn cube_point([x, y, z]: [f32; 3]) -> ([f32; 2], [f32; 2]) {
    let [across, up, ahead] = [x, y, z].map(f32::abs);
    if ahead >= across && ahead >= up {
        // In front, or behind, where right is the other way.
        let column = if z >= 0. { 1. } else { 2. };
        return ([x * z.signum() / ahead, y / ahead], [column, 1.]);
    }
    if across >= up {
        let column = if x >= 0. { 0. } else { 1. };
        return ([-z * x.signum() / across, y / across], [column, 0.]);
    }
    // Up has its top to the front, and down to the back.
    let cell = if y >= 0. { [0., 1.] } else { [2., 0.] };
    ([-x / up, z * y.signum() / up], cell)
}

#[cfg(test)]
#[path = "tests/sphere.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/sphere_samples.rs"]
mod samples;

#[cfg(test)]
#[path = "tests/sphere_properties.rs"]
mod properties;
