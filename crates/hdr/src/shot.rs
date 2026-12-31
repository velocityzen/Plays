//! The tone curve of Dolby Vision for a shot, from the RPU of a frame.
//!
//! The RPU has numbered blocks of metadata, which are called levels.
//! [`ShotCurve`] reads these:
//!
//! - Level 1 has the darkest, average and brightest signal of the shot, and
//!   level 3 has offsets to them.
//! - Levels 2 and 8 have trims, which are the corrections of a colorist for a
//!   display with a given peak.
//! - Level 5 has the black bars around the picture.
//! - Level 9 has the primaries of the mastering display.
//! - Level 10 has the peak, black and primaries of a display that level 8
//!   refers to.
//! - Level 254 is present if the metadata is for version 4.0 of the content
//!   mapping (CM).
//!
//! [`ShotFit`] is the curve for one screen. A picture is fitted in these
//! steps:
//!
//! 1. A curve in PQ goes through three anchors, which are the darkest, average
//!    and brightest signal. For CM v2.9, it is the curve of SMPTE ST 2094-10,
//!    with the anchors of US 9,961,237. For CM v4.0, it is the curve of US
//!    10,600,166, with the mid-tone contrast of level 8 (US 12,573,352).
//! 2. The trims apply, interpolated between the displays that they were made
//!    for (US 12,573,352).
//! 3. The saturation changes, as in equation 9 of ST 2094-10.
//! 4. The six-vector trims change the saturation and hue of single colors in
//!    ICtCp (US 11,803,948).
//! 5. A [`GamutSqueeze`] moves the colors into the gamut of the screen.
//!
//! The darkest signal goes to the black of the displays that the trims were
//! made for (ST 2094-10, Annex B). If there are several trims for the same
//! peak, the primaries of the screen select one. The SDR white of a screen is
//! 100 nits, because the trims are graded for it. A frame without a valid
//! level 1 has no curve.

#[cfg(feature = "frames")]
use ffmpeg_next::{frame, util::color};
#[cfg(feature = "frames")]
use ffmpeg_safe::{Colors, sys};

use std::sync::Arc;

#[cfg(feature = "frames")]
use crate::{
    BT709_LUMA, BT709_TO_LMS, D65, ICTCP_TO_LMS, LMS_TO_BT709, LMS_TO_ICTCP, SIX_VECTOR_HUES,
    Tables, Transfer, nits_to_pq, primaries_code,
};
use crate::{
    BT709_TO_BT2020, BT2020_TO_BT709, Gamut, GamutSqueeze, P3_TO_BT709, P3_TO_BT2020, PQ_C1, PQ_C2,
    PQ_C3, PQ_M1, PQ_M2, PQ_PEAK_NITS, REFERENCE_WHITE_NITS, Squeezes, pq_to_nits,
};

/// The value of [`ShotFit::picture`] for a frame without bars.
pub const WHOLE_PICTURE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// The part of a frame that the picture fills, from level 5 of the Dolby
/// Vision metadata.
///
/// It has the width of the black bar at each side in pixels, and the size of
/// the frame that they are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveArea {
    bars: [u16; 4],
    size: [u32; 2],
}

impl ActiveArea {
    /// Creates an area from the bars at the left, right, top and bottom, in
    /// pixels.
    ///
    /// `size` is the width and the height of the frame. Returns `None` if
    /// there are no bars, or if they leave no picture.
    pub fn new(bars: [u16; 4], size: [u32; 2]) -> Option<Self> {
        let [left, right, top, bottom] = bars.map(u32::from);
        let [width, height] = size;
        (bars != [0; 4] && left + right < width && top + bottom < height)
            .then_some(Self { bars, size })
    }

    /// Returns the bars at the left, right, top and bottom, in pixels.
    pub fn bars(&self) -> [u16; 4] {
        self.bars
    }

    /// Returns the left, top, right and bottom edges of the picture.
    ///
    /// They are shares of the width and the height of the frame, from 0 to 1.
    pub fn edges(&self) -> [f32; 4] {
        let [left, right, top, bottom] = self.bars.map(f32::from);
        let [width, height] = self.size.map(|side| side as f32);
        [
            left / width,
            top / height,
            1.0 - right / width,
            1.0 - bottom / height,
        ]
    }

    /// Returns the area for a frame that was cropped.
    ///
    /// The argument is the number of pixels that were removed from the left,
    /// top, right and bottom. Returns `None` if no bars are left, or no
    /// picture.
    pub fn cropped(self, [left, top, right, bottom]: [u32; 4]) -> Option<Self> {
        let less =
            |bar: u16, by: u32| u16::try_from(u32::from(bar).saturating_sub(by)).unwrap_or(0);
        let [bar_left, bar_right, bar_top, bar_bottom] = self.bars;
        let [width, height] = self.size;
        let size = [
            width.checked_sub(left + right)?,
            height.checked_sub(top + bottom)?,
        ];
        let bars = [
            less(bar_left, left),
            less(bar_right, right),
            less(bar_top, top),
            less(bar_bottom, bottom),
        ];
        Self::new(bars, size)
    }

    /// Returns the bars for a frame of another size, scaled and rounded to
    /// whole pixels.
    pub fn bars_in(&self, size: [u32; 2]) -> [u16; 4] {
        if size == self.size {
            return self.bars;
        }
        let scale = |bar: u16, to: u32, from: u32| {
            (f64::from(bar) * f64::from(to) / f64::from(from)).round() as u16
        };
        let [left, right, top, bottom] = self.bars;
        let ([width, height], [own_width, own_height]) = (size, self.size);
        [
            scale(left, width, own_width),
            scale(right, width, own_width),
            scale(top, height, own_height),
            scale(bottom, height, own_height),
        ]
    }
}

/// The maximum number of trims that a [`ShotCurve`] keeps.
pub const MAX_TRIMS: usize = 8;

/// The SDR white of a screen for Dolby Vision, in nits.
///
/// Dolby grades the trims for SDR on a display with a peak of 100 nits.
pub const GRADED_WHITE_NITS: f32 = 100.0;

/// The number of values that [`ShotFit::params`] returns.
pub const SHOT_PARAMS: usize = 32;

/// The number of values that [`Trim::values`] returns.
pub const TRIM_VALUES: usize = 21;

/// The index of the tone detail factor in the values of [`ShotFit::params`].
///
/// A renderer that does not blur the tone detail must set this value to 0.
pub const SHOT_DETAIL_PARAM: usize = 19;

/// Where a fitted curve's shader parameters have its six-vector trims:
/// their saturations, then their hues.
const VECTOR_PARAMS: usize = 20;

/// A screen's black, in nits.
pub(crate) const BLACK_NITS: f64 = 0.005;

/// The black of a display if the metadata does not give it, as a 12-bit PQ
/// code.
///
/// It is the code nearest to 0.005 nits.
pub const DEFAULT_BLACK: u16 = 62;

/// Level 10's index for primaries of its own, which Plays doesn't read: a
/// trim's display whose primaries aren't known is written with it, its
/// primaries left 0.
#[cfg(feature = "frames")]
const CUSTOM_PRIMARIES: u8 = 255;

/// A 12-bit PQ code's step, the least the anchors are apart.
const STEP: f64 = 1.0 / 4095.0;

/// A 12-bit code that leaves a trim or offset as it is.
const NEUTRAL: u16 = 2048;

/// The trims that leave a shot as it is: slope, offset, power, chroma
/// weight, saturation gain, mid-contrast, the six-vector trims, then tone
/// detail, then the display's black.
const NO_TRIMS: [f64; TRIM_VALUES - 1] = {
    let mut none = [0.0; TRIM_VALUES - 1];
    none[0] = 1.0;
    none[2] = 1.0;
    none
};

/// An 8-bit code that leaves a six-vector trim as it is.
const NEUTRAL_VECTOR: u8 = 128;

/// Where CM v4's curve keeps a shot's average, as a share of the screen's
/// range from its black: past it, the average moves toward the middle as
/// far as the shot's highlights or shadows need (US 10,600,166's cutoff).
const CUTOFF: f64 = 0.5;

/// The share of a shot's highlights and shadows CM v4's curve keeps room
/// for beyond its average.
const PRESERVED: f64 = 0.5;

/// The most CM v4's curve's slope at an anchor is, times the rise over the
/// run on either side, which keeps it climbing.
const STEEPEST: f64 = 3.0;

/// The first number level 8's blocks are given for the displays of a
/// curve put on a frame, each named by a level 10: none a preset's.
#[cfg(feature = "frames")]
const ATTACHED_DISPLAYS: u8 = 100;

/// The least Dolby Vision's tools give a shot's brightest, a 12-bit PQ
/// code: 100 nits, as dovi_tool clamps the levels it makes.
#[cfg(feature = "frames")]
const MIN_BRIGHTEST: u16 = 2081;

/// Steps in a fitted curve's table, over PQ signals.
#[cfg(feature = "frames")]
pub(crate) const TABLE_STEPS: usize = 4096;

/// The peaks of the displays level 8 names by number, in nits, as Dolby's
/// tools number them; level 10 says any others'.
#[cfg(feature = "frames")]
const PRESET_TARGETS: [(&[u8], f64); 7] = [
    (&[1], 100.0),
    (&[16, 18, 21], 48.0),
    (&[42], 108.0),
    (&[24, 25], 300.0),
    (&[27, 28], 600.0),
    (&[48, 49], 1000.0),
    (&[37, 38], 2000.0),
];

/// The primaries of a picture, of a screen, or of the display that a trim was
/// made for.
///
/// The numbers are those of the Dolby tools, which also have numbers for other
/// primaries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Primaries {
    /// Number 0: P3 with a D65 white, as in Display P3.
    DisplayP3,
    /// Number 1: BT.709.
    #[default]
    Bt709,
    /// Number 2: BT.2020.
    Bt2020,
}

impl Primaries {
    /// Returns the primaries with this number in the Dolby tools, or `None`
    /// for any other number.
    pub fn of_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::DisplayP3),
            1 => Some(Self::Bt709),
            2 => Some(Self::Bt2020),
            _ => None,
        }
    }

    /// Returns the number of the primaries in the Dolby tools.
    pub fn index(self) -> u8 {
        match self {
            Self::DisplayP3 => 0,
            Self::Bt709 => 1,
            Self::Bt2020 => 2,
        }
    }

    /// Returns the primaries of an HDR picture from the color tags of `frame`.
    ///
    /// They are BT.2020 if the frame has no such tag or a different one,
    /// because HDR10 and HLG use them.
    #[cfg(feature = "frames")]
    pub fn of(frame: &frame::Video) -> Self {
        match Colors::of_frame(frame).primaries {
            color::Primaries::SMPTE432 => Self::DisplayP3,
            color::Primaries::BT709 => Self::Bt709,
            _ => Self::Bt2020,
        }
    }

    /// Returns the matrix from linear RGB in these primaries to linear BT.2020
    /// RGB, by rows.
    pub fn to_bt2020(self) -> &'static [[f32; 3]; 3] {
        match self {
            Self::DisplayP3 => &P3_TO_BT2020,
            Self::Bt709 => &BT709_TO_BT2020,
            Self::Bt2020 => &IDENTITY,
        }
    }

    /// Returns the matrix from linear RGB in these primaries to linear BT.709
    /// RGB, by rows. sRGB has the same primaries as BT.709.
    pub fn to_bt709(self) -> &'static [[f32; 3]; 3] {
        match self {
            Self::DisplayP3 => &P3_TO_BT709,
            Self::Bt709 => &IDENTITY,
            Self::Bt2020 => &BT2020_TO_BT709,
        }
    }
}

/// The matrix that changes nothing.
const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The version of the Dolby content mapping (CM) that the metadata of a shot
/// is made for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CmVersion {
    /// CM v2.9, with the curve of SMPTE ST 2094-10 and the trims of level 2.
    #[default]
    V2_9,
    /// CM v4.0, with its own curve and the trims of level 8.
    ///
    /// An RPU for this version has a level 254.
    V4_0,
}

/// The corrections that a colorist made to a shot for one display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trim {
    /// The peak of the display, as a 12-bit PQ code.
    pub target: u16,
    /// The slope, offset, power, chroma weight and saturation gain, as 12-bit
    /// codes.
    ///
    /// A code of 2048 changes nothing.
    pub codes: [u16; 5],
    /// The mid-tone contrast from level 8, as a 12-bit code.
    ///
    /// A code of 2048 changes nothing.
    pub mid_contrast: u16,
    /// The six-vector trims from level 8: six saturations, then six hues.
    ///
    /// The six values are for BT.709 red, yellow, green, cyan, blue and
    /// magenta. They are 8-bit codes, and 128 changes nothing.
    pub vectors: [[u8; 6]; 2],
    /// The amount of flattened local contrast to add back (`ms_weight`).
    ///
    /// This code divided by 4096 is the `ToneDetailFactor` of ATSC A/341. A
    /// code of 0 adds nothing.
    pub tone_detail: u16,
    /// The black of the display from level 10, as a 12-bit PQ code.
    ///
    /// It is [`DEFAULT_BLACK`] if the metadata does not give it.
    pub black: u16,
    /// The primaries of the display from level 10, or `None` if they are not
    /// known.
    pub primaries: Option<Primaries>,
}

impl Trim {
    /// Creates a trim with these codes, for a display with the peak `target`.
    ///
    /// The mid-tone contrast, the six-vector trims and the tone detail change
    /// nothing. The black is [`DEFAULT_BLACK`], and the primaries are not
    /// known.
    pub fn new(target: u16, codes: [u16; 5]) -> Self {
        Self {
            target,
            codes,
            mid_contrast: NEUTRAL,
            vectors: [[NEUTRAL_VECTOR; 6]; 2],
            tone_detail: 0,
            black: DEFAULT_BLACK,
            primaries: None,
        }
    }

    /// Converts the codes to the values that [`fit`] takes.
    ///
    /// The values are, in this order:
    ///
    /// - The peak of the display, as a PQ signal.
    /// - The slope, offset, power, chroma weight and saturation gain (ETSI TS
    ///   103 572, section 4.3).
    /// - The mid-tone contrast, which is added to the slope of the curve at
    ///   the average of the shot.
    /// - Six saturations, from -1 to less than 1. Each one is added to 1 to
    ///   scale the chroma.
    /// - Six hues, from -0.5 to less than 0.5. Each one is the sine of the
    ///   angle to turn the hue by.
    /// - The tone detail factor, from 0 to 1.
    /// - The black of the display as a PQ signal, minus the signal of
    ///   [`DEFAULT_BLACK`].
    ///
    /// A slope and a power of 1 change nothing. For the other corrections,
    /// that value is 0.
    pub fn values(&self) -> [f32; TRIM_VALUES] {
        let [slope, offset, power, chroma, saturation] = self.codes.map(|c| f32::from(c) / 4096.0);
        let [saturations, hues] = self.vectors;
        let vector = |code: u8, scale: f32| (f32::from(code) - f32::from(NEUTRAL_VECTOR)) / scale;
        let mut values = [0.0; TRIM_VALUES];
        values[..7].copy_from_slice(&[
            f32::from(self.target) / 4095.0,
            slope + 0.5,
            offset - 0.5,
            power + 0.5,
            chroma - 0.5,
            saturation - 0.5,
            (f32::from(self.mid_contrast) - f32::from(NEUTRAL)) / 4096.0,
        ]);
        values[7..13].copy_from_slice(&saturations.map(|code| vector(code, 128.0)));
        values[13..19].copy_from_slice(&hues.map(|code| vector(code, 256.0)));
        values[19] = (f32::from(self.tone_detail) / 4096.0).min(1.0);
        values[20] = (f32::from(self.black) - f32::from(DEFAULT_BLACK)) / 4095.0;
        values
    }
}

/// The Dolby Vision tone curve of a shot, as the RPU of a frame gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShotCurve {
    /// The darkest, average and brightest signal of the shot (level 1), as
    /// 12-bit PQ codes.
    ///
    /// They are measured on the brightest channel of each pixel.
    pub level1: [u16; 3],
    /// The offsets to `level1` (level 3), as 12-bit codes.
    ///
    /// A code of 2048 changes nothing.
    pub level3: [u16; 3],
    /// The peak of the mastering display, as a 12-bit PQ code.
    pub mastered: u16,
    /// The version of the content mapping, which selects the curve.
    pub version: CmVersion,
    /// The gamut of the mastering display (level 9), or `None` if it is not
    /// known.
    pub mastering: Option<Gamut>,
    /// The part of the frame that the picture fills (level 5), or `None` if
    /// there are no bars.
    pub active: Option<ActiveArea>,
    /// Trims for displays, the dimmest first: `count` of them.
    trims: [Trim; MAX_TRIMS],
    count: usize,
}

impl ShotCurve {
    /// Creates a curve for CM v2.9 from its levels and trims.
    ///
    /// The curve sorts the trims by the peak of their display, with the
    /// dimmest first. It keeps at most [`MAX_TRIMS`] of them, and only the
    /// first one for each combination of peak and primaries. It ignores a trim
    /// for a display with a peak of 0.
    pub fn new(level1: [u16; 3], level3: [u16; 3], mastered: u16, trims: &[Trim]) -> Self {
        let mut kept = [Trim::new(0, [NEUTRAL; 5]); MAX_TRIMS];
        let mut count = 0;
        for trim in trims {
            if count == MAX_TRIMS || trim.target == 0 {
                continue;
            }
            let display = |trim: &Trim| (trim.target, trim.primaries);
            if kept[..count]
                .iter()
                .all(|kept| display(kept) != display(trim))
            {
                kept[count] = *trim;
                count += 1;
            }
        }
        kept[..count].sort_by_key(|trim| trim.target);
        Self {
            level1,
            level3,
            mastered,
            version: CmVersion::V2_9,
            mastering: None,
            active: None,
            trims: kept,
            count,
        }
    }

    /// Returns this curve for another version of the content mapping.
    pub fn for_version(self, version: CmVersion) -> Self {
        Self { version, ..self }
    }

    /// Returns this curve for another gamut of the mastering display.
    pub fn mastered_in(self, mastering: Option<Gamut>) -> Self {
        Self { mastering, ..self }
    }

    /// Returns this curve for another part of the frame that the picture
    /// fills.
    pub fn filling(self, active: Option<ActiveArea>) -> Self {
        Self { active, ..self }
    }

    /// Reads the curve from the RPU of `frame`.
    ///
    /// The trims depend on the version of the content mapping. CM v4.0 uses
    /// level 8, or level 2 if there is no level 8. CM v2.9 uses level 2, and
    /// level 8 only for display peaks that level 2 does not have.
    ///
    /// Level 8 refers to its display by a number. The number is that of a
    /// preset with a known peak, or that of a level 10 with the peak, black
    /// and primaries. Dolby does not publish the black and primaries of the
    /// presets, so they are not known here.
    ///
    /// Returns `None` in these cases:
    ///
    /// - The frame has no RPU, or its RPU has no level 1.
    /// - The values of level 1 are not in order, or the brightest one is below
    ///   100 nits.
    /// - The frame is HLG, because the curves are not made for it.
    #[cfg(feature = "frames")]
    pub fn of(frame: &frame::Video) -> Option<Self> {
        Self::of_cropped(frame, [0; 4])
    }

    /// Reads the curve from the RPU of a frame that was cropped.
    ///
    /// `crop` is the number of pixels that were removed from the left, top,
    /// right and bottom. The bars in the metadata are for the frame before the
    /// crop, and the function adjusts them. In all other ways, it is the same
    /// as [`of`](Self::of).
    #[cfg(feature = "frames")]
    pub fn of_cropped(frame: &frame::Video, crop: [u32; 4]) -> Option<Self> {
        if Transfer::of(frame) == Some(Transfer::Hlg) {
            return None;
        }
        let rpu = ffmpeg_safe::rpu(frame)?;
        let level1 = rpu
            .level1
            .filter(|l1| keeps_the_rules([l1.min_pq, l1.avg_pq, l1.max_pq]))?;
        let level3 = rpu
            .block::<sys::DmLevel3>()
            .map_or([NEUTRAL; 3], |offsets| {
                [
                    offsets.min_pq_offset,
                    offsets.avg_pq_offset,
                    offsets.max_pq_offset,
                ]
            });
        let version = if rpu.block::<sys::DmLevel254>().is_some() {
            CmVersion::V4_0
        } else {
            CmVersion::V2_9
        };
        let level2 = rpu.blocks::<sys::DmLevel2>().map(|trim| Trim {
            // -1 is none.
            tone_detail: u16::try_from(trim.ms_weight).unwrap_or(0),
            ..Trim::new(
                trim.target_max_pq,
                [
                    trim.trim_slope,
                    trim.trim_offset,
                    trim.trim_power,
                    trim.trim_chroma_weight,
                    trim.trim_saturation_gain,
                ],
            )
        });
        let level8 = rpu.blocks::<sys::DmLevel8>().filter_map(|trim| {
            let index = trim.target_display_index;
            let preset = PRESET_TARGETS
                .iter()
                .find(|(indices, _)| indices.contains(&index))
                .map(|&(_, nits)| (pq_signal(nits) * 4095.0).round() as u16);
            let display = rpu
                .blocks::<sys::DmLevel10>()
                .find(|display| display.target_display_index == index)
                .filter(|_| preset.is_none());
            let target = preset.or(display.map(|display| display.target_max_pq))?;
            Some(Trim {
                target,
                black: display.map_or(DEFAULT_BLACK, |display| display.target_min_pq),
                primaries: display.and_then(display_primaries),
                codes: [
                    trim.trim_slope,
                    trim.trim_offset,
                    trim.trim_power,
                    trim.trim_chroma_weight,
                    trim.trim_saturation_gain,
                ],
                mid_contrast: mid_contrast(trim),
                vectors: [trim.saturation_vector_field, trim.hue_vector_field].map(|codes| {
                    if codes == [0; 6] {
                        [NEUTRAL_VECTOR; 6]
                    } else {
                        codes
                    }
                }),
                tone_detail: trim.ms_weight,
            })
        });
        let trims = trims_of(version, level2, level8);
        let mastering = rpu.block::<sys::DmLevel9>().and_then(mastering_gamut);
        let active = rpu
            .block::<sys::DmLevel5>()
            .and_then(|level5| active_area(level5, frame, crop));
        let curve = Self::new(
            [level1.min_pq, level1.avg_pq, level1.max_pq],
            level3,
            rpu.color.source_max_pq,
            &trims,
        );
        Some(
            curve
                .for_version(version)
                .mastered_in(mastering)
                .filling(active),
        )
    }

    /// Returns the trims, with the dimmest display first.
    pub fn trims(&self) -> &[Trim] {
        &self.trims[..self.count]
    }

    /// Returns the darkest, average and brightest signal of the shot, as PQ
    /// signals.
    ///
    /// They include the offsets of level 3.
    pub fn signals(&self) -> [f32; 3] {
        let mut signals = [0.0; 3];
        for (signal, (&code, &offset)) in
            signals.iter_mut().zip(self.level1.iter().zip(&self.level3))
        {
            *signal = (f32::from(code) / 4095.0 + f32::from(offset) / 2048.0 - 1.0).clamp(0.0, 1.0);
        }
        signals
    }

    /// Returns the peak of the mastering display, as a PQ signal.
    pub fn mastered_signal(&self) -> f32 {
        f32::from(self.mastered) / 4095.0
    }

    /// Returns the trims for a screen with the primaries `screen`, with the
    /// dimmest display first.
    ///
    /// There is one trim for each display peak. It is the one for these
    /// primaries, or the first one if there is none for them.
    pub fn trims_for(&self, screen: Primaries) -> Vec<Trim> {
        let mut chosen: Vec<Trim> = Vec::with_capacity(self.count);
        for trim in self.trims() {
            match chosen.last_mut() {
                Some(last) if last.target == trim.target => {
                    if last.primaries != Some(screen) && trim.primaries == Some(screen) {
                        *last = *trim;
                    }
                }
                _ => chosen.push(*trim),
            }
        }
        chosen
    }

    /// Returns the squeeze of the colors into the gamut of a screen with the
    /// primaries `screen`.
    ///
    /// The squeeze comes from `squeezes`, which keeps it for the next frames.
    /// Returns `None` if the gamut of the mastering display is not known, or
    /// if it fits in that of the screen.
    pub fn squeeze(&self, screen: Primaries, squeezes: &mut Squeezes) -> Option<Arc<GamutSqueeze>> {
        squeezes.squeeze(self.mastering?, screen)
    }

    /// Fits the curve to a screen with a peak of `display` nits and the
    /// primaries `screen`.
    ///
    /// The SDR white of the screen is [`GRADED_WHITE_NITS`].
    pub fn fitted(&self, display: f32, screen: Primaries) -> ShotFit {
        let trims: Vec<[f32; TRIM_VALUES]> =
            self.trims_for(screen).iter().map(Trim::values).collect();
        let fitted = fit(
            self.version,
            self.signals(),
            self.mastered_signal(),
            &trims,
            display,
        );
        ShotFit {
            picture: self.active.map_or(WHOLE_PICTURE, |active| active.edges()),
            ..fitted
        }
    }

    /// Writes the curve to `frame` as an RPU.
    ///
    /// Use it for a picture that was read back from the GPU, so that
    /// [`of`](Self::of) can read the curve again. The RPU is not complete. Its
    /// header, its reshaping curves and its colors are 0, except for the peak
    /// of the mastering display.
    ///
    /// Each trim becomes a level 8, with a level 10 for its display. Returns
    /// `false` if FFmpeg cannot allocate the metadata.
    #[must_use]
    #[cfg(feature = "frames")]
    pub fn attach(&self, frame: &mut frame::Video) -> bool {
        // SAFETY: all-zero is valid for these plain structs.
        let header: sys::RpuDataHeader = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        let mapping: Box<sys::DataMapping> = Box::new(unsafe { std::mem::zeroed() });
        // SAFETY: as above.
        let mut color: sys::ColorMetadata = unsafe { std::mem::zeroed() };
        color.source_max_pq = self.mastered;
        let [min_pq, avg_pq, max_pq] = self.level1;
        let [min_pq_offset, avg_pq_offset, max_pq_offset] = self.level3;
        let mut blocks = vec![
            Block::L1(sys::DmLevel1 {
                min_pq,
                max_pq,
                avg_pq,
            }),
            Block::L3(sys::DmLevel3 {
                min_pq_offset,
                max_pq_offset,
                avg_pq_offset,
            }),
        ];
        if let Some(mastering) = self.mastering {
            // White's x and y, then red's, green's and blue's, as rationals.
            let mut primaries = [[0; 2]; 8];
            if let Some([red, green, blue]) = mastering.own() {
                let white = D65.map(primaries_code);
                let codes = [white, red, green, blue].into_iter().flatten();
                for (rational, code) in primaries.iter_mut().zip(codes) {
                    *rational = [i32::from(code), 32767];
                }
            }
            blocks.push(Block::L9(sys::DmLevel9 {
                source_primary_index: mastering.index(),
                source_display_primaries: primaries,
            }));
        }
        if let Some(active) = self.active {
            let [left, right, top, bottom] = active.bars_in([frame.width(), frame.height()]);
            blocks.push(Block::L5(sys::DmLevel5 {
                left_offset: left,
                right_offset: right,
                top_offset: top,
                bottom_offset: bottom,
            }));
        }
        for (display, trim) in (ATTACHED_DISPLAYS..).zip(self.trims()) {
            let [slope, offset, power, chroma, saturation] = trim.codes;
            blocks.push(Block::L8(sys::DmLevel8 {
                target_display_index: display,
                trim_slope: slope,
                trim_offset: offset,
                trim_power: power,
                trim_chroma_weight: chroma,
                trim_saturation_gain: saturation,
                ms_weight: trim.tone_detail,
                target_mid_contrast: trim.mid_contrast,
                clip_trim: NEUTRAL,
                saturation_vector_field: trim.vectors[0],
                hue_vector_field: trim.vectors[1],
            }));
            blocks.push(Block::L10(sys::DmLevel10 {
                target_display_index: display,
                target_max_pq: trim.target,
                target_min_pq: trim.black,
                target_primary_index: trim.primaries.map_or(CUSTOM_PRIMARIES, Primaries::index),
                target_display_primaries: [[0; 2]; 8],
            }));
        }
        if self.version == CmVersion::V4_0 {
            blocks.push(Block::L254(sys::DmLevel254 {
                dm_mode: 0,
                dm_version_index: 2,
            }));
        }
        attach_rpu(frame, &header, &mapping, &color, &blocks)
    }
}

/// The gamut of the display a video was mastered on, as `level9` gives it;
/// none where it isn't one Dolby's tools number, or its own primaries make
/// none.
#[cfg(feature = "frames")]
pub(crate) fn mastering_gamut(level9: &sys::DmLevel9) -> Option<Gamut> {
    let [_, red, green, blue] = primaries_codes(level9.source_display_primaries);
    Gamut::of_level9(level9.source_primary_index, [red, green, blue])
}

/// The primaries of the display a level 10 describes, if they're a
/// screen's: as it numbers them, or as its own are, with D65's white,
/// within a code of each x and y.
#[cfg(feature = "frames")]
fn display_primaries(level10: &sys::DmLevel10) -> Option<Primaries> {
    let [white, red, green, blue] = primaries_codes(level10.target_display_primaries);
    let gamut = Gamut::of_level9(level10.target_primary_index, [red, green, blue])?;
    let d65 = D65.map(primaries_code);
    let white_d65 = (white.iter().zip(d65)).all(|(&code, d65)| code.abs_diff(d65) <= 1);
    gamut
        .screen_primaries()
        .filter(|_| gamut.own().is_none() || white_d65)
}

/// Level 9's or 10's primaries of their own, white's, then red's, green's
/// and blue's x and y, each a rational, as the codes nearest: 0 for a
/// denominator of 0, as FFmpeg leaves a block too short to have them.
#[cfg(feature = "frames")]
fn primaries_codes(rationals: [[i32; 2]; 8]) -> [[i16; 2]; 4] {
    let code = |[numerator, denominator]: [i32; 2]| {
        if denominator == 0 {
            0
        } else {
            primaries_code(f64::from(numerator) / f64::from(denominator))
        }
    };
    [0, 1, 2, 3].map(|i| [code(rationals[2 * i]), code(rationals[2 * i + 1])])
}

/// Level 8's mid-contrast code, 2048 where its block is too short to have
/// it: FFmpeg leaves the fields a short block lacks at 0, so a 0 with
/// nothing after it is none. Six-vector codes all 0 are none the same way.
#[cfg(feature = "frames")]
fn mid_contrast(trim: &sys::DmLevel8) -> u16 {
    let after = trim.clip_trim != 0
        || trim.saturation_vector_field != [0; 6]
        || trim.hue_vector_field != [0; 6];
    if trim.target_mid_contrast == 0 && !after {
        NEUTRAL
    } else {
        trim.target_mid_contrast
    }
}

/// Whether a shot's level 1, its darkest, average and brightest as 12-bit PQ
/// codes, is in order, its brightest no less than Dolby Vision's tools give
/// it; a shot's curve isn't made of one that isn't.
#[cfg(feature = "frames")]
fn keeps_the_rules([darkest, average, brightest]: [u16; 3]) -> bool {
    darkest <= average && average <= brightest && (MIN_BRIGHTEST..=4095).contains(&brightest)
}

/// The Dolby Vision curve of a shot, fitted to a screen.
///
/// It converts the brightest channel of a pixel from a PQ signal of the video
/// to a PQ signal of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotFit {
    /// The curve through the anchors of the shot.
    pub shape: ShotShape,
    /// The black and the peak of the screen, as PQ signals.
    pub target: [f32; 2],
    /// The trims for the screen: slope, offset, power, chroma weight and
    /// saturation gain.
    pub trims: [f32; 5],
    /// The six-vector trims for the screen: six saturations, then six hues.
    ///
    /// See [`Trim::values`].
    pub vectors: [[f32; 6]; 2],
    /// The tone detail factor for the screen, from 0 (none) to 1.
    pub detail: f32,
    /// The left, top, right and bottom edges of the picture, as shares of the
    /// width and height of the frame.
    ///
    /// The blur of the tone detail does not go past them. See
    /// [`ActiveArea::edges`].
    pub picture: [f32; 4],
    /// The peak of the screen relative to its SDR white.
    pub peak_light: f32,
    /// The SDR white of the screen, in nits.
    pub white: f32,
}

/// The curve through the anchors of a shot, for PQ signals.
///
/// It does not include the trims, or the limits at the black and the peak of
/// the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShotShape {
    /// The curve of SMPTE ST 2094-10, `(c1 + c2 u) / (1 + c3 u)`.
    ///
    /// `u` is the distance of a signal from the darkest signal of the shot.
    Rational {
        /// The darkest and the brightest signal of the shot.
        ///
        /// Signals outside them are limited to them.
        source: [f32; 2],
        /// The values of `c1`, `c2` and `c3`.
        ///
        /// `c1` is the result for the darkest signal.
        coefficients: [f32; 3],
    },
    /// The curve of CM v4.0: cubic Hermite splines between the anchors, and
    /// straight lines outside them.
    Spline {
        /// The darkest, average and brightest signal of the shot.
        source: [f32; 3],
        /// The results of the curve for them.
        target: [f32; 3],
        /// The slopes of the curve at them.
        slopes: [f32; 3],
    },
}

impl ShotShape {
    /// Returns the darkest and the brightest signal that the curve was fitted
    /// for.
    pub fn ends(&self) -> [f32; 2] {
        match *self {
            Self::Rational { source, .. } => source,
            Self::Spline {
                source: [x1, _, x3],
                ..
            } => [x1, x3],
        }
    }

    /// Returns the result of the curve for the signal `x`, without the limits
    /// of the screen.
    pub fn at(&self, x: f32) -> f32 {
        match *self {
            Self::Rational {
                source: [low, high],
                coefficients: [c1, c2, c3],
            } => {
                let u = x.clamp(low, high) - low;
                (c1 + c2 * u) / (1.0 + c3 * u)
            }
            Self::Spline {
                source: [x1, x2, x3],
                target: [y1, y2, y3],
                slopes: [s1, s2, s3],
            } => {
                if x <= x1 {
                    return y1 + (x - x1) * s1;
                }
                if x >= x3 {
                    return y3 + (x - x3) * s3;
                }
                if x < x2 {
                    hermite(x, [x1, x2], [y1, y2], [s1, s2])
                } else {
                    hermite(x, [x2, x3], [y2, y3], [s2, s3])
                }
            }
        }
    }
}

/// Hermite's cubic from `(xa, ya)` to `(xb, yb)`, its slopes there `sa` and
/// `sb`, at `x` between them (US 10,600,166's equation 3).
#[inline]
fn hermite(x: f32, [xa, xb]: [f32; 2], [ya, yb]: [f32; 2], [sa, sb]: [f32; 2]) -> f32 {
    let run = xb - xa;
    let t = (x - xa) / run;
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * ya
        + (t3 - 2.0 * t2 + t) * run * sa
        + (-2.0 * t3 + 3.0 * t2) * yb
        + (t3 - t2) * run * sb
}

impl ShotFit {
    /// Fits a PQ signal of the brightest channel of a pixel to the screen,
    /// with the trims.
    ///
    /// The result is a PQ signal of the screen.
    pub fn signal(&self, x: f32) -> f32 {
        let [black, peak] = self.target;
        let [slope, offset, power, ..] = self.trims;
        let y = self.shape.at(x).clamp(black, peak);
        let range = peak - black;
        let trimmed = (slope * (y - black) / range + offset)
            .clamp(0.0, 1.0)
            .powf(power);
        black + trimmed * range
    }

    /// Fits a PQ signal to the screen as [`signal`](Self::signal) does, with
    /// tone detail.
    ///
    /// The second argument has two values for the pixel. The first is the
    /// difference between the input and the fitted signal, blurred over the
    /// picture. The second is the share of the tone detail to keep. The shader
    /// function `shot_detail` calculates both.
    pub fn detailed_signal(&self, x: f32, [blurred, kept]: [f32; 2]) -> f32 {
        let fitted = self.signal(x);
        let kept = self.detail * kept;
        if kept <= 0.0 {
            return fitted;
        }
        let [black, peak] = self.target;
        (fitted + kept * (x - fitted - blurred)).clamp(black, peak)
    }

    /// Fits the brightest channel of a pixel to the screen, as light, before
    /// the saturation trim.
    ///
    /// The input is relative to an SDR white of 203 nits. The result is
    /// relative to the SDR white of the screen.
    pub fn light(&self, light: f32) -> f32 {
        self.detailed_light(light, [0.0; 2])
    }

    /// Fits light to the screen as [`light`](Self::light) does, with tone
    /// detail.
    ///
    /// `detail` is the same as the second argument of
    /// [`detailed_signal`](Self::detailed_signal).
    pub fn detailed_light(&self, light: f32, detail: [f32; 2]) -> f32 {
        let x = crate::nits_to_pq(light * REFERENCE_WHITE_NITS);
        pq_to_nits(self.detailed_signal(x, detail)) / self.white
    }

    /// Returns the parameters for the shaders.
    ///
    /// The values are, in this order:
    ///
    /// - The type of the curve: 1 for ST 2094-10, or 2 for CM v4.0.
    /// - The darkest and the brightest signal of the shot.
    /// - The three coefficients of the ST 2094-10 curve, or the three results
    ///   of the CM v4.0 curve.
    /// - The black and the peak of the screen, as PQ signals.
    /// - The five trims.
    /// - The peak of the screen relative to its SDR white, and that white in
    ///   nits.
    /// - The average signal of the shot and the three slopes, which are 0 for
    ///   ST 2094-10.
    /// - The tone detail factor, at the index [`SHOT_DETAIL_PARAM`].
    /// - The six-vector trims: six saturations, then six hues.
    pub fn params(&self) -> [f32; SHOT_PARAMS] {
        let mut params = [0.0; SHOT_PARAMS];
        match self.shape {
            ShotShape::Rational {
                source,
                coefficients,
            } => {
                params[0] = 1.0;
                params[1..3].copy_from_slice(&source);
                params[3..6].copy_from_slice(&coefficients);
            }
            ShotShape::Spline {
                source: [x1, x2, x3],
                target,
                slopes,
            } => {
                params[0] = 2.0;
                params[1..3].copy_from_slice(&[x1, x3]);
                params[3..6].copy_from_slice(&target);
                params[15] = x2;
                params[16..19].copy_from_slice(&slopes);
            }
        }
        params[6..8].copy_from_slice(&self.target);
        params[8..13].copy_from_slice(&self.trims);
        params[13] = self.peak_light;
        params[14] = self.white;
        params[SHOT_DETAIL_PARAM] = self.detail;
        params[VECTOR_PARAMS..VECTOR_PARAMS + 6].copy_from_slice(&self.vectors[0]);
        params[VECTOR_PARAMS + 6..].copy_from_slice(&self.vectors[1]);
        params
    }
}

/// Fits the curve of a shot to a screen.
///
/// - `shot` has the darkest, average and brightest signal of the shot, as PQ
///   signals.
/// - `mastered` is the peak of the mastering display, as a PQ signal.
/// - `trims` has the result of [`Trim::values`] for each trim. There must be
///   one trim for each display peak, with the dimmest display first.
/// - `display` is the peak of the screen in nits.
///
/// The SDR white of the screen is [`GRADED_WHITE_NITS`]. Its black is that of
/// the displays of the trims, interpolated in the same way as the trims.
pub fn fit(
    version: CmVersion,
    shot: [f32; 3],
    mastered: f32,
    trims: &[[f32; TRIM_VALUES]],
    display: f32,
) -> ShotFit {
    fit_under(version, shot, mastered, trims, display, GRADED_WHITE_NITS)
}

/// As `fit`, to a screen whose SDR white is `white` nits.
pub(crate) fn fit_under(
    version: CmVersion,
    shot: [f32; 3],
    mastered: f32,
    trims: &[[f32; TRIM_VALUES]],
    display: f32,
    white: f32,
) -> ShotFit {
    let [low, mid, high] = shot.map(f64::from);
    let screens_black = pq_signal(BLACK_NITS);
    let screen = pq_signal(f64::from(display)).max(screens_black + 4.0 * STEP);
    let mixed = trims_at(trims, f64::from(mastered), screen);
    // The black of the displays the trims were made for, as theirs mix:
    // under the screen's peak, which a display's black past it doesn't
    // raise.
    let black =
        (screens_black + f64::from(mixed[19])).clamp(0.0, (screen - 4.0 * STEP).max(screens_black));
    let peak = screen;
    // The shot's anchors, strictly climbing, a step apart at least. (Each
    // kept under its upper bound last: rounding may put its lower bound a
    // hair above.)
    let x1 = low.clamp(0.0, 1.0 - 2.0 * STEP);
    let x3 = high.max(x1 + 2.0 * STEP).min(1.0);
    let x2 = mid.max(x1 + STEP).min(x3 - STEP);
    let [slope, offset, power, chroma, saturation, contrast] = [0, 1, 2, 3, 4, 5].map(|i| mixed[i]);
    let vectors = [6, 12].map(|from| std::array::from_fn(|i| mixed[from + i]));
    let detail = mixed[18];
    let shape = match version {
        CmVersion::V2_9 => rational([x1, x2, x3], black, peak),
        CmVersion::V4_0 => spline([x1, x2, x3], black, peak, f64::from(contrast)),
    };
    ShotFit {
        shape,
        target: [black as f32, peak as f32],
        trims: [slope, offset, power, chroma, saturation],
        vectors,
        detail,
        picture: WHOLE_PICTURE,
        peak_light: (pq_nits(peak) / f64::from(white)) as f32,
        white,
    }
}

/// ST 2094-10's curve through a shot's anchors `x`, to a screen from
/// `black` to `peak`: the screen's, the shot darkened halfway to the
/// screen's middle where its average is above it (US 9,961,237, equations
/// 3 to 5), strictly climbing, a step apart at least.
fn rational([x1, x2, x3]: [f64; 3], black: f64, peak: f64) -> ShotShape {
    let shift = ((x2 - (black + peak) / 2.0) / 2.0).max(0.0);
    let y1 = (x1 - shift).max(black).min(peak - 2.0 * STEP);
    let y3 = (x3 - shift).max(y1 + 2.0 * STEP).min(peak);
    let y2 = (x2 - shift).max(y1 + STEP).min(y3 - STEP);
    // Through (0, y1): c2 - c3 y = the slope from there to each other
    // anchor.
    let (u2, u3) = (x2 - x1, x3 - x1);
    let (s2, s3) = ((y2 - y1) / u2, (y3 - y1) / u3);
    let c3 = (s2 - s3) / (y3 - y2);
    let c2 = s2 + c3 * y2;
    ShotShape::Rational {
        source: [x1 as f32, x3 as f32],
        coefficients: [y1 as f32, c2 as f32, c3 as f32],
    }
}

/// Dolby's CM v4 curve (US 10,600,166) through a shot's anchors `x`, a
/// step apart at least, to a screen from `black` to `peak`, its slope at
/// the shot's average steeper by `contrast` (US 12,573,352's equation 4).
fn spline([x1, x2, x3]: [f64; 3], black: f64, peak: f64, contrast: f64) -> ShotShape {
    // The average kept, unless it's past the cutoff and the shot's
    // highlights, or its shadows, wouldn't fit beyond it: then moved from
    // that end as far as the share of them kept needs, never past the
    // cutoff (Table 1, the variant that keeps the curve climbing).
    let range = peak - black;
    let middle = (x2 - black) / range;
    let head = (x3 - x2) / range;
    let tail = (x2 - x1) / range;
    let down = (middle - CUTOFF)
        .max(0.0)
        .min((head * PRESERVED + middle - 1.0).max(0.0));
    let up = (CUTOFF - middle)
        .max(0.0)
        .min((tail * PRESERVED - middle).max(0.0));
    let y2 = x2 + (up - down) * range;
    // The darkest and brightest as far from it as they were, within the
    // screen.
    let y3 = (y2 + x3 - x2).min(peak);
    let y1 = (y2 - x2 + x1).max(black);
    // Slopes: the rise over the run below the average squared, above it to
    // the fourth power and no more than 1; at the average, the diagonal's,
    // moved as far as it went, and the mid-contrast. None more than
    // `STEEPEST` times the rise over the run beside it, which keeps the
    // curve climbing (its equation 4).
    let (below, above) = ((y2 - y1) / (x2 - x1), (y3 - y2) / (x3 - x2));
    let (most_below, most_above) = (STEEPEST * below, STEEPEST * above);
    let s1 = most_below.min(below * below);
    let s3 = most_above.min(1.0).min(above.powi(4));
    let most = most_below.min(most_above);
    let s2 = (most.min(1.0 - x2 + y2) + contrast).clamp(0.0, most);
    ShotShape::Spline {
        source: [x1, x2, x3].map(|x| x as f32),
        target: [y1, y2, y3].map(|y| y as f32),
        slopes: [s1, s2, s3].map(|s| s as f32),
    }
}

/// The trims for a display whose peak is the PQ signal `target`: those for
/// the displays either side of it mixed by its signal, the dimmest's below
/// all, and above all eased to none at the peak it was mastered on, if
/// that's brighter.
fn trims_at(trims: &[[f32; TRIM_VALUES]], mastered: f64, target: f64) -> [f32; TRIM_VALUES - 1] {
    let values = |trim: &[f32; TRIM_VALUES]| -> (f64, [f64; TRIM_VALUES - 1]) {
        (
            f64::from(trim[0]),
            std::array::from_fn(|i| f64::from(trim[i + 1])),
        )
    };
    let mix = |a: [f64; TRIM_VALUES - 1], b: [f64; TRIM_VALUES - 1], t: f64| {
        std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * t) as f32)
    };
    let (Some(first), Some(last)) = (trims.first(), trims.last()) else {
        return NO_TRIMS.map(|v| v as f32);
    };
    let (first_at, first) = values(first);
    let (last_at, last) = values(last);
    if target <= first_at {
        return first.map(|v| v as f32);
    }
    if target >= last_at {
        if mastered <= last_at {
            return last.map(|v| v as f32);
        }
        let t = ((target - last_at) / (mastered - last_at)).min(1.0);
        return mix(last, NO_TRIMS, t);
    }
    let above = trims
        .iter()
        .position(|trim| f64::from(trim[0]) > target)
        .unwrap_or(trims.len() - 1);
    let (below_at, below) = values(&trims[above - 1]);
    let (above_at, above) = values(&trims[above]);
    mix(below, above, (target - below_at) / (above_at - below_at))
}

/// PQ's inverse EOTF in f64: nits to a signal in 0..=1.
pub(crate) fn pq_signal(nits: f64) -> f64 {
    let [m1, m2, c1, c2, c3] = [PQ_M1, PQ_M2, PQ_C1, PQ_C2, PQ_C3].map(f64::from);
    let y = (nits / f64::from(PQ_PEAK_NITS)).clamp(0.0, 1.0).powf(m1);
    ((c1 + c2 * y) / (1.0 + c3 * y)).powf(m2)
}

/// PQ's EOTF in f64: a signal in 0..=1 to nits.
fn pq_nits(signal: f64) -> f64 {
    let [m1, m2, c1, c2, c3] = [PQ_M1, PQ_M2, PQ_C1, PQ_C2, PQ_C3].map(f64::from);
    let p = signal.clamp(0.0, 1.0).powf(1.0 / m2);
    f64::from(PQ_PEAK_NITS) * ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1)
}

/// A shot's curve fitted to an SDR screen, for the CPU: a pixel's
/// brightest channel looked up by its PQ signal in a table rather than
/// worked out for each pixel, then its saturation and six-vector trims,
/// then its colors squeezed into BT.709's gamut from its mastering
/// display's.
#[cfg(feature = "frames")]
pub(crate) struct ShotTable {
    tables: &'static Tables,
    /// Light relative to the screen's SDR white at each step of PQ signal.
    steps: Box<[f32]>,
    /// The screen's PQ signal at each step, for tone detail.
    signals: Box<[f32]>,
    /// The screen's black and peak, as PQ signals.
    target: [f32; 2],
    /// The chroma weight and saturation gain.
    chroma: f32,
    saturation: f32,
    /// The six-vector trims, as `ShotFit` has them, where any changes
    /// light.
    vectors: Option<[[f32; 6]; 2]>,
    /// The tone detail factor, 0 for none.
    detail: f32,
    /// The screen's peak relative to its SDR white.
    peak: f32,
    /// How colors are squeezed into BT.709's gamut, and how much of a
    /// color's brightest channel its dimmest has that is left as it is
    /// (`GamutSqueeze::protected_under`).
    squeeze: Option<(Arc<GamutSqueeze>, f32)>,
}

#[cfg(feature = "frames")]
impl ShotTable {
    /// `curve` fitted to an SDR screen, its squeeze out of `squeezes`.
    pub(crate) fn new(curve: &ShotCurve, squeezes: &mut Squeezes) -> Self {
        let fitted = curve.fitted(GRADED_WHITE_NITS, Primaries::Bt709);
        let signals: Box<[f32]> = (0..=TABLE_STEPS)
            .map(|step| fitted.signal(step as f32 / TABLE_STEPS as f32))
            .collect();
        let steps = (signals.iter())
            .map(|&signal| pq_to_nits(signal) / GRADED_WHITE_NITS)
            .collect();
        let [.., chroma, saturation] = fitted.trims;
        Self {
            tables: Tables::get(),
            steps,
            signals,
            target: fitted.target,
            chroma,
            saturation,
            vectors: (fitted.vectors != [[0.0; 6]; 2]).then_some(fitted.vectors),
            detail: fitted.detail,
            peak: fitted.peak_light,
            squeeze: curve.squeeze(Primaries::Bt709, squeezes).map(|squeeze| {
                let protected = squeeze.protected_under(fitted.peak_light * fitted.white);
                (squeeze, protected)
            }),
        }
    }

    /// Its tone detail factor, 0 for none.
    pub(crate) fn detail(&self) -> f32 {
        self.detail
    }

    /// The PQ signal of `brightest`, light relative to SDR white (203
    /// nits), and where it falls in the table: the step before it, and how
    /// far past that it is.
    #[inline(always)]
    fn at(&self, brightest: f32) -> (f32, usize, f32) {
        let x = self.tables.pq_signal(brightest * REFERENCE_WHITE_NITS);
        let at = (x * TABLE_STEPS as f32).clamp(0.0, TABLE_STEPS as f32);
        let step = (at as usize).min(TABLE_STEPS - 1);
        (x, step, at - step as f32)
    }

    /// `table`'s value between `step` and the next, `past` the way.
    #[inline(always)]
    fn between(table: &[f32], step: usize, past: f32) -> f32 {
        table[step] + (table[step + 1] - table[step]) * past
    }

    /// How far its curve and trims take the brightest channel of `rgb`,
    /// BT.709 light relative to SDR white, down, in PQ: tone detail's
    /// difference, as the shaders' `shot_detail_difference`.
    #[inline(always)]
    pub(crate) fn difference(&self, rgb: [f32; 3]) -> f32 {
        let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
        if brightest <= 0.0 {
            return 0.0;
        }
        let (x, step, past) = self.at(brightest);
        x - Self::between(&self.signals, step, past)
    }

    /// BT.709 light relative to SDR white (203 nits), fitted, with tone
    /// detail by `detail` (its blurred difference and the share kept, as
    /// the shaders' `shot_detail`), relative to the screen's (100 nits),
    /// squeezed into BT.709's gamut.
    #[inline(always)]
    pub(crate) fn tone(&self, rgb: [f32; 3], [blurred, kept]: [f32; 2]) -> [f32; 3] {
        let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
        if brightest <= 0.0 {
            return rgb;
        }
        let (x, step, past) = self.at(brightest);
        let kept = self.detail * kept;
        let light = if kept > 0.0 {
            let fitted = Self::between(&self.signals, step, past);
            let [black, peak] = self.target;
            let signal = (fitted + kept * (x - fitted - blurred)).clamp(black, peak);
            self.tables.pq_nits(signal) / GRADED_WHITE_NITS
        } else {
            Self::between(&self.steps, step, past)
        };
        let fitted = rgb.map(|c| c * (light / brightest));
        let saturated = saturated(fitted, self.chroma, self.saturation, self.peak);
        let trimmed = match self.vectors {
            Some(vectors) => six_vectored(saturated, vectors, GRADED_WHITE_NITS, self.peak),
            None => saturated,
        };
        match &self.squeeze {
            Some((squeeze, protected)) => {
                squeeze.squeezed_quickly(trimmed, GRADED_WHITE_NITS, *protected, self.tables)
            }
            None => trimmed,
        }
    }
}

/// `rgb`, BT.709 light relative to a screen's SDR white of `white` nits,
/// its chroma in ICtCp (BT.2100) scaled and turned by Dolby Vision's
/// six-vector trims `vectors`, saturations then hues, each mixed between
/// those for the two of BT.709's primaries and secondaries either side of
/// its hue (US 11,803,948, equations 18 to 20); no more than `peak`. Left as
/// it is where they're all 0.
#[cfg(feature = "frames")]
pub(crate) fn six_vectored(
    rgb: [f32; 3],
    vectors: [[f32; 6]; 2],
    white: f32,
    peak: f32,
) -> [f32; 3] {
    if vectors == [[0.0; 6]; 2] {
        return rgb;
    }
    let by_rows = |rows: [[f32; 3]; 3], v: [f32; 3]| {
        rows.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
    };
    let lms = by_rows(BT709_TO_LMS, rgb.map(|c| c * white)).map(nits_to_pq);
    let [intensity, ct, cp] = by_rows(LMS_TO_ICTCP, lms);
    let [scale, sine] = vector_at(cp.atan2(ct), vectors);
    let scale = 1.0 + scale;
    let cosine = 1.0 - sine * sine / 2.0;
    let turned = [
        intensity,
        scale * (ct * cosine - cp * sine),
        scale * (ct * sine + cp * cosine),
    ];
    let nits = by_rows(ICTCP_TO_LMS, turned).map(pq_to_nits);
    by_rows(LMS_TO_BT709, nits).map(|c| (c / white).min(peak))
}

/// The six-vector trims `vectors` for a hue in ICtCp, in radians: the
/// saturation and hue of the two of `SIX_VECTOR_HUES` either side of it,
/// mixed by how far round it is from one to the other. The first is the
/// one it's least far round from, and it's no further than the next, so a
/// hue a rounding off one of them takes about that one's.
#[cfg(feature = "frames")]
pub(crate) fn vector_at(hue: f32, [saturations, hues]: [[f32; 6]; 2]) -> [f32; 2] {
    let turn = std::f32::consts::TAU;
    let round = |angle: f32| angle - turn * (angle / turn).floor();
    let (mut from, mut past) = (0, f32::INFINITY);
    for (k, vector) in SIX_VECTOR_HUES.iter().enumerate() {
        let round_from = round(hue - vector);
        if round_from < past {
            (from, past) = (k, round_from);
        }
    }
    let next = (from + 1) % 6;
    let t = (past / round(SIX_VECTOR_HUES[next] - SIX_VECTOR_HUES[from])).min(1.0);
    [
        saturations[from] + (saturations[next] - saturations[from]) * t,
        hues[from] + (hues[next] - hues[from]) * t,
    ]
}

/// `rgb`, BT.709 light, its saturation changed as ST 2094-10's equation 9
/// says: each channel times `(1 + chroma) channel / luminance` to the power
/// of `saturation`, no more than `peak`; channels of no light, and pixels,
/// left as they are.
#[cfg(feature = "frames")]
#[inline(always)]
pub(crate) fn saturated(rgb: [f32; 3], chroma: f32, saturation: f32, peak: f32) -> [f32; 3] {
    if saturation == 0.0 {
        return rgb;
    }
    let [r, g, b] = BT709_LUMA;
    let luminance = r * rgb[0] + g * rgb[1] + b * rgb[2];
    if luminance <= 0.0 {
        return rgb;
    }
    rgb.map(|c| {
        let ratio = (1.0 + chroma) * c / luminance;
        if ratio > 0.0 {
            (c * ratio.powf(saturation)).min(peak)
        } else {
            c
        }
    })
}

/// An extension block of an RPU, which has one level of metadata.
#[cfg(feature = "frames")]
#[derive(Clone, Copy, Debug)]
pub enum Block {
    /// The darkest, average and brightest signal of the shot.
    L1(sys::DmLevel1),
    /// The trims for one display, for CM v2.9.
    #[cfg(any(test, feature = "testing"))]
    L2(sys::DmLevel2),
    /// The offsets to the signals of level 1.
    L3(sys::DmLevel3),
    /// The black bars around the picture.
    L5(sys::DmLevel5),
    /// The static HDR10 metadata of the video.
    #[cfg(any(test, feature = "testing"))]
    L6(sys::DmLevel6),
    /// The trims for one display, for CM v4.0.
    L8(sys::DmLevel8),
    /// The primaries of the mastering display.
    L9(sys::DmLevel9),
    /// A display that a level 8 refers to.
    L10(sys::DmLevel10),
    /// The marker of CM v4.0.
    L254(sys::DmLevel254),
}

/// Give `frame` an RPU of these parts and extension blocks, in order, as
/// FFmpeg's side data has it, as big as FFmpeg makes it. False if FFmpeg
/// had no memory for it, or there are more blocks than an RPU has.
#[must_use]
#[cfg(feature = "frames")]
pub(crate) fn attach_rpu(
    frame: &mut frame::Video,
    header: &sys::RpuDataHeader,
    mapping: &sys::DataMapping,
    color: &sys::ColorMetadata,
    blocks: &[Block],
) -> bool {
    let Ok(num_ext_blocks) = i32::try_from(blocks.len()) else {
        return false;
    };
    if blocks.len() > sys::MAX_EXT_BLOCKS {
        return false;
    }
    let Some((placed, bytes)) = ffmpeg_safe::add_dovi_metadata(frame) else {
        return false;
    };
    let metadata = sys::DoviMetadata {
        num_ext_blocks,
        ..placed
    };
    let at = |index: usize| placed.ext_block_offset + placed.ext_block_size * index;
    put(bytes, 0, &metadata)
        && put(bytes, placed.header_offset, header)
        && put(bytes, placed.mapping_offset, mapping)
        && put(bytes, placed.color_offset, color)
        && blocks
            .iter()
            .enumerate()
            .all(|(index, block)| match *block {
                Block::L1(value) => put(bytes, at(index), &sys::DmData::new(value)),
                #[cfg(any(test, feature = "testing"))]
                Block::L2(value) => put(bytes, at(index), &sys::DmData::new(value)),
                Block::L3(value) => put(bytes, at(index), &sys::DmData::new(value)),
                Block::L5(value) => put(bytes, at(index), &sys::DmData::new(value)),
                #[cfg(any(test, feature = "testing"))]
                Block::L6(value) => put(bytes, at(index), &sys::DmData::new(value)),
                Block::L8(value) => put(bytes, at(index), &sys::DmData::new(value)),
                Block::L9(value) => put(bytes, at(index), &sys::DmData::new(value)),
                Block::L10(value) => put(bytes, at(index), &sys::DmData::new(value)),
                Block::L254(value) => put(bytes, at(index), &sys::DmData::new(value)),
            })
}

/// Put `value`'s bytes at `offset` in `bytes`, if it's within them.
#[cfg(feature = "frames")]
fn put<T>(bytes: &mut [u8], offset: usize, value: &T) -> bool {
    let Some(into) = offset
        .checked_add(size_of::<T>())
        .and_then(|end| bytes.get_mut(offset..end))
    else {
        return false;
    };
    // SAFETY: `value`'s bytes, any padding among them too, copied as they
    // are, byte by byte, so placed anywhere; they're read back as a `T`,
    // never as bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(
            std::ptr::from_ref(value).cast::<u8>(),
            into.as_mut_ptr(),
            into.len(),
        );
    }
    true
}

/// The trims a shot's curve takes from its RPU's `level2` and `level8`,
/// as its content mapping's `version` takes them.
#[cfg(feature = "frames")]
fn trims_of(
    version: CmVersion,
    level2: impl Iterator<Item = Trim>,
    level8: impl Iterator<Item = Trim>,
) -> Vec<Trim> {
    match version {
        // Level 2's for a display's peak, whatever primaries level 8's
        // display has.
        CmVersion::V2_9 => {
            let level2: Vec<Trim> = level2.collect();
            let unsaid = |trim: &Trim| level2.iter().all(|by| by.target != trim.target);
            level2
                .iter()
                .copied()
                .chain(level8.filter(unsaid))
                .collect()
        }
        CmVersion::V4_0 => {
            let level8: Vec<Trim> = level8.collect();
            if level8.is_empty() {
                level2.collect()
            } else {
                level8
            }
        }
    }
}

/// The part of `frame` its shot's picture fills, as `level5` gives it for
/// the frame as it was before `crop` took its left, top, right and bottom
/// pixels: none where it has no bars, or no picture.
#[cfg(feature = "frames")]
fn active_area(level5: &sys::DmLevel5, frame: &frame::Video, crop: [u32; 4]) -> Option<ActiveArea> {
    let bars = [
        level5.left_offset,
        level5.right_offset,
        level5.top_offset,
        level5.bottom_offset,
    ];
    let [left, top, right, bottom] = crop;
    let size = [frame.width() + left + right, frame.height() + top + bottom];
    ActiveArea::new(bars, size)?.cropped(crop)
}

#[cfg(test)]
#[path = "tests/shot.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/shot_samples.rs"]
mod samples;

#[cfg(test)]
#[path = "tests/shot_properties.rs"]
mod properties;
