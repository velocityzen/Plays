use super::*;

#[test]
fn a_speaker_that_takes_alac_gets_it_and_one_that_takes_pcm_alone_gets_that() {
    assert_eq!(Codec::for_speaker(&[0, 1, 2, 3]), Some(Codec::Alac));
    assert_eq!(Codec::for_speaker(&[1]), Some(Codec::Alac));
    assert_eq!(Codec::for_speaker(&[0]), Some(Codec::Pcm));
    assert_eq!(Codec::for_speaker(&[]), Some(Codec::Pcm), "it lists none");
}

#[test]
fn a_speaker_that_takes_neither_gets_nothing() {
    assert_eq!(Codec::for_speaker(&[2, 3]), None);
    assert_eq!(Codec::for_speaker(&[9]), None);
}

/// As AirPlay 2's SETUP and AirPlay 1's ANNOUNCE name them, and back.
#[test]
fn each_is_named_as_airplay_names_it() {
    assert_eq!(
        (Codec::Pcm.compression_type(), Codec::Pcm.audio_format()),
        (1, 0x800)
    );
    assert_eq!(
        (Codec::Alac.compression_type(), Codec::Alac.audio_format()),
        (2, 0x40000)
    );
    for codec in [Codec::Pcm, Codec::Alac] {
        assert_eq!(
            Codec::from_compression_type(codec.compression_type()),
            Some(codec)
        );
        let rtpmap = format!("96 {}", codec.rtpmap());
        assert_eq!(Codec::from_rtpmap(&rtpmap), Some(codec));
    }
    assert_eq!(Codec::from_compression_type(4), None);
    assert_eq!(Codec::from_rtpmap("96 mpeg4-generic/44100/2"), None);
    assert_eq!(Codec::from_rtpmap("96"), None);
}

#[test]
fn samples_come_back_from_either() {
    let samples: Vec<i16> = (0..704).map(|i| (i * 37 % 5000) as i16 - 2500).collect();
    for codec in [Codec::Pcm, Codec::Alac] {
        assert_eq!(codec.decode(&codec.encode(&samples)), Some(samples.clone()));
    }
    assert_eq!(Codec::Alac.decode(&Codec::Pcm.encode(&samples)), None);
}
