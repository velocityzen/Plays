#[test]
fn leaves_bluetooth_be_outside_the_app() {
    use super::super::os::{connect, may_use, paired};

    // The test binary's Info.plist, which it hasn't, says nothing
    // of Bluetooth: macOS would stop it.
    assert!(!may_use());
    assert!(paired().is_empty());
    assert!(connect("00-00-5e-00-53-01").is_err());
}
