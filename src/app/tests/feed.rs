use super::*;

/// Downloads go to the cache, and when the newest feed read was published
/// to the app's own folder, so clearing the cache doesn't let an older
/// feed be taken again.
#[test]
fn downloads_go_to_the_cache_and_the_newest_feeds_time_to_the_apps_folder() {
    let cache = PathBuf::from("/cache");
    let folder = Folder::for_test("feed-kept");
    let kept = kept_in(Some(cache.clone()), &folder).unwrap();
    assert_eq!(kept.downloads, cache.join("plays").join("updates"));
    assert_eq!(Some(kept.newest.clone()), folder.file("feed-published"));
    assert!(
        !kept.newest.starts_with(&cache),
        "{}",
        kept.newest.display()
    );
}

/// Without a cache to download to, or a folder of the app's to keep the
/// feed's time in, as tests have none, updates are off.
#[test]
fn without_a_cache_or_a_folder_of_its_own_updates_are_off() {
    let folder = Folder::for_test("feed-kept-nowhere");
    let said = kept_in(None, &folder).err().unwrap();
    assert!(said.contains("download"), "{said}");
    let said = kept_in(Some(PathBuf::from("/cache")), &Folder::app())
        .err()
        .unwrap();
    assert!(said.contains("published"), "{said}");
}
