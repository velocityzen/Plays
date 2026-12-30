use ffmpeg_next::format::Pixel;

use super::*;
use crate::filter::tests::gpu_here;

/// The planes of a frame of `width` by 16, which the GPU has.
fn planes(gpu: &mut Gpu, width: u32) -> Planes {
    let frame = frame::Video::new(Pixel::YUV420P, width, 16);
    gpu.of_layout(Layout::of(&frame).expect("a frame it takes"))
}

/// The sizes of the buffers kept to be used again.
fn spare(gpu: &mut Gpu) -> Vec<u64> {
    gpu.spare.gather();
    let mut sizes: Vec<u64> = (gpu.spare.buffers.iter())
        .map(|buffer| buffer.size)
        .collect();
    sizes.sort_unstable();
    sizes
}

/// Where the CPU has each of `planes`' buffers.
fn at(planes: &Planes) -> Vec<*mut u8> {
    let mut at: Vec<_> = (planes.buffers.iter())
        .map(|buffer| buffer.buffer.data())
        .collect();
    at.sort_unstable();
    at
}

#[test]
fn frames_of_one_size_use_the_same_buffers_again() {
    if !gpu_here() {
        return;
    }
    let mut gpu = Gpu::new().unwrap();
    let first = planes(&mut gpu, 64);
    let used = at(&first);
    drop(first);
    assert_eq!(spare(&mut gpu), [256, 256, 1024]);
    let second = planes(&mut gpu, 64);
    assert_eq!(at(&second), used);
    assert!(spare(&mut gpu).is_empty());
}

/// Once frames are of another size, the buffers of the one before go, those
/// let go of only then too, however often it changes.
#[test]
fn buffers_of_a_size_gone_go_with_it() {
    if !gpu_here() {
        return;
    }
    let mut gpu = Gpu::new().unwrap();
    for width in [64, 128, 32, 256, 64, 96, 128, 160] {
        let (held, spared) = (planes(&mut gpu, width), planes(&mut gpu, width));
        drop(spared);
        let y = u64::from(width) * 16;
        assert_eq!(spare(&mut gpu), [y / 4, y / 4, y]);
        let next = planes(&mut gpu, width + 8);
        assert!(spare(&mut gpu).is_empty(), "those of {width} are gone");
        drop(held);
        assert!(spare(&mut gpu).is_empty(), "and the one held till now");
        drop(next);
    }
}

/// Kept, no more than so many are.
#[test]
fn no_more_are_kept_than_are_of_use() {
    if !gpu_here() {
        return;
    }
    let mut gpu = Gpu::new().unwrap();
    let many: Vec<_> = (0..MAX_SPARE).map(|_| planes(&mut gpu, 64)).collect();
    drop(many);
    assert_eq!(spare(&mut gpu).len(), MAX_SPARE);
}

/// Planes let go of after what they were taken from is, on whichever
/// thread, have their buffers destroyed, as those it kept are.
#[test]
fn no_buffer_outlives_the_planes_and_what_they_were_taken_from() {
    if !gpu_here() {
        return;
    }
    let context = new_context().unwrap();
    let mut spare = Spare::new(Arc::clone(&context));
    let mut taken = || Planes {
        buffers: spare.take(vec![1024, 256, 256]),
        layout: Layout::of(&frame::Video::new(Pixel::YUV420P, 64, 16)).unwrap(),
        give: spare.give.clone(),
    };
    let (late, given_back) = (taken(), taken());
    drop(given_back);
    drop(spare);
    assert_eq!(Arc::strong_count(&context), 1 + 3, "the late one's alone");
    std::thread::spawn(move || drop(late)).join().unwrap();
    assert_eq!(Arc::strong_count(&context), 1);
}
