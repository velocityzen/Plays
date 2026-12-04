//! What the picture shortcuts and menu items do to a block: turning and
//! flipping it, another aspect ratio, a crop, and back to as the file is;
//! and how its HDR is tone mapped.

use gpui::Context;

use super::block::Block;
use super::osd::{Reel, ReelRow, Roll};
use crate::app::refresh_menus;
use crate::block::framing::{ASPECT_RATIOS, Adjustments, CROPS, Ratio, next_ratio};
use crate::media::hdr::ToneMapping;
use crate::media::picture::{Offered, Tone};

impl Block {
    /// A quarter turn clockwise (`1`) or the other way (`-1`).
    pub fn rotate(&mut self, quarter_turns: i32, cx: &mut Context<Self>) {
        let note = if quarter_turns > 0 {
            "Rotated right"
        } else {
            "Rotated left"
        };
        self.adjust(note, cx, |a| {
            a.orientation = a.orientation.rotated(quarter_turns)
        });
    }

    /// Mirror the picture as it shows, left to right.
    pub fn flip_horizontally(&mut self, cx: &mut Context<Self>) {
        self.adjust("Flipped horizontally", cx, |a| {
            a.orientation = a.orientation.flipped_horizontally();
        });
    }

    /// Mirror the picture as it shows, upside down.
    pub fn flip_vertically(&mut self, cx: &mut Context<Self>) {
        self.adjust("Flipped vertically", cx, |a| {
            a.orientation = a.orientation.flipped_vertically();
        });
    }

    pub fn set_aspect_ratio(&mut self, aspect: Option<Ratio>, cx: &mut Context<Self>) {
        let note = match aspect {
            Some(aspect) => format!("Aspect ratio {}", aspect.name),
            None => "Aspect ratio as the file is".to_owned(),
        };
        self.adjust(note, cx, |a| a.aspect = aspect);
    }

    pub fn next_aspect_ratio(&mut self, cx: &mut Context<Self>) {
        self.set_aspect_ratio(next_ratio(self.adjustments.aspect, &ASPECT_RATIOS), cx);
    }

    pub fn set_crop(&mut self, crop: Option<Ratio>, cx: &mut Context<Self>) {
        let note = match crop {
            Some(crop) => format!("Crop {}", crop.name),
            None => "No crop".to_owned(),
        };
        self.adjust(note, cx, |a| a.crop = crop);
    }

    pub fn next_crop(&mut self, cx: &mut Context<Self>) {
        self.set_crop(next_ratio(self.adjustments.crop, &CROPS), cx);
    }

    /// Back to the picture as the file has it.
    pub fn reset_picture(&mut self, cx: &mut Context<Self>) {
        self.adjust("Picture reset", cx, |a| *a = Adjustments::default());
    }

    /// Change the adjustments and say how, if the block shows a video.
    fn adjust(
        &mut self,
        note: impl Into<gpui::SharedString>,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Adjustments),
    ) {
        if !self.playback.local().has_video() {
            self.note("No video", cx);
            return;
        }
        change(&mut self.adjustments);
        self.send_cast_changes(cx);
        self.note_change(note, cx);
        // Video → Aspect Ratio and Crop check what it is now.
        refresh_menus(cx);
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

    /// Tone map HDR by the next curve (`back`, the one before): from the
    /// video's own to each of Plays' in turn, then back to its own; where
    /// the video has none, its own is BT.2390's. The reel rolls to it.
    pub fn step_tone_mapping(&mut self, back: bool, cx: &mut Context<Self>) {
        match self.tone().step(self.tone.offered(), back) {
            Some(tone) => {
                let roll = if back { Roll::Back } else { Roll::Forward };
                self.set_tone_rolling(tone, roll, cx);
            }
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
        refresh_menus(cx);
    }

    fn set_tone_rolling(&mut self, tone: Tone, roll: Roll, cx: &mut Context<Self>) {
        self.set_tone_quietly(tone, cx);
        if let Some(reel) = tone_reel(tone, self.tone.offered(), roll) {
            self.roll_reel(reel, cx);
        }
    }
}

/// The reel of what H goes through for pictures `offered` as they are, at
/// `tone`, rolling `roll`; none for SDR, which isn't tone mapped.
fn tone_reel(tone: Tone, offered: Offered, roll: Roll) -> Option<Reel> {
    let cycle = Tone::cycle(offered);
    let at = tone.place(&cycle)?;
    let rows = cycle
        .iter()
        .map(|tone| ReelRow {
            label: tone.label(offered),
            detail: None,
        })
        .collect();
    Some(Reel { rows, at, roll })
}

#[cfg(test)]
#[path = "tests/adjust.rs"]
mod tests;
