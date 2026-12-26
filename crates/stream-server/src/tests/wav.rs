use super::*;

const HOUR: f64 = 3600.0;

fn pcm(channels: u16, rate: u32, bits: u16) -> Pcm {
    Pcm {
        channels,
        rate,
        bits,
    }
}

fn wav(pcm: Pcm, duration: f64) -> Wav {
    Wav {
        pcm,
        data: pcm.data(duration).unwrap(),
    }
}

#[test]
fn sound_goes_as_it_is_where_a_wav_takes_it() {
    for rate in RATES {
        for (deep, bits) in [(false, 16), (true, 24)] {
            assert_eq!(
                Pcm::fitting(2, rate, deep, 60.0),
                Some(pcm(2, rate, bits)),
                "{rate} Hz, deep: {deep}"
            );
        }
    }
    assert_eq!(
        Pcm::fitting(6, 48_000, true, 60.0),
        Some(pcm(6, 48_000, 24))
    );
}

#[test]
fn a_rate_no_player_takes_becomes_one_they_do() {
    // Halved, a rate stays in its family.
    let at = |rate| Pcm::fitting(2, rate, true, 60.0).unwrap().rate;
    assert_eq!(at(352_800), 176_400);
    assert_eq!(at(768_000), 192_000);
    assert_eq!(at(8_000), USUAL_RATE);
    assert_eq!(at(0), USUAL_RATE);
}

#[test]
fn sound_too_long_for_a_wav_goes_in_less_of_its_quality() {
    let as_deep_as = |hours: f64| Pcm::fitting(2, 96_000, true, hours * HOUR);
    // 4 GB hold 2.07 hours of it, 3.1 of its 16 bits, 6.2 at half the rate.
    assert_eq!(as_deep_as(2.0), Some(pcm(2, 96_000, 24)));
    assert_eq!(as_deep_as(3.0), Some(pcm(2, 96_000, 16)));
    assert_eq!(as_deep_as(6.0), Some(pcm(2, 48_000, 16)));
    assert_eq!(as_deep_as(7.0), None);
}

#[test]
fn sound_of_no_length_goes_in_no_wav() {
    for duration in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e300] {
        assert_eq!(Pcm::fitting(2, 48_000, false, duration), None, "{duration}");
    }
}

#[test]
fn stereo_in_16_bits_has_the_header_every_player_reads() {
    let wav = wav(pcm(2, 44_100, 16), 1.0);
    let header = wav.header();
    let mut whole = b"RIFF\x34\xb1\x02\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
    whole.extend(b"\x44\xac\0\0\x10\xb1\x02\0\x04\0\x10\0data\x10\xb1\x02\0");
    assert_eq!(header, whole);
    assert_eq!(wav.len(), 44 + 176_400);
}

#[test]
fn deeper_sound_and_more_speakers_say_which() {
    let deep = wav(pcm(2, 96_000, 24), 1.0).header();
    assert_eq!(deep.len(), 68);
    assert_eq!(deep[20..22], [0xfe, 0xff], "extensible");
    // 24 bits used, for the left and right.
    assert_eq!(deep[38..44], [24, 0, 3, 0, 0, 0]);
    // PCM, as `KSDATAFORMAT_SUBTYPE_PCM`.
    let subtype = b"\x01\0\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71";
    assert_eq!(&deep[44..60], subtype);

    // 5.1: the front, the low, and the back or the sides.
    let surround = wav(pcm(6, 48_000, 16), 1.0).header();
    let speakers = u32::from_le_bytes(surround[40..44].try_into().unwrap());
    assert_eq!(speakers.count_ones(), 6);
    assert_eq!(speakers & 0xf, 0xf);
}

/// FFmpeg reads the header as what it was made of.
#[test]
fn a_header_reads_as_what_it_was_made_of() {
    crate::init();
    for made in [
        pcm(1, 44_100, 16),
        pcm(2, 192_000, 24),
        pcm(6, 48_000, 24),
        pcm(8, 96_000, 16),
    ] {
        let wav = wav(made, 0.5);
        let mut bytes = wav.header();
        bytes.resize(wav.len() as usize, 0);
        let path = crate::tests::written(&bytes, "wav");
        let input = ffmpeg_safe::input_file(&path).unwrap();
        let read = MediaInfo::read(&input, "a.wav");
        drop(input);
        std::fs::remove_file(&path).unwrap();
        assert!((read.duration.unwrap() - 0.5).abs() < 1e-6, "{made:?}");
        let audio = read.audio(0).unwrap();
        assert_eq!(audio.codec, crate::AudioCodec::Pcm);
        assert_eq!(
            (audio.channels, audio.sample_rate),
            (made.channels, made.rate)
        );
        assert_eq!(audio.deep, made.bits > 16, "{made:?}");
    }
}
