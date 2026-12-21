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
        [Format::ALAC, Format::PCM]
    );
    assert_eq!(Format::for_codecs(&[1]), [Format::ALAC]);
    assert_eq!(Format::for_codecs(&[0]), [Format::PCM]);
    assert_eq!(Format::for_codecs(&[]), [Format::PCM], "it lists none");
}

#[test]
fn a_speaker_that_takes_neither_gets_nothing() {
    assert_eq!(Format::for_codecs(&[2, 3]), []);
    assert_eq!(Format::for_codecs(&[9]), []);
}

/// Each has a bit of its own, 2 to 18, as `audioFormat` names them.
#[test]
fn each_is_named_as_airplay_names_it() {
    let mut bits: Vec<u64> = Format::ALL.iter().map(|f| f.audio_format()).collect();
    bits.sort_unstable();
    let expected: Vec<u64> = (2..=18).map(|bit| 1 << bit).collect();
    assert_eq!(bits, expected);
    let pcm_48_24 = Format::ALL[0];
    assert_eq!(
        (pcm_48_24.rate(), pcm_48_24.bits(), pcm_48_24.channels()),
        (48_000, 24, 2)
    );
    assert_eq!(
        (pcm_48_24.audio_format(), pcm_48_24.compression_type()),
        (0x20000, 1)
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
    for format in [Format::PCM, Format::ALAC] {
        assert_eq!(
            Format::from_compression_type(format.compression_type()),
            Some(format)
        );
        let rtpmap = format!("96 {}", format.rtpmap().unwrap());
        assert_eq!(Format::from_rtpmap(&rtpmap), Some(format));
    }
    assert_eq!(pcm_48_24.rtpmap(), None, "AirPlay 1 takes it not");
    assert_eq!(Format::from_audio_format(1 << 22), None, "AAC");
    assert_eq!(Format::from_audio_format(0x20800), None, "two at once");
    assert_eq!(Format::from_compression_type(4), None);
    assert_eq!(Format::from_rtpmap("96 mpeg4-generic/44100/2"), None);
    assert_eq!(Format::from_rtpmap("96"), None);
}

#[test]
fn each_is_said_and_kept_by_a_name_of_its_own() {
    assert_eq!(Format::ALL[0].to_string(), "PCM, 24-bit stereo at 48 kHz");
    assert_eq!(Format::ALAC.to_string(), "ALAC, 16-bit stereo at 44.1 kHz");
    assert_eq!(Format::ALL[0].name(), "PCM/48000/24/2");
    for format in Format::ALL {
        assert_eq!(Format::named(&format.name()), Some(format));
    }
    assert_eq!(Format::named("PCM/96000/24/2"), None);
    assert_eq!(Format::named(""), None);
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
/// `audioFormats`, AAC and AAC-ELD among them, which Plays doesn't send.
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
    assert_eq!(Format::listed_in(&apple_tv), Some(Format::ALL.to_vec()));

    let both_kinds = info(vec![(
        "audioFormats",
        Value::Array(vec![
            Value::Dictionary(info(vec![("audioInputFormats", int(0x800))])),
            Value::Dictionary(info(vec![("audioInputFormats", int(0x8000))])),
        ]),
    )]);
    assert_eq!(
        Format::listed_in(&both_kinds),
        Some(vec![Format::ALL[2], Format::PCM]),
        "48 kHz before 44.1"
    );
}

#[test]
fn a_speaker_that_lists_nothing_plays_takes_says_none_or_nothing() {
    assert_eq!(Format::listed_in(&Dictionary::new()), None);
    let aac_only = info(vec![(
        "supportedFormats",
        Value::Dictionary(info(vec![("audioStream", int(1 << 22))])),
    )]);
    assert_eq!(Format::listed_in(&aac_only), Some(Vec::new()));
    let garbled = info(vec![
        ("supportedFormats", Value::String("ALAC".into())),
        ("audioFormats", Value::Array(vec![Value::Boolean(true)])),
    ]);
    assert_eq!(Format::listed_in(&garbled), Some(Vec::new()));
}

#[test]
fn samples_come_back_from_every_stereo_format() {
    let sound = sound(352);
    for format in Format::ALL.into_iter().filter(|f| f.channels() == 2) {
        assert_eq!(
            format.decode(&format.encode(&sound)),
            Some(sound.clone()),
            "{format}"
        );
    }
    let pcm = Format::PCM.encode(&sound);
    assert_eq!(Format::ALAC.decode(&pcm), None);
}

/// Mono is its two channels mixed, at its depth.
#[test]
fn a_mono_format_gets_the_channels_mixed() {
    let mono = Format::named("PCM/44100/16/1").unwrap();
    let packet = mono.encode(&[0.5, 0.25, -1.0, 1.0]);
    assert_eq!(packet.len(), 2 * 2, "a sample a frame");
    assert_eq!(mono.decode(&packet), Some(vec![0.375, 0.0]));
}

/// Three bytes a sample, the highest first, as L24 has them; finer than
/// 16 bits, which round the finest away.
#[test]
fn twenty_four_bits_go_big_endian_and_keep_what_sixteen_round_away() {
    let pcm_48_24 = Format::ALL[0];
    let finest = 1.0 / 8_388_608.0;
    let packet = pcm_48_24.encode(&[0.5, -finest]);
    assert_eq!(packet, [0x40, 0, 0, 0xff, 0xff, 0xff]);
    assert_eq!(pcm_48_24.decode(&packet), Some(vec![0.5, -finest]));
    assert_eq!(Format::PCM.encode(&[0.5, -finest]), [0x40, 0, 0, 0]);
}

#[test]
fn louder_than_full_goes_at_full() {
    let pcm_48_24 = Format::ALL[0];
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
}
