//! Dolby Vision's own tone mapping for a shot, from a frame's RPU: a curve
//! in PQ through three anchors, the shot's darkest, average and brightest
//! (its level 1, moved by level 3's offsets), taken to a screen's. For CM
//! v2.9's metadata, SMPTE ST 2094-10's curve, its anchors placed as Dolby's
//! US 9,961,237 places them; for CM v4.0's, whose RPUs have a level 254,
//! Dolby's CM v4 curve (US 10,600,166), its slope at the average changed by
//! level 8's mid-contrast (US 12,573,352). Then the colorist's trims for
//! that screen (levels 2 and 8), interpolated between the displays they
//! were made for, as US 12,573,352 applies them; then their saturation, as
//! ST 2094-10's equation 9; then level 8's six-vector trims of saturation
//! and hue, in ICtCp (US 11,803,948). The curve takes the shot's darkest to
//! the black of the displays the trims were made for (ST 2094-10's Annex
//! B), as level 10 says it; and of trims for displays of one peak, the
//! screen's primaries pick one, as level 10 numbers them or gives them as
//! its own. Level 9's primaries of the display it was mastered on squeeze
//! its colors into the screen's gamut (`gamut`). A level 1 out of order, or
//! whose brightest is under the least Dolby's tools give it, makes no
//! curve: the frame is fitted as one without. A screen's SDR white is the
//! 100 nits Dolby's trims are graded for. vendor/gpui fits it under the
//! headroom it draws with, for the shaders' prelude to follow
//! (`ShotFit::params`).

#[cfg(feature = "frames")]
use ffmpeg_next::frame;
#[cfg(feature = "frames")]
use ffmpeg_safe::sys;

use std::sync::Arc;

#[cfg(feature = "frames")]
use crate::{
    BT709_LUMA, BT709_TO_LMS, D65, ICTCP_TO_LMS, LMS_TO_BT709, LMS_TO_ICTCP, SIX_VECTOR_HUES,
    Tables, Transfer, nits_to_pq, primaries_code,
};
use crate::{
    Gamut, GamutSqueeze, PQ_C1, PQ_C2, PQ_C3, PQ_M1, PQ_M2, PQ_PEAK_NITS, REFERENCE_WHITE_NITS,
    pq_to_nits,
};

/// The whole frame, as `ShotFit::picture` has it: a picture without bars.
pub const WHOLE_PICTURE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// The part of a frame a shot's picture fills, as level 5 gives it: how
/// many pixels of bars are at the left, right, top and bottom of frames of
/// its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveArea {
    bars: [u16; 4],
    size: [u32; 2],
}

impl ActiveArea {
    /// Bars of `bars` pixels, left, right, top and bottom, in frames `size`
    /// big. None where there are none, or they leave no picture.
    pub fn new(bars: [u16; 4], size: [u32; 2]) -> Option<Self> {
        let [left, right, top, bottom] = bars.map(u32::from);
        let [width, height] = size;
        (bars != [0; 4] && left + right < width && top + bottom < height)
            .then_some(Self { bars, size })
    }

    /// Its bars, left, right, top and bottom, as level 5 gives them.
    pub fn bars(&self) -> [u16; 4] {
        self.bars
    }

    /// Its picture's left, top, right and bottom edges, as parts of the
    /// frame's width and height.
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

    /// It in its frames cropped by `crop` pixels from their left, top,
    /// right and bottom: none where the crop leaves no bars, or no frame.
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

    /// Its bars in frames `size` big, scaled from its own, nearest.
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

/// The most trims a curve keeps, each for a display.
pub const MOST_TRIMS: usize = 8;

/// A screen's SDR white, in nits: Dolby's 100-nit display, which an SDR
/// screen is taken as.
pub const GRADED_WHITE_NITS: f32 = 100.0;

/// Floats in a fitted curve's shader parameters.
pub const SHOT_PARAMS: usize = 32;

/// A trim's values (`Trim::values`): its display's peak, then what
/// `trims_at` mixes.
pub const TRIM_VALUES: usize = 21;

/// Where a fitted curve's shader parameters (`ShotFit::params`) have its
/// tone detail factor, which a renderer without the blur tone detail needs
/// sets to 0.
pub const SHOT_DETAIL_PARAM: usize = 19;

/// Where a fitted curve's shader parameters have its six-vector trims:
/// their saturations, then their hues.
const VECTOR_PARAMS: usize = 20;

/// A screen's black, in nits.
pub(crate) const BLACK_NITS: f64 = 0.005;

/// The 12-bit PQ code nearest a screen's black (`BLACK_NITS`): a trim's
/// display's black where its level 10 doesn't say, taken as that black.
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
const BRIGHTEST_AT_LEAST: u16 = 2081;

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

/// The primaries of a display a trim was made for, or of a screen, of
/// those Dolby's tools number (dovi_tool's predefined primaries).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Primaries {
    /// Number 0: P3's, D65 white, as Display P3 has them.
    DisplayP3,
    /// Number 1.
    #[default]
    Bt709,
    /// Number 2.
    Bt2020,
}

impl Primaries {
    /// Those Dolby's tools number `index`, if they're any of these. Other
    /// numbers, and 255's primaries of its own, aren't.
    pub fn of_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::DisplayP3),
            1 => Some(Self::Bt709),
            2 => Some(Self::Bt2020),
            _ => None,
        }
    }

    /// Their number in Dolby's tools.
    pub fn index(self) -> u8 {
        match self {
            Self::DisplayP3 => 0,
            Self::Bt709 => 1,
            Self::Bt2020 => 2,
        }
    }
}

/// Which of Dolby's display managements a shot's metadata is made for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CmVersion {
    /// CM v2.9's: ST 2094-10's curve, and level 2's trims.
    #[default]
    V2_9,
    /// CM v4.0's, whose RPUs have a level 254: Dolby's CM v4 curve, and
    /// level 8's trims.
    V4_0,
}

/// A colorist's trims of a shot for a display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trim {
    /// The display's peak, a 12-bit PQ code.
    pub target: u16,
    /// Its slope, offset, power, chroma weight and saturation gain, each a
    /// 12-bit code, 2048 leaving it be.
    pub codes: [u16; 5],
    /// Its mid-contrast, level 8's, a 12-bit code, 2048 leaving it be.
    pub mid_contrast: u16,
    /// Its six-vector trims, level 8's: a saturation, then a hue, for each
    /// of BT.709's red, yellow, green, cyan, blue and magenta, each an
    /// 8-bit code, 128 leaving it be.
    pub vectors: [[u8; 6]; 2],
    /// Its tone detail (`ms_weight`), how much of the local contrast its
    /// fitting flattens is added back: a code over 4096 (ATSC A/341's
    /// ToneDetailFactor), 0 adding none.
    pub tone_detail: u16,
    /// The display's black, level 10's, a 12-bit PQ code: `DEFAULT_BLACK`
    /// where nothing says.
    pub black: u16,
    /// The display's primaries, level 10's, where they're known.
    pub primaries: Option<Primaries>,
}

impl Trim {
    /// Trims of these codes for the display whose peak is `target`, its
    /// mid-contrast, six-vector trims and tone detail none, its black and
    /// primaries unsaid.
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

    /// The display's peak as a PQ signal, then the slope, offset, power,
    /// chroma weight and saturation gain (ETSI TS 103 572 §4.3); then the
    /// mid-contrast, a slope added at the shot's average, read as the
    /// others are; then the six-vector trims: six saturations, each added
    /// to 1 to scale chroma, from -1 to under 1, and six hues, each the
    /// sine of an angle to turn it by, from -0.5 to under 0.5; then the
    /// tone detail factor, from 0 to 1; then the display's black, as a PQ
    /// signal, less `DEFAULT_BLACK`'s. Each 0 leaves it be.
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

/// Dolby Vision's curve for a shot, as a frame's RPU gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShotCurve {
    /// The shot's darkest, average and brightest (its level 1), 12-bit PQ
    /// codes of each pixel's brightest channel.
    pub level1: [u16; 3],
    /// Level 3's offsets to them, 12-bit codes, 2048 moving none.
    pub level3: [u16; 3],
    /// The peak of the display it was mastered on, a 12-bit PQ code.
    pub mastered: u16,
    /// The display management its metadata is made for, which picks its
    /// curve.
    pub version: CmVersion,
    /// The gamut of the display it was mastered on, level 9's, where it's
    /// known.
    pub mastering: Option<Gamut>,
    /// The part of its frames its picture fills, level 5's, where it has
    /// bars.
    pub active: Option<ActiveArea>,
    /// Trims for displays, the dimmest first: `count` of them.
    trims: [Trim; MOST_TRIMS],
    count: usize,
}

impl ShotCurve {
    /// A curve of these levels and trims, CM v2.9's: the trims sorted, the
    /// dimmest display first, only the first for each display's peak and
    /// primaries and as many as it keeps, none for a display of no light.
    pub fn new(level1: [u16; 3], level3: [u16; 3], mastered: u16, trims: &[Trim]) -> Self {
        let mut kept = [Trim::new(0, [NEUTRAL; 5]); MOST_TRIMS];
        let mut count = 0;
        for trim in trims {
            if count == MOST_TRIMS || trim.target == 0 {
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

    /// As it is, for the display management `version`.
    pub fn for_version(self, version: CmVersion) -> Self {
        Self { version, ..self }
    }

    /// As it is, mastered on a display of `mastering`'s gamut.
    pub fn mastered_in(self, mastering: Option<Gamut>) -> Self {
        Self { mastering, ..self }
    }

    /// As it is, its picture filling `active` of its frames.
    pub fn filling(self, active: Option<ActiveArea>) -> Self {
        Self { active, ..self }
    }

    /// `frame`'s, as its RPU gives it, if it gives a shot's level 1 that
    /// keeps the rules (`keeps_the_rules`) and the frame isn't HLG, which
    /// Dolby Vision's curves aren't for. CM v4.0's, whose RPU has a level
    /// 254, takes level 8's trims, or level 2's where it has none: its
    /// level 2's are worked out from them for CM v2.9's curve. CM v2.9's
    /// takes level 2's before level 8's for the same display's peak. Level
    /// 8 names its display by number: a preset's peak, else as a level 10
    /// of that number says, with its black and primaries. Dolby hasn't
    /// published a preset's black and primaries, which are taken as unsaid.
    /// Level 9 gives the mastering display's gamut, where its primaries are
    /// those Dolby's tools number or ones that make a gamut. Level 5 gives
    /// the bars around the picture, where they leave some of it.
    #[cfg(feature = "frames")]
    pub fn of(frame: &frame::Video) -> Option<Self> {
        Self::of_cropped(frame, [0; 4])
    }

    /// `frame`'s, as `of` reads it, the frame cropped by `crop` pixels from
    /// its left, top, right and bottom: level 5's bars were of the frame
    /// before it was, and are now of what's left.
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

    /// Its trims, the dimmest display first.
    pub fn trims(&self) -> &[Trim] {
        &self.trims[..self.count]
    }

    /// The shot's darkest, average and brightest as PQ signals, level 3's
    /// offsets (in -1..=1) added.
    pub fn signals(&self) -> [f32; 3] {
        let mut signals = [0.0; 3];
        for (signal, (&code, &offset)) in
            signals.iter_mut().zip(self.level1.iter().zip(&self.level3))
        {
            *signal = (f32::from(code) / 4095.0 + f32::from(offset) / 2048.0 - 1.0).clamp(0.0, 1.0);
        }
        signals
    }

    /// The peak of the display it was mastered on, as a PQ signal.
    pub fn mastered_signal(&self) -> f32 {
        f32::from(self.mastered) / 4095.0
    }

    /// Its trims for a screen of `screen`'s primaries: for each display's
    /// peak, the one made for those primaries, else the first, the dimmest
    /// display first.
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

    /// How its colors are squeezed into the gamut of a screen of `screen`'s
    /// primaries: none where its mastering display's isn't known, or fits
    /// in the screen's.
    pub fn squeeze(&self, screen: Primaries) -> Option<Arc<GamutSqueeze>> {
        GamutSqueeze::of(self.mastering?, screen)
    }

    /// Fitted to a screen whose peak is `display` nits, by its trims for
    /// `screen`'s primaries (`trims_for`), its tone detail held within its
    /// picture.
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

    /// Put it on `frame` as an RPU of these levels and trims, for a picture
    /// read back from the GPU, for `of` to find again: the mastering
    /// display's gamut level 9's, with D65's white for primaries of its
    /// own, the bars level 5's, at the frame's size, each trim level 8's,
    /// its display named by a level 10, and a level 254 for CM v4.0; its
    /// header, mapping and colors zero but the mastering display's peak.
    /// False if FFmpeg had no memory for it.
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
    darkest <= average && average <= brightest && (BRIGHTEST_AT_LEAST..=4095).contains(&brightest)
}

/// A shot's curve fitted to a screen, from a PQ signal of a pixel's
/// brightest channel to the screen's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotFit {
    /// The curve through the shot's anchors.
    pub shape: ShotShape,
    /// The screen's black and peak, as PQ signals.
    pub target: [f32; 2],
    /// The trims for the screen: slope, offset, power, chroma weight and
    /// saturation gain.
    pub trims: [f32; 5],
    /// The six-vector trims for the screen: saturations, then hues, as
    /// `Trim::values` has them.
    pub vectors: [[f32; 6]; 2],
    /// The tone detail factor for the screen, from 0 for none to 1.
    pub detail: f32,
    /// The part of the frame the picture fills, which tone detail is held
    /// within: its left, top, right and bottom edges, as parts of the
    /// frame's width and height (`ActiveArea::edges`).
    pub picture: [f32; 4],
    /// The screen's peak relative to its SDR white.
    pub peak_light: f32,
    /// The screen's SDR white, in nits.
    pub white: f32,
}

/// The curve through a shot's anchors, as PQ signals, before the screen's
/// black and peak.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShotShape {
    /// ST 2094-10's, `(c1 + c2 u) / (1 + c3 u)`, `u` how far past the
    /// shot's darkest a signal is: worked out from its first anchor, so it
    /// has one wherever its anchors climb.
    Rational {
        /// The shot's darkest and brightest: signals outside them are taken
        /// as them.
        source: [f32; 2],
        /// The curve's at the shot's darkest, then `c2` and `c3`.
        coefficients: [f32; 3],
    },
    /// Dolby's CM v4 curve: Hermite's cubic between its anchors, given its
    /// slopes there, and lines past them.
    Spline {
        /// The shot's darkest, average and brightest.
        source: [f32; 3],
        /// Where the curve takes them.
        target: [f32; 3],
        /// The curve's slopes at them.
        slopes: [f32; 3],
    },
}

impl ShotShape {
    /// The shot's darkest and brightest signals, as fitted.
    pub fn ends(&self) -> [f32; 2] {
        match *self {
            Self::Rational { source, .. } => source,
            Self::Spline {
                source: [x1, _, x3],
                ..
            } => [x1, x3],
        }
    }

    /// The curve's signal for `x`, before the screen's black and peak.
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
    /// A PQ signal of a pixel's brightest channel, fitted and trimmed: a
    /// PQ signal of the screen's.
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

    /// As `signal`, with tone detail by `detail`: the pixel's blurred
    /// difference and the share of tone detail it keeps, as the shaders'
    /// `shot_detail` gives them. What its fitting flattened, less the blur,
    /// is added back as far as the tone detail factor and the share kept
    /// say, within the screen's black and peak.
    pub fn detailed_signal(&self, x: f32, [blurred, kept]: [f32; 2]) -> f32 {
        let fitted = self.signal(x);
        let kept = self.detail * kept;
        if kept <= 0.0 {
            return fitted;
        }
        let [black, peak] = self.target;
        (fitted + kept * (x - fitted - blurred)).clamp(black, peak)
    }

    /// Light relative to SDR white, as the shaders have it (203 nits),
    /// fitted to the screen relative to its SDR white (Dolby's 100 nits, as
    /// `fit` fits it), before saturation.
    pub fn light(&self, light: f32) -> f32 {
        self.detailed_light(light, [0.0; 2])
    }

    /// As `light`, with tone detail by `detail`, as `detailed_signal`.
    pub fn detailed_light(&self, light: f32, detail: [f32; 2]) -> f32 {
        let x = crate::nits_to_pq(light * REFERENCE_WHITE_NITS);
        pq_to_nits(self.detailed_signal(x, detail)) / self.white
    }

    /// For the shaders: 1 for ST 2094-10's curve, 2 for CM v4's; the shot's
    /// darkest and brightest signals; the curve's coefficients, or where
    /// CM v4's takes the shot's darkest, average and brightest; the
    /// screen's black and peak signals; the trims; the screen's peak
    /// relative to its SDR white; that white, in nits; then CM v4's: the
    /// shot's average, and the slopes at its three anchors; the tone detail
    /// factor; the six-vector trims' saturations, then hues.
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

/// A shot of `shot`'s darkest, average and brightest PQ signals, mastered
/// at a peak of `mastered`, with `trims` (each its display's peak signal,
/// then its values, one for each peak, the dimmest first), fitted by
/// `version`'s curve to a screen whose peak is `display` nits, its SDR
/// white Dolby's 100, and whose black is that of the displays the trims
/// were made for, mixed as they are. In f64 from the f32s given.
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
    /// `curve` fitted to an SDR screen.
    pub(crate) fn new(curve: &ShotCurve) -> Self {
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
            squeeze: curve.squeeze(Primaries::Bt709).map(|squeeze| {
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

/// An extension block of an RPU. Only tests make levels 2 and 6.
#[cfg(feature = "frames")]
#[derive(Clone, Copy, Debug)]
pub enum Block {
    L1(sys::DmLevel1),
    #[cfg(any(test, feature = "testing"))]
    L2(sys::DmLevel2),
    L3(sys::DmLevel3),
    L5(sys::DmLevel5),
    #[cfg(any(test, feature = "testing"))]
    L6(sys::DmLevel6),
    L8(sys::DmLevel8),
    L9(sys::DmLevel9),
    L10(sys::DmLevel10),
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
