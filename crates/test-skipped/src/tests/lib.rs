use std::fs;

use super::*;

/// A file to list in, new, in a folder of this test's.
fn list_in(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("test-skipped-{}-{name}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let list = folder.join("list");
    let _ = fs::remove_file(&list);
    list
}

#[test]
fn a_test_skipped_is_listed_as_what_it_needs_why_and_which() {
    let list = list_in("listed");
    skip_as(
        Need::Encoder,
        "no encoder",
        "assets",
        Some(&list),
        "a::test",
    );
    skip_as(Need::Assets, "a\tfile\nmissing", "", Some(&list), "b::test");
    assert_eq!(
        fs::read_to_string(&list).unwrap(),
        "encoder\tno encoder\ta::test\nassets\ta file missing\tb::test\n"
    );
    // Without a list, only said.
    skip_as(Need::Fonts, "no fonts", "", None, "c::test");
    assert_eq!(fs::read_to_string(&list).unwrap().lines().count(), 2);
}

#[test]
fn a_list_that_cant_be_written_leaves_the_test_skipped() {
    let folder = list_in("unwritable");
    skip_as(Need::Gpu, "no GPU", "", Some(&folder.join("no/such")), "t");
}

#[test]
#[should_panic(expected = "no encoder: PLAYS_REQUIRE requires encoder")]
fn a_test_skipped_for_what_is_required_fails() {
    skip_as(Need::Encoder, "no encoder", "assets, encoder", None, "t");
}

#[test]
fn a_gpu_that_refuses_nothing_leaves_a_test_checked() {
    assert!(!gpu_refused(false));
}

#[test]
fn what_is_required_is_named_by_commas_or_all() {
    for need in Need::ALL {
        assert!(requires(need.name(), need));
        assert!(requires(&format!("x, {} ,y", need.name()), need));
        assert!(requires("all", need));
        assert!(!requires("", need));
        assert!(!requires("everything", need));
    }
    assert!(!requires("assets", Need::Encoder));
    let names: Vec<_> = Need::ALL.iter().map(|need| need.name()).collect();
    assert_eq!(
        names,
        [
            "assets",
            "encoder",
            "fonts",
            "gpu",
            "fallback",
            "wayland",
            "x11",
            "bus",
            "shell",
            "unprivileged",
            "network",
            "multicast",
            "keychain",
            "energy"
        ]
    );
}
