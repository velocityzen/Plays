use plist::{Dictionary, Value};

use super::*;

/// A dictionary of `pairs`, as a speaker's `GET /info` has them.
fn info(pairs: Vec<(&str, Value)>) -> Dictionary {
    pairs
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

fn int(n: u64) -> Value {
    Value::Integer(n.into())
}

/// An SDP whose `rtpmap` and `fmtp` are these.
fn sdp((rtpmap, fmtp): (&str, &str)) -> String {
    format!("v=0\r\nm=audio 0 RTP/AVP 96\r\na=rtpmap:96 {rtpmap}\r\na=fmtp:96 {fmtp}\r\n")
}

/// A frame of each 16-bit sample, which every format carries as it is.
fn sound(frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| {
            let sample = (i * 37 % 5000) as f32 - 2500.0;
            [sample / 32_768.0, -sample / 32_768.0]
        })
        .collect()
}

#[test]
fn a_speaker_that_takes_alac_gets_it_first_and_one_that_takes_pcm_gets_that() {
    assert_eq!(
        Format::for_codecs(&[0, 1, 2, 3]),
        [Format::ALAC, Format::PCM, Format::AAC_LC, Format::AAC_ELD]
    );
    assert_eq!(Format::for_codecs(&[1]), [Format::ALAC]);
    assert_eq!(Format::for_codecs(&[0]), [Format::PCM]);
    assert_eq!(Format::for_codecs(&[2]), [Format::AAC_LC]);
    assert_eq!(Format::for_codecs(&[3]), [Format::AAC_ELD]);
    assert_eq!(Format::for_codecs(&[]), [Format::PCM], "it lists none");
}

#[test]
fn a_speaker_that_takes_none_plays_sends_gets_nothing() {
    assert_eq!(Format::for_codecs(&[4]), [], "Opus");
    assert_eq!(Format::for_codecs(&[9]), []);
}

/// Each has a bit of its own, as `audioFormat` names them: 2 to 21 the
/// lossless ones, 22 and 23 AAC-LC, 24 to 27, 31 and 32 AAC-ELD.
#[test]
fn each_is_named_as_airplay_names_it() {
    let mut bits: Vec<u64> = Format::ALL.iter().map(|f| f.audio_format()).collect();
    bits.sort_unstable();
    let expected: Vec<u64> = (2..=27).chain([31, 32]).map(|bit| 1 << bit).collect();
    assert_eq!(bits, expected);
    for (name, bit) in [
        ("ALAC/48000/24/2", 0x20_0000),
        ("ALAC/48000/16/2", 0x10_0000),
        ("ALAC/44100/24/2", 0x8_0000),
        ("PCM/48000/24/2", 0x2_0000),
    ] {
        let format = Format::from_name(name).unwrap();
        assert_eq!(format.audio_format(), bit, "{name}");
    }
    let best = Format::ALL[0];
    assert_eq!(
        (best.codec(), best.rate(), best.bits, best.channels()),
        (Codec::Alac, 48_000, 24, 2)
    );
    assert_eq!(
        (best.audio_format(), best.compression_type()),
        (0x20_0000, 2)
    );
    assert_eq!(
        (Format::PCM.compression_type(), Format::PCM.audio_format()),
        (1, 0x800)
    );
    assert_eq!(
        (Format::ALAC.compression_type(), Format::ALAC.audio_format()),
        (2, 0x40000)
    );
    for format in Format::ALL {
        assert_eq!(
            Format::from_audio_format(format.audio_format()),
            Some(format)
        );
    }
    assert_eq!(
        (
            Format::AAC_ELD.compression_type(),
            Format::AAC_ELD.audio_format()
        ),
        (8, 1 << 24)
    );
    assert_eq!(
        (
            Format::AAC_LC.compression_type(),
            Format::AAC_LC.audio_format()
        ),
        (4, 1 << 22)
    );
    for format in [Format::PCM, Format::ALAC, Format::AAC_LC, Format::AAC_ELD] {
        assert_eq!(
            Format::from_compression_type(format.compression_type()),
            Some(format)
        );
        assert_eq!(Format::from_sdp(&sdp(format.sdp().unwrap())), Some(format));
    }
    assert_eq!(best.sdp(), None, "AirPlay 1 takes it not");
    assert_eq!(Format::from_name("AAC-ELD/48000/16/2").unwrap().sdp(), None);
    assert_eq!(Format::from_audio_format(1 << 28), None, "Opus");
    assert_eq!(Format::from_audio_format(0x20800), None, "two at once");
    assert_eq!(Format::from_compression_type(32), None);
    let hbr = (
        "mpeg4-generic/44100/2",
        "mode=AAC-hbr; constantDuration=1024",
    );
    assert_eq!(
        Format::from_sdp(&sdp(hbr)),
        Some(Format::AAC_LC),
        "AAC-LC by RFC 3640"
    );
    let ld = (
        "mpeg4-generic/44100/2",
        "mode=AAC-eld; constantDuration=512",
    );
    assert_eq!(Format::from_sdp(&sdp(ld)), None, "AAC-ELD in frames of 512");
    assert_eq!(Format::from_sdp("a=rtpmap:96\r\n"), None);
    assert_eq!(Format::from_sdp(""), None);
}

/// AirPlay 1 is told ALAC's parameters for PCM too, as iTunes tells it;
/// AAC-ELD, its mode and its frames.
#[test]
fn airplay_1_is_told_each_format_as_itunes_tells_it() {
    let alac = "352 0 16 40 10 14 2 255 0 0 44100";
    assert_eq!(Format::PCM.sdp(), Some(("L16/44100/2", alac)));
    assert_eq!(Format::ALAC.sdp(), Some(("AppleLossless", alac)));
    assert_eq!(Format::AAC_LC.sdp(), Some(("mpeg4-generic/44100/2", "")));
    assert_eq!(
        Format::AAC_ELD.sdp(),
        Some((
            "mpeg4-generic/44100/2",
            "mode=AAC-eld; constantDuration=480"
        ))
    );
}

/// Each lossless packet is 352 frames, as ALAC's; AAC-LC's 1024,
/// AAC-ELD's 480.
#[test]
fn each_format_goes_in_packets_of_its_own_frames() {
    for format in Format::ALL {
        let frames = match format.codec() {
            Codec::Pcm | Codec::Alac => 352,
            Codec::AacLc => 1024,
            Codec::AacEld => 480,
        };
        assert_eq!(format.frames(), frames, "{format}");
        assert_eq!(format.coded_here(), frames == 352, "{format}");
    }
}

/// What a receiver decodes AAC by, without being sent it: AAC-LC's plain
/// config; AAC-ELD's, UxPlay's fixed one for 44.1 kHz stereo; and each
/// other rate and channels.
#[test]
fn aac_says_the_config_receivers_decode_it_by() {
    let configs: Vec<(String, Option<Vec<u8>>)> = Format::ALL
        .into_iter()
        .filter(|format| !format.coded_here())
        .map(|format| (format.name(), format.audio_specific_config()))
        .collect();
    let expected = [
        ("AAC-LC/48000/16/2", vec![0x11, 0x90]),
        ("AAC-LC/44100/16/2", vec![0x12, 0x10]),
        ("AAC-ELD/48000/16/2", vec![0xf8, 0xe6, 0x50, 0]),
        ("AAC-ELD/44100/16/2", vec![0xf8, 0xe8, 0x50, 0]),
        ("AAC-ELD/48000/16/1", vec![0xf8, 0xe6, 0x30, 0]),
        ("AAC-ELD/44100/16/1", vec![0xf8, 0xe8, 0x30, 0]),
        ("AAC-ELD/24000/16/1", vec![0xf8, 0xec, 0x30, 0]),
        ("AAC-ELD/16000/16/1", vec![0xf8, 0xf0, 0x30, 0]),
    ]
    .map(|(name, config)| (name.to_owned(), Some(config)));
    assert_eq!(configs, expected);
    assert_eq!(Format::PCM.audio_specific_config(), None);
    assert_eq!(Format::ALAC.audio_specific_config(), None);
}

#[test]
fn each_is_said_and_kept_by_a_name_of_its_own() {
    assert_eq!(Format::ALL[0].to_string(), "ALAC, 24-bit stereo at 48 kHz");
    assert_eq!(Format::ALL[1].to_string(), "PCM, 24-bit stereo at 48 kHz");
    assert_eq!(Format::ALAC.to_string(), "ALAC, 16-bit stereo at 44.1 kHz");
    assert_eq!(Format::AAC_ELD.to_string(), "AAC-ELD, stereo at 44.1 kHz");
    assert_eq!(Format::AAC_ELD.name(), "AAC-ELD/44100/16/2");
    assert_eq!(Format::AAC_LC.to_string(), "AAC-LC, stereo at 44.1 kHz");
    assert_eq!(Format::AAC_LC.name(), "AAC-LC/44100/16/2");
    assert_eq!(Format::ALL[0].name(), "ALAC/48000/24/2");
    for format in Format::ALL {
        assert_eq!(Format::from_name(&format.name()), Some(format));
    }
    assert_eq!(Format::from_name("PCM/96000/24/2"), None);
    assert_eq!(Format::from_name(""), None);
}

/// Down from the best, each once, ALAC right above PCM of its own.
#[test]
fn each_steps_down_to_the_next_till_the_last() {
    let mut format = Format::ALL[0];
    let mut seen = vec![format];
    while let Some(below) = format.below() {
        seen.push(below);
        format = below;
    }
    assert_eq!(seen, Format::ALL);
    assert_eq!(Format::ALAC.below(), Some(Format::PCM));
}

/// Shairport Sync lists ALAC alone for realtime sound, in
/// `supportedFormats`; an Apple TV lists bits 2 to 25 for each of its
/// `audioFormats`, AAC-LC among them, which Plays doesn't send, and
/// AAC-ELD in stereo.
#[test]
fn a_speaker_lists_its_formats_either_way_and_only_those_plays_sends_count() {
    let shairport = info(vec![(
        "supportedFormats",
        Value::Dictionary(info(vec![
            ("audioStream", int(0x40000)),
            ("bufferStream", int(0x012c_0000)),
        ])),
    )]);
    assert_eq!(Format::listed_in(&shairport), Some(vec![Format::ALAC]));
    let deep = Format::from_name("ALAC/48000/24/2").unwrap();
    assert_eq!(
        Format::buffered_in(&shairport),
        Some(vec![deep, Format::ALAC]),
        "but those no buffered packet names"
    );

    let apple_tv = info(vec![(
        "audioFormats",
        Value::Array(
            [100, 101]
                .into_iter()
                .map(|kind| {
                    Value::Dictionary(info(vec![
                        ("type", int(kind)),
                        ("audioInputFormats", int(0x3ff_fffc)),
                        ("audioOutputFormats", int(0x3ff_fffc)),
                    ]))
                })
                .collect(),
        ),
    )]);
    let to_25: Vec<Format> = Format::ALL
        .into_iter()
        .filter(|format| format.audio_format() <= 1 << 25)
        .collect();
    assert_eq!(to_25.len(), Format::ALL.len() - 4, "but mono AAC-ELD");
    assert_eq!(Format::listed_in(&apple_tv), Some(to_25));

    let both_kinds = info(vec![(
        "audioFormats",
        Value::Array(vec![
            Value::Dictionary(info(vec![("audioInputFormats", int(0x800))])),
            Value::Dictionary(info(vec![("audioInputFormats", int(0x8000))])),
        ]),
    )]);
    assert_eq!(
        Format::listed_in(&both_kinds),
        Some(vec![
            Format::from_name("PCM/48000/16/2").unwrap(),
            Format::PCM
        ]),
        "48 kHz before 44.1"
    );
}

#[test]
fn a_speaker_that_lists_nothing_plays_takes_says_none_or_nothing() {
    assert_eq!(Format::listed_in(&Dictionary::new()), None);
    let opus_only = info(vec![(
        "supportedFormats",
        Value::Dictionary(info(vec![("audioStream", int(1 << 28))])),
    )]);
    assert_eq!(Format::listed_in(&opus_only), Some(Vec::new()));
    let garbled = info(vec![
        ("supportedFormats", Value::String("ALAC".into())),
        ("audioFormats", Value::Array(vec![Value::Boolean(true)])),
    ]);
    assert_eq!(Format::listed_in(&garbled), Some(Vec::new()));
}

#[test]
fn samples_come_back_from_every_stereo_format() {
    let sound = sound(352);
    let stereo = Format::ALL
        .into_iter()
        .filter(|f| f.channels() == 2 && f.coded_here());
    for format in stereo {
        assert_eq!(
            format.decode(&format.encode(&sound)),
            Some(sound.clone()),
            "{format}"
        );
    }
    let pcm = Format::PCM.encode(&sound);
    assert_eq!(Format::ALAC.decode(&pcm), None);
}

/// Mono is its two channels mixed, at its depth; stereo, as it is.
#[test]
fn a_mono_format_gets_the_channels_mixed() {
    let mono = Format::from_name("PCM/44100/16/1").unwrap();
    let channelled = mono.channelled(&[0.5, 0.25, -1.0, 1.0]);
    assert_eq!(*channelled, [0.375, 0.0]);
    let packet = mono.encode(&channelled);
    assert_eq!(packet.len(), 2 * 2, "a sample a frame");
    assert_eq!(mono.decode(&packet), Some(vec![0.375, 0.0]));
    let eld = Format::from_name("AAC-ELD/48000/16/1").unwrap();
    assert_eq!(*eld.channelled(&[0.5, 0.25]), [0.375]);
    assert_eq!(*Format::AAC_ELD.channelled(&[0.5, 0.25]), [0.5, 0.25]);
}

/// AAC-ELD isn't coded here: no bytes of its own, and a receiver keeps
/// its frames as they came.
#[test]
fn aac_is_coded_elsewhere_and_kept_as_it_came() {
    for aac in [Format::AAC_LC, Format::AAC_ELD] {
        assert_eq!(aac.encode(&sound(aac.frames())), []);
        assert_eq!(aac.decode(&[1, 2, 3]), Some(Vec::new()));
    }
}

/// Three bytes a sample, the highest first, as L24 has them; finer than
/// 16 bits, which round the finest away.
#[test]
fn twenty_four_bits_go_big_endian_and_keep_what_sixteen_round_away() {
    let pcm_48_24 = Format::from_name("PCM/48000/24/2").unwrap();
    let finest = 1.0 / 8_388_608.0;
    let packet = pcm_48_24.encode(&[0.5, -finest]);
    assert_eq!(packet, [0x40, 0, 0, 0xff, 0xff, 0xff]);
    assert_eq!(pcm_48_24.decode(&packet), Some(vec![0.5, -finest]));
    assert_eq!(Format::PCM.encode(&[0.5, -finest]), [0x40, 0, 0, 0]);
    let alac_48_24 = Format::from_name("ALAC/48000/24/2").unwrap();
    let frame = alac_48_24.encode(&[0.5, -finest]);
    assert_eq!(alac_48_24.decode(&frame), Some(vec![0.5, -finest]));
}

#[test]
fn louder_than_full_goes_at_full() {
    let pcm_48_24 = Format::from_name("PCM/48000/24/2").unwrap();
    assert_eq!(
        pcm_48_24.encode(&[2.0, -2.0]),
        [0x7f, 0xff, 0xff, 0x80, 0, 0]
    );
    assert_eq!(Format::PCM.encode(&[2.0, -2.0]), [0x7f, 0xff, 0x80, 0]);
    let alac = Format::ALAC.encode(&[2.0, -2.0]);
    assert_eq!(
        Format::ALAC.decode(&alac),
        Some(vec![32_767.0 / 32_768.0, -1.0])
    );
    let alac_48_24 = Format::from_name("ALAC/48000/24/2").unwrap();
    let alac = alac_48_24.encode(&[2.0, -2.0]);
    assert_eq!(
        alac_48_24.decode(&alac),
        Some(vec![8_388_607.0 / 8_388_608.0, -1.0])
    );
}

/// Every format, buffered and in realtime: the best first.
fn every_sound() -> Vec<Sound> {
    Format::ALL
        .into_iter()
        .flat_map(|format| [Sound::buffered(format), Sound::realtime(format)])
        .collect()
}

/// A sound is kept by its format's name, with `/buffered` after a
/// buffered one's, and read back; a realtime one's name is its format's.
#[test]
fn a_sound_is_kept_by_name_and_read_back() {
    for sound in every_sound() {
        assert_eq!(Sound::from_name(&sound.name()), Some(sound), "{sound}");
    }
    assert_eq!(Sound::realtime(Format::ALAC).name(), "ALAC/44100/16/2");
    assert_eq!(
        Sound::from_name("ALAC/44100/16/2/buffered"),
        Some(Sound::buffered(Format::ALAC))
    );
    for name in [
        "",
        "/buffered",
        "ALAC/44100/16/2/buffered/buffered",
        "ALAC/buffered",
    ] {
        assert_eq!(Sound::from_name(name), None, "{name:?}");
    }
}

/// Down from a buffered format is the same in realtime; down from that,
/// the next format buffered; down from the last, nothing.
#[test]
fn a_sound_steps_down_from_buffered_to_realtime_then_to_the_next_format() {
    let every = every_sound();
    for pair in every.windows(2) {
        assert_eq!(pair[0].below(), Some(pair[1]), "{}", pair[0]);
        assert!(pair[0].rank() < pair[1].rank(), "{}", pair[0]);
    }
    assert_eq!(every.last().unwrap().below(), None);
    assert_eq!(every[0].rank(), Some(0));
    assert_eq!(
        Sound::buffered(Format::PCM).to_string(),
        "PCM, 16-bit stereo at 44.1 kHz, buffered"
    );
    assert_eq!(
        Sound::realtime(Format::PCM).to_string(),
        Format::PCM.to_string()
    );
}

/// The formats a speaker takes buffered are its `bufferStream`'s that a
/// buffered packet can name, which it may not say.
#[test]
fn the_formats_taken_buffered_are_those_of_buffer_stream() {
    let mut supported = Dictionary::new();
    supported.insert(
        "audioStream".into(),
        Value::Integer(Format::PCM.audio_format().into()),
    );
    let mut info = Dictionary::new();
    info.insert(
        "supportedFormats".into(),
        Value::Dictionary(supported.clone()),
    );
    assert_eq!(Format::buffered_in(&info), None);
    let both = Format::ALAC.audio_format() | Format::AAC_LC.audio_format();
    let pcm = Format::PCM.audio_format();
    supported.insert("bufferStream".into(), Value::Integer((both | pcm).into()));
    info.insert("supportedFormats".into(), Value::Dictionary(supported));
    assert_eq!(
        Format::buffered_in(&info),
        Some(vec![Format::ALAC, Format::AAC_LC])
    );
    assert_eq!(Format::buffered_in(&Dictionary::new()), None);
}

/// Each format a buffered packet names, by the SSRC Apple's senders give
/// it, and back; the rest are named by none.
#[test]
fn buffered_packets_name_their_formats_by_their_ssrc() {
    let named: Vec<(String, u32)> = Format::ALL
        .into_iter()
        .filter_map(|format| Some((format.name(), format.buffered_ssrc()?)))
        .collect();
    let expected = [
        ("ALAC/48000/24/2", 0x1500_0000),
        ("ALAC/44100/16/2", 0x1200_0000),
        ("AAC-LC/48000/16/2", 0x1700_0000),
        ("AAC-LC/44100/16/2", 0x1600_0000),
    ]
    .map(|(name, ssrc)| (name.to_owned(), ssrc));
    assert_eq!(named, expected);
    for (name, ssrc) in expected {
        assert_eq!(Format::from_buffered_ssrc(ssrc), Format::from_name(&name));
    }
    assert_eq!(Format::PCM.buffered_ssrc(), None);
    assert_eq!(Format::from_buffered_ssrc(0), None);
    assert_eq!(Format::from_buffered_ssrc(0x1200_0001), None);
}
