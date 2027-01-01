//! Changes to the picture of a block, for the shortcuts and the menu items.
//!
//! These are rotation, mirroring, the aspect ratio, the crop, the projection of
//! 360° video, the color format, the fit, upscaling, deinterlacing, deblocking,
//! debanding and HDR tone mapping. Tone mapping fits the brightness of HDR video
//! to the screen. Deblocking smooths the edges of compression blocks.
//!
//! A shortcut that steps through several values shows them on a reel, which is
//! a short list that rolls to the new value.

use gpui::Context;

use super::Block;
use super::osd::{Reel, ReelRow, Roll};
use crate::screens::refresh_rate::Shows;
use crate::settings::fields::{DEBANDINGS, DEBLOCKINGS, UPSCALINGS};
use crate::settings::{Debanding, Deblocking, Settings, Upscaling, VideoFit};
use media::decoder::MediaInfo;
use media::framing::{ASPECT_RATIOS, Adjustments, CROPS, Ratio, ratio_place, step_ratio};
use media::hdr::{ColorFormat, ToneMapping};
use media::picture::{Look, Offered, Tone};
use media::sphere::{Facing, Projection};
use media::zoom::Zoom;

/// The number of frames per second that the video of a file shows, if it has
/// video with a frame rate. Deinterlaced video shows two for each frame of the
/// file, one for each field.
fn frames_shown(info: &MediaInfo, deinterlaces: bool) -> Option<f64> {
    let frame_rate = info.frame_rate.filter(|_| info.has_video)?;
    let interlaced = (info.video_details.as_ref()).is_some_and(|video| video.interlaced);
    let fields = if interlaced && deinterlaces { 2.0 } else { 1.0 };
    Some(frame_rate * fields)
}

impl Block {
    /// Rotates the picture by a quarter turn, clockwise (`1`) or
    /// counterclockwise (`-1`).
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

    /// Mirrors the picture left to right, as it shows now.
    pub fn flip_horizontally(&mut self, cx: &mut Context<Self>) {
        self.adjust_noting("Flipped horizontally", cx, |a| {
            a.orientation = a.orientation.flipped_horizontally();
        });
    }

    /// Mirrors the picture top to bottom, as it shows now.
    pub fn flip_vertically(&mut self, cx: &mut Context<Self>) {
        self.adjust_noting("Flipped vertically", cx, |a| {
            a.orientation = a.orientation.flipped_vertically();
        });
    }

    /// Shows the picture at the aspect ratio `aspect`, and shows the reel at
    /// that value.
    ///
    /// `None` uses the aspect ratio of the file.
    pub fn set_aspect_ratio(&mut self, aspect: Option<Ratio>, cx: &mut Context<Self>) {
        self.reshape(Shape::Aspect, aspect, Roll::Still, cx);
    }

    /// Changes to the next aspect ratio, or to the previous one if `back` is
    /// `true`, and rolls the reel.
    ///
    /// The aspect ratio of the file comes between the last value and the
    /// first.
    pub fn step_aspect_ratio(&mut self, back: bool, cx: &mut Context<Self>) {
        let aspect = step_ratio(self.adjustments.aspect, &ASPECT_RATIOS, back);
        self.reshape(Shape::Aspect, aspect, Roll::going(back), cx);
    }

    /// Changes to the next aspect ratio, and rolls the reel.
    pub fn next_aspect_ratio(&mut self, cx: &mut Context<Self>) {
        self.step_aspect_ratio(false, cx);
    }

    /// Changes to the previous aspect ratio, and rolls the reel.
    pub fn previous_aspect_ratio(&mut self, cx: &mut Context<Self>) {
        self.step_aspect_ratio(true, cx);
    }

    /// Crops the picture to `crop`, and shows the reel at that value. `None`
    /// removes the crop.
    pub fn set_crop(&mut self, crop: Option<Ratio>, cx: &mut Context<Self>) {
        self.reshape(Shape::Crop, crop, Roll::Still, cx);
    }

    /// Changes to the next crop, or to the previous one if `back` is `true`,
    /// and rolls the reel.
    ///
    /// No crop comes between the last value and the first.
    pub fn step_crop(&mut self, back: bool, cx: &mut Context<Self>) {
        let crop = step_ratio(self.adjustments.crop, &CROPS, back);
        self.reshape(Shape::Crop, crop, Roll::going(back), cx);
    }

    /// Changes to the next crop, and rolls the reel.
    pub fn next_crop(&mut self, cx: &mut Context<Self>) {
        self.step_crop(false, cx);
    }

    /// Changes to the previous crop, and rolls the reel.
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

    /// Returns the projection that the picture shows with, from the user or
    /// from the file.
    pub fn projection(&self) -> Projection {
        self.framing()
            .map_or(Projection::Flat, |framing| framing.projection())
    }

    /// Shows the picture with `projection`, looking to the front, and shows
    /// the reel at that value.
    ///
    /// `None` uses the projection that the file names.
    pub fn set_projection(&mut self, projection: Option<Projection>, cx: &mut Context<Self>) {
        self.project(projection, Roll::Still, cx);
    }

    /// Changes to the next projection, or to the previous one if `back` is
    /// `true`, and rolls the reel.
    ///
    /// The projection of the file comes between the last value and the first.
    pub fn step_projection(&mut self, back: bool, cx: &mut Context<Self>) {
        let projection = Projection::step(self.adjustments.projection, back);
        self.project(projection, Roll::going(back), cx);
    }

    /// Changes to the next projection, and rolls the reel.
    pub fn next_projection(&mut self, cx: &mut Context<Self>) {
        self.step_projection(false, cx);
    }

    /// Changes to the previous projection, and rolls the reel.
    pub fn previous_projection(&mut self, cx: &mut Context<Self>) {
        self.step_projection(true, cx);
    }

    fn project(&mut self, projection: Option<Projection>, roll: Roll, cx: &mut Context<Self>) {
        if self.adjust(cx, |a| a.projection = projection) {
            self.zoom = Zoom::default();
            self.facing = Facing::default();
            self.roll_reel(projection_reel(projection, roll), cx);
        }
    }

    /// Reads the video as `colors`, in place of what its label says, and shows
    /// the reel at that value.
    ///
    /// `None` uses the label again. The file does not change.
    pub fn set_color_format(&mut self, colors: Option<ColorFormat>, cx: &mut Context<Self>) {
        self.read_as(colors, Roll::Still, cx);
    }

    /// Changes to the next color format, or to the previous one if `back` is
    /// `true`, and rolls the reel.
    ///
    /// The label of the file comes between the last value and the first.
    pub fn step_color_format(&mut self, back: bool, cx: &mut Context<Self>) {
        let colors = ColorFormat::step(self.adjustments.colors, back);
        self.read_as(colors, Roll::going(back), cx);
    }

    /// Changes to the next color format, and rolls the reel.
    pub fn next_color_format(&mut self, cx: &mut Context<Self>) {
        self.step_color_format(false, cx);
    }

    /// Changes to the previous color format, and rolls the reel.
    pub fn previous_color_format(&mut self, cx: &mut Context<Self>) {
        self.step_color_format(true, cx);
    }

    fn read_as(&mut self, colors: Option<ColorFormat>, roll: Roll, cx: &mut Context<Self>) {
        if self.adjust(cx, |a| a.colors = colors) {
            self.roll_reel(color_format_reel(colors, roll), cx);
        }
    }

    /// Removes all adjustments of the picture and the zoom, and uses the fit
    /// from Settings.
    pub fn reset_picture(&mut self, cx: &mut Context<Self>) {
        if self.adjust(cx, |a| *a = Adjustments::default()) {
            self.fit = cx.global::<Settings>().video_fit;
            self.zoom = Zoom::default();
            self.facing = Facing::default();
            self.note_change("Picture reset", cx);
        }
    }

    /// Returns how the picture fits the block: whole, or filling the block.
    pub fn fit(&self) -> VideoFit {
        self.fit
    }

    /// Returns `true` if the picture fills the block and is cut at the edges.
    pub fn fills(&self) -> bool {
        self.fit == VideoFit::Fill
    }

    /// Sets how the picture fits the block, and shows a note.
    ///
    /// The choice stays when another file opens. If the block shows no video,
    /// a note says so and nothing changes.
    pub fn set_fit(&mut self, fit: VideoFit, cx: &mut Context<Self>) {
        if !self.playback.local().has_video() {
            self.note("No video", cx);
            return;
        }
        // The menus check it once the command that set it has run.
        self.fit = fit;
        let note = match fit {
            VideoFit::Fit => "Picture Fit",
            VideoFit::Fill => "Picture Fill",
        };
        self.note_change(note, cx);
    }

    /// Sets how the picture fits the block, without a note. This is for a
    /// change in Settings.
    pub fn set_fit_quietly(&mut self, fit: VideoFit, cx: &mut Context<Self>) {
        self.fit = fit;
        cx.notify();
    }

    /// Returns how the picture is scaled up. The choice stays when another
    /// file opens.
    pub fn upscaling(&self) -> Upscaling {
        self.upscaling
    }

    /// Sets how the picture is scaled up, and shows the reel at that value.
    ///
    /// If the block shows no video, a note says so and nothing changes.
    pub fn set_upscaling(&mut self, upscaling: Upscaling, cx: &mut Context<Self>) {
        self.upscale_rolling(upscaling, Roll::Still, cx);
    }

    /// Changes to the next way to scale up, or to the previous one if `back`
    /// is `true`, and rolls the reel.
    ///
    /// The first value follows the last. If the block shows no video, a note
    /// says so and nothing changes.
    pub fn step_upscaling(&mut self, back: bool, cx: &mut Context<Self>) {
        let upscaling = self.upscaling.step(back);
        self.upscale_rolling(upscaling, Roll::going(back), cx);
    }

    /// Changes to the next way to scale up, and rolls the reel.
    pub fn next_upscaling(&mut self, cx: &mut Context<Self>) {
        self.step_upscaling(false, cx);
    }

    /// Changes to the previous way to scale up, and rolls the reel.
    pub fn previous_upscaling(&mut self, cx: &mut Context<Self>) {
        self.step_upscaling(true, cx);
    }

    /// Sets how the picture is scaled up, without a reel. This is for a change
    /// in Settings.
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

    /// Returns how frames are deinterlaced, deblocked and debanded. The choice stays
    /// when another file opens.
    pub fn filters(&self) -> filters::Filters {
        self.filters.get()
    }

    /// Returns `true` if the block deinterlaces video that is marked as
    /// interlaced.
    pub fn deinterlaces(&self) -> bool {
        self.filters().deinterlace
    }

    /// Returns what the refresh rate of a screen must match, to show the
    /// video of this block evenly at its normal speed.
    pub fn shows_on_screen(&self) -> Shows {
        let player = self.playback.local();
        if self.casts_picture() || player.error().is_some() {
            return Shows::Nothing;
        }
        let Some(info) = player.info() else {
            return Shows::Unknown;
        };
        frames_shown(&info, self.deinterlaces()).map_or(Shows::Nothing, Shows::Video)
    }

    /// Turns deinterlacing on or off, and shows a note.
    ///
    /// `turn` gets the current state and returns the new one. If the block
    /// shows no video, a note says so and nothing changes.
    pub fn turn_deinterlace(&mut self, turn: impl FnOnce(bool) -> bool, cx: &mut Context<Self>) {
        if !self.playback.local().has_video() {
            self.note("No video", cx);
            return;
        }
        let on = turn(self.deinterlaces());
        self.set_deinterlace_quietly(on, cx);
        self.note_change(
            if on {
                "Deinterlace On"
            } else {
                "Deinterlace Off"
            },
            cx,
        );
    }

    /// Turns deinterlacing on or off, without a note. This is for a change in
    /// Settings.
    pub fn set_deinterlace_quietly(&mut self, deinterlace: bool, cx: &mut Context<Self>) {
        self.refilter(
            filters::Filters {
                deinterlace,
                ..self.filters()
            },
            cx,
        );
    }

    /// Returns how strongly the blocks of the video are smoothed.
    pub fn deblocking(&self) -> Deblocking {
        Deblocking::of(self.filters().deblock)
    }

    /// Sets how strongly the blocks of the video are smoothed, and shows the
    /// reel at that value.
    ///
    /// If the block shows no video, a note says so and nothing changes.
    pub fn set_deblocking(&mut self, deblocking: Deblocking, cx: &mut Context<Self>) {
        self.deblock_rolling(deblocking, Roll::Still, cx);
    }

    /// Changes to the next strength of deblocking, or to the previous one if
    /// `back` is `true`, and rolls the reel.
    ///
    /// The first value follows the last. If the block shows no video, a note
    /// says so and nothing changes.
    pub fn step_deblocking(&mut self, back: bool, cx: &mut Context<Self>) {
        let deblocking = self.deblocking().step(back);
        self.deblock_rolling(deblocking, Roll::going(back), cx);
    }

    /// Changes to the next strength of deblocking, and rolls the reel.
    pub fn next_deblocking(&mut self, cx: &mut Context<Self>) {
        self.step_deblocking(false, cx);
    }

    /// Changes to the previous strength of deblocking, and rolls the reel.
    pub fn previous_deblocking(&mut self, cx: &mut Context<Self>) {
        self.step_deblocking(true, cx);
    }

    /// Sets the strength of deblocking, without a reel. This is for a change
    /// in Settings.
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

    /// Returns how strongly the bands in flat areas of the video are smoothed.
    pub fn debanding(&self) -> Debanding {
        Debanding::of(self.filters().deband)
    }

    /// Sets how strongly the bands in flat areas of the video are smoothed, and
    /// shows the reel at that value.
    ///
    /// If the block shows no video, a note says so and nothing changes.
    pub fn set_debanding(&mut self, debanding: Debanding, cx: &mut Context<Self>) {
        self.deband_rolling(debanding, Roll::Still, cx);
    }

    /// Changes to the next strength of debanding, and rolls the reel.
    ///
    /// The first value follows the last. If the block shows no video, a note
    /// says so and nothing changes.
    pub fn next_debanding(&mut self, cx: &mut Context<Self>) {
        let debanding = self.debanding().step(false);
        self.deband_rolling(debanding, Roll::going(false), cx);
    }

    /// Changes to the previous strength of debanding, as
    /// [`next_debanding`](Self::next_debanding) does to the next.
    pub fn previous_debanding(&mut self, cx: &mut Context<Self>) {
        let debanding = self.debanding().step(true);
        self.deband_rolling(debanding, Roll::going(true), cx);
    }

    /// Sets the strength of debanding, without a reel. This is for a change
    /// in Settings.
    pub fn set_debanding_quietly(&mut self, debanding: Debanding, cx: &mut Context<Self>) {
        self.refilter(
            filters::Filters {
                deband: debanding.filtered(),
                ..self.filters()
            },
            cx,
        );
    }

    fn deband_rolling(&mut self, debanding: Debanding, roll: Roll, cx: &mut Context<Self>) {
        if !self.playback.local().has_video() {
            self.note("No video", cx);
            return;
        }
        self.set_debanding_quietly(debanding, cx);
        self.roll_reel(debanding_reel(debanding, roll), cx);
    }

    /// Filter its frames as `filters` say from now on: the picture on
    /// screen too, where it's paused, and a device's where it's re-encoded
    /// for it.
    pub(super) fn refilter(&mut self, filters: filters::Filters, cx: &mut Context<Self>) {
        if filters == self.filters() {
            return;
        }
        self.filters.set(filters);
        self.playback.redecode_picture();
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
        let mut adjustments = self.adjustments;
        change(&mut adjustments);
        self.set_adjustments(adjustments);
        self.send_cast_changes(cx);
        true
    }

    /// Show the picture with `adjustments` from now on: where they read the
    /// video as another color format, the picture on screen is decoded again
    /// if playback is paused, and a file opened ahead, whose player shares
    /// that, is let go of.
    pub(super) fn set_adjustments(&mut self, adjustments: Adjustments) {
        self.adjustments = adjustments;
        if self.tone.colors() != adjustments.colors {
            self.playback.let_go_of_next();
            self.tone.set_colors(adjustments.colors);
            self.playback.redecode_picture();
        }
    }

    /// Returns how the picture is rotated, mirrored, shaped and cropped.
    pub fn adjustments(&self) -> Adjustments {
        self.adjustments
    }

    /// Returns how the block tone maps HDR. The choice stays when another file
    /// opens.
    pub fn tone(&self) -> Tone {
        self.tone.get()
    }

    /// Returns the tone mapping that fits HDR to the screen now.
    pub fn tone_mapping(&self) -> ToneMapping {
        self.tone().mapping()
    }

    /// Returns the gamma and the tone mapping of the pictures now.
    pub fn look(&self) -> Look {
        self.tone.look()
    }

    /// Changes to the next tone mapping, or to the previous one if `back` is
    /// `true`, and rolls the reel.
    ///
    /// The order is Auto, then each curve of Plays, then Auto again. Auto uses
    /// the curves of the video itself. If the video has none, Auto uses the
    /// BT.2390 curve. If the video is not HDR, a note says so and nothing
    /// changes.
    pub fn step_tone_mapping(&mut self, back: bool, cx: &mut Context<Self>) {
        match self.tone().step(self.playback.local().offered(), back) {
            Some(tone) => self.set_tone_rolling(tone, Roll::going(back), cx),
            None => self.note("No HDR video", cx),
        }
    }

    /// Changes to the next tone mapping, and rolls the reel.
    pub fn next_tone_mapping(&mut self, cx: &mut Context<Self>) {
        self.step_tone_mapping(false, cx);
    }

    /// Changes to the previous tone mapping, and rolls the reel.
    pub fn previous_tone_mapping(&mut self, cx: &mut Context<Self>) {
        self.step_tone_mapping(true, cx);
    }

    /// Sets how HDR is tone mapped, and shows the reel at that value.
    pub fn set_tone(&mut self, tone: Tone, cx: &mut Context<Self>) {
        self.set_tone_rolling(tone, Roll::Still, cx);
    }

    /// Sets how HDR is tone mapped, without a reel. This is for a change in
    /// Settings.
    pub fn set_tone_quietly(&mut self, tone: Tone, cx: &mut Context<Self>) {
        self.tone.set(tone);
        self.picture_settings_changed(cx);
    }

    fn set_tone_rolling(&mut self, tone: Tone, roll: Roll, cx: &mut Context<Self>) {
        self.set_tone_quietly(tone, cx);
        if let Some(reel) = tone_reel(tone, self.playback.local().offered(), roll) {
            self.roll_reel(reel, cx);
        }
    }
}

/// The reel of the projections, at `projection`, rolling `roll`. The file's
/// comes first.
fn projection_reel(projection: Option<Projection>, roll: Roll) -> Reel {
    let named = |each: Projection| ReelRow::named(format!("Projection {}", each.name()));
    let rows = std::iter::once(ReelRow::named("Projection Auto"))
        .chain(Projection::ALL.into_iter().map(named))
        .collect();
    Reel::round(rows, Projection::place(projection), roll)
}

/// The reel of the color formats, at `colors`, rolling `roll`. The label's
/// comes first.
fn color_format_reel(colors: Option<ColorFormat>, roll: Roll) -> Reel {
    let rows = std::iter::once("Auto")
        .chain(ColorFormat::ALL.map(ColorFormat::name))
        .map(|name| ReelRow::named(format!("Color Format {name}")))
        .collect();
    Reel::round(rows, ColorFormat::place(colors), roll)
}

/// The reel of the ways to scale up, at `upscaling`, rolling `roll`.
fn upscaling_reel(upscaling: Upscaling, roll: Roll) -> Reel {
    let at = UPSCALINGS
        .iter()
        .position(|(each, _)| *each == upscaling)
        .unwrap_or(0);
    let rows = UPSCALINGS
        .iter()
        .map(|(_, name)| ReelRow::named(format!("{name} Upscaling")))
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
        .map(|(_, name)| ReelRow::named(format!("Deblocking {name}")))
        .collect();
    Reel::round(rows, at, roll)
}

/// The reel of the ways to deband, at `debanding`, rolling `roll`.
fn debanding_reel(debanding: Debanding, roll: Roll) -> Reel {
    let at = DEBANDINGS
        .iter()
        .position(|(each, _)| *each == debanding)
        .unwrap_or(0);
    let rows = DEBANDINGS
        .iter()
        .map(|(_, name)| ReelRow::named(format!("Debanding {name}")))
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
        .map(|tone| ReelRow::named(format!("Tone Mapping {}", tone.label(offered))))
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
    let (shape, none, ratios) = match shape {
        Shape::Aspect => ("Aspect Ratio", "Original", &ASPECT_RATIOS[..]),
        Shape::Crop => ("Crop", "None", &CROPS[..]),
    };
    let rows = std::iter::once(none)
        .chain(ratios.iter().map(|ratio| ratio.name))
        .map(|name| ReelRow::named(format!("{shape} {name}")))
        .collect();
    Reel::round(rows, ratio_place(ratio, ratios), roll)
}

#[cfg(test)]
#[path = "tests/adjust.rs"]
mod tests;
