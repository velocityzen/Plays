use std::time::Duration;

use decoders::pool::Admission;

use super::*;

#[test]
fn the_apps_pool_keeps_decoders_for_reuse_closes_them_apart_and_admits_the_background_by_playback()
{
    let policy = global().policy();
    assert!(policy.reuse, "kept for reuse");
    assert!(policy.idle_max > 0 && policy.idle_ttl > Duration::ZERO);
    assert!(policy.close_apart, "closed apart");
    assert_eq!(policy.admission, Admission::Adaptive);
}
