//! The playback of a block, here or on the device that it casts to.
//!
//! Every playback command of the block goes through `Playback`, which sends it
//! to the device or to the local player. The rest of the block does not have
//! to check whether it casts. Only this file can command the local player. The
//! rest of the block reads it through `Playback::local`.
//!
//! Some methods command the local player while the block casts, and their docs
//! say so. They make the picture follow sound that plays on a device, or let
//! the local player take over when a cast ends.
//!
//! The next file can open before the current file ends (`Next`). The sound of
//! a sound file then follows with no gap. While the block casts, the device
//! gets the next file early.

use std::sync::Arc;

use gpui::{App, RenderImage, Task};
use stream_server::Pick;

use super::Block;
use super::ab_loop::AbLoop;
use super::cast::{Cast, NextCast, loudness, pick, subtitle_choice};
use super::recap::Recap;
use super::sync::Delays;
use crate::cast::{Changes, Device, Phase, Request};
use crate::frame_caches::FrameCaches;
use crate::time::Seconds;
use media::decoder::Previewed;
use media::fitting::Speed;
use media::hdr::ColorFormat;
use media::loudness::Measured;
use media::player::Tick;
use media::tracks::{Track, TrackKind};
use media::{Effects, Mixer, Picture, Player, PlayerOptions, Source};

/// A picture that followed the sound on a device is taken to be where the
/// device was when the cast ends, this near, in seconds.
const END_FOLLOW_SEEK: f64 = 0.25;

/// The direction of a frame step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// To the next frame.
    Forward,
    /// To the previous frame.
    Backward,
}

impl Direction {
    /// How many frames it goes.
    fn frames(self) -> f64 {
        match self {
            Self::Forward => 1.0,
            Self::Backward => -1.0,
        }
    }
}

/// The file that plays on after the one here, opened ahead, waiting: its
/// sound queued, for the sound here to run straight into it as it ends;
/// or, while it casts, for its device to be given it.
struct Next {
    source: Source,
    /// What its video is read as.
    colors: Option<ColorFormat>,
    /// None once it was seen to have a picture: only sound here runs on
    /// into sound, so it was let go of, and it opens as any file does.
    player: Option<Player>,
    /// The sound here is set to run into it.
    cued: bool,
}

/// A block's playback, here or on the device it casts to.
pub(in crate::block) struct Playback {
    /// The player here. Its commands take `&mut`, which only this file
    /// can get; the rest of the block reads it through `local`.
    player: Player,
    /// The device it plays on instead, while it casts.
    pub(in crate::block) cast: Option<Cast>,
    /// The device it goes on casting to once the file just opened is
    /// known.
    pub(in crate::block) next_cast: Option<NextCast>,
    /// It played as the seek slider was pressed, so it plays on once the
    /// slider is let go.
    resume_after_scrub: bool,
    /// Counts the files opened in place of the first, to tell them apart.
    openings: u64,
    /// Counts the seeks, here or there.
    seeks: u64,
    /// Where the last seek went.
    sought: f64,
    /// The file starts again at its end, unless a part of it repeats
    /// (`apply_looping`).
    looping: bool,
    /// The volume set last. The maximum can hold the player below it since.
    volume: f32,
    /// The highest volume, as Settings say.
    max_volume: f32,
    /// The part of the file that repeats.
    ab_loop: AbLoop,
    /// Counts the times it went back to A.
    repeats: u64,
    /// The file that plays on after this one, opened ahead.
    next: Option<Next>,
    /// What its casts go by, the same for each file it plays
    /// (`Request::cast_id`).
    pub(in crate::block) cast_id: String,
}

impl Playback {
    /// Opens `source` in a new local player. The block does not cast yet, and
    /// has no maximum volume but [`media::MAX_VOLUME`].
    pub fn open(source: Source, mixer: Option<Arc<Mixer>>, options: PlayerOptions) -> Self {
        let looping = options.looping;
        Self::with(Player::open(source, mixer, options), looping)
    }

    /// Does not open `source`, for the reason `why`. The local player shows
    /// this reason, and [`reopen`](Self::reopen) opens the source.
    pub fn refuse(
        source: Source,
        mixer: Option<Arc<Mixer>>,
        options: PlayerOptions,
        why: String,
    ) -> Self {
        let looping = options.looping;
        Self::with(Player::unopened(source, mixer, options, why), looping)
    }

    fn with(player: Player, looping: bool) -> Self {
        Self {
            looping,
            volume: player.volume(),
            max_volume: media::MAX_VOLUME,
            ab_loop: AbLoop::Unset,
            repeats: 0,
            player,
            cast: None,
            next_cast: None,
            resume_after_scrub: false,
            openings: 0,
            seeks: 0,
            sought: 0.0,
            next: None,
            cast_id: peers::cast_id(),
        }
    }

    /// Opens `source` in the local player, in place of the current file.
    ///
    /// If the file was opened ahead, its player takes over from its current
    /// position. The mixer and the speed stay the same. The A-B loop is
    /// cleared. The cast ends, unless the device already plays the new file
    /// (`there`). To cast the new file, call `Block::cast_once_known`.
    ///
    /// The file opens again if its video was read as another color format
    /// until now.
    pub fn reopen(&mut self, source: Source, options: PlayerOptions, there: bool) {
        self.cast.take_if(|_| !there);
        self.next_cast = None;
        self.looping = options.looping;
        self.ab_loop = AbLoop::Unset;
        if let Some(cast) = &mut self.cast {
            cast.gave_next = false;
        }
        let speed = self.player.speed();
        self.player.run_into(None);
        let ahead = (self.next.take())
            .filter(|next| next.source == source && next.colors == options.tone.colors())
            .and_then(|next| next.player);
        self.player = match ahead {
            Some(mut player) => {
                player.set_looping(options.looping);
                if options.autoplay {
                    player.play();
                } else {
                    player.pause();
                }
                player
            }
            None => Player::open(source, self.player.mixer(), options),
        };
        // As fast as the one before.
        self.player.set_speed(speed);
        if self.cast.is_some() {
            self.player.stay_awake(true);
        }
        self.openings += 1;
    }

    /// Opens `source` ahead of time, as the file that plays after the current
    /// one.
    ///
    /// The player waits and uses the same mixer. This releases a file that was
    /// opened ahead before.
    pub fn open_next(&mut self, source: &Source, options: PlayerOptions) {
        self.let_go_of_next();
        let colors = options.tone.colors();
        let mut player = Player::open(source.clone(), self.player.mixer(), options);
        player.set_speed(self.player.speed());
        player.set_muted(self.player.is_muted());
        self.next = Some(Next {
            source: source.clone(),
            colors,
            player: Some(player),
            cued: false,
        });
    }

    /// Returns `true` if `source` was opened ahead as the next file.
    ///
    /// If the block does not cast, this stays `true` after the file was
    /// released because it has a picture.
    pub fn has_opened_next(&self, source: &Source) -> bool {
        self.next.as_ref().is_some_and(|next| {
            next.source == *source && (next.player.is_some() || self.cast.is_none())
        })
    }

    /// Sets the delays and the subtitle speed of the file that was opened
    /// ahead.
    pub fn delay_next(&mut self, delays: Delays) {
        if let Some(player) = self.ahead() {
            player.set_audio_delay(Seconds(delays.audio));
            player.set_subtitle_delay(Seconds(delays.subtitles));
            player.set_subtitle_speed(delays.subtitle_speed);
        }
    }

    /// Returns the source of the file that was opened ahead.
    pub fn next_source(&self) -> Option<&Source> {
        self.next.as_ref().map(|next| &next.source)
    }

    /// Sets the sound effects of the file that was opened ahead.
    pub fn set_next_effects(&mut self, effects: Effects) {
        if let Some(player) = self.ahead() {
            player.set_effects(effects);
        }
    }

    /// Records the loudness that was measured of `source`, for the file that
    /// plays and the one opened ahead, whichever it is.
    pub fn set_measured(&mut self, source: &Source, measured: Measured) {
        let ahead = self.next.as_mut().and_then(|next| next.player.as_mut());
        for player in [Some(&mut self.player), ahead].into_iter().flatten() {
            if player.source() == source {
                player.set_measured(measured);
            }
        }
    }

    /// Returns the player of the file opened ahead, if the cast device does
    /// not have that file yet.
    pub fn next_to_give(&self) -> Option<&Player> {
        self.cast.as_ref().filter(|cast| !cast.gave_next)?;
        self.next.as_ref()?.player.as_ref()
    }

    /// Tells the cast device to continue with the file opened ahead, as
    /// `request` describes it.
    pub fn give_next(&mut self, request: Request) {
        if let Some(cast) = &mut self.cast {
            cast.link.set_next(Some(request));
            cast.gave_next = true;
        }
    }

    /// Returns the file that the cast device started by itself after the
    /// previous file.
    ///
    /// Each change is returned only once.
    pub fn take_device_advance(&mut self) -> Option<stream_server::Source> {
        self.cast.as_mut()?.link.take_went_on()
    }

    /// Returns the file opened ahead, its player, and whether the local sound
    /// is set to run into it.
    ///
    /// Returns `None` if no file is open ahead.
    pub fn next(&self) -> Option<(&Source, &Player, bool)> {
        let next = self.next.as_ref()?;
        Some((&next.source, next.player.as_ref()?, next.cued))
    }

    /// Returns the file opened ahead that was released because it has a
    /// picture.
    #[cfg(test)]
    pub fn released_next(&self) -> Option<&Source> {
        let next = self.next.as_ref()?;
        next.player.is_none().then_some(&next.source)
    }

    /// Returns the player of the file opened ahead, so that a test can make it
    /// fail.
    #[cfg(test)]
    pub fn next_player(&mut self) -> Option<&mut Player> {
        self.next.as_mut()?.player.as_mut()
    }

    /// Releases the file opened ahead, if there is one.
    ///
    /// If its sound plays already, the sound stops. If the cast device has the
    /// file, the device does not continue with it.
    pub fn let_go_of_next(&mut self) {
        if let Some(cast) = &mut self.cast
            && std::mem::take(&mut cast.gave_next)
        {
            cast.link.set_next(None);
        }
        // Not run into as it goes.
        self.player.run_into(None);
        self.next = None;
    }

    /// Connects the local sound to the file opened ahead, when that file is
    /// ready.
    ///
    /// The method releases that file if it has a picture. It also releases the
    /// file if its sound already started, but the current file moved to
    /// another position since then.
    pub fn run_on(&mut self) {
        let Some(next) = &mut self.next else {
            return;
        };
        let Some(player) = &next.player else {
            return;
        };
        if (player.previous_serial()).is_some_and(|from| from != self.player.serial()) {
            self.let_go_of_next();
        } else if player.info().is_some_and(|info| info.has_video) {
            self.player.run_into(None);
            next.player = None;
        } else if !next.cued && player.is_cued() {
            self.player.run_into(Some(player));
            next.cued = true;
        }
    }

    /// Returns how many files were opened in place of the first one.
    ///
    /// The number is different for each file, so it identifies the current
    /// one.
    pub fn openings(&self) -> u64 {
        self.openings
    }

    /// Returns the number of seeks, here or on the device, and the target of
    /// the last seek in seconds.
    pub fn seeks(&self) -> (u64, f64) {
        (self.seeks, self.sought)
    }

    /// Returns a number that changes each time playback jumps to another
    /// position: with a seek, a step, or a loop here or an A-B loop on the
    /// device.
    pub fn jumps(&self) -> u64 {
        self.player.serial() + self.repeats
    }

    /// Note a seek to `time`.
    fn sought(&mut self, time: f64) {
        self.seeks += 1;
        self.sought = time;
        self.turn_ab_loop(self.ab_loop.sought(time));
    }

    /// Returns the number of times that a part went back from B to A, here or
    /// on the device.
    pub fn repeats(&self) -> u64 {
        self.repeats
    }

    /// Returns the A-B loop of the file.
    pub fn ab_loop(&self) -> AbLoop {
        self.ab_loop
    }

    /// Sets the A-B loop of the file.
    ///
    /// If the file played to its end, playback stays there. It continues at A
    /// when it is played again.
    pub fn set_ab_loop(&mut self, ab_loop: AbLoop) {
        let ab_loop = match self.played_out() {
            true => ab_loop.passed(),
            false => ab_loop,
        };
        self.turn_ab_loop(ab_loop);
    }

    /// Have the part `to` says repeat, the whole file only while it doesn't.
    fn turn_ab_loop(&mut self, to: AbLoop) {
        let repeated = self.ab_loop.repeats();
        self.ab_loop = to;
        if to.repeats() != repeated {
            self.apply_looping();
        }
    }

    /// Go back to A once it plays to B, here or on the device it casts to.
    /// Only where its position is to go by: not one from before a seek, nor
    /// one it waits at.
    fn repeat_part(&mut self) {
        let ended = self.played_out();
        let moves = match &self.cast {
            Some(cast) => cast.link.is_moving(),
            None => self.player.is_playing() && !self.player.is_buffering(),
        };
        if !moves && !ended {
            return;
        }
        let (ab_loop, back_to) = self.ab_loop.played(self.position(), ended);
        self.turn_ab_loop(ab_loop);
        if let Some(a) = back_to {
            self.repeats += 1;
            self.go_to(Seconds(a));
            if ended {
                self.play();
            }
        }
    }

    /// Returns the local player, for reading only.
    ///
    /// The commands of a player need `&mut`, so they are not available here.
    pub fn local(&self) -> &Player {
        &self.player
    }

    /// Returns the device that the block casts to, or `None` if it does not
    /// cast.
    ///
    /// This includes a cast that waits for the file that just opened.
    pub fn casting(&self) -> Option<&Device> {
        match &self.cast {
            Some(cast) => Some(cast.link.device()),
            None => self.next_cast.as_ref().map(|next| &next.device),
        }
    }

    /// Returns `true` if only the sound is cast and the picture plays here.
    pub fn casts_sound_only(&self) -> bool {
        self.cast.as_ref().is_some_and(|cast| cast.picture_here)
    }

    /// Returns `true` if the picture is cast. The block then shows where the
    /// video plays instead of the video.
    pub fn casts_picture(&self) -> bool {
        self.cast.as_ref().is_some_and(|cast| !cast.picture_here)
    }

    /// Returns `true` if the media plays, here or on the cast device.
    pub fn is_playing(&self) -> bool {
        match &self.cast {
            Some(cast) => cast.link.is_playing(),
            None => self.player.is_playing(),
        }
    }

    /// Returns `true` if the block is paused, or if only a cast is about to
    /// play it.
    ///
    /// A block that was paused when its cast started counts as paused until
    /// the device plays (`Cast::waited`).
    pub fn waits(&self) -> bool {
        match (&self.cast, &self.next_cast) {
            (Some(cast), _) => cast.waited || !cast.link.is_playing(),
            // The file just opened, about to be cast.
            (None, Some(next)) => !next.autoplay,
            (None, None) => !self.player.is_playing(),
        }
    }

    /// Returns `true` if the media plays and has moved since playback was
    /// requested.
    ///
    /// A cast device reports only whether it plays, so its position is not
    /// checked.
    pub fn has_started(&self) -> bool {
        match &self.cast {
            Some(cast) => cast.link.is_playing(),
            None => self.player.has_started(),
        }
    }

    /// Returns `true` if the local player waits for data before it continues.
    ///
    /// This happens after the file opens, after a seek, or when the data runs
    /// out. The value is always `false` while the block casts.
    pub fn is_buffering(&self) -> bool {
        self.cast.is_none() && self.player.is_buffering()
    }

    /// Returns the playback position in seconds, here or on the cast device.
    pub fn position(&self) -> f64 {
        match &self.cast {
            Some(cast) => cast.link.position(),
            None => self.player.position(),
        }
    }

    /// Returns the length of the media in seconds, or `None` if it is not
    /// known.
    pub fn duration(&self) -> Option<f64> {
        match &self.cast {
            Some(cast) => cast.link.duration().or_else(|| self.player.duration()),
            None => self.player.duration(),
        }
    }

    /// Returns the position in seconds up to which the cast device has loaded
    /// the media.
    ///
    /// Returns `None` if the block does not cast, or if the device does not
    /// report it.
    pub fn loaded(&self) -> Option<f64> {
        self.cast.as_ref()?.link.loaded()
    }

    /// Returns `true` if playback is at the end of the media, here or on the
    /// cast device.
    pub fn has_ended(&self) -> bool {
        match &self.cast {
            Some(cast) => cast.link.has_ended(),
            None => self
                .duration()
                .is_some_and(|duration| self.position() >= duration - 0.05),
        }
    }

    /// Returns `true` if the media played to its end and stopped, here or on
    /// the cast device.
    ///
    /// A seek to the end does not count.
    pub fn played_out(&self) -> bool {
        match &self.cast {
            Some(cast) => cast.link.has_ended(),
            None => self.player.has_played_out(),
        }
    }

    /// Starts or resumes playback, here or on the cast device.
    ///
    /// After the end, playback starts again from A if the A-B loop is on, or
    /// else from the beginning.
    pub fn play(&mut self) {
        if self.played_out()
            && self.ab_loop.is_on()
            && let (Some(a), _) = self.ab_loop.points()
        {
            self.turn_ab_loop(self.ab_loop.sought(a));
            self.go_to(Seconds(a));
        }
        match &mut self.cast {
            Some(cast) => {
                cast.waited = false;
                cast.link.play();
            }
            None => self.player.play(),
        }
    }

    /// Prepares the local player to start without a delay.
    ///
    /// This wakes its decoder if the decoder rests. The method does nothing
    /// while the block casts, because the decoder then stays awake.
    pub fn warm(&mut self) {
        if self.cast.is_none() {
            self.player.warm();
        }
    }

    /// Pauses playback, here or on the cast device.
    ///
    /// A local picture that follows the sound of the device pauses too.
    pub fn pause(&mut self) {
        match &mut self.cast {
            Some(cast) => {
                cast.link.pause();
                // A picture following the sound stops with it.
                if cast.picture_here {
                    self.player.pause();
                }
            }
            None => self.player.pause(),
        }
    }

    /// Pauses playback, here or on the cast device, and marks the local player
    /// as failed.
    ///
    /// `why` is the reason that the block shows. This is for a block that
    /// Plays cannot draw.
    pub fn fail(&mut self, why: String) {
        self.pause();
        self.player.fail(why);
    }

    /// Moves playback to exactly `time`, here or on the cast device.
    ///
    /// A local picture that follows the sound of the device moves too, and
    /// then waits for the device. After a drag of the seek bar, the local
    /// player resumes if it played before the drag.
    pub fn seek(&mut self, time: Seconds) {
        self.sought(time.0);
        self.go_to(time);
        // The seek bar let go: it plays on if it played.
        if self.cast.is_none() && std::mem::take(&mut self.resume_after_scrub) {
            self.player.play();
        }
    }

    /// Go to `time`, here or on the device it casts to, and here with it
    /// where a picture here follows its sound.
    fn go_to(&mut self, time: Seconds) {
        if let Some(cast) = &mut self.cast {
            cast.link.seek(time);
            if !cast.picture_here {
                return;
            }
        }
        self.player.seek(time);
    }

    /// The position, or where a seek on its way goes, with the skips that wait
    /// for it.
    pub(super) fn heading_to(&self) -> f64 {
        let heading = (self.casting().is_none()).then(|| self.player.seeking_to());
        heading.flatten().unwrap_or_else(|| self.position())
    }

    /// Whether other subtitles show at once: here, or on a device that plays
    /// the media itself. Another device can have to load the media again.
    pub(super) fn changes_subtitles_at_once(&self) -> bool {
        self.casts_sound_only()
            || self
                .casting()
                .is_none_or(|device| device.kind.plays_itself())
    }

    /// Moves playback by a number of seconds. A negative number moves it back.
    ///
    /// The local player lands on the nearest keyframe in that direction. A
    /// keyframe decodes without other frames, so it shows quickly. A cast
    /// device seeks to the exact time, and so does a file that waits for its
    /// cast.
    pub fn seek_by(&mut self, by: Seconds) {
        let seconds = by.0;
        if self.casting().is_some() {
            self.seek(Seconds(self.position() + seconds));
        } else {
            // About there: it lands on a keyframe. A live stream may go back
            // to before it was opened.
            let mut time = self.heading_to() + seconds;
            if !self.player.is_live() {
                time = time.max(0.0);
            }
            if let Some(duration) = self.duration() {
                time = time.min(duration);
            }
            self.sought(time);
            self.player.seek_by(by);
        }
    }

    /// Starts a drag of the seek bar at `time`.
    ///
    /// The local player pauses during the drag. If it played before, it
    /// resumes when the drag ends and [`seek`](Self::seek) is called.
    pub fn begin_scrub(&mut self, time: Seconds) {
        if self.casting().is_none() {
            self.resume_after_scrub = self.player.is_playing();
            self.player.pause();
        }
        self.scrub(time);
    }

    /// Shows the picture at `time` while the seek bar is dragged.
    ///
    /// A cast device does not follow the drag. It seeks only when the drag
    /// ends. A local picture that follows the sound of the device does follow
    /// the drag.
    pub fn scrub(&mut self, time: Seconds) {
        if self.casting().is_none() || self.casts_sound_only() {
            self.player.scrub(time);
        }
    }

    /// Pauses, and shows the next or the previous frame.
    ///
    /// A cast device must play the media itself, as another Plays does. Other
    /// devices cannot step through frames. Returns `false` if no step was
    /// possible.
    pub fn step_frame(&mut self, direction: Direction) -> bool {
        if let Some(device) = self.casting() {
            if !device.kind.plays_itself() {
                return false;
            }
            let Some(cast) = &mut self.cast else {
                return false;
            };
            cast.link.step(matches!(direction, Direction::Forward));
            return true;
        }
        let frame = 1.0
            / self
                .player
                .info()
                .and_then(|info| info.frame_rate)
                .filter(|fps| *fps > 0.0)
                .unwrap_or(25.0);
        let Some(shown) = self.player.frame_pts() else {
            return false;
        };
        // A seek shows the first frame that hasn't ended by its target, so
        // it goes a frame on from the middle of the frame shown; or, while
        // a seek (another step's, say) is on its way, from where that
        // goes, its frame still to show, or the step waiting for it. No
        // further than the middle of the first frame or the last, so steps
        // past either end don't pile up.
        let from = (self.player.seeking_to()).unwrap_or(shown + 0.5 * frame);
        let last = (self.player.duration()).map_or(f64::INFINITY, |end| end - 0.5 * frame);
        let target = (from + direction.frames() * frame).clamp(0.5 * frame, last.max(0.5 * frame));
        self.player.pause();
        self.sought(target);
        self.player.step_to(Seconds(target));
        true
    }

    /// Returns `true` if the block changes without a command, so that it must
    /// be ticked.
    ///
    /// This is the case while the local player plays or waits, and during a
    /// cast.
    pub fn changes(&self) -> bool {
        self.player.is_changing() || self.cast.is_some()
    }

    /// The player opened ahead, to command as the one here is: as loud,
    /// muted and as fast.
    fn ahead(&mut self) -> Option<&mut Player> {
        self.next.as_mut()?.player.as_mut()
    }

    /// Sets the volume, from 0 to the [maximum](Self::max_volume), here and on
    /// the cast device.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, self.max_volume);
        self.apply_volume();
    }

    /// Returns the highest volume that the block can have.
    pub fn max_volume(&self) -> f32 {
        self.max_volume
    }

    /// Sets the highest volume that the block can have.
    ///
    /// A louder block gets quieter. If the maximum goes up again, and nothing
    /// else changed the volume, the block is as loud as before.
    pub fn set_max_volume(&mut self, max: f32) {
        self.max_volume = max;
        if self.player.volume() != self.volume.min(max) {
            self.apply_volume();
        }
    }

    fn apply_volume(&mut self) {
        let volume = self.volume.min(self.max_volume);
        self.player.set_volume(volume);
        if let Some(player) = self.ahead() {
            player.set_volume(volume);
        }
        self.volume_changed();
    }

    /// Mutes or unmutes the sound, here and on the cast device.
    pub fn set_muted(&mut self, muted: bool) {
        self.player.set_muted(muted);
        if let Some(player) = self.ahead() {
            player.set_muted(muted);
        }
        self.volume_changed();
    }

    /// Sets the sound effects that are on.
    pub fn set_effects(&mut self, effects: Effects) {
        self.player.set_effects(effects);
    }

    fn volume_changed(&mut self) {
        let (volume, muted) = (self.player.volume(), self.player.is_muted());
        if let Some(cast) = &mut self.cast {
            cast.link.set_volume(volume, muted);
        }
    }

    /// Returns `true` if the media starts again at its end.
    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// Sets whether the media starts again at its end, here and on the cast
    /// device.
    ///
    /// While an A-B loop repeats a part, the end does not start the media
    /// again. Playback goes back to A.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
        self.apply_looping();
    }

    /// Have the player and the device start the file again at its end, but
    /// not while a part of it repeats: that goes back to its own start.
    fn apply_looping(&mut self) {
        let looping = self.looping && !self.ab_loop.repeats();
        self.player.set_looping(looping);
        if let Some(cast) = &mut self.cast {
            cast.link.set_looping(looping);
        }
    }

    /// Turns the preview pictures of the seek bar on or off.
    ///
    /// This does not change the file opened ahead.
    pub fn set_previews(&mut self, on: bool) {
        self.player.set_previews(on);
    }

    /// Requests the picture of the local file at the media time `time`, in
    /// seconds, and returns what is available now.
    pub fn preview_at(&mut self, time: f64) -> Previewed {
        self.player.preview_at(time)
    }

    /// Adds the tracks of another file, and plays the first track of `kind`.
    ///
    /// A cast device plays the sound of the media itself, not the sound of an
    /// added file. Returns the index of the track that plays. Returns `None`
    /// if the media is not known yet, or if `tracks` has no track of `kind`.
    pub fn add_tracks(&mut self, tracks: Vec<Track>, kind: TrackKind, cx: &App) -> Option<usize> {
        let index = self.player.add_tracks(tracks, kind)?;
        self.select_track(kind, Some(index), cx);
        Some(index)
    }

    /// Plays another track, here and on the cast device. `None` turns the
    /// subtitles off.
    ///
    /// A device changes its subtitles immediately. For another video or audio
    /// track, it loads the media again at the current position.
    pub fn select_track(&mut self, kind: TrackKind, index: Option<usize>, cx: &App) {
        self.player.select_track(kind, index);
        self.repick_next();
        let Some(cast) = &mut self.cast else {
            return;
        };
        // The track asked for, as the decoder may yet say an earlier one.
        let mut info = self.player.info();
        if let Some(info) = &mut info {
            Arc::make_mut(info).select(kind, index);
        }
        let subtitles = info.as_ref().and_then(|info| subtitle_choice(info, cx));
        // With the picture here, so are its subtitles: only the sound is
        // the device's.
        match (kind, cast.picture_here) {
            (TrackKind::Audio, true) => cast.link.reload(
                Pick::Off,
                pick(info.as_deref(), TrackKind::Audio),
                info.as_deref().and_then(loudness),
            ),
            (_, true) => {}
            (TrackKind::Subtitle, false) => cast.link.set_subtitles(subtitles),
            (TrackKind::Video | TrackKind::Audio, false) => cast.link.reload(
                pick(info.as_deref(), TrackKind::Video),
                pick(info.as_deref(), TrackKind::Audio),
                info.as_deref().and_then(loudness),
            ),
        }
    }

    /// Have the file opened ahead for the device open again, in the
    /// languages now picked, which it was given it in.
    fn repick_next(&mut self) {
        if self.cast.is_some() {
            self.let_go_of_next();
        }
    }

    /// Shows only the forced events of the current subtitles, or all events,
    /// here and on the cast device.
    ///
    /// Forced events are the lines that viewers always need, such as
    /// translations of foreign speech. `alone` is `true` to show only these.
    pub fn show_forced(&mut self, alone: bool, cx: &App) {
        if !self.player.show_forced(alone) {
            return;
        }
        self.repick_next();
        let Some(cast) = &mut self.cast else {
            return;
        };
        if !cast.picture_here {
            let info = self.player.info();
            cast.link
                .set_subtitles(info.as_ref().and_then(|info| subtitle_choice(info, cx)));
        }
    }

    /// Sets how long after the picture the sound is heard, in seconds. A
    /// negative delay is before the picture.
    ///
    /// A local picture that follows the sound of a device uses the same delay.
    /// A device that plays both gets the delay through
    /// [`set_cast_changes`](Self::set_cast_changes).
    pub fn set_audio_delay(&mut self, delay: Seconds) {
        self.player.set_audio_delay(delay);
    }

    /// Sets the playback speed, where 1 is the normal speed.
    ///
    /// A cast device gets the speed only if it plays the media itself, as
    /// another Plays does. During a cast to another kind of device, this
    /// method does nothing.
    pub fn set_speed(&mut self, speed: f64) {
        if (self.casting()).is_some_and(|device| !device.kind.plays_itself()) {
            return;
        }
        self.player.set_speed(speed);
        if let Some(player) = self.ahead() {
            player.set_speed(speed);
        }
        if let Some(cast) = &mut self.cast {
            cast.link.set_speed(speed);
        }
    }

    /// Sets how long after their times the subtitles show, in seconds. A
    /// negative delay is before their times.
    ///
    /// A device that plays the picture gets the delay through
    /// [`set_cast_changes`](Self::set_cast_changes).
    pub fn set_subtitle_delay(&mut self, delay: Seconds) {
        self.player.set_subtitle_delay(delay);
    }

    /// Sets the speed of the subtitles, for subtitles that were timed for
    /// another frame rate.
    ///
    /// A device that plays the picture gets the speed through
    /// [`set_cast_changes`](Self::set_cast_changes).
    pub fn set_subtitle_speed(&mut self, speed: Speed) {
        self.player.set_subtitle_speed(speed);
    }

    /// Sends the delays, the adjustments, the filters and the sound effects to
    /// the cast device.
    ///
    /// If they are different from before, the media is served again with them.
    pub fn set_cast_changes(&mut self, changes: Changes) {
        if let Some(cast) = &mut self.cast {
            cast.link.set_changes(changes);
        }
    }

    /// Makes the block give the file opened ahead to the cast device again,
    /// after a change to how it plays.
    pub fn give_next_again(&mut self) {
        if let Some(cast) = &mut self.cast {
            cast.gave_next = false;
        }
    }

    /// Takes in what the threads of the local player, and of the file that was
    /// opened ahead, found out since the last call. Returns `true` if they
    /// found out something.
    pub fn hear(&mut self) -> bool {
        let ahead = self.ahead().is_some_and(Player::hear);
        self.player.hear() || ahead
    }

    /// Advances the local player: its frame queues, the end of the file, and
    /// looping. At B of the A-B loop, playback goes back to A.
    ///
    /// This also happens during a cast, because a picture that follows the
    /// sound of a device plays here. A sound file that was opened ahead
    /// advances too.
    pub fn tick(&mut self) -> Tick {
        // The one opened ahead waits till it has its sound, once it's seen
        // to have no picture to show.
        if let Some(player) = self.ahead() {
            player.hear();
            if player.info().is_some_and(|info| !info.has_video) {
                player.tick();
            }
        }
        let tick = self.player.tick();
        self.repeat_part();
        tick
    }

    /// Makes the local player, and the one of the file that was opened ahead,
    /// share their decoded frames with the other players of their files. Call it
    /// after [`hear`](Self::hear) and [`tick`](Self::tick).
    pub fn share_frames(&mut self, cx: &mut App) {
        FrameCaches::share(&mut self.player, cx);
        if let Some(player) = self.ahead() {
            FrameCaches::share(player, cx);
        }
    }

    /// Decodes the current picture again if playback is paused on a converted
    /// image.
    ///
    /// Call it when pictures look different, for example after a change of the
    /// gamma. A cast device draws its own picture.
    pub fn refresh_picture(&mut self) {
        if !self.player.is_playing() && matches!(self.player.frame(), Some(Picture::Image(_))) {
            self.player.refresh();
        }
    }

    /// Decodes the current picture again if playback is paused.
    ///
    /// Call it when the video filters or the color format change. The picture
    /// of a cast device changes when it is encoded for the device.
    pub fn redecode_picture(&mut self) {
        if !self.player.is_playing() && self.player.frame().is_some() {
            self.player.refresh();
        }
    }

    /// Sends the local sound into `mixer` from now on.
    ///
    /// This releases the file opened ahead, which then opens again with the
    /// new mixer.
    pub fn set_mixer(&mut self, mixer: Option<Arc<Mixer>>) {
        self.let_go_of_next();
        self.player.set_mixer(mixer);
    }

    /// Takes all pictures that the local player possibly drew, so that the
    /// caller can release them.
    pub fn take_pictures(&mut self) -> Vec<Picture> {
        self.player.take_pictures()
    }

    /// Shows the picture at `url` as the cover, if the file has no cover of
    /// its own.
    pub fn show_sent_cover(&mut self, url: String) {
        self.player.show_sent_cover(url);
    }

    /// Takes the cover art that the local player shows, if there is any.
    pub fn take_cover(&mut self) -> Option<Arc<RenderImage>> {
        self.player.take_cover()
    }

    /// Moves playback to the device of `cast`. A previous cast ends first.
    ///
    /// The local player waits, paused. If only the sound goes to the device,
    /// the local picture plays on without sound and follows the device
    /// (`follow_sound`). The speed changes to 1, unless the device plays the
    /// media itself, as another Plays does.
    pub fn hand_over(&mut self, cast: Cast) {
        // A device it cast to before lets go, and with it the sound.
        self.let_go_of_cast();
        // Opened for the sound here to run into.
        self.let_go_of_next();
        // A device plays at its own speed, which a picture here follows;
        // one that plays the media itself, as another Plays does, at the
        // block's.
        if !cast.link.device().kind.plays_itself() {
            self.player.set_speed(1.0);
        }
        // Its decoder is kept while it waits, or follows the device.
        self.player.stay_awake(true);
        if cast.picture_here {
            self.player.set_sound_elsewhere(true);
        } else {
            self.player.pause();
        }
        self.cast = Some(cast);
        // Ticked while it casts, as the device changes by itself.
        self.player.nudge();
    }

    /// Ends the cast here, but leaves the device as it is for the next file
    /// (`Link::pass_on`).
    ///
    /// The block casts the next file to the device when that file is known.
    pub fn pass_on_cast(&mut self) {
        if let Some(cast) = &self.cast {
            cast.link.pass_on();
        }
        self.let_go_of_cast();
    }

    /// Releases the cast device, if there is one, without a change of the
    /// local position.
    ///
    /// The sound is heard here again until another device plays it.
    pub fn let_go_of_cast(&mut self) {
        let Some(cast) = self.cast.take() else {
            return;
        };
        self.player.stay_awake(false);
        if cast.picture_here {
            self.player.set_sound_elsewhere(false);
        }
    }

    /// Keeps the local picture in step with the sound on the cast device.
    ///
    /// The picture plays only while the device plays, and at the same
    /// position. The method commands the local player during a cast, because
    /// the picture is here. It does nothing if the picture is cast too.
    pub fn follow_sound(&mut self) {
        let Some(cast) = self.cast.as_ref().filter(|cast| cast.picture_here) else {
            return;
        };
        let (time, moving) = (cast.link.position(), cast.link.is_moving());
        if moving && !self.player.is_playing() {
            self.player.play();
        } else if !moving && self.player.is_playing() {
            self.player.pause();
        }
        self.player.follow(Seconds(time));
    }

    /// Ends the cast, and continues here from the position of the device.
    ///
    /// Playback continues only if the device played (`Cast::plays_on_here`).
    /// If the cast of a new file has not started, the file plays here if the
    /// cast was about to play it. Returns `true` if the block was casting.
    pub fn end_cast(&mut self) -> bool {
        if let Some(next) = self.next_cast.take() {
            // The file just opened hadn't gone there yet; it plays here as
            // it would have there.
            if next.autoplay {
                self.player.play();
            }
            return true;
        }
        let Some(cast) = self.cast.take() else {
            return false;
        };
        self.player.stay_awake(false);
        let picture_here = cast.picture_here;
        let (position, playing) = (cast.link.position(), cast.plays_on_here());
        // The device stops, and its URL goes, on the link's thread.
        drop(cast);
        if picture_here {
            self.player.set_sound_elsewhere(false);
        }
        // A picture that followed the sound is there already.
        let there = picture_here && (self.player.position() - position).abs() < END_FOLLOW_SEEK;
        if !self.player.is_live() && !there {
            self.player.seek(Seconds(position));
        }
        if playing {
            self.player.play();
        } else {
            self.player.pause();
        }
        true
    }

    /// Moves a live stream to its live edge, which is the newest part, if
    /// playback is behind.
    ///
    /// This does nothing during a cast, because the device controls its own
    /// position.
    pub fn go_live(&mut self) {
        if self.cast.is_none() {
            self.player.go_live();
        }
    }

    /// Stops the cast when the app quits, and returns the task to wait for.
    ///
    /// The local player moves to the position of the device, so the file
    /// resumes there the next time. Returns `None` if there is nothing to wait
    /// for.
    pub fn stop_cast(&mut self) -> Option<Task<()>> {
        self.next_cast = None;
        let cast = self.cast.take()?;
        self.player.stay_awake(false);
        if !self.player.is_live() {
            self.player.seek(Seconds(cast.link.position()));
        }
        cast.link.stop()
    }
}

/// The block's playback, as the player window, the menus and the shortcuts
/// reach it: each goes through `Playback`.
impl Block {
    /// Returns the local player, for reading only.
    pub fn player(&self) -> &Player {
        self.playback.local()
    }

    /// Returns the device that the block casts to, or `None` if it does not
    /// cast.
    ///
    /// This includes a cast that waits for the file that just opened.
    pub fn casting(&self) -> Option<&Device> {
        self.playback.casting()
    }

    /// The device its picture plays on, and how far casting to it has
    /// got: none while its picture plays here.
    pub(crate) fn picture_cast(&self) -> Option<(&Device, Phase)> {
        let cast = self.playback.cast.as_ref()?;
        (!cast.picture_here).then(|| (cast.link.device(), cast.link.phase()))
    }

    /// Returns `true` if only the sound is cast and the picture plays here.
    #[cfg(test)]
    pub fn casts_sound_only(&self) -> bool {
        self.playback.casts_sound_only()
    }

    /// It casts, picture and all: the block shows where it plays instead.
    pub(in crate::block) fn casts_picture(&self) -> bool {
        self.playback.casts_picture()
    }

    /// Returns `true` if the media plays, here or on the cast device.
    pub fn is_playing(&self) -> bool {
        self.playback.is_playing()
    }

    /// Returns `true` if the block must be ticked while its window does not
    /// draw.
    ///
    /// This is the case if its media plays, waits or moves, or if the block
    /// casts.
    pub fn changes(&self) -> bool {
        self.playback.changes() || self.opens_held()
    }

    /// Returns `true` if the media plays and has moved since playback was
    /// requested.
    ///
    /// Events report this value as the playing state.
    pub fn has_started(&self) -> bool {
        self.playback.has_started()
    }

    /// Returns the playback position in seconds, here or on the cast device.
    pub fn position(&self) -> f64 {
        self.playback.position()
    }

    /// Returns the length of the media in seconds, or `None` if it is not
    /// known.
    pub fn duration(&self) -> Option<f64> {
        self.playback.duration()
    }

    /// Returns the position of the seek bar in seconds.
    ///
    /// During a drag, this is the position of the drag, until playback
    /// continues from there. Otherwise it is the playback position.
    pub fn bar_position(&self) -> f64 {
        self.scrub.unwrap_or_else(|| self.position())
    }

    /// Returns the position in seconds up to which the cast device has loaded
    /// the media.
    ///
    /// Returns `None` if the block does not cast, or if the device does not
    /// report it.
    pub fn loaded(&self) -> Option<f64> {
        self.playback.loaded()
    }

    /// Returns `true` if playback is at the end of the media, here or on the
    /// cast device.
    pub fn has_ended(&self) -> bool {
        self.playback.has_ended()
    }

    /// Starts or resumes playback, here or on the cast device.
    pub fn play(&mut self) {
        self.playback.play();
    }

    /// Prepares the block to start without a delay. Call it when the pointer
    /// reaches the controls.
    pub fn warm(&mut self) {
        self.playback.warm();
    }

    /// Pauses playback, here or on the cast device.
    pub fn pause(&mut self) {
        self.playback.pause();
    }

    /// Moves playback to exactly `time`, here or on the cast device.
    pub fn seek(&mut self, time: Seconds) {
        self.playback.seek(time);
    }

    /// Sets the volume, from 0 to the maximum volume, here and on the cast
    /// device.
    pub fn set_volume(&mut self, volume: f32) {
        self.playback.set_volume(volume);
    }

    /// Returns the highest volume that the block can have, as set in Settings.
    pub fn max_volume(&self) -> f32 {
        self.playback.max_volume()
    }

    /// Mutes or unmutes the sound, here and on the cast device.
    pub fn set_muted(&mut self, muted: bool) {
        self.playback.set_muted(muted);
    }

    /// Sets whether the media repeats, here and on the cast device.
    pub fn set_looping(&mut self, looping: bool) {
        self.playback.set_looping(looping);
    }

    /// Turns the preview pictures of the seek bar on or off, as Settings say
    /// (`seek_preview`).
    pub fn set_previews(&mut self, on: bool) {
        self.playback.set_previews(on);
    }

    /// Requests the picture of the file at the media time `time`, in seconds,
    /// and returns what is available now.
    ///
    /// Call this again with the same time until the result is
    /// [`Previewed::Exact`] or [`Previewed::Nothing`].
    pub fn preview_at(&mut self, time: f64) -> Previewed {
        self.playback.preview_at(time)
    }

    /// Plays another track, here and on the cast device. `None` turns the
    /// subtitles off.
    ///
    /// The block remembers the choice, and uses it when the file opens again.
    /// Of subtitles that this turns off, it remembers the track.
    pub fn select_track(&mut self, kind: TrackKind, index: Option<usize>, cx: &App) {
        let info = self.playback.local().info();
        let shown = info.and_then(|info| info.subtitle_track);
        self.playback.select_track(kind, index, cx);
        if let Some(index) = index {
            self.keep_pick(kind, index);
        } else if kind == TrackKind::Subtitle {
            self.recap = Recap::default();
            if let Some(shown) = shown {
                self.picked.hide_subtitles(shown);
            }
        }
    }

    /// Keeps the track that the user picked. Subtitles picked stay on.
    pub(super) fn keep_pick(&mut self, kind: TrackKind, index: usize) {
        if kind == TrackKind::Subtitle {
            self.recap = Recap::default();
        }
        self.picked.pick(kind, index);
    }

    /// Shows only the forced events of the current subtitles, or all events,
    /// here and on the cast device.
    ///
    /// The block remembers the choice, and uses it when the file opens again.
    /// The method does nothing if no subtitles show.
    pub fn show_forced(&mut self, alone: bool, cx: &App) {
        let Some(index) = self
            .playback
            .local()
            .info()
            .and_then(|info| info.subtitle_track)
        else {
            return;
        };
        self.playback.show_forced(alone, cx);
        self.recap = Recap::default();
        self.picked.pick_forced(index, alone);
    }
}

#[cfg(test)]
#[path = "tests/playback.rs"]
mod tests;
