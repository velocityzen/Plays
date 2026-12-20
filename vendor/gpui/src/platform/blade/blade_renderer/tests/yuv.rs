//! Plays: video frames' planes drawn with blade off screen, and the
//! textures they are uploaded to. With no GPU here, each test says so and
//! checks nothing.

use super::super::BladeOffscreen;
use super::*;
use crate::{
    Bounds, ContentMask, ContentTransform, DevicePixels, Size, Upscaling, YuvColor,
    offscreen::half_to_f32, point, px, size,
};

/// What draws off screen with blade, or `None`, saying so, with no GPU.
fn offscreen() -> Option<BladeOffscreen> {
    match BladeOffscreen::new() {
        Ok(offscreen) => Some(offscreen),
        Err(err) => {
            eprintln!("skipped: no GPU here ({err:#})");
            None
        }
    }
}

const IDENTITY: [[f32; 4]; 4] = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];

/// Y drawn as red, Cb as green and Cr as blue, as they are.
const AS_THEY_ARE: YuvColor = YuvColor {
    ycbcr_to_rgb: IDENTITY,
    to_srgb_primaries: IDENTITY,
    transfer: YuvTransfer::Sdr,
    peak_nits: None,
    chroma_siting: [0.5, 1.],
};

/// A frame `width` by 2 of one Y on its top row and another on its
/// bottom one, and one Cb and Cr all over, 8 bits each or 16, with Cb
/// and Cr apart or interleaved.
fn frame(width: u32, wide: bool, layout: YuvLayout) -> YuvFrame {
    let [top, bottom, cb, cr]: [&[u8]; 4] = match wide {
        false => [&[0x40], &[0x50], &[0x80], &[0xC0]],
        true => [&[0xFF, 0x40], &[0x0F, 0x50], &[0x01, 0x80], &[0x7F, 0xC0]],
    };
    let chroma = (width / 2) as usize;
    let luma = [top.repeat(width as usize), bottom.repeat(width as usize)].concat();
    let planes = match layout {
        YuvLayout::Planar => vec![luma, cb.repeat(chroma), cr.repeat(chroma)],
        _ => vec![luma, [cb, cr].concat().repeat(chroma)],
    };
    YuvFrame::new(width, 2, layout, wide, planes, AS_THEY_ARE).unwrap()
}

const AT: Size<DevicePixels> = Size {
    width: DevicePixels(4),
    height: DevicePixels(2),
};

/// Draws `frames`, each over all of a frame 4 by 2, and reads back what
/// it drew, row by row.
fn draw(offscreen: &mut BladeOffscreen, frames: &[YuvFrame]) -> Vec<[f32; 4]> {
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(4.), px(2.)));
    let content_mask = ContentMask { bounds }.scale(1.);
    let mut scene = Scene::default();
    for frame in frames {
        scene.insert_primitive(PaintSurface {
            order: 0,
            bounds: bounds.scale(1.),
            content_mask: content_mask.clone(),
            frame: frame.clone(),
            gamma: 1.,
            scene_curve: None,
            shot_curve: None,
            tone_curve: hdr::ToneCurve::default(),
            content: ContentTransform::IDENTITY,
            upscaling: Upscaling::Smooth,
        });
    }
    scene.finish();
    offscreen.render(&scene, AT).unwrap();
    let mut halves = Vec::new();
    offscreen.read(&mut halves);
    halves
        .chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]].map(half_to_f32))
        .collect()
}

/// Whether `a` and `b` hold the same views, in any order.
fn same_views(a: &[gpu::TextureView], b: &[gpu::TextureView]) -> bool {
    a.len() == b.len() && a.iter().all(|view| b.contains(view))
}

/// A frame's samples are drawn as they are, with a matrix that takes them
/// so, row after row: 8 bits each, or 16, little-endian, their two bytes
/// put back together, with Cb and Cr apart or interleaved.
#[test]
fn a_frames_samples_are_drawn_8_or_16_bits_each_apart_or_interleaved() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let narrow =
        [[0x40, 0x80, 0xC0], [0x50, 0x80, 0xC0]].map(|row| row.map(|sample| sample as f32 / 255.));
    let wide = [[0x40FF, 0x8001, 0xC07F], [0x500F, 0x8001, 0xC07F]]
        .map(|row| row.map(|sample| sample as f32 / 65535.));
    for (wide_samples, rows) in [(false, narrow), (true, wide)] {
        for layout in [YuvLayout::Planar, YuvLayout::SemiPlanar] {
            let drawn = draw(&mut offscreen, &[frame(4, wide_samples, layout)]);
            assert_eq!(drawn.len(), 4 * 2);
            for (at, pixel) in drawn.into_iter().enumerate() {
                let expected = rows[at / 4];
                let apart = (0..3).map(|channel| (pixel[channel] - expected[channel]).abs());
                assert!(
                    apart.fold(0., f32::max) < 1. / 1024. && pixel[3] == 1.,
                    "{layout:?}, {} bits: {pixel:?}, not {expected:?}",
                    if wide_samples { 16 } else { 8 },
                );
            }
        }
    }
}

/// A frame is uploaded once, however often it is drawn. Once a frame is
/// drawn without it, its textures are spare, and the next frame of its
/// size is uploaded into them, where one of another size is uploaded into
/// new ones.
#[test]
fn a_frame_is_uploaded_once_and_its_textures_used_again_once_it_is_not_drawn() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let [first, second, third] = [(); 3].map(|()| frame(4, false, YuvLayout::Planar));
    let other = frame(8, false, YuvLayout::Planar);
    draw(&mut offscreen, std::slice::from_ref(&first));
    let first_views = offscreen.renderer.yuv.views(first.id()).unwrap();
    draw(&mut offscreen, std::slice::from_ref(&first));
    let yuv = &offscreen.renderer.yuv;
    assert_eq!(yuv.views(first.id()), Some(first_views));
    assert_eq!((yuv.frames.len(), yuv.spare.len()), (1, 0));

    draw(&mut offscreen, std::slice::from_ref(&second));
    let yuv = &offscreen.renderer.yuv;
    assert_eq!(yuv.views(first.id()), None);
    let second_views = yuv.views(second.id()).unwrap();
    assert!(second_views.iter().all(|view| !first_views.contains(view)));
    assert_eq!((yuv.frames.len(), yuv.spare.len()), (1, 3));

    draw(&mut offscreen, std::slice::from_ref(&third));
    let third_views = offscreen.renderer.yuv.views(third.id()).unwrap();
    assert_eq!(third_views[0], first_views[0]);
    assert!(same_views(&third_views, &first_views));

    draw(&mut offscreen, std::slice::from_ref(&other));
    let yuv = &offscreen.renderer.yuv;
    let other_views = yuv.views(other.id()).unwrap();
    let older = [first_views, second_views].concat();
    assert!(other_views.iter().all(|view| !older.contains(view)));
    assert_eq!((yuv.frames.len(), yuv.spare.len()), (1, 6));
}

/// Spare textures are kept as many as the frames drawn use, or 12 where
/// they use fewer, the oldest destroyed first.
#[test]
fn spare_textures_are_kept_as_many_as_those_in_use_or_12_the_oldest_destroyed_first() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let frames = |widths: std::ops::Range<u32>| -> Vec<YuvFrame> {
        let frame = |width| frame(width, false, YuvLayout::Planar);
        widths.step_by(2).map(frame).collect()
    };
    let (first, second) = (frames(2..12), frames(12..22));
    draw(&mut offscreen, &first);
    draw(&mut offscreen, &second);
    let yuv = &offscreen.renderer.yuv;
    assert_eq!(yuv.spare.len(), 15);
    let second_views: Vec<_> = (second.iter())
        .flat_map(|frame| yuv.views(frame.id()).unwrap())
        .collect();

    draw(&mut offscreen, &[]);
    let yuv = &offscreen.renderer.yuv;
    assert_eq!((yuv.frames.len(), yuv.spare.len()), (0, 12));
    assert!(
        yuv.spare
            .iter()
            .all(|plane| second_views.contains(&plane.view))
    );
}

/// A ProRes RAW frame's mosaic is uploaded as 16-bit samples, each in two
/// channels, with a texture of half floats for the picture it develops
/// into, of the size its parameters say, once, however often it is drawn.
#[test]
fn a_mosaic_is_uploaded_once_with_a_texture_for_its_picture_of_the_size_it_says() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let mut raw = [0; RAW_PARAMS_SIZE];
    raw[88..92].copy_from_slice(&6u32.to_le_bytes());
    raw[92..96].copy_from_slice(&4u32.to_le_bytes());
    let mosaic = YuvFrame::mosaic(4, 2, vec![0; 4 * 2 * 2], raw, AS_THEY_ARE).unwrap();
    draw(&mut offscreen, std::slice::from_ref(&mosaic));
    let yuv = &offscreen.renderer.yuv;
    let planes = &yuv.frames[&mosaic.id()].planes;
    let shapes: Vec<_> = planes
        .iter()
        .map(|plane| (plane.format, plane.size))
        .collect();
    let samples = (gpu::TextureFormat::Rg8Unorm, (4, 2));
    assert_eq!(shapes, [samples, (DEVELOPED_FORMAT, (6, 4))]);
    let views = yuv.views(mosaic.id()).unwrap();
    assert_eq!(views[1], views[2]);

    draw(&mut offscreen, std::slice::from_ref(&mosaic));
    let yuv = &offscreen.renderer.yuv;
    assert_eq!(yuv.views(mosaic.id()), Some(views));
    assert_eq!((yuv.frames.len(), yuv.spare.len()), (1, 0));
}
