//! Tests that time decoding and playing against the clock. A virtual
//! machine, as a CI runner's, is too slow or too loaded for them, so CI
//! leaves them out with the rest of the `hardware` tests.

use super::*;

#[test]
fn a_frame_comes_out_as_often_as_the_slower_of_decoding_and_making_its_picture_takes() {
    let shared = shared();
    let converting = spawned(&shared);
    let each = Duration::from_millis(30);
    shared.slow_converting(each);
    let started = Instant::now();
    for &pts in &times(10) {
        // Decoding it.
        std::thread::sleep(each);
        assert!(converting.convert(job(pts, shared.serial())));
    }
    converting.wait();
    let took = started.elapsed();
    // 11 steps of 30 ms, not 20.
    assert!(took < each * 15, "{took:?}");
    assert_eq!(queued(&shared), times(10));
}
