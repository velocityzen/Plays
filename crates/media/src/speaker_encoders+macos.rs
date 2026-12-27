//! AAC encoding with the audio converter of AudioToolbox.
//!
//! Each packet is one raw AAC frame, as AirPlay sends it: 1024 samples for
//! AAC-LC, and 480 for AAC-ELD. The encoder uses the highest bit rate that the
//! converter accepts.
//!
//! AirPlay receivers decode with a fixed configuration. If the converter
//! cannot produce sound for that configuration, there is no encoder. The
//! speaker then gets another encoder or another format.

use std::ffi::c_void;
use std::mem::{MaybeUninit, size_of};
use std::ptr::{self, NonNull};

use airplay::{Codec, Encoder, Format};
use objc2_audio_toolbox::{
    AudioConverterDispose, AudioConverterFillComplexBuffer, AudioConverterGetProperty,
    AudioConverterGetPropertyInfo, AudioConverterNew, AudioConverterPrimeInfo, AudioConverterRef,
    AudioConverterSetProperty, kAudioConverterApplicableEncodeBitRates,
    kAudioConverterCodecQuality, kAudioConverterCompressionMagicCookie,
    kAudioConverterCurrentOutputStreamDescription, kAudioConverterEncodeBitRate,
    kAudioConverterPrimeInfo, kAudioConverterPropertyMaximumOutputPacketSize,
    kAudioConverterQuality_Max,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioStreamBasicDescription, AudioStreamPacketDescription,
    kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked, kAudioFormatLinearPCM, kAudioFormatMPEG4AAC,
    kAudioFormatMPEG4AAC_ELD,
};

/// What the input callback says once it has given the packet: any status
/// but 0 stops the converter till it's called again.
const GIVEN: i32 = i32::from_be_bytes(*b"gvn!");
/// MPEG-4's descriptors in the converter's cookie: the stream's, its
/// decoder's config, and the decoder's own config, the AudioSpecificConfig.
const ES_DESCRIPTOR: u8 = 3;
const DECODER_CONFIG: u8 = 4;
const DECODER_SPECIFIC: u8 = 5;

/// An AAC encoder that uses AudioToolbox.
pub struct AudioToolbox {
    converter: AudioConverterRef,
    format: Format,
    /// Bytes in the largest packet it makes.
    largest: u32,
    /// Frames it holds back.
    delay: u32,
}

// SAFETY: the converter is used by one thread at a time, through `&mut`
// or before it's shared, and AudioToolbox lets a converter move between
// threads.
unsafe impl Send for AudioToolbox {}

/// A packet's samples, for the input callback to give once.
struct Input<'a> {
    samples: &'a [f32],
    channels: u32,
    given: bool,
}

impl AudioToolbox {
    /// Creates an encoder for `format`.
    ///
    /// Returns `None` if the format is not AAC, or if the converter cannot
    /// encode it in the way that receivers decode it.
    pub fn new(format: Format) -> Option<Self> {
        let coded = match format.codec() {
            Codec::AacLc => kAudioFormatMPEG4AAC,
            Codec::AacEld => kAudioFormatMPEG4AAC_ELD,
            Codec::Pcm | Codec::Alac => return None,
        };
        let channels = u32::from(format.channels());
        let bytes = 4 * channels;
        let input = AudioStreamBasicDescription {
            mSampleRate: f64::from(format.rate()),
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
            mBytesPerPacket: bytes,
            mFramesPerPacket: 1,
            mBytesPerFrame: bytes,
            mChannelsPerFrame: channels,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        let output = AudioStreamBasicDescription {
            mSampleRate: f64::from(format.rate()),
            mFormatID: coded,
            mFormatFlags: 0,
            mBytesPerPacket: 0,
            mFramesPerPacket: format.frames() as u32,
            mBytesPerFrame: 0,
            mChannelsPerFrame: channels,
            mBitsPerChannel: 0,
            mReserved: 0,
        };
        let mut converter: AudioConverterRef = ptr::null_mut();
        // SAFETY: each points at a value that outlives the call.
        let status = unsafe {
            AudioConverterNew(
                NonNull::from(&input),
                NonNull::from(&output),
                NonNull::from(&mut converter),
            )
        };
        if status != 0 || converter.is_null() {
            log::info!("airplay: AudioToolbox has no converter to {format}: {status}");
            return None;
        }
        // Disposed of as it drops, from here on.
        let mut encoder = Self {
            converter,
            format,
            largest: 0,
            delay: 0,
        };
        encoder.set(kAudioConverterCodecQuality, kAudioConverterQuality_Max);
        if let Some(best) = encoder.bit_rates().into_iter().reduce(f64::max) {
            encoder.set(kAudioConverterEncodeBitRate, best as u32);
        }
        let made: AudioStreamBasicDescription =
            encoder.get(kAudioConverterCurrentOutputStreamDescription)?;
        if made.mFramesPerPacket as usize != format.frames() {
            log::info!(
                "airplay: AudioToolbox codes {format} in packets of {}, not {}",
                made.mFramesPerPacket,
                format.frames()
            );
            return None;
        }
        let config = encoder.config();
        if config != format.audio_specific_config() {
            log::info!("airplay: AudioToolbox codes {format} by another config: {config:02x?}");
            return None;
        }
        encoder.largest = encoder.get(kAudioConverterPropertyMaximumOutputPacketSize)?;
        encoder.delay = encoder
            .get::<AudioConverterPrimeInfo>(kAudioConverterPrimeInfo)
            .map_or(0, |prime| prime.leadingFrames);
        Some(encoder)
    }

    /// Its property `property`, if it has one the size of a `T`.
    fn get<T: Copy>(&self, property: u32) -> Option<T> {
        let mut value = MaybeUninit::<T>::uninit();
        let mut size = size_of::<T>() as u32;
        // SAFETY: `value` has room for `size` bytes, which is as many as
        // the converter writes.
        let status = unsafe {
            AudioConverterGetProperty(
                self.converter,
                property,
                NonNull::from(&mut size),
                NonNull::from(&mut value).cast(),
            )
        };
        if status != 0 || size as usize != size_of::<T>() {
            return None;
        }
        // SAFETY: the converter wrote all of it, and it's plain data.
        Some(unsafe { value.assume_init() })
    }

    /// Its property `property`, as bytes, whatever its size.
    fn bytes(&self, property: u32) -> Option<Vec<u8>> {
        let mut size = 0u32;
        // SAFETY: `size` outlives the call; the writable flag isn't asked.
        let status = unsafe {
            AudioConverterGetPropertyInfo(self.converter, property, &mut size, ptr::null_mut())
        };
        if status != 0 || size == 0 {
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        // SAFETY: `bytes` has room for `size` bytes, which the converter
        // writes at most, saying how many.
        let status = unsafe {
            AudioConverterGetProperty(
                self.converter,
                property,
                NonNull::from(&mut size),
                NonNull::new(bytes.as_mut_ptr())?.cast::<c_void>(),
            )
        };
        bytes.truncate(size as usize);
        (status == 0).then_some(bytes)
    }

    /// Set its property `property` to `value`: whether it took it.
    fn set<T>(&self, property: u32, value: T) -> bool {
        // SAFETY: `value` is `size_of::<T>()` bytes, and outlives the call.
        let status = unsafe {
            AudioConverterSetProperty(
                self.converter,
                property,
                size_of::<T>() as u32,
                NonNull::from(&value).cast(),
            )
        };
        status == 0
    }

    /// The bit rates it codes at, the highest of each range.
    fn bit_rates(&self) -> Vec<f64> {
        self.bytes(kAudioConverterApplicableEncodeBitRates)
            .unwrap_or_default()
            .as_chunks::<16>()
            .0
            .iter()
            .map(|range| f64::from_ne_bytes(range[8..].try_into().unwrap_or_default()))
            .collect()
    }

    /// The AudioSpecificConfig it codes by, from the decoder's config in
    /// its cookie.
    fn config(&self) -> Option<Vec<u8>> {
        decoder_specific(&self.bytes(kAudioConverterCompressionMagicCookie)?).map(<[u8]>::to_vec)
    }
}

impl Encoder for AudioToolbox {
    fn encode(&mut self, samples: &[f32]) -> Result<Vec<u8>, String> {
        let channels = u32::from(self.format.channels());
        let wanted = self.format.frames() * channels as usize;
        if samples.len() != wanted {
            return Err(format!(
                "{} samples, not a packet's {wanted}",
                samples.len()
            ));
        }
        let mut input = Input {
            samples,
            channels,
            given: false,
        };
        let mut packet = vec![0u8; self.largest as usize];
        let mut list = AudioBufferList {
            mNumberBuffers: 1,
            mBuffers: [AudioBuffer {
                mNumberChannels: channels,
                mDataByteSize: self.largest,
                mData: packet.as_mut_ptr().cast(),
            }],
        };
        let mut packets = 1u32;
        let mut description = AudioStreamPacketDescription {
            mStartOffset: 0,
            mVariableFramesInPacket: 0,
            mDataByteSize: 0,
        };
        // SAFETY: `input` outlives the call, and the callback reads it
        // alone; the list points at `packet`, the largest packet's size.
        let status = unsafe {
            AudioConverterFillComplexBuffer(
                self.converter,
                Some(give),
                (&raw mut input).cast(),
                NonNull::from(&mut packets),
                NonNull::from(&mut list),
                &mut description,
            )
        };
        if status != 0 && status != GIVEN {
            return Err(format!("AudioToolbox couldn't code it: {status}"));
        }
        if packets != 1 {
            return Err(format!("AudioToolbox coded {packets} packets of one"));
        }
        packet.truncate(list.mBuffers[0].mDataByteSize as usize);
        Ok(packet)
    }

    fn delay(&self) -> u32 {
        self.delay
    }
}

impl Drop for AudioToolbox {
    fn drop(&mut self) {
        // SAFETY: it's the converter `AudioConverterNew` made, disposed of
        // once.
        unsafe { AudioConverterDispose(self.converter) };
    }
}

/// The converter asks for input: the packet `user` holds, once.
unsafe extern "C-unwind" fn give(
    _converter: AudioConverterRef,
    packets: NonNull<u32>,
    data: NonNull<AudioBufferList>,
    _descriptions: *mut *mut AudioStreamPacketDescription,
    user: *mut c_void,
) -> i32 {
    // SAFETY: `user` is the `Input` that `encode` passed, alive while the
    // converter runs; `packets` and `data` are the converter's, to fill.
    let (input, packets, list) = unsafe {
        (
            &mut *user.cast::<Input>(),
            &mut *packets.as_ptr(),
            &mut *data.as_ptr(),
        )
    };
    if input.given {
        *packets = 0;
        return GIVEN;
    }
    input.given = true;
    *packets = (input.samples.len() / input.channels as usize) as u32;
    list.mNumberBuffers = 1;
    list.mBuffers[0] = AudioBuffer {
        mNumberChannels: input.channels,
        mDataByteSize: size_of_val(input.samples) as u32,
        // Read, never written.
        mData: input.samples.as_ptr().cast_mut().cast(),
    };
    0
}

/// The AudioSpecificConfig in an MPEG-4 elementary stream descriptor, as
/// the converter's cookie holds it.
fn decoder_specific(mut cookie: &[u8]) -> Option<&[u8]> {
    while let Some((&tag, rest)) = cookie.split_first() {
        let (length, rest) = descriptor_length(rest)?;
        match tag {
            ES_DESCRIPTOR => {
                // Its id, then flags for what follows.
                let (&flags, mut rest) = rest.get(2..)?.split_first()?;
                if flags & 0x80 != 0 {
                    rest = rest.get(2..)?;
                }
                if flags & 0x40 != 0 {
                    let (&url, after) = rest.split_first()?;
                    rest = after.get(usize::from(url)..)?;
                }
                if flags & 0x20 != 0 {
                    rest = rest.get(2..)?;
                }
                cookie = rest;
            }
            // The object type, the stream type, the buffer's size and the
            // bit rates: the config's own descriptor follows.
            DECODER_CONFIG => cookie = rest.get(13..)?,
            DECODER_SPECIFIC => return rest.get(..length),
            _ => cookie = rest.get(length..)?,
        }
    }
    None
}

/// A descriptor's length, seven bits a byte while the top one's set, and
/// what follows it.
fn descriptor_length(bytes: &[u8]) -> Option<(usize, &[u8])> {
    let mut length = 0;
    for (at, &byte) in bytes.iter().enumerate().take(4) {
        length = length << 7 | usize::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Some((length, &bytes[at + 1..]));
        }
    }
    None
}

#[cfg(test)]
#[path = "tests/speaker_encoders+macos.rs"]
mod tests;
