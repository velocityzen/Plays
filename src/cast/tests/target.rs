use super::*;

const PROTOCOLS: [Protocol; 4] = [
    Protocol::AirPlay,
    Protocol::Chromecast,
    Protocol::Dlna,
    Protocol::Fake,
];

#[test]
fn each_protocol_is_kept_in_the_file_by_its_name() {
    for protocol in PROTOCOLS {
        assert_eq!(
            serde_json::to_value(protocol).unwrap(),
            protocol.name(),
            "the key of whether it looks is its name"
        );
    }
}

#[test]
fn each_protocol_says_it_finds_its_own_devices() {
    for (protocol, finds) in [
        (Protocol::AirPlay, "AirPlay"),
        (Protocol::Chromecast, "Chromecasts"),
        (Protocol::Dlna, "network"),
        (Protocol::Fake, "fake"),
    ] {
        assert!(
            protocol.finds().contains(finds),
            "{protocol}: {}",
            protocol.finds()
        );
    }
}
