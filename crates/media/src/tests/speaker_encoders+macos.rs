use airplay::Codec;

use super::*;

/// Every AAC-ELD format there is.
fn eld() -> impl Iterator<Item = Format> {
    Format::ALL
        .into_iter()
        .filter(|format| format.codec() == Codec::AacEld)
}

/// `silent` frames of silence, then `frames` of a 1 kHz tone at half of
/// full, its right channel half its left; in `format`'s channels.
fn tone_after(format: Format, silent: usize, frames: usize) -> Vec<f32> {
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

/// AAC-ELD packets as FFmpeg's own decoder takes them back, as a receiver
/// does: given the config receivers decode by, not the encoder's.
/// Interleaved, from -1 to 1.
fn decoded_by_ffmpeg(format: Format, packets: &[Vec<u8>]) -> Vec<f32> {
    use ffmpeg_next::format::{Sample, sample};
    use ffmpeg_next::{Packet, codec, decoder, frame};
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
            assert_eq!(decoded.samples(), 480, "480 frames a packet");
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

/// Each AAC-ELD format is coded by the config receivers decode it by, in
/// packets of 480 that FFmpeg's decoder takes back to the tone: as loud,
/// its channels as they were, and heard as late as the encoder says. But
/// at 16 kHz, which FFmpeg's decoder has no bands for: its config alone
/// is checked, as `AudioToolbox::new` checks every one's.
#[test]
fn each_aac_eld_format_comes_back_as_loud_and_as_late_as_said() {
    let sixteen = Format::named("AAC-ELD/16000/16/1").unwrap();
    assert!(AudioToolbox::new(sixteen).is_some());
    for format in eld().filter(|format| *format != sixteen) {
        let mut encoder = AudioToolbox::new(format).expect("AudioToolbox codes it");
        assert_eq!(
            encoder.config().as_deref(),
            format.audio_specific_config().as_ref().map(|c| &c[..]),
            "{format}"
        );
        let channels = usize::from(format.channels());
        let silent = 4 * 480;
        let tone = tone_after(format, silent, 60 * 480);
        let packets: Vec<Vec<u8>> = tone
            .chunks(480 * channels)
            .map(|packet| encoder.encode(packet).unwrap())
            .collect();
        assert!(
            packets
                .iter()
                .all(|packet| !packet.is_empty() && packet.len() <= encoder.largest as usize),
            "{format}"
        );
        let decoded = decoded_by_ffmpeg(format, &packets);
        assert_eq!(decoded.len(), tone.len(), "{format}");

        let delay = encoder.delay() as usize;
        let heard = onset(&decoded, channels, 0.25).expect("the tone");
        let played = onset(&tone, channels, 0.25).unwrap();
        assert!(
            heard.abs_diff(played + delay) <= 48,
            "{format}: heard at {heard}, played at {played}, {delay} late"
        );
        let steady = silent + delay + 10 * 480;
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
