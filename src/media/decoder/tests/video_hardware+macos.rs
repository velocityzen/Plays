//! Tests that time decoding and playing against the clock. A virtual
//! machine, as a CI runner's, is too slow or too loaded for them, so CI
//! leaves them out with the rest of the `hardware` tests.

use super::*;

#[test]
fn frames_decoded_on_the_gpu_come_out_as_often_as_the_slower_of_decoding_and_converting_takes() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let Some((mut decoder, session, packets)) = decoding_apart(&shared) else {
        return;
    };
    // Its converter set up, and its pool.
    for packet in &packets[..4] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    let each = Duration::from_millis(40);
    shared.slow_decoding(each);
    shared.slow_converting(each);
    let started = Instant::now();
    for packet in &packets[4..20] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    let took = started.elapsed();
    let times: Vec<i64> = (shared.frames().unwrap().iter())
        .map(|frame| (frame.pts * 25.0).round() as i64)
        .collect();
    // Some held back by the decoder, the rest in order, each once.
    assert!(times.len() >= 16, "{times:?}");
    assert_eq!(times, (0..times.len() as i64).collect::<Vec<_>>());
    // 16 packets' decoding and the last frame's converting, 17 steps, not
    // each frame's converting too, 34.
    assert!(took < each * 25, "{took:?} for {} frames", times.len());
}
