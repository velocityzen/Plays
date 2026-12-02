#[test]
fn appkit_is_asked_the_screens_names_on_the_main_thread_only() {
    // Tests run off it, as this one does.
    assert!(super::super::os::names().is_empty());
    assert_eq!(super::super::os::with_mouse(), None);
}
