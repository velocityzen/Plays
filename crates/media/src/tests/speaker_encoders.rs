use airplay::{Codec, Format};

use super::*;

/// The airplay crate codes the lossless formats itself.
#[test]
fn nothing_here_codes_what_the_airplay_crate_codes() {
    for format in [Format::ALL[0], Format::ALAC, Format::PCM] {
        assert!(encoder(format).is_none(), "{format}");
    }
}

/// macOS codes each AAC-ELD format, a packet at a time; Linux none.
#[test]
fn aac_eld_is_coded_on_macos_alone() {
    let eld = Format::ALL
        .into_iter()
        .filter(|f| f.codec() == Codec::AacEld);
    for format in eld {
        let coded = encoder(format).map(|mut encoder| {
            let packet = vec![0.0; format.frames() * usize::from(format.channels())];
            encoder.encode(&packet)
        });
        if cfg!(target_os = "macos") {
            assert!(matches!(coded, Some(Ok(_))), "{format}: {coded:?}");
        } else {
            assert!(coded.is_none(), "{format}");
        }
    }
}

/// A packet short of its frames, or past them, isn't coded.
#[cfg(target_os = "macos")]
#[test]
fn a_packet_not_of_its_frames_is_not_coded() {
    let mut encoder = encoder(Format::AAC_ELD).expect("AAC-ELD");
    for samples in [0, 958, 962, 1920] {
        let coded = encoder.encode(&vec![0.0; samples]);
        assert!(
            coded.as_ref().is_err_and(|why| why.contains("960")),
            "{coded:?}"
        );
    }
    assert!(encoder.encode(&[0.0; 960]).is_ok(), "and goes on after");
}
