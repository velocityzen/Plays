//! Tests that time decoding and playing against the clock. A virtual
//! machine, as a CI runner's, is too slow or too loaded for them, so CI
//! leaves them out with the rest of the `hardware` tests.

use super::*;

#[test]
fn frames_decoded_on_the_gpu_come_out_as_often_as_the_slower_of_decoding_and_converting_takes() {
    let each = Duration::from_millis(40);
    // 16 packets' decoding and the last frame's converting, 17 steps, not
    // each frame's converting too, 34. As the whole suite runs, a try can
    // take longer than 25: other tests decode at the same time, and FFmpeg
    // decodes on the CPU where VideoToolbox can't take the stream, its
    // frames then made here, none apart. Converting after decoding takes 34
    // every try.
    let mut tries = Vec::new();
    for _ in 0..3 {
        let Some((took, frames, apart)) = slowed(each) else {
            return;
        };
        if took < each * 25 {
            return;
        }
        tries.push(format!("{took:?} for {frames} frames, {apart} made apart"));
    }
    panic!("{}", tries.join(", "));
}

/// How long 16 packets take to come out as frames, decoding and
/// converting each slowed by `each`, how many came out, and how many of
/// them were made apart. `None` where this Mac decodes on the CPU.
fn slowed(each: Duration) -> Option<(Duration, usize, usize)> {
    let shared = Arc::new(Shared::new(None, 1.0));
    let (mut decoder, session, packets) = decoding_apart(&shared)?;
    // Its converter set up, and its pool.
    for packet in &packets[..4] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    shared.slow_decoding(each);
    shared.slow_converting(each);
    let before = shared.made_apart();
    let started = Instant::now();
    for packet in &packets[4..20] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    let took = started.elapsed();
    let apart = shared.made_apart() - before;
    let times: Vec<i64> = (shared.frames().unwrap().iter())
        .map(|frame| (frame.pts * 25.0).round() as i64)
        .collect();
    // Some held back by the decoder, the rest in order, each once.
    assert!(times.len() >= 16, "{times:?}");
    assert_eq!(times, (0..times.len() as i64).collect::<Vec<_>>());
    Some((took, times.len(), apart))
}
