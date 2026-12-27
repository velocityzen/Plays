//! Conversion of colors to the smaller gamut of a screen.
//!
//! A gamut is the range of colors that a display can show. Level 9 of the
//! Dolby Vision metadata gives the gamut of the mastering display ([`Gamut`]).
//! If it is wider than that of the screen, a [`GamutSqueeze`] moves the colors
//! into the gamut of the screen.
//!
//! The conversion works in ICtCp (ITU-R BT.2100). The intensity and the hue of
//! a color stay the same, and its chroma decreases toward gray. Colors up to
//! [`SQUEEZE_FROM`] of the way to the edge of the screen gamut do not change.
//! A Reinhard curve compresses the chroma past that point into the rest of the
//! way, like the gamut compression of ACES.
//!
//! The edges are calculated once for a mastering display and a screen, into a
//! table of intensities and hues. The CPU reads the table directly, and the
//! shaders read it as a texture. In ICtCp, the blues of some camera gamuts
//! end, and start again farther out. The table has a stronger squeeze next to
//! these places, for the colors that are between two of its steps.

use std::sync::{Arc, Mutex};

#[cfg(feature = "frames")]
use crate::Tables;
use crate::{
    BT709_TO_LMS, GAMUT_HUES, GAMUT_INTENSITIES, ICTCP_TO_LMS, LMS_TO_BT709, LMS_TO_ICTCP,
    Primaries, SQUEEZE_FROM, nits_to_pq, pq_to_nits,
};

/// The number of intensities in the table of a [`GamutSqueeze`].
///
/// They are PQ signals from 0 to 1, at equal distances.
pub const INTENSITIES: usize = GAMUT_INTENSITIES as usize;

/// The number of hues in the table of a [`GamutSqueeze`].
///
/// They start at an angle of 0 and divide a full turn into equal steps.
pub const HUES: usize = GAMUT_HUES as usize;

/// Level 9's index for primaries of their own.
const OWN_PRIMARIES: u8 = 255;

/// A code of level 9's primaries is its x or y over this.
const CODE_SCALE: f64 = 32767.0;

/// The x and y chromaticity of D65, the white point of screens.
pub const D65: [f64; 2] = [0.3127, 0.3290];

/// DCI's white, x and y: DCI-P3's.
const DCI_WHITE: [f64; 2] = [0.314, 0.351];

/// ACES's white, x and y.
const ACES_WHITE: [f64; 2] = [0.32168, 0.33767];

/// The primaries Dolby's tools number 0 to 8 (dovi_tool's predefined
/// primaries): red's, green's and blue's x and y. Their whites don't
/// change which colors their gamut has.
const NUMBERED: [[[f64; 2]; 3]; 9] = [
    // P3's, D65's white.
    [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06]],
    // BT.709's.
    [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]],
    // BT.2020's.
    [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
    // BT.601's for NTSC: SMPTE C's.
    [[0.63, 0.34], [0.31, 0.595], [0.155, 0.07]],
    // BT.601's for PAL: BT.470 BG's.
    [[0.64, 0.33], [0.29, 0.60], [0.15, 0.06]],
    // DCI-P3's, DCI's white.
    [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06]],
    // ACES's (AP0).
    [[0.7347, 0.2653], [0.0, 1.0], [0.0001, -0.077]],
    // Sony's S-Gamut.
    [[0.73, 0.28], [0.14, 0.855], [0.10, -0.05]],
    // Sony's S-Gamut3.Cine.
    [[0.766, 0.275], [0.225, 0.80], [0.089, -0.087]],
];

/// How far chroma is walked out at a time, looking for a gamut's edge,
/// before it's halved down to it.
const EDGE_STEP: f32 = 1.0 / 32.0;

/// The most chroma a gamut is taken to end at on the way out from gray.
const MAX_CHROMA: f32 = 1.0;

/// How many times the step a gamut's edge is found in is halved: to within
/// 1e-5 of chroma.
const EDGE_HALVINGS: u32 = 12;

/// How far toward the edge a color is, as a share of where a squeeze
/// starts, that its channels are measured at for `GamutSqueeze::protected`:
/// under 1, for the hues and intensities between the table's.
const PROTECTED_MARGIN: f32 = 0.9;

/// How far, as a share of the screen's, a mastering display's edge and
/// most chroma may be past them and still be taken to fit: primaries in
/// level 9's codes are a screen's only to within a code.
const FITS_WITHIN: f32 = 1.001;

/// The most pairs of gamuts whose squeezes are kept.
const KEPT_SQUEEZES: usize = 8;

/// The gamut of a display, as level 9 of the Dolby Vision metadata describes
/// it.
///
/// It is one of the gamuts that the Dolby tools number, or a gamut with its
/// own primaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Gamut {
    /// Level 9's index: 0 to 8 for numbered primaries, 255 for its own.
    index: u8,
    /// Its own primaries, red's, green's and blue's x and y, each a code
    /// over 32767; 0 for numbered ones.
    own: [[i16; 2]; 3],
}

impl Gamut {
    /// Creates a gamut from the values of level 9.
    ///
    /// An `index` from 0 to 8 selects a numbered gamut. For an `index` of 255,
    /// the primaries come from `own`: the x and y of red, green and blue, each
    /// multiplied by 32767.
    ///
    /// Returns `None` for any other index. For own primaries, also returns
    /// `None` if they are on one line, or if the D65 white is outside them.
    pub fn of_level9(index: u8, own: [[i16; 2]; 3]) -> Option<Self> {
        match index {
            0..=8 => Some(Self {
                index,
                own: [[0; 2]; 3],
            }),
            OWN_PRIMARIES => {
                let gamut = Self { index, own };
                to_xyz(gamut.chromaticities()).map(|_| gamut)
            }
            _ => None,
        }
    }

    /// Returns the gamut of a screen with these primaries.
    pub fn of_screen(primaries: Primaries) -> Self {
        Self {
            index: primaries.index(),
            own: [[0; 2]; 3],
        }
    }

    /// Returns the index in level 9: 0 to 8 for a numbered gamut, or 255 for
    /// own primaries.
    pub fn index(&self) -> u8 {
        self.index
    }

    /// Returns the own primaries of the gamut, or `None` if the gamut is
    /// numbered.
    ///
    /// They are the x and y of red, green and blue, each multiplied by 32767.
    pub fn own(&self) -> Option<[[i16; 2]; 3]> {
        (self.index == OWN_PRIMARIES).then_some(self.own)
    }

    /// Returns the screen primaries that are the same as those of this gamut.
    ///
    /// Own primaries match if each x and y differs by at most one code.
    /// Returns `None` for any other gamut, such as DCI-P3.
    pub fn screen_primaries(&self) -> Option<Primaries> {
        let Some(own) = self.own() else {
            return Primaries::of_index(self.index);
        };
        [Primaries::Bt709, Primaries::DisplayP3, Primaries::Bt2020]
            .into_iter()
            .find(|&screen| {
                let theirs = Self::of_screen(screen).chromaticities();
                (own.iter().flatten())
                    .zip(theirs.iter().flatten())
                    .all(|(&code, &value)| code.abs_diff(primaries_code(value)) <= 1)
            })
    }

    /// Returns the x and y chromaticity of the white point.
    ///
    /// It is [`D65`], except for DCI-P3 (index 5) and ACES (index 6).
    pub fn white(&self) -> [f64; 2] {
        match self.index {
            5 => DCI_WHITE,
            6 => ACES_WHITE,
            _ => D65,
        }
    }

    /// Returns the x and y chromaticity of red, green and blue.
    pub fn chromaticities(&self) -> [[f64; 2]; 3] {
        match self.own() {
            Some(own) => own.map(|xy| xy.map(|code| f64::from(code) / CODE_SCALE)),
            None => NUMBERED[usize::from(self.index)],
        }
    }
}

/// Converts an x or y chromaticity to the nearest code of level 9.
///
/// The code is the value multiplied by 32767.
pub fn primaries_code(value: f64) -> i16 {
    (value * CODE_SCALE).round().clamp(-CODE_SCALE, CODE_SCALE) as i16
}

/// A table that moves colors from the gamut of a mastering display into that
/// of a screen.
///
/// For each intensity and hue, the table has two values. The first is the edge
/// of the screen gamut, as ICtCp chroma. The second is the strength of the
/// squeeze for chroma past [`SQUEEZE_FROM`] of that edge. It is the `1 / s` of
/// a Reinhard curve, which moves the highest chroma of the mastering display
/// to the edge. A strength of 0 changes nothing.
#[derive(Debug, PartialEq)]
pub struct GamutSqueeze {
    table: Box<[[f32; 2]]>,
    /// Linear BT.709 RGB to the screen's, by rows.
    to_screen: [[f32; 3]; 3],
    /// For each of the table's intensities: the most of a color's
    /// brightest channel in the screen's RGB its dimmest has, where it
    /// starts to be squeezed, at that intensity or below. A color with more
    /// in its dimmest channel is left as it is.
    protected: [f32; INTENSITIES],
}

impl GamutSqueeze {
    /// Returns the squeeze from the gamut `from` to a screen with the
    /// primaries `screen`.
    ///
    /// The function keeps the last few results, because a table takes time to
    /// make. Returns `None` if `from` fits in the gamut of the screen.
    pub fn of(from: Gamut, screen: Primaries) -> Option<Arc<Self>> {
        static KEPT: Mutex<KeptSqueezes> = Mutex::new(KeptSqueezes(Vec::new()));
        let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.squeeze(from, screen)
    }

    /// Creates the squeeze from the gamut `from` to a screen with the
    /// primaries `screen`.
    ///
    /// This always calculates a new table, but [`of`](Self::of) can return an
    /// existing one. Returns `None` if `from` fits in the gamut of the screen.
    pub fn new(from: Gamut, screen: Primaries) -> Option<Self> {
        let screens = Gamut::of_screen(screen);
        let to_screen = from_bt709(screens.chromaticities())?;
        let into = from_lms(to_screen);
        let out_of = from_lms(from_bt709(from.chromaticities())?);
        let mut table = vec![[0.0; 2]; INTENSITIES * HUES].into_boxed_slice();
        let mut goes_on = vec![false; INTENSITIES * HUES];
        let mut protected = [0.0f32; INTENSITIES];
        for (row, protected) in protected.iter_mut().enumerate() {
            let intensity = row as f32 / (INTENSITIES - 1) as f32;
            for column in 0..HUES {
                let hue = column as f32 / HUES as f32 * std::f32::consts::TAU;
                let turn = [hue.cos(), hue.sin()];
                let theirs = edge(&out_of, intensity, turn);
                let most = most_chroma(&out_of, intensity, turn, theirs);
                let edge = edge(&into, intensity, turn);
                let fits = theirs <= FITS_WITHIN * edge
                    && most <= FITS_WITHIN * most_chroma(&into, intensity, turn, edge);
                let squeeze = if edge > 0.0 && !fits {
                    1.0 / (1.0 - SQUEEZE_FROM) - 1.0 / (most / edge - SQUEEZE_FROM)
                } else {
                    0.0
                };
                table[row * HUES + column] = [edge, squeeze];
                goes_on[row * HUES + column] = most > FITS_WITHIN * theirs;
                let at = PROTECTED_MARGIN * SQUEEZE_FROM * edge;
                let rgb = by_rows(into, lms_at(intensity, turn, at));
                let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
                if brightest > 0.0 {
                    *protected = protected.max(rgb[0].min(rgb[1]).min(rgb[2]) / brightest);
                }
            }
        }
        let table = hardened(&table, &goes_on);
        let mut most = 0.0f32;
        for protected in &mut protected {
            most = most.max(*protected);
            *protected = most;
        }
        table
            .iter()
            .any(|&[_, squeeze]| squeeze > 0.0)
            .then(|| Self {
                table,
                to_screen: to_screen.map(|row| row.map(|c| c as f32)),
                protected,
            })
    }

    /// Returns the table, for a texture with [`HUES`] columns and
    /// [`INTENSITIES`] rows.
    ///
    /// Each entry has the edge of the screen gamut and the strength of the
    /// squeeze.
    pub fn table(&self) -> &[[f32; 2]] {
        &self.table
    }

    /// Returns the edge of the screen gamut and the strength of the squeeze
    /// for a color.
    ///
    /// `intensity` is a PQ signal, and `hue` is an angle in radians. The
    /// function interpolates between the entries of the table, and wraps
    /// around after the last hue.
    pub fn at(&self, intensity: f32, hue: f32) -> [f32; 2] {
        let last = (INTENSITIES - 1) as f32;
        let down = (intensity * last).clamp(0.0, last);
        let row = (down as usize).min(INTENSITIES - 2);
        let below = down - row as f32;
        let hues = HUES as f32;
        let across = hue / std::f32::consts::TAU * hues;
        let across = across - (across / hues).floor() * hues;
        let column = (across as usize).min(HUES - 1);
        let past = across - column as f32;
        let next = (column + 1) % HUES;
        let value = |row: usize, column: usize| self.table[row * HUES + column];
        let mix = |a: [f32; 2], b: [f32; 2], t: f32| [0, 1].map(|i| a[i] + (b[i] - a[i]) * t);
        let first = mix(value(row, column), value(row, next), past);
        let second = mix(value(row + 1, column), value(row + 1, next), past);
        mix(first, second, below)
    }

    /// Returns a limit for colors that the squeeze does not change, for a peak
    /// of `peak` nits.
    ///
    /// Divide the dimmest channel of a color by its brightest channel, in the
    /// linear RGB of the screen. If the result reaches the limit, the color is
    /// close to gray, and the squeeze has no effect.
    pub fn protected_under(&self, peak: f32) -> f32 {
        let row = (nits_to_pq(peak) * (INTENSITIES - 1) as f32).ceil() as usize + 1;
        self.protected[row.min(INTENSITIES - 1)]
    }

    /// Moves a color into the gamut of the screen.
    ///
    /// `rgb` is linear BT.709 light relative to the SDR white of the screen,
    /// and so is the result. `white` is that SDR white in nits.
    pub fn squeezed(&self, rgb: [f32; 3], white: f32) -> [f32; 3] {
        self.squeezed_by(rgb, white, (nits_to_pq, pq_to_nits), |ct, cp| cp.atan2(ct))
    }

    /// As `squeezed`, PQ's curves read from `tables`, and left as it is
    /// where its dimmest channel in the screen's RGB has `protected` of its
    /// brightest or more (`protected_under`).
    #[cfg(feature = "frames")]
    #[inline(always)]
    pub(crate) fn squeezed_quickly(
        &self,
        rgb: [f32; 3],
        white: f32,
        protected: f32,
        tables: &Tables,
    ) -> [f32; 3] {
        let screens = by_rows(self.to_screen, rgb);
        let brightest = screens[0].max(screens[1]).max(screens[2]);
        if screens[0].min(screens[1]).min(screens[2]) >= protected * brightest {
            return rgb;
        }
        self.squeezed_by(
            rgb,
            white,
            (
                |nits| tables.pq_signal(nits),
                |signal| tables.pq_nits(signal),
            ),
            hue_of,
        )
    }

    /// As `squeezed`, by PQ's curves `to_signal` and `to_nits`, and the
    /// hue `hue(ct, cp)` of a color's chroma.
    #[inline(always)]
    fn squeezed_by(
        &self,
        rgb: [f32; 3],
        white: f32,
        (to_signal, to_nits): (impl Fn(f32) -> f32, impl Fn(f32) -> f32),
        hue: impl Fn(f32, f32) -> f32,
    ) -> [f32; 3] {
        let lms = by_rows(BT709_TO_LMS, rgb.map(|c| c * white)).map(to_signal);
        let [intensity, ct, cp] = by_rows(LMS_TO_ICTCP, lms);
        let chroma = (ct * ct + cp * cp).sqrt();
        let [edge, squeeze] = self.at(intensity, hue(ct, cp));
        if squeeze <= 0.0 || edge <= 0.0 {
            return rgb;
        }
        let toward = chroma / edge;
        if toward <= SQUEEZE_FROM {
            return rgb;
        }
        let past = toward - SQUEEZE_FROM;
        let scale = (SQUEEZE_FROM + past / (1.0 + past * squeeze)) / toward;
        let nits = by_rows(ICTCP_TO_LMS, [intensity, ct * scale, cp * scale]).map(to_nits);
        by_rows(LMS_TO_BT709, nits).map(|c| c / white)
    }
}

/// A mastering display's gamut and the primaries of a screen.
type Pair = (Gamut, Primaries);

/// The squeezes made last, each with its pair, the oldest first:
/// `KEPT_SQUEEZES` of them at the most.
struct KeptSqueezes(Vec<(Pair, Option<Arc<GamutSqueeze>>)>);

impl KeptSqueezes {
    /// The squeeze from `from` into a screen of `screen`'s primaries, as
    /// kept, or made and kept in the oldest's place where there's no room;
    /// none where `from` fits in the screen's gamut.
    fn squeeze(&mut self, from: Gamut, screen: Primaries) -> Option<Arc<GamutSqueeze>> {
        let Self(kept) = self;
        if let Some((_, squeeze)) = kept.iter().find(|(pair, _)| *pair == (from, screen)) {
            return squeeze.clone();
        }
        let squeeze = GamutSqueeze::new(from, screen).map(Arc::new);
        if kept.len() == KEPT_SQUEEZES {
            kept.remove(0);
        }
        kept.push(((from, screen), squeeze.clone()));
        squeeze
    }
}

/// The hue of a color of chroma `ct` and `cp` in ICtCp, as `cp.atan2(ct)`
/// is, within 1e-5 of it, without calling it: in radians from −π to π.
#[cfg(feature = "frames")]
#[inline(always)]
fn hue_of(ct: f32, cp: f32) -> f32 {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (across, up) = (ct.abs(), cp.abs());
    let ratio = across.min(up) / across.max(up).max(f32::MIN_POSITIVE);
    let square = ratio * ratio;
    let turn = [-0.121_239_07, 0.195_635_93, -0.332_994_6, 0.999_995_6]
        .into_iter()
        .fold(-0.013_480_47 * square + 0.057_477_314, |sum, term| {
            sum * square + term
        })
        * ratio;
    let turn = if up > across { FRAC_PI_2 - turn } else { turn };
    let turn = if ct < 0.0 { PI - turn } else { turn };
    if cp < 0.0 { -turn } else { turn }
}

/// `table`, each step squeezing no less than those beside it, in intensity
/// and hue, where the mastering display's gamut `goes_on` past its first
/// end. A color between two steps can be as far out as at one of them, and
/// halfway to one that hardly squeezes, it would stay far outside the
/// screen's gamut.
fn hardened(table: &[[f32; 2]], goes_on: &[bool]) -> Box<[[f32; 2]]> {
    let beside = |at: usize| {
        let (row, column) = (at / HUES, at % HUES);
        let rows = row.saturating_sub(1)..=(row + 1).min(INTENSITIES - 1);
        rows.flat_map(move |row| {
            [column + HUES - 1, column, column + 1].map(|column| row * HUES + column % HUES)
        })
    };
    (table.iter().enumerate())
        .map(|(at, &[edge, squeeze])| {
            let hardest = beside(at)
                .filter(|&beside| goes_on[beside])
                .fold(squeeze, |hardest, beside| hardest.max(table[beside][1]));
            [edge, hardest]
        })
        .collect()
}

/// The chroma in ICtCp of the edge of the gamut whose RGB `to_gamut`
/// makes of BT.2100's LMS, at `intensity`, a PQ signal, and a hue's cosine
/// and sine `turn`: the first chroma out from gray at which a channel is
/// under 0. `MAX_CHROMA` where none is.
fn edge(to_gamut: &[[f32; 3]; 3], intensity: f32, turn: [f32; 2]) -> f32 {
    let inside = |chroma| {
        by_rows(*to_gamut, lms_at(intensity, turn, chroma))
            .iter()
            .all(|&c| c >= 0.0)
    };
    let mut within = 0.0;
    while within < MAX_CHROMA && inside(within + EDGE_STEP) {
        within += EDGE_STEP;
    }
    if within >= MAX_CHROMA {
        return MAX_CHROMA;
    }
    let mut past = within + EDGE_STEP;
    for _ in 0..EDGE_HALVINGS {
        let middle = (within + past) / 2.0;
        if inside(middle) {
            within = middle;
        } else {
            past = middle;
        }
    }
    within
}

/// The most chroma in ICtCp of the gamut whose RGB `to_gamut` makes of
/// BT.2100's LMS, at `intensity`, a PQ signal, and a hue's cosine and sine
/// `turn`: its `edge` there, but where it goes on again farther out, as
/// cameras' gamuts do in blue, the end of that, up to where a real color
/// ends, with an LMS signal under 0 or over 1.
fn most_chroma(to_gamut: &[[f32; 3]; 3], intensity: f32, turn: [f32; 2], edge: f32) -> f32 {
    let real = by_rows(ICTCP_TO_LMS, [0.0, turn[0], turn[1]])
        .map(|out| {
            if out < 0.0 {
                -intensity / out
            } else {
                (1.0 - intensity) / out
            }
        })
        .into_iter()
        .fold(f32::INFINITY, f32::min);
    let inside = |chroma| {
        by_rows(*to_gamut, lms_at(intensity, turn, chroma))
            .iter()
            .all(|&c| c >= 0.0)
    };
    let mut past = real;
    let mut within = past;
    while !inside(within) {
        past = within;
        within -= EDGE_STEP;
        if within <= edge {
            return edge;
        }
    }
    for _ in 0..EDGE_HALVINGS {
        let middle = (within + past) / 2.0;
        if inside(middle) {
            within = middle;
        } else {
            past = middle;
        }
    }
    within.max(edge)
}

/// BT.2100's LMS, in nits, of the color at `intensity`, a PQ signal, with
/// `chroma` toward the hue of cosine and sine `turn`.
fn lms_at(intensity: f32, [cosine, sine]: [f32; 2], chroma: f32) -> [f32; 3] {
    by_rows(ICTCP_TO_LMS, [intensity, chroma * cosine, chroma * sine]).map(pq_to_nits)
}

/// From BT.2100's LMS to the RGB `from_bt709` makes of BT.709's, by rows:
/// BT.709's itself, as the crate has it, for a BT.709 screen.
fn from_lms(from_bt709: [[f64; 3]; 3]) -> [[f32; 3]; 3] {
    let lms_to_bt709 = LMS_TO_BT709.map(|row| row.map(f64::from));
    let product = multiplied(from_bt709, lms_to_bt709);
    product.map(|row| row.map(|c| c as f32))
}

/// From linear BT.709 RGB to the RGB of `primaries`, by rows: none where
/// they make no gamut. BT.709's own is exactly the identity.
fn from_bt709(primaries: [[f64; 2]; 3]) -> Option<[[f64; 3]; 3]> {
    let bt709 = NUMBERED[1];
    if primaries == bt709 {
        return Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    }
    Some(multiplied(inverse(to_xyz(primaries)?)?, to_xyz(bt709)?))
}

/// The XYZ of the color at chromaticity `[x, y]` whose Y is 1.
fn xyz_of([x, y]: [f64; 2]) -> [f64; 3] {
    [x / y, 1.0, (1.0 - x - y) / y]
}

/// From the RGB of `primaries`, D65's white at 1, to XYZ, by rows; none
/// where they make no gamut: all on a line, or D65's white outside them,
/// which takes some of a primary away. A primary is the XYZ of its x and y
/// that sum to 1: a camera's past the colors we see, of a y under 0, too.
fn to_xyz(primaries: [[f64; 2]; 3]) -> Option<[[f64; 3]; 3]> {
    let columns = primaries.map(|[x, y]| [x, y, 1.0 - x - y]);
    let rows = [0, 1, 2].map(|i| columns.map(|column| column[i]));
    let scale = by_rows64(inverse(rows)?, xyz_of(D65));
    if scale.iter().any(|&s| s <= 0.0) {
        return None;
    }
    Some(rows.map(|row| [0, 1, 2].map(|i| row[i] * scale[i])))
}

/// `m`'s inverse, none where it has none.
fn inverse(m: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let determinant = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if determinant.abs() < 1e-9 || !determinant.is_finite() {
        return None;
    }
    let over = 1.0 / determinant;
    Some([
        [
            (e * i - f * h) * over,
            (c * h - b * i) * over,
            (b * f - c * e) * over,
        ],
        [
            (f * g - d * i) * over,
            (a * i - c * g) * over,
            (c * d - a * f) * over,
        ],
        [
            (d * h - e * g) * over,
            (b * g - a * h) * over,
            (a * e - b * d) * over,
        ],
    ])
}

/// `a` times `b`.
fn multiplied(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    a.map(|row| [0, 1, 2].map(|j| row[0] * b[0][j] + row[1] * b[1][j] + row[2] * b[2][j]))
}

/// `v` times the matrix of `rows`.
fn by_rows(rows: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    rows.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// As `by_rows`, in f64.
fn by_rows64(rows: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    rows.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

#[cfg(test)]
#[path = "tests/gamut.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/gamut_properties.rs"]
mod properties;
