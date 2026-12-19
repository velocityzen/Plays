use super::*;

#[test]
fn no_stream_latency_for_a_device_not_there() {
    assert_eq!(os::stream_latency("no-such-device"), 0);
}

#[test]
fn a_device_not_there_is_not_bluetooth() {
    assert!(!os::is_bluetooth("no-such-device"));
}
