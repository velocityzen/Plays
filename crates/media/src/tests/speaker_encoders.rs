use airplay::{Codec, Format};

use super::*;

/// Every format of `codec` there is.
pub(super) fn every(codec: Codec) -> impl Iterator<Item = Format> {
    Format::ALL
        .into_iter()
        .filter(move |format| format.codec() == codec)
}

/// `silent` frames of silence, then `frames` of a 1 kHz tone at half of
/// full, its right channel half its left; in `format`'s channels.
pub(super) fn tone_after(format: Format, silent: usize, frames: usize) -> Vec<f32> {
    let rate = format.rate() as f32;
    (0..silent + frames)
        .flat_map(|i| {
            let left = if i < silent {
                0.0
            } else {
                0.5 * (std::f32::consts::TAU * 1000.0 * (i - silent) as f32 / rate).sin()
            };
            if format.channels() == 1 {
                vec![left]
            } else {
                vec![left, left / 2.0]
            }
        })
        .collect()
}

/// AAC packets as FFmpeg's own decoder takes them back, as a receiver
/// does: given the config receivers decode by, not the encoder's.
/// Interleaved, from -1 to 1.
pub(super) fn decoded_by_ffmpeg(format: Format, packets: &[Vec<u8>]) -> Vec<f32> {
    use ffmpeg_next::{codec, decoder};
    ffmpeg_next::init().unwrap();
    let aac = decoder::find(codec::Id::AAC).expect("FFmpeg's AAC decoder");
    let parameters = codec::Parameters::from(codec::Context::new_with_codec(aac).decoder());
    let config = format.audio_specific_config().unwrap();
    let mut parameters = ffmpeg_safe::with_extradata(&parameters, &config).unwrap();
    // SAFETY: the parameters are this test's own, and their rate and
    // layout plain fields, as a receiver sets them from the stream's SETUP.
    unsafe {
        let raw = parameters.as_mut_ptr();
        (*raw).sample_rate = format.rate() as i32;
        ffmpeg_next::ffi::av_channel_layout_default(
            &mut (*raw).ch_layout,
            i32::from(format.channels()),
        );
    }
    let mut decoder = codec::Context::from_parameters(parameters)
        .unwrap()
        .decoder()
        .audio()
        .unwrap();
    let mut samples = Vec::new();
    let mut decoded = frame::Audio::empty();
    for bytes in packets {
        decoder.send_packet(&Packet::copy(bytes)).unwrap();
        while decoder.receive_frame(&mut decoded).is_ok() {
            assert_eq!(decoded.format(), Sample::F32(sample::Type::Planar));
            assert_eq!(decoded.samples(), format.frames(), "a packet's frames");
            let channels = usize::from(format.channels());
            let planes: Vec<Vec<f32>> = (0..channels)
                .map(|index| {
                    decoded.data(index)[..decoded.samples() * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|bytes| f32::from_ne_bytes(*bytes))
                        .collect()
                })
                .collect();
            for frame in 0..decoded.samples() {
                samples.extend(planes.iter().map(|plane| plane[frame]));
            }
        }
    }
    samples
}

/// The first frame whose left channel is at least `level`.
fn onset(samples: &[f32], channels: usize, level: f32) -> Option<usize> {
    samples
        .iter()
        .step_by(channels)
        .position(|sample| sample.abs() >= level)
}

/// The left channel's loudness, from `frame` on.
fn loudness(samples: &[f32], channels: usize, frame: usize) -> f32 {
    let left: Vec<f32> = samples
        .iter()
        .step_by(channels)
        .skip(frame)
        .copied()
        .collect();
    (left.iter().map(|sample| sample * sample).sum::<f32>() / left.len() as f32).sqrt()
}

/// What `encoder` codes of a tone in `format`, a packet at a time, comes
/// back from FFmpeg's decoder, given only the config receivers decode by:
/// as loud, its channels as they were, and heard as late as the encoder
/// says. Its packets.
pub(super) fn comes_back_as_loud_and_as_late_as_said(
    format: Format,
    encoder: &mut dyn Encoder,
) -> Vec<Vec<u8>> {
    let (channels, frames) = (usize::from(format.channels()), format.frames());
    let silent = 4 * frames;
    let tone = tone_after(format, silent, 30 * frames);
    let packets: Vec<Vec<u8>> = tone
        .chunks(frames * channels)
        .map(|packet| encoder.encode(packet).unwrap())
        .collect();
    assert!(packets.iter().all(|packet| !packet.is_empty()), "{format}");
    let decoded = decoded_by_ffmpeg(format, &packets);
    assert_eq!(decoded.len(), tone.len(), "{format}");

    let delay = encoder.delay() as usize;
    let heard = onset(&decoded, channels, 0.25).expect("the tone");
    let played = onset(&tone, channels, 0.25).unwrap();
    assert!(
        heard.abs_diff(played + delay) <= 48,
        "{format}: heard at {heard}, played at {played}, {delay} late"
    );
    let steady = silent + delay + 5 * frames;
    let (loud, was) = (
        loudness(&decoded, channels, steady),
        loudness(&tone, channels, silent),
    );
    assert!((loud / was - 1.0).abs() < 0.1, "{format}: {loud} of {was}");
    if channels == 2 {
        let right = loudness(&decoded[1..], 2, steady);
        assert!(
            (right / loud - 0.5).abs() < 0.05,
            "{format}: {right} of {loud}"
        );
    }
    packets
}

/// The airplay crate codes the lossless formats itself.
#[test]
fn nothing_here_codes_what_the_airplay_crate_codes() {
    for format in [Format::ALL[0], Format::ALAC, Format::PCM] {
        assert!(encoder(format).is_none(), "{format}");
    }
}

/// Each AAC-LC format is coded, a packet at a time, on macOS and Linux.
#[test]
fn aac_lc_is_coded_everywhere() {
    for format in every(Codec::AacLc) {
        let mut encoder = encoder(format).expect("an encoder");
        let packet = vec![0.0; format.frames() * usize::from(format.channels())];
        assert!(encoder.encode(&packet).is_ok(), "{format}");
    }
}

/// macOS codes each AAC-ELD format, a packet at a time; Linux none.
#[test]
fn aac_eld_is_coded_on_macos_alone() {
    for format in every(Codec::AacEld) {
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

/// FFmpeg's encoder codes each AAC-LC format as receivers decode it, held
/// back its frame of silence and its own.
#[test]
fn ffmpeg_codes_aac_lc_back_as_loud_and_as_late_as_said() {
    for format in every(Codec::AacLc) {
        let mut encoder = Ffmpeg::new(format).expect("FFmpeg codes it");
        assert_eq!(encoder.delay(), 2048, "{format}");
        comes_back_as_loud_and_as_late_as_said(format, &mut encoder);
    }
}

/// FFmpeg's AAC-LC encoder makes no AAC-ELD, as its packets aren't 480,
/// and nothing of the formats the airplay crate codes.
#[test]
fn ffmpeg_makes_nothing_but_aac_lc() {
    for format in [Format::AAC_ELD, Format::ALAC, Format::PCM] {
        assert!(Ffmpeg::new(format).is_none(), "{format}");
    }
}

/// A packet short of its frames, or past them, isn't coded, and the
/// encoder goes on after.
#[test]
fn a_packet_not_of_its_frames_is_not_coded() {
    let mut coders: Vec<(Format, Box<dyn Encoder>)> = vec![(
        Format::AAC_LC,
        Box::new(Ffmpeg::new(Format::AAC_LC).unwrap()),
    )];
    if cfg!(target_os = "macos") {
        for format in [Format::AAC_LC, Format::AAC_ELD] {
            coders.push((format, encoder(format).unwrap()));
        }
    }
    for (format, mut encoder) in coders {
        let packet = format.frames() * 2;
        for samples in [0, packet - 2, packet + 2, packet * 2] {
            let coded = encoder.encode(&vec![0.0; samples]);
            assert!(
                coded
                    .as_ref()
                    .is_err_and(|why| why.contains(&packet.to_string())),
                "{format}: {coded:?}"
            );
        }
        assert!(encoder.encode(&vec![0.0; packet]).is_ok(), "{format}");
    }
}
