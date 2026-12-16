//! What the picture shortcuts and menu items do to a block: turning and
//! flipping it, another aspect ratio, a crop, and back to as the file is;
//! filling the block with it or fitting it whole; how it's scaled up;
//! whether it's deinterlaced and how it's deblocked; and how its HDR is
//! tone mapped. Aspect ratios, crops, upscalings, deblockings and tone
//! mappings roll a reel of them.

use gpui::Context;

use super::Block;
use super::osd::{Reel, ReelRow, Roll};
use crate::media::framing::{ASPECT_RATIOS, Adjustments, CROPS, Ratio, ratio_place, step_ratio};
use crate::media::hdr::ToneMapping;
use crate::media::picture::{Offered, Tone};
use crate::settings::fields::{DEBLOCKINGS, UPSCALINGS};
use crate::settings::{Deblocking, Settings, Upscaling, VideoFit};

impl Block {
    /// A quarter turn clockwise (`1`) or the other way (`-1`).
    pub fn rotate(&mut self, quarter_turns: i32, cx: &mut Context<Self>) {
        let note = if quarter_turns > 0 {
            "Rotated right"
        } else {
            "Rotated left"
        };
        self.adjust_noting(note, cx, |a| {
            a.orientation = a.orientation.rotated(quarter_turns)
        });
    }

    /// Mirror the picture as it shows, left to right.
    pub fn flip_horizontally(&mut self, cx: &mut Context<Self>) {
        self.adjust_noting("Flipped horizontally", cx, |a| {
            a.orientation = a.orientation.flipped_horizontally();
        });
    }

    /// Mirror the picture as it shows, upside down.
    pub fn flip_vertically(&mut self, cx: &mut Context<Self>) {
        self.adjust_noting("Flipped vertically", cx, |a| {
            a.orientation = a.orientation.flipped_vertically();
        });
    }

    /// Show the picture at `aspect`, or as the file is, and the reel at it.
    pub fn set_aspect_ratio(&mut self, aspect: Option<Ratio>, cx: &mut Context<Self>) {
        self.reshape(Shape::Aspect, aspect, Roll::Still, cx);
    }

    /// Show the picture at the next aspect ratio (`back`, the one before),
    /// as the file is between the last and the first, rolling the reel.
    pub fn step_aspect_ratio(&mut self, back: bool, cx: &mut Context<Self>) {
        let aspect = step_ratio(self.adjustments.aspect, &ASPECT_RATIOS, back);
        self.reshape(Shape::Aspect, aspect, Roll::going(back), cx);
    }

    pub fn next_aspect_ratio(&mut self, cx: &mut Context<Self>) {
        self.step_aspect_ratio(false, cx);
    }

    pub fn previous_aspect_ratio(&mut self, cx: &mut Context<Self>) {
        self.step_aspect_ratio(true, cx);
    }

    /// Crop the picture to `crop`, or not at all, and show the reel at it.
    pub fn set_crop(&mut self, crop: Option<Ratio>, cx: &mut Context<Self>) {
        self.reshape(Shape::Crop, crop, Roll::Still, cx);
    }

    /// Crop the picture to the next shape (`back`, the one before), not at
    /// all between the last and the first, rolling the reel.
    pub fn step_crop(&mut self, back: bool, cx: &mut Context<Self>) {
        let crop = step_ratio(self.adjustments.crop, &CROPS, back);
        self.reshape(Shape::Crop, crop, Roll::going(back), cx);
    }

    pub fn next_crop(&mut self, cx: &mut Context<Self>) {
        self.step_crop(false, cx);
    }

    pub fn previous_crop(&mut self, cx: &mut Context<Self>) {
        self.step_crop(true, cx);
    }

    fn reshape(&mut self, shape: Shape, ratio: Option<Ratio>, roll: Roll, cx: &mut Context<Self>) {
        let changed = self.adjust(cx, |a| match shape {
            Shape::Aspect => a.aspect = ratio,
            Shape::Crop => a.crop = ratio,
        });
        if changed {
            self.roll_reel(ratio_reel(shape, ratio, roll), cx);
        }
    }

    /// Back to the picture as the file has it, fitting the block as
    /// Settings start blocks.
    pub fn reset_picture(&mut self, cx: &mut Context<Self>) {
        if self.adjust(cx, |a| *a = Adjustments::default()) {
            self.fit = cx.global::<Settings>().video_fit;
            self.note_change("Picture reset", cx);
        }
    }

    /// How its picture fits it: whole, or filling it.
    pub fn fit(&self) -> VideoFit {
        self.fit
    }

    /// Whether its picture fills it, cropped at the edges.
    pub fn fills(&self) -> bool {
        self.fit == VideoFit::Fill
    }

    /// Fit the whole picture in it, or fill it with the picture, as `fit`
    /// says, if it shows a video; from file to file.
    pub fn set_fit(&mut self, fit: VideoFit, cx: &mut Context<Self>) {
        if !self.playback.local().has_video() {
            self.note("No video", cx);
            return;
        }
        // The menus check it once the command that set it has run.
        self.fit = fit;
        let note = match fit {
            VideoFit::Fit => "Fit",
            VideoFit::Fill => "Fill",
        };
        self.note_change(note, cx);
    }

    /// Fit its picture as Settings now start blocks, without a note; the
    /// menus check it once the command that set them has run.
    pub fn set_fit_quietly(&mut self, fit: VideoFit, cx: &mut Context<Self>) {
        self.fit = fit;
        cx.notify();
    }

    /// How its picture is scaled up, as picked: kept from file to file.
    pub fn upscaling(&self) -> Upscaling {
        self.upscaling
    }

    /// Scale its picture up as `upscaling` says, and show the reel at it,
    /// if it shows a video.
    pub fn set_upscaling(&mut self, upscaling: Upscaling, cx: &mut Context<Self>) {
        self.upscale_rolling(upscaling, Roll::Still, cx);
    }

    /// Scale its picture up the next way (`back`, the one before), the
    /// first after the last, rolling the reel, if it shows a video.
    pub fn step_upscaling(&mut self, back: bool, cx: &mut Context<Self>) {
        let upscaling = self.upscaling.step(back);
        self.upscale_rolling(upscaling, Roll::going(back), cx);
    }

    pub fn next_upscaling(&mut self, cx: &mut Context<Self>) {
        self.step_upscaling(false, cx);
    }

    pub fn previous_upscaling(&mut self, cx: &mut Context<Self>) {
        self.step_upscaling(true, cx);
    }

    /// Scale its picture up as Settings now start blocks, without a reel;
    /// the menus check it once the command that set them has run.
    pub fn set_upscaling_quietly(&mut self, upscaling: Upscaling, cx: &mut Context<Self>) {
        self.upscaling = upscaling;
        cx.notify();
    }

    fn upscale_rolling(&mut self, upscaling: Upscaling, roll: Roll, cx: &mut Context<Self>) {
        if !self.playback.local().has_video() {
            self.note("No video", cx);
            return;
        }
        self.set_upscaling_quietly(upscaling, cx);
        self.roll_reel(upscaling_reel(upscaling, roll), cx);
    }

    /// How its frames are deinterlaced and deblocked, as picked: kept from
    /// file to file.
    pub fn filters(&self) -> filters::Filters {
        self.filters.get()
    }

    /// Whether it deinterlaces video marked interlaced.
    pub fn deinterlaces(&self) -> bool {
        self.filters().deinterlace
    }

    /// Deinterlace its video, or not, as `turn` has it, given whether it
    /// does, saying which, if it shows a video.
    pub fn turn_deinterlace(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        if !self.playback.local().has_video() {
            self.note("No video", cx);
            return;
        }
        let on = turn(self.deinterlaces());
        self.set_deinterlace_quietly(on, cx);
        self.note_change(
            if on {
                "Deinterlace on"
            } else {
                "Deinterlace off"
            },
            cx,
        );
    }

    /// Deinterlace its video, or not, as Settings now start blocks,
    /// without a note.
    pub fn set_deinterlace_quietly(&mut self, deinterlace: bool, cx: &mut Context<Self>) {
        self.refilter(
            filters::Filters {
                deinterlace,
                ..self.filters()
            },
            cx,
        );
    }

    /// How hard its video's blocks are smoothed.
    pub fn deblocking(&self) -> Deblocking {
        Deblocking::of(self.filters().deblock)
    }

    /// Deblock its video as `deblocking` says, and show the reel at it, if
    /// it shows a video.
    pub fn set_deblocking(&mut self, deblocking: Deblocking, cx: &mut Context<Self>) {
        self.deblock_rolling(deblocking, Roll::Still, cx);
    }

    /// Deblock its video the next way (`back`, the one before), the first
    /// after the last, rolling the reel, if it shows a video.
    pub fn step_deblocking(&mut self, back: bool, cx: &mut Context<Self>) {
        let deblocking = self.deblocking().step(back);
        self.deblock_rolling(deblocking, Roll::going(back), cx);
    }

    pub fn next_deblocking(&mut self, cx: &mut Context<Self>) {
        self.step_deblocking(false, cx);
    }

    pub fn previous_deblocking(&mut self, cx: &mut Context<Self>) {
        self.step_deblocking(true, cx);
    }

    /// Deblock its video as Settings now start blocks, without a reel.
    pub fn set_deblocking_quietly(&mut self, deblocking: Deblocking, cx: &mut Context<Self>) {
        self.refilter(
            filters::Filters {
                deblock: deblocking.filtered(),
                ..self.filters()
            },
            cx,
        );
    }

    fn deblock_rolling(&mut self, deblocking: Deblocking, roll: Roll, cx: &mut Context<Self>) {
        if !self.playback.local().has_video() {
            self.note("No video", cx);
            return;
        }
        self.set_deblocking_quietly(deblocking, cx);
        self.roll_reel(deblocking_reel(deblocking, roll), cx);
    }

    /// Filter its frames as `filters` say from now on: the picture on
    /// screen too, where it's paused, and a device's where it's re-encoded
    /// for it.
    pub(super) fn refilter(&mut self, filters: filters::Filters, cx: &mut Context<Self>) {
        if filters == self.filters() {
            return;
        }
        self.filters.set(filters);
        self.playback.refilter_picture();
        self.send_cast_changes(cx);
        cx.notify();
    }

    /// Change the adjustments and say how, if the block shows a video.
    fn adjust_noting(
        &mut self,
        note: impl Into<gpui::SharedString>,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Adjustments),
    ) {
        if self.adjust(cx, change) {
            self.note_change(note, cx);
        }
    }

    /// Change the adjustments, if the block shows a video: whether it does.
    fn adjust(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Adjustments)) -> bool {
        if !self.playback.local().has_video() {
            self.note("No video", cx);
            return false;
        }
        change(&mut self.adjustments);
        self.send_cast_changes(cx);
        true
    }

    /// How it is turned, shaped and cropped.
    pub fn adjustments(&self) -> Adjustments {
        self.adjustments
    }

    /// How it tone maps HDR, as picked: kept from file to file.
    pub fn tone(&self) -> Tone {
        self.tone.get()
    }

    /// How it fits HDR to the screen now.
    pub fn tone_mapping(&self) -> ToneMapping {
        self.tone().mapping()
    }

    /// Tone map HDR by the next curve (`back`, the one before): from Auto,
    /// the video's own, to each of Plays' in turn, then back to Auto; where
    /// the video has none, Auto is BT.2390's. The reel rolls to it.
    pub fn step_tone_mapping(&mut self, back: bool, cx: &mut Context<Self>) {
        match self.tone().step(self.tone.offered(), back) {
            Some(tone) => self.set_tone_rolling(tone, Roll::going(back), cx),
            None => self.note("No HDR video", cx),
        }
    }

    pub fn next_tone_mapping(&mut self, cx: &mut Context<Self>) {
        self.step_tone_mapping(false, cx);
    }

    pub fn previous_tone_mapping(&mut self, cx: &mut Context<Self>) {
        self.step_tone_mapping(true, cx);
    }

    /// Tone map HDR as `tone` says, and show the reel at it.
    pub fn set_tone(&mut self, tone: Tone, cx: &mut Context<Self>) {
        self.set_tone_rolling(tone, Roll::Still, cx);
    }

    /// Tone map HDR as Settings now start blocks on, without a reel.
    pub fn set_tone_quietly(&mut self, tone: Tone, cx: &mut Context<Self>) {
        self.tone.set(tone);
        self.picture_settings_changed(cx);
    }

    fn set_tone_rolling(&mut self, tone: Tone, roll: Roll, cx: &mut Context<Self>) {
        self.set_tone_quietly(tone, cx);
        if let Some(reel) = tone_reel(tone, self.tone.offered(), roll) {
            self.roll_reel(reel, cx);
        }
    }
}

/// The reel of the ways to scale up, at `upscaling`, rolling `roll`.
fn upscaling_reel(upscaling: Upscaling, roll: Roll) -> Reel {
    let at = UPSCALINGS
        .iter()
        .position(|(each, _)| *each == upscaling)
        .unwrap_or(0);
    let rows = UPSCALINGS
        .iter()
        .map(|(_, name)| ReelRow::named(format!("{name} upscaling")))
        .collect();
    Reel::round(rows, at, roll)
}

/// The reel of the ways to deblock, at `deblocking`, rolling `roll`.
fn deblocking_reel(deblocking: Deblocking, roll: Roll) -> Reel {
    let at = DEBLOCKINGS
        .iter()
        .position(|(each, _)| *each == deblocking)
        .unwrap_or(0);
    let rows = DEBLOCKINGS
        .iter()
        .map(|(_, name)| ReelRow::named(format!("Deblocking {}", name.to_lowercase())))
        .collect();
    Reel::round(rows, at, roll)
}

/// The reel of what H goes through for pictures `offered` as they are, at
/// `tone`, rolling `roll`; none for SDR, which isn't tone mapped.
fn tone_reel(tone: Tone, offered: Offered, roll: Roll) -> Option<Reel> {
    let cycle = Tone::cycle(offered);
    let at = tone.place(&cycle)?;
    let rows = cycle
        .iter()
        .map(|tone| ReelRow::named(tone.label(offered)))
        .collect();
    Some(Reel::round(rows, at, roll))
}

/// What the picture's shape is changed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Aspect,
    Crop,
}

/// The reel of what X goes through for the aspect ratio, or C for the
/// crop, at `ratio`, rolling `roll`: as the file is, then each shape.
fn ratio_reel(shape: Shape, ratio: Option<Ratio>, roll: Roll) -> Reel {
    let (none, named, ratios) = match shape {
        Shape::Aspect => ("Aspect as the file is", "Aspect", &ASPECT_RATIOS[..]),
        Shape::Crop => ("No crop", "Crop", &CROPS[..]),
    };
    let rows = std::iter::once(ReelRow::named(none))
        .chain(
            ratios
                .iter()
                .map(|ratio| ReelRow::named(format!("{named} {}", ratio.name))),
        )
        .collect();
    Reel::round(rows, ratio_place(ratio, ratios), roll)
}

#[cfg(test)]
#[path = "tests/adjust.rs"]
mod tests;
