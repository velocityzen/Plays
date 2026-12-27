use airplay::Codec;

use super::*;
use crate::speaker_encoders::tests::{comes_back_as_loud_and_as_late_as_said, every};

/// Each AAC format is coded by the config receivers decode it by, in
/// packets of its frames that FFmpeg's decoder takes back to the tone: as
/// loud, its channels as they were, and heard as late as the encoder says.
/// But AAC-ELD at 16 kHz, which FFmpeg's decoder has no bands for: its
/// config alone is checked, as `AudioToolbox::new` checks every one's.
#[test]
fn each_aac_format_comes_back_as_loud_and_as_late_as_said() {
    let sixteen = Format::from_name("AAC-ELD/16000/16/1").unwrap();
    assert!(AudioToolbox::new(sixteen).is_some());
    let aac = every(Codec::AacLc).chain(every(Codec::AacEld));
    for format in aac.filter(|format| *format != sixteen) {
        let mut encoder = AudioToolbox::new(format).expect("AudioToolbox codes it");
        assert_eq!(encoder.config(), format.audio_specific_config(), "{format}");
        let largest = encoder.largest as usize;
        let packets = comes_back_as_loud_and_as_late_as_said(format, &mut encoder);
        assert!(
            packets.iter().all(|packet| packet.len() <= largest),
            "{format}"
        );
    }
}

/// AudioToolbox makes nothing of the formats the airplay crate codes.
#[test]
fn audio_toolbox_makes_nothing_but_aac() {
    for format in [Format::ALL[0], Format::ALAC, Format::PCM] {
        assert!(AudioToolbox::new(format).is_none(), "{format}");
    }
}

/// The config is the decoder's own in the cookie's descriptors, however
/// their lengths are written.
#[test]
fn the_config_is_read_from_the_cookies_descriptors() {
    let config = [0xf8, 0xe8, 0x50, 0];
    let mut cookie = vec![3, 25, 0, 0, 0, 4, 17, 0x40, 0x15];
    cookie.extend([0; 11]);
    cookie.extend([5, 4]);
    cookie.extend(config);
    cookie.extend([6, 1, 2]);
    assert_eq!(decoder_specific(&cookie), Some(&config[..]));

    let long = [&[3, 0x80, 0x80, 0x80, 25][..], &cookie[2..]].concat();
    assert_eq!(decoder_specific(&long), Some(&config[..]));
    // A dependency, a URL and an OCR stream before the config.
    let mut flagged = vec![3, 33, 0, 0, 0xe0, 0, 1, 3, b'u', b'r', b'l', 0, 2];
    flagged.extend(&cookie[5..]);
    assert_eq!(decoder_specific(&flagged), Some(&config[..]));
}

#[test]
fn a_cookie_cut_short_or_without_a_config_has_none() {
    let mut cookie = vec![3, 25, 0, 0, 0, 4, 17, 0x40, 0x15];
    cookie.extend([0; 11]);
    cookie.extend([5, 4, 0xf8, 0xe8, 0x50, 0]);
    for cut in 0..cookie.len() {
        assert_eq!(decoder_specific(&cookie[..cut]), None, "cut at {cut}");
    }
    assert_eq!(decoder_specific(&[6, 1, 2]), None, "no config");
    assert_eq!(decoder_specific(&[5, 0x80, 0x80, 0x80, 0x80, 4]), None);
    assert_eq!(
        decoder_specific(&[3, 3, 0, 0, 0x40, 200]),
        None,
        "a URL past the end"
    );
}
