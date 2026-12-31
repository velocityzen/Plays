//! The conversion of HDR frames on the CPU.
//!
//! HDR video for a device that shows only SDR becomes SDR, with the tone
//! mapping of the `hdr` crate. The colors change from BT.2020, or from the
//! primaries that the frame names, to BT.709, and the brightness follows the
//! BT.1886 curve of a TV, a power of 2.4.
//!
//! Dolby Vision in the IPT color space is not correct on any device without
//! its metadata. The metadata of each frame (the RPU) converts it to HDR10, or
//! to SDR.

use std::ffi::c_uint;
use std::ptr::NonNull;

#[cfg(test)]
pub(crate) use ::hdr::TV_GAMMA;
use ::hdr::{
    Primaries, Reshaping, SceneCurve, ShotCurve, ToneMapping, Transfer, TvMapper, peak_nits,
};
use ffmpeg::format::Pixel;
use ffmpeg::util::color;
use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::Tags;
use rayon::prelude::*;

use crate::Error;

/// `frame`'s transfer, where it's HDR in YCbCr, whatever its matrix, as
/// the player takes it: not IPT, as Dolby Vision's profile 20 is, which
/// only its reshaping makes HDR10.
pub(crate) fn transfer(frame: &frame::Video) -> Option<Transfer> {
    let ipt = Tags::of_frame(frame).space == ffi::AVColorSpace::AVCOL_SPC_IPT_C2 as u32;
    Transfer::of(frame).filter(|_| !ipt)
}

/// What a frame is converted from, and into.
#[derive(Clone, Copy)]
pub(crate) enum Conversion<'a> {
    /// HDR10's or HLG's YCbCr, fitted to SDR.
    ToSdr(Transfer),
    /// Dolby Vision's IPT, reshaped by its RPU into HDR10 (`hdr10`), or
    /// fitted to SDR.
    Reshaped {
        reshaping: &'a Reshaping,
        hdr10: bool,
    },
}

/// How a frame is coded, as its tags say to swscale.
#[derive(Clone, Copy)]
pub(crate) struct Coding {
    primaries: color::Primaries,
    transfer: color::TransferCharacteristic,
    space: color::Space,
    range: color::Range,
}

impl Coding {
    const SDR: Self = Self {
        primaries: color::Primaries::BT709,
        transfer: color::TransferCharacteristic::BT709,
        space: color::Space::BT709,
        range: color::Range::MPEG,
    };
    const HDR10: Self = Self {
        primaries: color::Primaries::BT2020,
        transfer: color::TransferCharacteristic::SMPTE2084,
        space: color::Space::BT2020NCL,
        range: color::Range::MPEG,
    };

    /// The same, in full-range RGB.
    fn rgb(self) -> Self {
        Self {
            space: color::Space::RGB,
            range: color::Range::JPEG,
            ..self
        }
    }

    fn tag(self, frame: &mut frame::Video) {
        frame.set_color_primaries(self.primaries);
        frame.set_color_transfer_characteristic(self.transfer);
        frame.set_color_space(self.space);
        frame.set_color_range(self.range);
    }
}

/// Converts HDR frames for a device: scaled to the size asked for, into
/// nonlinear RGB48 in its own primaries (or, Dolby Vision's IPT, 16-bit
/// 4:4:4 samples as they are), each row converted there into RGB48, then that into the
/// format asked for.
pub(crate) struct Converter {
    to_work: Option<Scaler>,
    from_rgb: Option<Scaler>,
    /// Converts the rows.
    mapper: TvMapper,
    /// How HDR is fitted to SDR: by the video's own curves, where it gives
    /// them and this says (Dolby Vision's for each shot, else HDR10+'s for
    /// each scene), else by one of Plays'.
    tone: ToneMapping,
    /// Dolby Vision's samples, reshaped into `rgb`.
    planes: frame::Video,
    rgb: frame::Video,
}

// SAFETY: the scalers are used by one thread at a time, the job's.
unsafe impl Send for Converter {}

impl Default for Converter {
    /// Fitting HDR to SDR by the video's own curves, else by Plays' first,
    /// till `set_tone` says otherwise.
    fn default() -> Self {
        let mut converter = Self {
            to_work: None,
            from_rgb: None,
            mapper: TvMapper::new(),
            tone: ToneMapping::default(),
            planes: frame::Video::empty(),
            rgb: frame::Video::empty(),
        };
        converter.set_tone(ToneMapping::default());
        converter
    }
}

impl Converter {
    /// Fit HDR to SDR as `tone` says from the next frame on.
    pub(crate) fn set_tone(&mut self, tone: ToneMapping) {
        self.tone = tone;
        self.mapper.set_tone_curve(tone.curve);
    }

    /// Converts a frame into another frame, at the size and in the format of
    /// the second frame.
    ///
    /// The result gets the tags of its colors: BT.709 for SDR, or BT.2020 with
    /// PQ for HDR10. `cropped` gives the pixels that were removed from the
    /// left, top, right and bottom of `from`. The black bars in its Dolby
    /// Vision metadata do not include this crop.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg cannot scale the frame.
    pub fn run(
        &mut self,
        from: &frame::Video,
        conversion: Conversion,
        cropped: [u32; 4],
        to: &mut frame::Video,
    ) -> Result<(), Error> {
        let (width, height) = (to.width(), to.height());
        let range = if Tags::of_frame(from).range == ffi::AVColorRange::AVCOL_RANGE_JPEG as u32 {
            color::Range::JPEG
        } else {
            color::Range::MPEG
        };
        if (self.rgb.width(), self.rgb.height()) != (width, height) {
            self.rgb = frame::Video::new(Pixel::RGB48LE, width, height);
        }
        let fitted = matches!(
            conversion,
            Conversion::ToSdr(_) | Conversion::Reshaped { hdr10: false, .. }
        );
        let (scene, shot) = if fitted && self.tone.own {
            (SceneCurve::of(from), ShotCurve::of_cropped(from, cropped))
        } else {
            (None, None)
        };
        self.mapper.set_curve(scene.as_ref());
        self.mapper.set_shot_curve(shot.as_ref());
        self.mapper.set_primaries(Primaries::of(from));
        let peak = match conversion {
            Conversion::ToSdr(transfer) => {
                // From its matrix, in the range the frame says, to RGB in
                // the same light and primaries, which swscale is told are
                // BT.2020's on both sides, so that it converts neither.
                let coding = Coding {
                    primaries: color::Primaries::BT2020,
                    transfer: match transfer {
                        Transfer::Pq => color::TransferCharacteristic::SMPTE2084,
                        Transfer::Hlg => color::TransferCharacteristic::ARIB_STD_B67,
                    },
                    space: matrix(from),
                    range,
                };
                coding.rgb().tag(&mut self.rgb);
                scaler(&mut self.to_work)?.run(&retagged(from, coding)?, &mut self.rgb)?;
                peak_nits(from)
            }
            Conversion::Reshaped { reshaping, .. } => {
                // Its samples aren't YCbCr: they're only scaled, never
                // converted, tagged alike on either side.
                let coding = Coding {
                    range,
                    ..Coding::HDR10
                };
                if (self.planes.width(), self.planes.height()) != (width, height) {
                    self.planes = frame::Video::new(Pixel::YUV444P16LE, width, height);
                }
                coding.tag(&mut self.planes);
                scaler(&mut self.to_work)?.run(&retagged(from, coding)?, &mut self.planes)?;
                reshaping.peak_nits()
            }
        };
        let out = self.convert(conversion, peak);

        // Into the matrix it's tagged with, in limited range.
        out.rgb().tag(&mut self.rgb);
        out.tag(to);
        scaler(&mut self.from_rgb)?.run(&self.rgb, to)
    }

    /// The frame as it was scaled, in `rgb`, or Dolby Vision's in `planes`,
    /// converted as `conversion` says into `rgb`, fitted to SDR by the
    /// video's `peak`, in nits, if it's known; how it's coded then.
    /// A shot's tone detail is worked out first, on the picture as it was
    /// scaled.
    pub(crate) fn convert(&mut self, conversion: Conversion, peak: Option<f32>) -> Coding {
        self.mapper.set_peak(peak);
        let (width, height) = (self.rgb.width() as usize, self.rgb.height() as usize);
        match conversion {
            Conversion::ToSdr(transfer) => {
                let (data, stride) =
                    ffmpeg_safe::plane(&self.rgb, 0).expect("a frame made here, stored top down");
                let picture = |y: usize| &data[y * stride..][..width * 6];
                self.mapper.ready_detail(transfer, width, height, picture);
                let mapper = &self.mapper;
                rows(&mut self.rgb, |y, row| mapper.row(transfer, y, row));
                Coding::SDR
            }
            Conversion::Reshaped { reshaping, hdr10 } => {
                let planes: [(&[u8], usize); 3] = std::array::from_fn(|i| {
                    ffmpeg_safe::plane(&self.planes, i).expect("a frame made here, stored top down")
                });
                // Two bytes a sample, where RGB48 has six a pixel.
                let lines =
                    |y: usize| planes.map(|(data, stride)| &data[y * stride..][..width * 2]);
                if !hdr10 {
                    self.mapper
                        .ready_reshaped_detail(reshaping, width, height, lines);
                }
                let mapper = &self.mapper;
                rows(&mut self.rgb, |y, row| {
                    if hdr10 {
                        mapper.reshaped_hdr10_row(reshaping, lines(y), row);
                    } else {
                        mapper.reshaped_row(reshaping, y, lines(y), row);
                    }
                });
                if hdr10 { Coding::HDR10 } else { Coding::SDR }
            }
        }
    }
}

#[cfg(any(test, feature = "testing"))]
impl Converter {
    /// Ready to `convert` `width × height` frames as they were scaled,
    /// their samples ramping along each row, each row's from a pixel
    /// further on than the one above, each channel's from a third of the
    /// way further on than the one before: RGB48 in `rgb`, and Dolby
    /// Vision's planes in `planes`, luma ramping and chroma around neutral,
    /// their codes in the top 10 bits.
    pub(crate) fn with_ramps(width: u32, height: u32) -> Self {
        let mut converter = Self {
            rgb: frame::Video::new(Pixel::RGB48LE, width, height),
            planes: frame::Video::new(Pixel::YUV444P16LE, width, height),
            ..Self::default()
        };
        let (width, height) = (width as usize, height as usize);
        let code = |x: usize, y: usize, c: usize| {
            ((x + y + c * width / 3) % width * 65535 / (width - 1).max(1)) as u16
        };
        let (data, stride) =
            ffmpeg_safe::plane_mut(&mut converter.rgb, 0).expect("a frame made here");
        for (y, row) in data.chunks_mut(stride).take(height).enumerate() {
            for (x, pixel) in row[..width * 6]
                .as_chunks_mut::<6>()
                .0
                .iter_mut()
                .enumerate()
            {
                for (c, sample) in pixel.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    *sample = code(x, y, c).to_le_bytes();
                }
            }
        }
        for c in 0..3 {
            let (data, stride) =
                ffmpeg_safe::plane_mut(&mut converter.planes, c).expect("a frame made here");
            for (y, row) in data.chunks_mut(stride).take(height).enumerate() {
                for (x, sample) in row[..width * 2]
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .enumerate()
                {
                    let code = if c == 0 {
                        code(x, y, 0)
                    } else {
                        26_000 + code(x, y, c) / 5
                    };
                    *sample = (code & !0x3f).to_le_bytes();
                }
            }
        }
        converter
    }

    /// How many pixels its frames have.
    pub(crate) fn pixels(&self) -> usize {
        self.rgb.width() as usize * self.rgb.height() as usize
    }
}

/// `convert` run on each of an RGB48 frame's rows, in parallel, with its
/// number and its pixels' bytes.
fn rows(rgb: &mut frame::Video, convert: impl Fn(usize, &mut [u8]) + Sync) {
    let (width, height) = (rgb.width() as usize, rgb.height() as usize);
    let (data, stride) =
        ffmpeg_safe::plane_mut(rgb, 0).expect("a frame made here, stored top down");
    data.par_chunks_mut(stride)
        .take(height)
        .enumerate()
        .for_each(|(y, row)| convert(y, &mut row[..width * 6]));
}

/// The scaler in `slot`, made if it isn't yet.
fn scaler(slot: &mut Option<Scaler>) -> Result<&mut Scaler, Error> {
    if slot.is_none() {
        *slot = Some(Scaler::new()?);
    }
    Ok(slot.as_mut().expect("the scaler was just made"))
}

/// FFmpeg's scaling of whole frames, slice-threaded, set up anew whenever
/// the frames it's given change. How each is tagged says how it's coded:
/// frames alike in primaries and transfer are only scaled, and their
/// matrix and range converted.
struct Scaler(NonNull<ffi::SwsContext>);

impl Scaler {
    fn new() -> Result<Self, Error> {
        // SAFETY: sws_alloc_context has no preconditions, and a context it
        // gives is ours to set before it's first used.
        unsafe {
            let context = NonNull::new(ffi::sws_alloc_context())
                .ok_or_else(|| Error::Encode("converting HDR: no scaler".into()))?;
            (*context.as_ptr()).flags = ffi::SwsFlags::SWS_BILINEAR as c_uint;
            // As many threads as there are cores.
            (*context.as_ptr()).threads = 0;
            Ok(Self(context))
        }
    }

    /// `from` scaled into `to`, whose pictures are allocated, each at the
    /// size, in the format and the colors it's tagged with.
    fn run(&mut self, from: &frame::Video, to: &mut frame::Video) -> Result<(), Error> {
        // SAFETY: the context is ours and both frames valid; FFmpeg checks
        // that one converts to the other, and writes within `to`'s
        // pictures.
        let result =
            unsafe { ffi::sws_scale_frame(self.0.as_ptr(), to.as_mut_ptr(), from.as_ptr()) };
        if result < 0 {
            return Err(Error::Encode(format!(
                "converting HDR: {}",
                ffmpeg::Error::from(result)
            )));
        }
        Ok(())
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        let mut context = self.0.as_ptr();
        // SAFETY: the context is ours, and freed only here.
        unsafe { ffi::sws_free_context(&mut context) };
    }
}

/// The matrix HDR `frame`'s YCbCr is decoded by: its own, as the player
/// takes it, else BT.2020's, as HDR10's and HLG's is, where it says none or
/// one swscale doesn't decode (BT.2020's constant luminance, whose weights
/// are the same).
pub(crate) fn matrix(frame: &frame::Video) -> color::Space {
    use ffi::AVColorSpace::*;
    let space = Tags::of_frame(frame).space;
    [
        AVCOL_SPC_BT709,
        AVCOL_SPC_FCC,
        AVCOL_SPC_BT470BG,
        AVCOL_SPC_SMPTE170M,
        AVCOL_SPC_SMPTE240M,
    ]
    .into_iter()
    .find(|known| *known as u32 == space)
    .map_or(color::Space::BT2020NCL, color::Space::from)
}

/// A new reference to `frame`'s pictures, tagged as `coding`.
fn retagged(frame: &frame::Video, coding: Coding) -> Result<frame::Video, Error> {
    let mut retagged = frame::Video::empty();
    // SAFETY: both frames are valid, and the new one empty; it refers to
    // the same pictures, which FFmpeg counts references to.
    let result = unsafe { ffi::av_frame_ref(retagged.as_mut_ptr(), frame.as_ptr()) };
    if result < 0 {
        return Err(Error::Encode(format!(
            "converting HDR: {}",
            ffmpeg::Error::from(result)
        )));
    }
    coding.tag(&mut retagged);
    Ok(retagged)
}

#[cfg(test)]
#[path = "tests/hdr.rs"]
pub(crate) mod tests;
