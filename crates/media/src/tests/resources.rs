use std::time::Duration;

use super::*;

#[test]
fn the_pool_keeps_decoders_for_reuse_closes_them_apart_and_admits_the_background_by_playback() {
    let policy = Resources::new().decoders.policy();
    assert!(policy.reuse, "kept for reuse");
    assert!(policy.idle_max > 0 && policy.idle_ttl > Duration::ZERO);
    assert!(policy.close_apart, "closed apart");
    assert_eq!(policy.admission, Admission::Adaptive);
}

/// Clones share a pool and caches; two made apart share neither, in one
/// process.
#[test]
fn clones_share_what_two_made_apart_dont() {
    let (one, other) = (Resources::new(), Resources::new());
    let clone = one.clone();
    let _room = one.decoders.admit();
    assert_eq!(clone.decoders.background(), 1);
    assert_eq!(other.decoders.background(), 0);

    let join = |resources: &Resources| resources.files.join(Some("a".into()));
    let (here, there, apart) = (join(&one), join(&clone), join(&other));
    assert!(Arc::ptr_eq(&here.cache, &there.cache));
    assert!(!Arc::ptr_eq(&here.cache, &apart.cache));
    assert_eq!((here.cache.players(), apart.cache.players()), (2, 1));
}
