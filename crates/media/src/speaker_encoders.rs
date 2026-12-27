//! Encoders for the AirPlay audio formats that the `airplay` crate cannot
//! encode itself.
//!
//! AAC-LC uses AudioToolbox on macOS, and the encoder of FFmpeg otherwise.
//! AAC-ELD is a version of AAC with a short delay, and only AudioToolbox
//! encodes it. FFmpeg has no AAC-ELD encoder with an LGPL license, so other
//! systems send another format to such speakers.

use airplay::{Codec, Encoder, Format};
use ffmpeg_next::codec::{self, Flags};
use ffmpeg_next::format::{Sample, sample};
use ffmpeg_next::util::channel_layout::ChannelLayout;
use ffmpeg_next::{Packet, Rational, encoder, frame};

#[cfg(target_os = "macos")]
#[path = "speaker_encoders+macos.rs"]
mod macos;

/// The bit rate FFmpeg codes AAC-LC at, each channel's: as AudioToolbox's
/// highest for stereo.
const FFMPEG_BITS_A_CHANNEL: usize = 160_000;

/// Returns an encoder for `format`, or `None` if this module cannot encode it
/// on this system.
pub fn encoder(format: Format) -> Option<Box<dyn Encoder>> {
    match format.codec() {
        Codec::AacLc => {
            #[cfg(target_os = "macos")]
            if let Some(encoder) = macos::AudioToolbox::new(format) {
                return Some(Box::new(encoder));
            }
            Ffmpeg::new(format).map(|encoder| Box::new(encoder) as Box<dyn Encoder>)
        }
        #[cfg(target_os = "macos")]
        Codec::AacEld => {
            macos::AudioToolbox::new(format).map(|encoder| Box::new(encoder) as Box<dyn Encoder>)
        }
        _ => None,
    }
}

/// AAC-LC by FFmpeg's own encoder: a raw frame of 1024 a packet, coded by
/// the config receivers decode it by. FFmpeg codes nothing of the first
/// frame it's sent, so it's sent one of silence as it's made: each one
/// after is a packet.
struct Ffmpeg {
    encoder: encoder::Audio,
    format: Format,
    /// The next frame's first sample.
    pts: i64,
    /// Frames it holds back: the silence, and the encoder's own.
    delay: u32,
}

impl Ffmpeg {
    /// One for `format`, if FFmpeg codes it as receivers decode it.
    fn new(format: Format) -> Option<Self> {
        let coded = Self::open(format);
        if let Err(why) = &coded {
            log::info!("airplay: FFmpeg doesn't code {format}: {why}");
        }
        coded.ok()
    }

    fn open(format: Format) -> Result<Self, String> {
        ffmpeg_safe::init().map_err(|err| err.to_string())?;
        let aac = encoder::find_by_name("aac").ok_or("no AAC encoder")?;
        let rate = format.rate() as i32;
        let channels = format.channels();
        let layout = ChannelLayout::default(i32::from(channels));
        let mut context = codec::Context::new_with_codec(aac)
            .encoder()
            .audio()
            .map_err(|err| err.to_string())?;
        context.set_rate(rate);
        context.set_channel_layout(layout);
        context.set_format(Sample::F32(sample::Type::Planar));
        context.set_time_base(Rational::new(1, rate));
        context.set_bit_rate(FFMPEG_BITS_A_CHANNEL * usize::from(channels));
        context.set_flags(Flags::GLOBAL_HEADER);
        let encoder = context.open_as(aac).map_err(|err| err.to_string())?;
        let frames = encoder.frame_size() as usize;
        if frames != format.frames() {
            return Err(format!("packets of {frames}"));
        }
        // The config, and then where SBR is said to be left out, as
        // receivers take it to be.
        let parameters = codec::Parameters::from(&encoder);
        let config = ffmpeg_safe::extradata(&parameters);
        let wanted = format.audio_specific_config().unwrap_or_default();
        if wanted.is_empty() || !config.starts_with(&wanted) {
            return Err(format!("its config is {config:02x?}"));
        }
        // SAFETY: the context is the open encoder's, and its padding a
        // plain field.
        let padding = unsafe { (*encoder.as_ptr()).initial_padding };
        let mut coder = Self {
            encoder,
            format,
            pts: 0,
            delay: frames as u32 + padding.max(0) as u32,
        };
        coder.send(&vec![0.0; frames * usize::from(channels)])?;
        let mut packet = Packet::empty();
        if coder.encoder.receive_packet(&mut packet).is_ok() {
            return Err("a packet of its silence".into());
        }
        Ok(coder)
    }

    /// Send it interleaved `samples`, a frame's worth.
    fn send(&mut self, samples: &[f32]) -> Result<(), String> {
        let channels = usize::from(self.format.channels());
        let frames = samples.len() / channels;
        let layout = ChannelLayout::default(channels as i32);
        let mut frame = frame::Audio::new(Sample::F32(sample::Type::Planar), frames, layout);
        frame.set_rate(self.format.rate());
        frame.set_pts(Some(self.pts));
        for channel in 0..channels {
            let plane = frame.plane_mut::<f32>(channel);
            for (to, from) in plane
                .iter_mut()
                .zip(samples.iter().skip(channel).step_by(channels))
            {
                *to = *from;
            }
        }
        self.pts += frames as i64;
        self.encoder
            .send_frame(&frame)
            .map_err(|err| format!("FFmpeg couldn't code it: {err}"))
    }
}

impl Encoder for Ffmpeg {
    fn encode(&mut self, samples: &[f32]) -> Result<Vec<u8>, String> {
        let wanted = self.format.frames() * usize::from(self.format.channels());
        if samples.len() != wanted {
            return Err(format!(
                "{} samples, not a packet's {wanted}",
                samples.len()
            ));
        }
        self.send(samples)?;
        let mut packet = Packet::empty();
        self.encoder
            .receive_packet(&mut packet)
            .map_err(|err| format!("FFmpeg coded no packet: {err}"))?;
        Ok(packet.data().unwrap_or_default().to_vec())
    }

    fn delay(&self) -> u32 {
        self.delay
    }
}

impl Drop for Ffmpeg {
    /// Drained of the frames it holds, which FFmpeg warns of otherwise.
    fn drop(&mut self) {
        if self.encoder.send_eof().is_ok() {
            let mut packet = Packet::empty();
            while self.encoder.receive_packet(&mut packet).is_ok() {}
        }
    }
}

#[cfg(test)]
#[path = "tests/speaker_encoders.rs"]
mod tests;
