//! The encoders for tracks that a device cannot decode.
//!
//! Video uses only the hardware encoder of the computer: VideoToolbox on
//! macOS, and NVENC or VA-API on Linux. Sound uses the AAC, AC-3, E-AC-3 and
//! FLAC encoders of FFmpeg, or goes out as PCM samples.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ::hdr::{ColorFormat, ToneMapping};
use ffmpeg::codec::{self, Flags};
use ffmpeg::ffi;
use ffmpeg::format::{Pixel, Sample};
use ffmpeg::software::scaling;
use ffmpeg::util::channel_layout::ChannelLayout;
use ffmpeg::{Dictionary, Packet, Rational, frame, picture};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{Layout, Resampler};
use network::lock;

#[cfg(target_os = "macos")]
use crate::convert::{self, Convert, Tone};
use crate::hdr;
use crate::layer::Layer;
use crate::playlist::Names;
use crate::profile::{AudioCodec, Hdr, VideoCodec};
use crate::sound::{self, Sound, SoundEffects};
use crate::{Adjustments, Error, adjust};

#[cfg(target_os = "macos")]
#[path = "encode+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "encode+linux.rs"]
mod os;

/// The hardware encoders of this computer that can open.
///
/// Encoders are tried when a cast or a clip first needs them, and the result is
/// kept. An encoder that does not open at a size is tried again after one
/// minute. Use one value for the whole app, because the hardware can encode
/// only a few videos at the same time, and each try is one of them.
#[derive(Debug, Default)]
pub struct Encoders {
    /// What opening them has shown: held while one is tried, so that no two
    /// tries take the hardware's sessions from each other.
    probed: Mutex<Probed>,
    /// The codecs of what they encode, by name.
    pub(crate) names: Names,
}

impl Encoders {
    /// The hardware encoder that opens here for `codec`, if any: one that has
    /// opened is had from then on; one that didn't isn't tried again at that
    /// size for a while.
    pub(crate) fn video(
        &self,
        codec: VideoCodec,
        width: u32,
        height: u32,
        ten_bit: bool,
    ) -> Option<&'static str> {
        let mut probed = lock(&self.probed);
        probed.encoder(codec, (width, height), ten_bit, Instant::now(), |name| {
            let settings = VideoSettings {
                encoder: name,
                codec,
                width,
                height,
                ten_bit,
                bit_rate: 2_000_000,
                time_base: Rational::new(1, 25),
                frame_rate: Some(Rational::new(25, 1)),
                colors: ten_bit.then(Colors::default),
                reshapes: false,
                global_header: true,
            };
            match VideoEncoder::open(&settings) {
                Ok(_) => true,
                Err(err) => {
                    log::info!("{name} doesn't open here: {err}");
                    false
                }
            }
        })
    }
}

/// How long an encoder that didn't open at a size isn't tried there again:
/// the hardware's sessions can be in use for a while.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// What opening the hardware encoders has shown.
#[derive(Debug, Default)]
struct Probed {
    /// Each codec and depth's encoder, once one has opened.
    found: HashMap<(VideoCodec, bool), &'static str>,
    /// When none opened, by codec, depth and size.
    failed: HashMap<(VideoCodec, bool, (u32, u32)), Instant>,
}

impl Probed {
    /// The first of `codec`'s encoders that `opens` at `size`, or none.
    fn encoder(
        &mut self,
        codec: VideoCodec,
        size: (u32, u32),
        ten_bit: bool,
        now: Instant,
        mut opens: impl FnMut(&'static str) -> bool,
    ) -> Option<&'static str> {
        if let Some(&name) = self.found.get(&(codec, ten_bit)) {
            return Some(name);
        }
        self.failed
            .retain(|_, at| now.saturating_duration_since(*at) < RETRY_AFTER);
        if self.failed.contains_key(&(codec, ten_bit, size)) {
            return None;
        }
        let found = os::video_encoders(codec)
            .iter()
            .copied()
            .find(|name| opens(name));
        match found {
            Some(name) => {
                self.found.insert((codec, ten_bit), name);
            }
            None => {
                self.failed.insert((codec, ten_bit, size), now);
            }
        }
        found
    }
}

/// How a picture's colors are coded, kept from the source.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Colors {
    pub primaries: Option<ffi::AVColorPrimaries>,
    pub transfer: Option<ffi::AVColorTransferCharacteristic>,
    pub space: Option<ffi::AVColorSpace>,
}

impl Colors {
    /// Reads the color tags of a stream.
    ///
    /// A tag is `None` if the stream does not give it, or if FFmpeg does not
    /// know it.
    pub fn of(parameters: &codec::Parameters) -> Self {
        let tags = ffmpeg_safe::Tags::of_parameters(parameters);
        Self {
            primaries: tags.primaries(),
            transfer: tags.transfer(),
            space: tags.space(),
        }
    }

    /// Returns the colors of a stream that is read as `format`, whose label
    /// says `label` and whose pictures have `height` rows.
    pub fn read_as(format: ColorFormat, label: ffmpeg_safe::Colors, height: u32) -> Self {
        let colors = format.colors(label, height);
        Self {
            primaries: Some(colors.primaries.into()),
            transfer: Some(colors.transfer.into()),
            space: Some(colors.space.into()),
        }
    }

    /// The colors of HDR10: BT.2020 primaries and matrix, with the PQ curve.
    pub const HDR10: Self = Self {
        primaries: Some(ffi::AVColorPrimaries::AVCOL_PRI_BT2020),
        transfer: Some(ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084),
        space: Some(ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL),
    };

    /// Returns `true` if the colors use the PQ curve, as HDR10 does.
    pub fn is_pq(&self) -> bool {
        self.transfer == Some(ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084)
    }

    /// Returns `true` if the colors are HDR, with the PQ or the HLG curve.
    pub fn is_hdr(&self) -> bool {
        use ffi::AVColorTransferCharacteristic::{AVCOL_TRC_ARIB_STD_B67, AVCOL_TRC_SMPTE2084};
        matches!(
            self.transfer,
            Some(AVCOL_TRC_SMPTE2084 | AVCOL_TRC_ARIB_STD_B67)
        )
    }
}

pub(crate) struct VideoSettings<'a> {
    pub encoder: &'a str,
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub ten_bit: bool,
    pub bit_rate: u64,
    /// The time base frames' timestamps come in, which packets keep.
    pub time_base: Rational,
    pub frame_rate: Option<Rational>,
    /// The source's colors, where the encoding keeps them (see
    /// [`kept_colors`]). Without, it's tagged BT.709 and HDR frames are
    /// fitted to SDR for it.
    pub colors: Option<Colors>,
    /// Whether the source is Dolby Vision in IPT, which each frame's RPU
    /// reshapes: into HDR10, where `colors` are HDR10's, else SDR.
    pub reshapes: bool,
    /// Parameter sets in the stream's header, as MP4 needs.
    pub global_header: bool,
}

/// HDR10's static values a frame is encoded with, for the encoders that
/// write them: a mastering display, and MaxCLL and MaxFALL, each where
/// known.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Hdr10 {
    pub display: Option<ffmpeg_safe::sys::MasteringDisplay>,
    pub light: Option<ffmpeg_safe::sys::ContentLightLevel>,
}

impl Hdr10 {
    /// Reads the HDR10 values of a decoded frame.
    ///
    /// If `reshaped` is `true`, the values come from the Dolby Vision metadata
    /// (the RPU) of the frame.
    pub fn of(decoded: &frame::Video, reshaped: bool) -> Self {
        if reshaped {
            return ffmpeg_safe::rpu(decoded).map_or_else(Self::default, |rpu| {
                let (display, light) = ::hdr::hdr10_values(&rpu);
                Self {
                    display: Some(display),
                    light,
                }
            });
        }
        Self {
            display: ffmpeg_safe::frame(decoded).copied(),
            light: ffmpeg_safe::frame(decoded).copied(),
        }
    }

    /// Puts the values on a frame, and removes the old values that it has.
    ///
    /// Returns `false` if there is no memory.
    pub fn put(self, frame: &mut frame::Video) -> bool {
        fn set<T: ffmpeg_safe::Framed + Copy>(frame: &mut frame::Video, value: Option<T>) -> bool {
            match value {
                Some(value) => ffmpeg_safe::put_frame(frame, value),
                None => {
                    ffmpeg_safe::remove_frame::<T>(frame);
                    true
                }
            }
        }
        set(frame, self.display) && set(frame, self.light)
    }
}

/// `spare` to make a frame of `format` at `width` × `height` in, where it's
/// one and nothing else holds its pixels (an encoder may, till it's done
/// with them), else a new one.
fn reused(spare: Option<frame::Video>, format: Pixel, width: u32, height: u32) -> frame::Video {
    match spare {
        Some(spare)
            if (spare.format(), spare.width(), spare.height()) == (format, width, height)
                // SAFETY: the frame is valid, and only read, as FFmpeg's
                // own callers do through a pointer it takes as mutable.
                && unsafe { ffi::av_frame_is_writable(spare.as_ptr().cast_mut()) } > 0 =>
        {
            spare
        }
        _ => frame::Video::new(format, width, height),
    }
}

/// Scaling, and the format and size it scales from and the size it scales
/// to.
type Scaler = (scaling::Context, (Pixel, u32, u32), (u32, u32));

#[cfg(test)]
thread_local! {
    /// Whether the jobs and encoders made on this thread convert frames on
    /// the CPU, their decoders copying them to memory, as they did before
    /// the GPU's pass: for the benchmark to compare.
    pub(crate) static ON_CPU: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A decoded frame on its way to the encoder (`VideoEncoder::prepare`).
pub(crate) enum Prepared {
    /// Made on the CPU: at the encoder's size and in its format.
    Frame(frame::Video),
    /// To be converted on the GPU as it's encoded.
    #[cfg(target_os = "macos")]
    OnGpu(Box<OnGpu>),
}

/// A decoded frame to convert on the GPU (`convert`), and what's done to
/// it on the CPU instead, where that fails.
#[cfg(target_os = "macos")]
pub(crate) struct OnGpu {
    pub source: frame::Video,
    /// How its planes lie, for one in memory.
    pub layout: Option<filters::Layout>,
    pub described: convert::Source,
    pub convert: Convert,
    pub tone: Tone,
    /// The table the shot's colors are squeezed into BT.709's gamut by.
    pub gamut: Option<std::sync::Arc<::hdr::GamutSqueeze>>,
    pub dovi: Vec<u8>,
    pub adjustments: Option<Adjustments>,
    pub fitted: Option<[u32; 4]>,
}

/// A hardware video encoder, scaling frames to its size and format first.
pub(crate) struct VideoEncoder {
    encoder: ffmpeg::encoder::Video,
    format: Pixel,
    width: u32,
    height: u32,
    scaler: Option<Scaler>,
    /// Whether it's tagged with the source's colors, not BT.709.
    keeps_colors: bool,
    /// Whether those are PQ's, so that its frames carry HDR10's values.
    pq: bool,
    /// Whether Dolby Vision's IPT is reshaped.
    reshapes: bool,
    /// HDR frames' conversion, made for the first of them.
    converter: Option<Box<hdr::Converter>>,
    /// How HDR is fitted to SDR.
    tone: ToneMapping,
    /// The squeezes of its frames' shots into BT.709's gamut on the GPU.
    #[cfg(target_os = "macos")]
    squeezes: ::hdr::Squeezes,
    /// Whether that conversion failed, after which frames are only scaled.
    conversion_failed: bool,
    /// The last frame encoded, to scale the next into once the encoder's
    /// let it go: a 4K frame is 25 MB to take and fault in each time.
    spare: Option<frame::Video>,
    /// Where frames go on their way to the encoder.
    upload: os::Upload,
    /// The subtitles drawn into its frames, blended into each.
    layer: Layer,
    /// H.264's headers rewritten to say its pixels are square, as
    /// VideoToolbox's never do, any shape at all: a receiver told none
    /// stretches it to fill its screen, as MPEG-TS has nowhere else to say
    /// it. None for HEVC, which says it, or where it can't be made.
    square: Option<ffmpeg_safe::BitstreamFilter>,
}

// SAFETY: the encoder and scaler are used by one thread at a time, the job's.
unsafe impl Send for VideoEncoder {}

impl VideoEncoder {
    /// Opens a hardware encoder.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg does not have the encoder, or if the encoder
    /// does not open.
    pub fn open(settings: &VideoSettings) -> Result<Self, Error> {
        let codec = ffmpeg::encoder::find_by_name(settings.encoder).ok_or(Error::NoEncoder)?;
        let mut context = codec::context::Context::new_with_codec(codec)
            .encoder()
            .video()
            .map_err(|err| Error::Encode(format!("{}: {err}", settings.encoder)))?;
        // What frames are scaled to before they are handed over.
        let format = if settings.ten_bit {
            Pixel::P010LE
        } else {
            Pixel::NV12
        };
        context.set_width(settings.width);
        context.set_height(settings.height);
        context.set_format(format);
        context.set_time_base(settings.time_base);
        context.set_bit_rate(settings.bit_rate as usize);
        context.set_max_bit_rate(settings.bit_rate as usize * 2);
        context.set_max_b_frames(0);
        // Keyframes come where segments start, when asked for.
        context.set_gop(600);
        if let Some(colors) = settings.colors {
            if let Some(primaries) = colors.primaries {
                context.set_color_primaries(primaries.into());
            }
            if let Some(transfer) = colors.transfer {
                context.set_color_transfer_characteristic(transfer.into());
            }
            if let Some(space) = colors.space {
                context.set_colorspace(space.into());
            }
        } else {
            context.set_color_primaries(ffmpeg::color::Primaries::BT709);
            context.set_color_transfer_characteristic(ffmpeg::color::TransferCharacteristic::BT709);
            context.set_colorspace(ffmpeg::color::Space::BT709);
        }
        context.set_color_range(ffmpeg::color::Range::MPEG);
        // Its pixels are square: anamorphic video is scaled to its shape.
        context.set_aspect_ratio(Rational::new(1, 1));
        if settings.global_header {
            context.set_flags(Flags::GLOBAL_HEADER);
        }
        if let Some(rate) = settings.frame_rate {
            // SAFETY: the context is valid and not yet open.
            unsafe { (*context.as_mut_ptr()).framerate = rate.into() };
        }

        let mut options = Dictionary::new();
        let main10 = if settings.ten_bit { "main10" } else { "main" };
        let profile = match settings.codec {
            VideoCodec::Hevc => main10,
            _ => "high",
        };
        options.set("profile", profile);
        if settings.encoder.ends_with("_videotoolbox") {
            // Hardware only: a software fallback is too slow to keep up.
            options.set("allow_sw", "0");
        } else if settings.encoder.ends_with("_nvenc") {
            options.set("preset", "p4");
            options.set("forced-idr", "1");
        }

        let upload = os::Upload::new(settings, format, &mut context)?;

        let encoder = context
            .open_as_with(codec, options)
            .map_err(|err| Error::Encode(format!("{}: {err}", settings.encoder)))?;
        let square = (settings.codec == VideoCodec::H264)
            .then(|| square(&encoder))
            .flatten();
        Ok(Self {
            encoder,
            format,
            width: settings.width,
            height: settings.height,
            scaler: None,
            keeps_colors: settings.colors.is_some(),
            pq: settings.colors.is_some_and(|colors| colors.is_pq()),
            reshapes: settings.reshapes,
            converter: None,
            tone: ToneMapping::default(),
            #[cfg(target_os = "macos")]
            squeezes: ::hdr::Squeezes::default(),
            conversion_failed: false,
            spare: None,
            upload,
            layer: Layer::new((settings.width, settings.height)),
            square,
        })
    }

    /// Returns the parameters of the encoded stream.
    ///
    /// If the settings ask for a global header, they include the parameter
    /// sets.
    pub fn parameters(&self) -> codec::Parameters {
        self.square
            .as_ref()
            .and_then(|square| square.parameters().ok())
            .unwrap_or_else(|| codec::Parameters::from(&self.encoder))
    }

    /// Returns the time base of the timestamps of the frames and the packets.
    pub fn time_base(&self) -> Rational {
        self.encoder.time_base()
    }

    /// Returns the width and height of the encoded picture in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns the GPU pass, so that a test can make it fail.
    ///
    /// `None` if the pass does not exist yet, or if it failed.
    #[cfg(all(test, target_os = "macos"))]
    pub fn gpu(&mut self) -> Option<&mut crate::convert::Gpu> {
        self.upload.gpu()
    }

    /// Returns the subtitle layer, which is blended into each frame.
    pub fn layer(&mut self) -> &mut Layer {
        &mut self.layer
    }

    /// Limits the subtitle layer to the part of the frame that the picture
    /// fills.
    ///
    /// `picture` gives the left, top, width and height in pixels. The left and
    /// the top must be even. The new layer is empty.
    pub fn fit(&mut self, picture: [u32; 4]) {
        self.layer = Layer::over(picture);
    }

    /// Sets the tone mapping that converts HDR to SDR.
    pub fn set_tone(&mut self, tone: ToneMapping) {
        self.tone = tone;
    }

    /// Prepares a decoded frame for the encoder.
    ///
    /// On macOS, the GPU converts the frame later, during
    /// [`encode`](Self::encode), if it can. Otherwise the CPU converts it now.
    /// `fitted` gives the left, top, width and height of the picture in the
    /// frame. `None` fills the frame.
    ///
    /// # Errors
    ///
    /// Returns an error if the CPU cannot convert the frame.
    pub fn prepare(
        &mut self,
        decoded: frame::Video,
        adjustments: Option<&Adjustments>,
        fitted: Option<[u32; 4]>,
    ) -> Result<Prepared, Error> {
        #[cfg(target_os = "macos")]
        if let Some((described, layout)) = self.upload.converts(&decoded) {
            let (mode, reshaping, peak) =
                convert::Mode::of(&decoded, self.keeps_colors, self.reshapes);
            let target = convert::Target {
                size: (self.width, self.height),
                ten_bit: self.format == Pixel::P010LE,
                picture: fitted.unwrap_or([0, 0, self.width, self.height]),
            };
            let gamut = Tone::squeeze(&decoded, mode, self.tone, &mut self.squeezes);
            return Ok(Prepared::OnGpu(Box::new(OnGpu {
                convert: Convert::new(&described, mode, &target, adjustments, peak),
                tone: Tone::of(&decoded, mode, self.tone, peak, gamut.is_some()),
                gamut,
                dovi: convert::dovi_bytes(reshaping.as_ref()),
                source: decoded,
                layout,
                described,
                adjustments: adjustments.copied(),
                fitted,
            })));
        }
        self.on_cpu(decoded, adjustments, fitted)
            .map(Prepared::Frame)
    }

    /// Converts a decoded frame to the size and format of the encoder, on the
    /// CPU.
    ///
    /// The function first copies a frame on the GPU into memory. It then
    /// crops, scales, mirrors and turns the picture, and adds black borders.
    /// For PQ video, the new frame gets HDR10 values, see `Hdr10::of`.
    ///
    /// # Errors
    ///
    /// Returns an error if the copy or the scaling fails, or if there is no
    /// memory.
    pub fn on_cpu(
        &mut self,
        mut decoded: frame::Video,
        adjustments: Option<&Adjustments>,
        fitted: Option<[u32; 4]>,
    ) -> Result<frame::Video, Error> {
        // Read before it's copied into memory, which leaves them.
        let hdr10 = self.pq.then(|| Hdr10::of(&decoded, self.reshapes));
        if decoders::is_hardware_frame(&decoded) {
            let mut memory = frame::Video::empty();
            decoders::download(&decoded, &mut memory)
                .map_err(|err| Error::Encode(format!("{err:#}")))?;
            decoded = memory;
        }
        let size = self.size();
        let [left, top, width, height] = fitted.unwrap_or([0, 0, size.0, size.1]);
        let frame = match adjustments {
            None if fitted.is_none() => self.scale(&decoded)?,
            None => self.scale_to(&decoded, width, height)?,
            Some(adjustments) => {
                let cropped = adjust::crop(&mut decoded, adjustments);
                let (width, height) = adjust::before_turning(adjustments, width, height);
                let scaled = self.scale_cropped(&decoded, cropped, width, height)?;
                adjust::finish(scaled, adjustments)
            }
        };
        let mut frame = match fitted {
            Some(_) => adjust::pad(&frame, size, (left, top)),
            None => frame,
        };
        if hdr10.is_some_and(|hdr10| !hdr10.put(&mut frame)) {
            return Err(Error::Encode("no memory for HDR10's values".into()));
        }
        Ok(frame)
    }

    /// Scales a decoded frame to the size and format of the encoder.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg cannot scale the frame.
    pub fn scale(&mut self, decoded: &frame::Video) -> Result<frame::Video, Error> {
        self.scale_to(decoded, self.width, self.height)
    }

    /// Scales a decoded frame to a size in pixels, in the format of the
    /// encoder.
    ///
    /// If the encoder does not keep the colors of the source, this also
    /// converts HDR to SDR. Dolby Vision in the IPT color space becomes HDR10
    /// or SDR.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg cannot scale the frame.
    pub fn scale_to(
        &mut self,
        decoded: &frame::Video,
        width: u32,
        height: u32,
    ) -> Result<frame::Video, Error> {
        self.scale_cropped(decoded, [0; 4], width, height)
    }

    /// `decoded`, cropped by `cropped` pixels from its left, top, right and
    /// bottom, at `width` × `height`, as `scale_to` makes it: its shot's
    /// bars were of the frame before it was cropped.
    fn scale_cropped(
        &mut self,
        decoded: &frame::Video,
        cropped: [u32; 4],
        width: u32,
        height: u32,
    ) -> Result<frame::Video, Error> {
        if !self.conversion_failed {
            let reshaping = self
                .reshapes
                .then(|| ::hdr::Reshaping::of(decoded))
                .flatten();
            let conversion = match &reshaping {
                Some(reshaping) => Some(hdr::Conversion::Reshaped {
                    reshaping,
                    hdr10: self.keeps_colors,
                }),
                None if !self.keeps_colors => hdr::transfer(decoded).map(hdr::Conversion::ToSdr),
                None => None,
            };
            if let Some(conversion) = conversion
                && let Some(frame) = self.convert(decoded, conversion, cropped, width, height)
            {
                return Ok(frame);
            }
        }
        let source = (decoded.format(), decoded.width(), decoded.height());
        if self
            .scaler
            .as_ref()
            .is_none_or(|(_, input, output)| *input != source || *output != (width, height))
        {
            let scaler = scaling::Context::get(
                source.0,
                source.1,
                source.2,
                self.format,
                width,
                height,
                scaling::Flags::BILINEAR,
            )
            .map_err(|err| Error::Encode(format!("scaling: {err}")))?;
            self.scaler = Some((scaler, source, (width, height)));
        }
        let mut frame = reused(self.spare.take(), self.format, width, height);
        let (scaler, ..) = self.scaler.as_mut().expect("the scaler was just made");
        scaler
            .run(decoded, &mut frame)
            .map_err(|err| Error::Encode(format!("scaling: {err}")))?;
        Ok(frame)
    }

    /// HDR `decoded` converted as `conversion` says, at `width` × `height`
    /// in the encoder's format; `None`, from then on, where that fails.
    fn convert(
        &mut self,
        decoded: &frame::Video,
        conversion: hdr::Conversion,
        cropped: [u32; 4],
        width: u32,
        height: u32,
    ) -> Option<frame::Video> {
        let mut frame = reused(self.spare.take(), self.format, width, height);
        let converter = self.converter.get_or_insert_with(Box::default);
        converter.set_tone(self.tone);
        if let Err(err) = converter.run(decoded, conversion, cropped, &mut frame) {
            log::warn!("HDR video can't be converted, so it's only scaled: {err}");
            self.converter = None;
            self.conversion_failed = true;
            return None;
        }
        Some(frame)
    }

    /// Encodes a frame from [`prepare`](Self::prepare), with the subtitle
    /// layer.
    ///
    /// `pts` is the timestamp of the frame in the time base of the encoder.
    /// `key` asks for a keyframe, which each segment must start with.
    ///
    /// # Errors
    ///
    /// Returns an error if this frame or the previous frame cannot be
    /// converted or encoded.
    pub fn encode(&mut self, prepared: Prepared, pts: i64, key: bool) -> Result<(), Error> {
        // The frame before handed over first, once the GPU's done with it.
        self.flush()?;
        match prepared {
            Prepared::Frame(frame) => self.send(frame, pts, key, true),
            #[cfg(target_os = "macos")]
            Prepared::OnGpu(mut job) => {
                stamp(&mut job.source, pts, key);
                match self.upload.convert(job, &self.layer) {
                    Ok(()) => Ok(()),
                    Err(job) => {
                        let frame =
                            self.on_cpu(job.source, job.adjustments.as_ref(), job.fitted)?;
                        self.send(frame, pts, key, true)
                    }
                }
            }
        }
    }

    /// Send `frame`, made on the CPU, at `pts`, a keyframe if `key`, the
    /// layer blended in if `blended`.
    fn send(
        &mut self,
        mut frame: frame::Video,
        pts: i64,
        key: bool,
        blended: bool,
    ) -> Result<(), Error> {
        stamp(&mut frame, pts, key);
        let bare;
        let layer = if blended {
            &self.layer
        } else {
            bare = Layer::new((self.width, self.height));
            &bare
        };
        let sent = match self.upload.send(&mut self.encoder, &mut frame, layer) {
            Some(sent) => sent,
            None => self
                .encoder
                .send_frame(&frame)
                .map_err(|err| Error::Encode(format!("encoding: {err}"))),
        };
        self.spare = Some(frame);
        sent
    }

    /// Hand the encoder the frame held while the GPU works on it, once
    /// it's done: where its conversion failed, made on the CPU instead,
    /// without the subtitles drawn since.
    fn flush(&mut self) -> Result<(), Error> {
        #[cfg(target_os = "macos")]
        if let Some(job) = self.upload.flush(&mut self.encoder)? {
            let pts = job.source.pts().unwrap_or_default();
            let key = job.source.kind() == picture::Type::I;
            let frame = self.on_cpu(job.source, job.adjustments.as_ref(), job.fitted)?;
            self.send(frame, pts, key, false)?;
        }
        #[cfg(not(target_os = "macos"))]
        self.upload.flush(&mut self.encoder)?;
        Ok(())
    }

    /// Sends the last frame, and ends the video.
    ///
    /// After this, call [`receive`](Self::receive) until it returns `false`.
    ///
    /// # Errors
    ///
    /// Returns an error if the last frame cannot be encoded.
    pub fn send_eof(&mut self) -> Result<(), Error> {
        self.flush()?;
        self.encoder
            .send_eof()
            .map_err(|err| Error::Encode(format!("encoding: {err}")))
    }

    /// Puts the next encoded packet into `packet`, and returns `false` if
    /// there is none.
    pub fn receive(&mut self, packet: &mut Packet) -> bool {
        if self.encoder.receive_packet(packet).is_err() {
            return false;
        }
        if let Some(square) = &mut self.square
            && let Err(err) = square.rewrite(packet)
        {
            // Sent as it is, as from here on.
            log::warn!("H.264 can't be told its pixels are square: {err}");
            self.square = None;
        }
        true
    }
}

/// `frame` to be encoded at `pts`, a keyframe if `key`.
fn stamp(frame: &mut frame::Video, pts: i64, key: bool) {
    frame.set_pts(Some(pts));
    frame.set_kind(if key {
        picture::Type::I
    } else {
        picture::Type::None
    });
}

/// A filter rewriting `encoder`'s H.264 to say its pixels are square,
/// where FFmpeg's `h264_metadata` can be made for it.
fn square(encoder: &ffmpeg::encoder::Video) -> Option<ffmpeg_safe::BitstreamFilter> {
    ffmpeg_safe::BitstreamFilter::new(
        c"h264_metadata",
        &[(c"sample_aspect_ratio", c"1/1")],
        &codec::Parameters::from(encoder),
        encoder.time_base(),
    )
    .inspect_err(|err| log::warn!("H.264 can't be told its pixels are square: {err}"))
    .ok()
}

/// The source's `colors` an encoding keeps: a 10-bit one's, unless they're
/// HDR the device isn't given (`hdr`), which is fitted to SDR instead.
/// Dolby Vision's IPT (`reshaped`) keeps none of its own: reshaped, it's
/// HDR10 where the device is given that, else SDR.
pub(crate) fn kept_colors(
    colors: Colors,
    ten_bit: bool,
    hdr: Option<Hdr>,
    reshaped: bool,
) -> Option<Colors> {
    if reshaped {
        return (ten_bit && hdr == Some(Hdr::Hdr10)).then_some(Colors::HDR10);
    }
    (ten_bit && (hdr.is_some() || !colors.is_hdr())).then_some(colors)
}

pub(crate) struct AudioSettings {
    pub codec: AudioCodec,
    pub channels: u16,
    pub sample_rate: u32,
    pub bit_rate: u64,
    pub global_header: bool,
    /// What is done to the sound before it's encoded.
    pub effects: Option<SoundEffects>,
}

/// How many samples of PCM are handed over at once.
const PCM_FRAME: usize = 4096;

/// How far the sound may drift from its times, in seconds, before silence
/// is put in or sound dropped to bring it back: about a frame of AAC.
const MAX_DRIFT: f64 = 0.02;

/// The longest gap in the sound filled with silence, in seconds: past it
/// the sound is encoded on from where it goes on, leaving the gap, as a
/// job started in it would, not after silence for all of it, an hour of
/// which is gigabytes.
const MAX_SILENCE: f64 = 10.0;

/// What makes packets of the sound's samples.
enum Encoding {
    Codec(ffmpeg::encoder::Audio),
    /// None: they're put as they are, 16 bits of each or, of 32, the top 24.
    Pcm,
}

/// An audio encoder, resampling what it is given to its format and
/// handing it over a frame of its size at a time.
pub(crate) struct AudioEncoder {
    encoding: Encoding,
    format: Sample,
    layout: ChannelLayout,
    rate: u32,
    frame_size: usize,
    resampler: Option<Resampler>,
    /// The effects, which the sound goes through after the resampler.
    pub(crate) effects: Option<Sound>,
    fifo: *mut ffi::AVAudioFifo,
    /// The next frame's timestamp, in samples.
    next_pts: Option<i64>,
    /// Samples still to drop before encoding, to start where asked.
    skip: usize,
    /// Packets taken from the encoder to make room for the next frame of
    /// those sent at once, handed out first.
    made: VecDeque<Packet>,
}

// SAFETY: the encoder, resampler and FIFO are used by one thread at a time.
unsafe impl Send for AudioEncoder {}

impl Drop for AudioEncoder {
    fn drop(&mut self) {
        // SAFETY: the FIFO was allocated in `open` and is freed once.
        unsafe { ffi::av_audio_fifo_free(self.fifo) };
    }
}

impl AudioEncoder {
    /// Opens an audio encoder.
    ///
    /// For PCM, FFmpeg is not necessary, and the packets are the samples.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no encoder for the codec, or if the
    /// encoder does not open.
    pub fn open(settings: &AudioSettings) -> Result<Self, Error> {
        if settings.codec == AudioCodec::Pcm {
            return Self::for_pcm(settings);
        }
        let name = match settings.codec {
            AudioCodec::Aac => "aac",
            AudioCodec::Ac3 => "ac3",
            AudioCodec::Eac3 => "eac3",
            AudioCodec::Flac => "flac",
            _ => return Err(Error::NoEncoder),
        };
        let codec = ffmpeg::encoder::find_by_name(name).ok_or(Error::NoEncoder)?;
        let format = codec
            .audio()
            .ok()
            .and_then(|audio| audio.formats())
            .and_then(|mut formats| formats.next())
            .unwrap_or(Sample::F32(ffmpeg::format::sample::Type::Planar));
        let layout = ChannelLayout::default(i32::from(settings.channels));
        let mut context = codec::context::Context::new_with_codec(codec)
            .encoder()
            .audio()
            .map_err(|err| Error::Encode(format!("{name}: {err}")))?;
        context.set_rate(settings.sample_rate as i32);
        context.set_channel_layout(layout);
        context.set_format(format);
        context.set_time_base(Rational::new(1, settings.sample_rate as i32));
        context.set_bit_rate(settings.bit_rate as usize);
        if settings.global_header {
            context.set_flags(Flags::GLOBAL_HEADER);
        }
        let encoder = context
            .open_as(codec)
            .map_err(|err| Error::Encode(format!("{name}: {err}")))?;
        let frame_size = (encoder.frame_size() as usize).max(1);
        Self::with(settings, Encoding::Codec(encoder), format, frame_size)
    }

    /// One whose packets are the samples themselves, little-endian, which
    /// FFmpeg isn't needed for.
    fn for_pcm(settings: &AudioSettings) -> Result<Self, Error> {
        let samples = u64::from(settings.channels) * u64::from(settings.sample_rate);
        let deep = settings.bit_rate / samples.max(1) > 16;
        let packed = ffmpeg::format::sample::Type::Packed;
        let format = if deep {
            Sample::I32(packed)
        } else {
            Sample::I16(packed)
        };
        Self::with(settings, Encoding::Pcm, format, PCM_FRAME)
    }

    fn with(
        settings: &AudioSettings,
        encoding: Encoding,
        format: Sample,
        frame_size: usize,
    ) -> Result<Self, Error> {
        // SAFETY: a new FIFO, freed on drop.
        let fifo = unsafe {
            ffi::av_audio_fifo_alloc(
                format.into(),
                i32::from(settings.channels),
                frame_size as i32 * 4,
            )
        };
        if fifo.is_null() {
            return Err(Error::Encode("no memory for audio".into()));
        }
        let mut encoder = Self {
            encoding,
            format,
            layout: ChannelLayout::default(i32::from(settings.channels)),
            rate: settings.sample_rate,
            frame_size,
            resampler: None,
            effects: None,
            fifo,
            next_pts: None,
            skip: 0,
            made: VecDeque::new(),
        };
        let taken = (format, settings.channels, settings.sample_rate);
        encoder.effects = (settings.effects.as_ref())
            .map(|effects| Sound::new(effects, taken))
            .transpose()?;
        Ok(encoder)
    }

    /// Returns the parameters of the encoded stream, which are empty for PCM.
    pub fn parameters(&self) -> codec::Parameters {
        match &self.encoding {
            Encoding::Codec(encoder) => codec::Parameters::from(encoder),
            // No muxer writes a WAV.
            Encoding::Pcm => codec::Parameters::new(),
        }
    }

    /// Returns the time base of the packets, which is one sample.
    pub fn time_base(&self) -> Rational {
        Rational::new(1, self.rate as i32)
    }

    /// Encodes a decoded frame whose first sample plays at `time`.
    ///
    /// `time` and `start` are in seconds. The encoder drops the sound before
    /// `start`. It fills a gap in the sound with silence if the gap is not
    /// longer than 10 seconds.
    ///
    /// # Errors
    ///
    /// Returns an error if the sound cannot be resampled or encoded.
    pub fn send(&mut self, decoded: &mut frame::Audio, time: f64, start: f64) -> Result<(), Error> {
        if decoded.samples() == 0 {
            return Ok(());
        }
        if self.next_pts.is_some() && time - self.reached() > MAX_SILENCE {
            self.break_off()?;
        }
        if self.next_pts.is_none() {
            let begin = time.max(start);
            self.next_pts = Some((begin * f64::from(self.rate)).round() as i64);
            self.skip = ((start - time).max(0.0) * f64::from(self.rate)).round() as usize;
        }
        let input = (decoded.format(), Layout::of(decoded), decoded.rate());
        let in_rate = f64::from(input.2.max(1));
        if self
            .resampler
            .as_ref()
            .is_none_or(|resampler| *resampler.input() != input)
        {
            // The resampler keeps the sound where its times put it, padding
            // a gap in it, up to MAX_SILENCE, with silence and dropping
            // sound that overlaps what came before, past MAX_DRIFT; one
            // made partway carries on from where the sound sent so far
            // reaches, in its samples.
            let reached = (self.reached() * in_rate).round() as i64;
            let output = (self.mix_format(), self.layout, self.rate);
            let resampler = |input| {
                let mut options = Dictionary::new();
                options.set("min_comp", "0.001");
                options.set("min_hard_comp", &MAX_DRIFT.to_string());
                options.set("first_pts", &reached.to_string());
                Resampler::new(input, output, options)
                    .map_err(|err| Error::Encode(format!("resampling: {err}")))
            };
            if let Some(effects) = &mut self.effects {
                let same = (input.0, Layout::of(decoded), input.2);
                effects.mixed_by(input.1.center(), || resampler(same))?;
            }
            self.resampler = Some(resampler(input)?);
        }
        let mix_format = self.mix_format();
        let resampler = self
            .resampler
            .as_mut()
            .expect("the resampler was just made");
        let pts = (time * in_rate * f64::from(self.rate)).round() as i64;
        resampler.set_next_pts(pts);
        let pending = resampler
            .delay()
            .map_or(0, |delay| delay.output.max(0) as usize);
        let capacity =
            decoded.samples() * self.rate as usize / decoded.rate().max(1) as usize + pending + 64;
        let mut resampled = frame::Audio::new(mix_format, capacity, self.layout);
        resampler
            .run(decoded, &mut resampled)
            .map_err(|err| Error::Encode(format!("resampling: {err}")))?;
        if let Some(effects) = &mut self.effects {
            resampled = effects.apply(decoded, pts, &resampled)?;
        }
        self.push(&resampled)?;
        self.encode_whole_frames()
    }

    /// What the resampler makes: what the effects take, or the encoder.
    fn mix_format(&self) -> Sample {
        if self.effects.is_some() {
            sound::FORMAT
        } else {
            self.format
        }
    }

    /// Encode all the sound sent so far, the resampler's too, its last
    /// frame padded with silence, to go on from the next sound sent, at its
    /// time, with a resampler made anew.
    fn break_off(&mut self) -> Result<(), Error> {
        let mut flushed = None;
        if let Some(mut resampler) = self.resampler.take()
            && let Some(delay) = resampler.delay()
        {
            let pending = delay.output.max(0) as usize;
            let mut rest = frame::Audio::new(self.mix_format(), pending + 64, self.layout);
            resampler
                .flush(&mut rest)
                .map_err(|err| Error::Encode(format!("resampling: {err}")))?;
            flushed = Some(rest);
        }
        if let Some(effects) = &mut self.effects {
            flushed = Some(effects.finish(flushed.as_ref())?);
        }
        if let Some(flushed) = flushed {
            self.push(&flushed)?;
        }
        self.encode_whole_frames()?;
        // SAFETY: the FIFO is valid.
        let left = unsafe { ffi::av_audio_fifo_size(self.fifo) }.max(0) as usize;
        if left > 0 {
            self.encode_frame(left)?;
        }
        self.next_pts = None;
        self.skip = 0;
        Ok(())
    }

    /// Where the sound sent so far reaches, in seconds: the next frame's
    /// time, and what's waiting to be encoded or held by the effects, less
    /// what's to be dropped.
    pub(crate) fn reached(&self) -> f64 {
        // SAFETY: the FIFO is valid.
        let waiting = i64::from(unsafe { ffi::av_audio_fifo_size(self.fifo) });
        let held = self.effects.as_ref().map_or(0, Sound::held) as i64;
        let samples = self.next_pts.unwrap_or(0) + waiting + held - self.skip as i64;
        samples as f64 / f64::from(self.rate)
    }

    fn push(&mut self, resampled: &frame::Audio) -> Result<(), Error> {
        let samples = resampled.samples();
        if samples == 0 {
            return Ok(());
        }
        // SAFETY: the frame holds `samples` samples in the FIFO's format and
        // layout; the FIFO grows to take them.
        let written = unsafe {
            ffi::av_audio_fifo_write(
                self.fifo,
                (*resampled.as_ptr()).extended_data.cast(),
                samples as i32,
            )
        };
        if written < samples as i32 {
            return Err(Error::Encode("no memory for audio".into()));
        }
        if self.skip > 0 {
            // SAFETY: the FIFO is valid; draining no more than it holds.
            let drop = unsafe { ffi::av_audio_fifo_size(self.fifo) }.min(self.skip as i32);
            // SAFETY: as above.
            unsafe { ffi::av_audio_fifo_drain(self.fifo, drop) };
            self.skip -= drop as usize;
        }
        Ok(())
    }

    fn encode_whole_frames(&mut self) -> Result<(), Error> {
        // SAFETY: the FIFO is valid.
        while unsafe { ffi::av_audio_fifo_size(self.fifo) } as usize >= self.frame_size {
            self.encode_frame(self.frame_size)?;
        }
        Ok(())
    }

    /// Encode `samples` from the FIFO, padded with silence to a whole frame.
    fn encode_frame(&mut self, samples: usize) -> Result<(), Error> {
        let mut frame = frame::Audio::new(self.format, self.frame_size, self.layout);
        frame.set_rate(self.rate);
        // SAFETY: the frame has room for a whole frame of samples, silenced
        // first so a short last one is padded.
        unsafe {
            ffi::av_samples_set_silence(
                (*frame.as_mut_ptr()).extended_data,
                0,
                self.frame_size as i32,
                i32::from(self.layout.channels() as u16),
                self.format.into(),
            );
            ffi::av_audio_fifo_read(
                self.fifo,
                (*frame.as_mut_ptr()).extended_data.cast(),
                samples as i32,
            );
        }
        let pts = self.next_pts.unwrap_or(0);
        frame.set_pts(Some(pts));
        self.next_pts = Some(pts + self.frame_size as i64);
        let encoder = match &mut self.encoding {
            Encoding::Codec(encoder) => encoder,
            Encoding::Pcm => {
                let mut packet = Packet::copy(&pcm_of(&frame));
                packet.set_pts(Some(pts));
                self.made.push_back(packet);
                return Ok(());
            }
        };
        encoder
            .send_frame(&frame)
            .map_err(|err| Error::Encode(format!("encoding sound: {err}")))?;
        // It takes no more until what it made is taken.
        let mut packet = Packet::empty();
        while encoder.receive_packet(&mut packet).is_ok() {
            self.made
                .push_back(std::mem::replace(&mut packet, Packet::empty()));
        }
        Ok(())
    }

    /// Encodes the remaining sound, with silence to fill the last frame, and
    /// ends the stream.
    ///
    /// # Errors
    ///
    /// Returns an error if the sound cannot be encoded.
    pub fn send_eof(&mut self) -> Result<(), Error> {
        if let Some(effects) = &mut self.effects {
            let rest = effects.finish(None)?;
            self.push(&rest)?;
        }
        self.encode_whole_frames()?;
        // SAFETY: the FIFO is valid.
        let left = unsafe { ffi::av_audio_fifo_size(self.fifo) }.max(0) as usize;
        if left > 0 && self.next_pts.is_some() {
            self.encode_frame(left)?;
        }
        match &mut self.encoding {
            Encoding::Codec(encoder) => encoder
                .send_eof()
                .map_err(|err| Error::Encode(format!("encoding sound: {err}"))),
            Encoding::Pcm => Ok(()),
        }
    }

    /// Puts the next encoded packet into `packet`, and returns `false` if
    /// there is none.
    pub fn receive(&mut self, packet: &mut Packet) -> bool {
        match self.made.pop_front() {
            Some(made) => {
                *packet = made;
                true
            }
            None => match &mut self.encoding {
                Encoding::Codec(encoder) => encoder.receive_packet(packet).is_ok(),
                Encoding::Pcm => false,
            },
        }
    }
}

/// The samples of `frame`, packed 16-bit or 32-bit ones, as `Encoding::Pcm`
/// puts them.
fn pcm_of(frame: &frame::Audio) -> Vec<u8> {
    let count = frame.samples() * usize::from(frame.channels());
    let deep = matches!(frame.format(), Sample::I32(_));
    let bytes = &frame.data(0)[..count * if deep { 4 } else { 2 }];
    if deep {
        let (samples, _) = bytes.as_chunks();
        let of = |sample: &[u8; 4]| i32::from_ne_bytes(*sample).to_le_bytes();
        samples
            .iter()
            .flat_map(|sample| of(sample).into_iter().skip(1))
            .collect()
    } else {
        let (samples, _) = bytes.as_chunks();
        samples
            .iter()
            .flat_map(|sample| i16::from_ne_bytes(*sample).to_le_bytes())
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/encode_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/encode.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "tests/encode_hardware.rs"]
mod hardware;
