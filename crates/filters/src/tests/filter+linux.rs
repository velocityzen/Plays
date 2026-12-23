use ffmpeg_next::format::Pixel;

use super::*;
use crate::filter::tests::gpu_here;

/// The planes of a frame of `width` by 16, which the GPU has.
fn planes(gpu: &Gpu, width: u32) -> Planes {
    let frame = frame::Video::new(Pixel::YUV420P, width, 16);
    gpu.of_layout(Layout::of(&frame).expect("a frame it takes"))
}

/// The sizes of the buffers kept to be used again.
fn spare(gpu: &Gpu) -> Vec<u64> {
    let kept = gpu.spare.kept();
    let mut sizes: Vec<u64> = kept.buffers.iter().map(|(size, _)| *size).collect();
    sizes.sort_unstable();
    sizes
}

/// Where the CPU has each of `planes`' buffers.
fn at(planes: &Planes) -> Vec<*mut u8> {
    let mut at: Vec<_> = (planes.buffers.iter())
        .map(|(_, buffer)| buffer.data())
        .collect();
    at.sort_unstable();
    at
}

#[test]
fn frames_of_one_size_use_the_same_buffers_again() {
    if !gpu_here() {
        return;
    }
    let gpu = Gpu::new().unwrap();
    let first = planes(&gpu, 64);
    let used = at(&first);
    drop(first);
    assert_eq!(spare(&gpu), [256, 256, 1024]);
    let second = planes(&gpu, 64);
    assert_eq!(at(&second), used);
    assert!(spare(&gpu).is_empty());
}

/// Once frames are of another size, the buffers of the one before go, those
/// let go of only then too, however often it changes.
#[test]
fn buffers_of_a_size_gone_go_with_it() {
    if !gpu_here() {
        return;
    }
    let gpu = Gpu::new().unwrap();
    for width in [64, 128, 32, 256, 64, 96, 128, 160] {
        let (held, spared) = (planes(&gpu, width), planes(&gpu, width));
        drop(spared);
        let y = u64::from(width) * 16;
        assert_eq!(spare(&gpu), [y / 4, y / 4, y]);
        let next = planes(&gpu, width + 8);
        assert!(spare(&gpu).is_empty(), "those of {width} are gone");
        drop(held);
        assert!(spare(&gpu).is_empty(), "and the one held till now");
        drop(next);
    }
}

/// Kept, no more than so many are.
#[test]
fn no_more_are_kept_than_are_of_use() {
    if !gpu_here() {
        return;
    }
    let gpu = Gpu::new().unwrap();
    let many: Vec<_> = (0..MOST_SPARE).map(|_| planes(&gpu, 64)).collect();
    drop(many);
    assert_eq!(spare(&gpu).len(), MOST_SPARE);
}
