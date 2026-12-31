//! Plays: video frames' planes painted in a window, as its scene has them.

use super::*;
use crate::{
    ContentMask, ContentTransform, Context, IntoElement, Render, Styled, TestAppContext, VisualTestContext, YuvColor,
    YuvFrame, YuvLayout, YuvTransfer, canvas, point, px, size,
};

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

const COLOR: YuvColor = YuvColor {
    ycbcr_to_rgb: [[0.; 4]; 4],
    to_srgb_primaries: [[0.; 4]; 4],
    transfer: YuvTransfer::Pq,
    peak_nits: Some(1000.),
    chroma_siting: [0.5, 1.],
};

/// A frame 2 by 2, its planes apart.
fn frame() -> YuvFrame {
    let planes = vec![vec![0; 4], vec![0], vec![0]];
    YuvFrame::new(2, 2, YuvLayout::Planar, false, planes, COLOR).unwrap()
}

/// The right half of a picture, turned a quarter.
const RIGHT_HALF_TURNED: ContentTransform = ContentTransform {
    origin: [0.5, 1.],
    across: [0., -1.],
    down: [0.5, 0.],
};

fn scene_curve() -> hdr::SceneCurve {
    hdr::SceneCurve::new(400., 1000., [0.2, 0.3], &[0.5, 0.8]).unwrap()
}

fn shot_curve() -> hdr::ShotCurve {
    hdr::ShotCurve::new([62, 2081, 3079], [0, 0, 0], 3079, &[])
}

/// Paints `frames` within a content mask 30 wide: the first at 10 across
/// and 20 down, 40 by 30, with each curve, turned and scaled up nearest;
/// the second under it, with none, as it is; the third past the mask.
struct Painted {
    frames: [YuvFrame; 3],
}

impl Render for Painted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let [first, second, third] = self.frames.clone();
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let mask = Some(ContentMask {
                    bounds: rect(0., 0., 30., 200.),
                });
                window.with_content_mask(mask, |window| {
                    window.paint_yuv_frame(
                        rect(10., 20., 40., 30.),
                        first.clone(),
                        2.4,
                        Some(scene_curve()),
                        Some(shot_curve()),
                        hdr::ToneCurve::Reinhard,
                        RIGHT_HALF_TURNED,
                        Upscaling::Nearest,
                    );
                    window.paint_yuv_frame(
                        rect(0., 100., 20., 20.),
                        second.clone(),
                        1.,
                        None,
                        None,
                        hdr::ToneCurve::Bt2390,
                        ContentTransform::IDENTITY,
                        Upscaling::Smooth,
                    );
                    window.paint_yuv_frame(
                        rect(60., 0., 20., 20.),
                        third.clone(),
                        1.,
                        None,
                        None,
                        hdr::ToneCurve::Bt2390,
                        ContentTransform::IDENTITY,
                        Upscaling::Smooth,
                    );
                });
            },
        )
        .size_full()
    }
}

/// A frame is painted as a surface carrying it, in device pixels, within
/// the content mask it's painted in, with the gamma, curves, transform and
/// upscaling it's painted with, and no curves where it's given none. One
/// painted past the mask isn't painted.
#[crate::test]
fn a_frame_is_painted_as_a_surface_carrying_it_and_how_its_drawn(cx: &mut TestAppContext) {
    let frames = [frame(), frame(), frame()];
    let ids = frames.clone().map(|frame| frame.id());
    let window = cx.add_window(|_, _| Painted { frames });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        let surfaces = &window.rendered_frame.scene.surfaces;
        assert_eq!(surfaces.len(), 2);
        let mask = rect(0., 0., 30., 200.).scale(2.);
        let [first, second] = [&surfaces[0], &surfaces[1]];
        assert_eq!(first.bounds, rect(10., 20., 40., 30.).scale(2.));
        assert_eq!(first.content_mask.bounds, mask);
        assert_eq!(first.frame.id(), ids[0]);
        assert_eq!(first.gamma, 2.4);
        assert_eq!(first.scene_curve, Some(scene_curve()));
        assert_eq!(first.shot_curve, Some(shot_curve()));
        assert_eq!(first.tone_curve, hdr::ToneCurve::Reinhard);
        assert_eq!(first.content, RIGHT_HALF_TURNED.into());
        assert_eq!(first.upscaling, Upscaling::Nearest);
        assert_eq!(second.bounds, rect(0., 100., 20., 20.).scale(2.));
        assert_eq!(second.content_mask.bounds, mask);
        assert_eq!(second.frame.id(), ids[1]);
        assert_eq!(second.gamma, 1.);
        assert_eq!((second.scene_curve, second.shot_curve), (None, None));
        assert_eq!(second.tone_curve, hdr::ToneCurve::Bt2390);
        assert_eq!(second.content, ContentTransform::IDENTITY.into());
        assert_eq!(second.upscaling, Upscaling::Smooth);
    });
}
