use std::collections::HashMap;

use super::*;

/// What `capabilities` read back from their own TXT record.
fn read_back(capabilities: &Capabilities) -> Capabilities {
    let txt: HashMap<&str, String> = capabilities.txt().into_iter().collect();
    Capabilities::from_txt(|key| txt.get(key).map(String::as_str))
}

fn from(txt: &[(&str, &'static str)]) -> Capabilities {
    let txt: HashMap<&str, &'static str> = txt.iter().copied().collect();
    Capabilities::from_txt(|key| txt.get(key).copied())
}

#[test]
fn what_a_plays_can_do_is_read_back_from_its_txt_record() {
    let capabilities = Capabilities {
        decodes: [
            Codec::H264,
            Codec::Hevc,
            Codec::ProRes422,
            Codec::ProRes4444Xq,
        ]
        .into(),
        hdr: [Hdr::Pq, Hdr::Hlg].into(),
        screen: Some((3840, 2160)),
        channels: Some(6),
    };
    assert_eq!(
        capabilities.txt(),
        [
            ("dec", "h264,hevc,prores-422,prores-xq".to_owned()),
            ("hdr", "pq,hlg".to_owned()),
            ("px", "3840x2160".to_owned()),
            ("ch", "6".to_owned()),
        ]
    );
    assert_eq!(read_back(&capabilities), capabilities);
    assert!(capabilities.decodes(Codec::Hevc));
    assert!(!capabilities.decodes(Codec::Av1));

    // Nothing known: no codec decoded, and nothing more said.
    let none = Capabilities::default();
    assert_eq!(none.txt(), [("dec", String::new())]);
    assert_eq!(read_back(&none), none);
}

#[test]
fn a_codec_or_hdr_not_known_here_is_left_out() {
    let read = from(&[("dec", " HEVC,h266,,av1 ,vvc"), ("hdr", "hlg,dolby")]);
    assert_eq!(read.decodes, [Codec::Hevc, Codec::Av1].into());
    assert_eq!(read.hdr, [Hdr::Hlg].into());
    // ProRes is told of by its kinds: RAW, or one of none, is no codec.
    let kinds = from(&[("dec", "prores,prores-raw,PRORES-LT,prores-4444")]);
    assert_eq!(kinds.decodes, [Codec::ProResLt, Codec::ProRes4444].into());
}

#[test]
fn a_screen_or_channels_that_cant_be_read_arent_known() {
    for px in [
        "4k",
        "3840x",
        "x2160",
        "0x1080",
        "70000x1080",
        "-1x1080",
        "3840 x 2160",
        "",
    ] {
        assert_eq!(from(&[("px", px)]).screen, None, "{px}");
    }
    assert_eq!(from(&[("px", "1920X1080")]).screen, Some((1920, 1080)));
    for ch in ["0", "65", "two", "-2", "2.0", ""] {
        assert_eq!(from(&[("ch", ch)]).channels, None, "{ch}");
    }
    assert_eq!(from(&[("ch", "64")]).channels, Some(64));
    assert_eq!(from(&[]), Capabilities::default());
}

#[test]
fn each_codec_and_hdr_has_its_own_key_and_name() {
    for codec in Codec::ALL {
        assert_eq!(Codec::keyed(codec.key()), Some(codec));
        assert!(!codec.name().is_empty());
    }
    for hdr in Hdr::ALL {
        assert_eq!(Hdr::keyed(hdr.key()), Some(hdr));
        assert!(!hdr.name().is_empty());
    }
}
