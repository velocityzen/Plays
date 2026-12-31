//! Casting, which plays the file of a block on a TV or a speaker.
//!
//! The device starts at the position of the block, paused or not, with the
//! same tracks. During the cast, the controls and the shortcuts of the block
//! control the device. The seek bar follows the device. The local player
//! waits, paused, and continues from the position of the device when the cast
//! ends.
//!
//! If a video is cast to a speaker, only its sound goes there. The picture
//! plays here and follows the speaker.
//!
//! The menu of the cast button is in the view (`cast_view`).

use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Context, Global, SharedString, Task};
use hdr::ActiveArea;
use serde_json::json;
use stream_server::{Pick, SubtitleSource, TextDrawing};
use subtitles::typeset::Typesetter;

use super::{Block, BlockEvent, Opening};
use crate::api::Run;
use crate::audio::{Held, hold_receiver, output_kind};
use crate::cast::target::FOLLOW_POLL;
use crate::cast::{
    Casting, Changes, Device, Error, Holds, Link, Phase, Protocol, Request, Shows, SubtitleChoice,
};
use crate::progress::Note;
use crate::resources::Resources;
use crate::settings::{Debanding, Deblocking, Settings};
use media::decoder::MediaInfo;
use media::details::VideoDetails;
use media::framing::{Adjustments, BARS_CUT, Framing};
use media::loudness::Measured;
use media::tracks::TrackKind;
use media::{Certificates, Player, Source, Tags};

/// How often a casting block looks at what its device last said, which
/// moves its bar.
pub(crate) const CAST_POLL: Duration = Duration::from_millis(250);
/// How often a cast going on with the next file looks whether it's known
/// yet what that file holds.
const NEXT_CAST_POLL: Duration = Duration::from_millis(50);
/// How many times it looks, the rest known, for the file's cover art to be
/// known too, for the device to show: 2 seconds, as the folder that's in
/// may never answer.
const COVER_POLLS: u32 = 40;

/// How long before the end of what it casts the file its device is to go on
/// to is given to it without its cover art, still looked for.
const COVERED_BY: f64 = 15.0;

/// A block's cast.
pub(in crate::block) struct Cast {
    pub(in crate::block) link: Link,
    /// Its device was given the file opened ahead (`Playback::give_next`).
    pub(in crate::block) gave_next: bool,
    /// It has played there, so its ending is the device going away rather
    /// than it not starting.
    on: bool,
    /// The block waited, paused, as it was cast, and it hasn't been seen
    /// moving there yet, nor told to play: it waits again if the cast ends,
    /// as only the cast was to play it.
    pub(in crate::block) waited: bool,
    /// Only the sound goes; the picture plays here, following the device.
    pub(in crate::block) picture_here: bool,
    /// The AirPlay receiver it's cast to, which no output plays through
    /// meanwhile; let go of once the link is.
    _held: Option<Held>,
    /// Keeps the block up to date with the device.
    _follow: Task<()>,
}

impl Cast {
    /// Whether the block plays on here once the cast ends.
    pub(in crate::block) fn plays_on_here(&self) -> bool {
        !self.waited && self.link.is_playing()
    }
}

/// A file to cast: the one the block plays, or the one opened ahead.
struct Casts<'a> {
    player: &'a Player,
    info: Option<&'a MediaInfo>,
    /// What its device is to show of it, titled `title` where that's not
    /// said.
    tags: Tags,
    title: SharedString,
    adjustments: Adjustments,
}

/// A cast going on with the file just opened, once it's known what's in
/// it: whether it has sound for a speaker, a picture to keep here, and
/// subtitles all decide what goes.
pub(in crate::block) struct NextCast {
    pub(in crate::block) device: Device,
    pub(in crate::block) autoplay: bool,
    _wait: Task<()>,
}

impl Block {
    /// Go on casting to `device` once the file just opened is known, with
    /// the subtitles it opens with picked and its cover art found, as they
    /// go along; or has failed to open; from where it is then.
    pub(in crate::block) fn cast_once_known(
        &mut self,
        device: Device,
        autoplay: bool,
        cx: &mut Context<Self>,
    ) {
        let wait = cx.spawn(async move |this, cx| {
            let mut covers_looked_for = 0;
            loop {
                let known = this.update(cx, |this, cx| {
                    let player = this.playback.local();
                    let known = player.is_known() && player.subtitles_settled();
                    if known && !player.cover_known() {
                        covers_looked_for += 1;
                    }
                    let covered = player.cover_known() || covers_looked_for > COVER_POLLS;
                    if !(known && covered) && player.error().is_none() {
                        return false;
                    }
                    if let Some(next) = this.playback.next_cast.take() {
                        let start = this.playback.local().position();
                        this.start_cast(next.device, start, next.autoplay, false, cx);
                        // Not there, so here: a music player goes on to no
                        // video.
                        if this.playback.cast.is_none() && next.autoplay {
                            this.playback.play();
                        }
                    }
                    true
                });
                if !matches!(known, Ok(false)) {
                    break;
                }
                cx.background_executor().timer(NEXT_CAST_POLL).await;
            }
        });
        self.playback.next_cast = Some(NextCast {
            device,
            autoplay,
            _wait: wait,
        });
    }

    /// Casts to `device`, or ends the cast and continues here if `device` is
    /// `None`.
    ///
    /// The device starts at the position of the block, paused or not. If the
    /// file has ended, the device starts from the beginning. If the block
    /// already casts to this device, nothing changes.
    pub fn cast_to(&mut self, device: Option<Device>, cx: &mut Context<Self>) {
        cx.emit(BlockEvent::CastTo);
        match device {
            None => {
                self.end_cast(cx);
            }
            Some(device) if self.casting().is_some_and(|cast| cast.is(&device)) => {}
            // A music player takes only songs, so what it is comes first.
            Some(device)
                if device.shows == Shows::Music
                    && !self.playback.local().is_known()
                    && self.playback.local().error().is_none() =>
            {
                self.cast_once_known(device, true, cx);
            }
            Some(device) => {
                let start = if self.has_ended() {
                    0.0
                } else {
                    self.position()
                };
                let waited = self.playback.waits();
                self.start_cast(device, start, true, waited, cx);
            }
        }
        cx.notify();
    }

    pub(in crate::block) fn start_cast(
        &mut self,
        device: Device,
        start: f64,
        autoplay: bool,
        waited: bool,
        cx: &mut Context<Self>,
    ) {
        // Another device picked meanwhile is the one it casts to.
        self.playback.next_cast = None;
        self.end_recap(cx);
        if self.playback.local().error().is_some() {
            self.note("Can't cast a file that doesn't play", cx);
            return;
        }
        let info = self.playback.local().info();
        if let Some(info) = &info
            && !device.shows.takes(Holds::of(Some(info)))
        {
            let why = match device.shows {
                _ if !info.has_audio => "only sound, and this has none",
                _ if info.has_video => "only music, and this is a video",
                _ => "only music that ends, and this is live",
            };
            self.note(format!("{} plays {why}", device.name), cx);
            return;
        }
        let picture_here =
            device.shows == Shows::Sound && info.as_ref().is_some_and(|info| info.has_video);
        let casts = self.casts(info.as_deref());
        let request = self.cast_request(casts, start, autoplay, picture_here, cx);
        // Another device this casts to lets go; its sound is here again
        // until the new one plays it.
        self.playback.let_go_of_cast();
        // A receiver plays one thing at a time: outputs playing through it
        // let go of it first, rather than take it back from the cast.
        let held = if device.kind == Protocol::AirPlay {
            hold_receiver(&device.id, cx)
        } else {
            None
        };
        match Casting::start_cast(cx, &device, request) {
            Ok(link) => {
                // With the picture there, its view closes Picture in
                // Picture: it plays there now, not in a window here.
                // A picture following the sound looks as often as the
                // link asks where the device is.
                let every = if picture_here { FOLLOW_POLL } else { CAST_POLL };
                let follow = cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(every).await;
                        let going = this.update(cx, |this, cx| this.follow_cast(cx));
                        if !matches!(going, Ok(true)) {
                            break;
                        }
                    }
                });
                self.playback.hand_over(Cast {
                    link,
                    gave_next: false,
                    on: false,
                    waited,
                    picture_here,
                    _held: held,
                    _follow: follow,
                });
            }
            Err(why) => self.note(format!("Can't play on {}: {why}", device.name), cx),
        }
    }

    /// The file it plays, which holds `info`, to cast.
    fn casts<'a>(&'a self, info: Option<&'a MediaInfo>) -> Casts<'a> {
        Casts {
            player: self.playback.local(),
            info,
            tags: info.map(|info| self.tags(info)).unwrap_or_default(),
            title: self.title.clone(),
            adjustments: self.adjustments,
        }
    }

    /// Give the device it casts to the file opened ahead, once it's known
    /// what's in it and its cover art is found, or may not be in time: that
    /// goes on from this one there. Not one that can't go so, which is cast
    /// once this one ends: a live stream, which would be behind by then,
    /// one that doesn't play, or one with a picture for a speaker.
    pub(super) fn give_next(&mut self, cx: &App) {
        let left = self.duration().unwrap_or_default() - self.position();
        let Some(player) = self.playback.next_to_give() else {
            return;
        };
        let Some(info) = player.info().filter(|_| player.subtitles_settled()) else {
            return;
        };
        if !player.cover_known() && left > COVERED_BY {
            return;
        }
        let goes = match self.casting().map(|device| device.shows) {
            Some(Shows::Sound | Shows::Music) => info.has_audio && !info.has_video,
            _ => true,
        };
        if player.error().is_some() || info.live || !goes {
            return;
        }
        let casts = Casts {
            player,
            info: Some(&*info),
            tags: info.tags.clone(),
            title: player.source().name().into(),
            adjustments: self.kept_of(player.source(), cx).picture,
        };
        let request = self.cast_request(casts, 0.0, true, false, cx);
        self.playback.give_next(request);
    }

    /// Go on to the next file with the device it casts to, once that went
    /// on to it by itself. Where another is next by then, as the playlist
    /// changed as the device did, the device plays that instead; and where
    /// none is, this one again, paused.
    pub(super) fn follow_on(&mut self, cx: &mut Context<Self>) {
        let Some(there) = self.playback.take_device_advance() else {
            return;
        };
        // The device played this one to its end.
        let progress = self.progress(cx).map(|note| Note {
            position: note.duration,
            ..note
        });
        let (next, opening) = match self.around.play_on() {
            Some(next) if served(&next, &self.certificates_of(&next), false) == there => {
                (next, Opening::There)
            }
            Some(next) => (next, Opening::Playing),
            None => (self.playback.local().source().clone(), Opening::Paused),
        };
        self.reopen_as(next, opening, progress, cx);
    }

    /// What to cast of `casts`: the file or stream, with the tracks playing
    /// here; or, with the picture here, its sound.
    fn cast_request(
        &self,
        casts: Casts,
        start: f64,
        autoplay: bool,
        picture_here: bool,
        cx: &App,
    ) -> Request {
        let changes = self.cast_changes(&casts, picture_here, cx);
        let Casts {
            player,
            info,
            tags,
            title,
            ..
        } = casts;
        let live = info.is_some_and(|info| info.live);
        Request {
            source: served(player.source(), player.certificates(), live),
            tags: Tags {
                title: tags.title.or_else(|| Some(title.to_string())),
                ..tags
            },
            cover: player.speaker_cover(),
            video: if picture_here {
                Pick::Off
            } else {
                pick(info, TrackKind::Video)
            },
            audio: pick(info, TrackKind::Audio),
            subtitles: info
                .filter(|_| !picture_here)
                .and_then(|info| subtitle_choice(info, cx)),
            start,
            autoplay,
            volume: player.volume(),
            muted: player.is_muted(),
            looping: player.is_looping(),
            speed: player.speed(),
            picture_here,
            changes,
            cast_id: self.playback.cast_id.clone(),
            resources: Resources::of(cx).clone(),
        }
    }

    /// What the block does to `casts` as it plays it, for a device playing
    /// its picture to do too: its delays, its picture's adjustments and its
    /// sound effects. With the picture here, all but the effects happens here.
    fn cast_changes(&self, casts: &Casts, picture_here: bool, cx: &App) -> Changes {
        let Casts {
            player,
            info,
            adjustments,
            ..
        } = casts;
        let effects = player.effects();
        let loudness = info.and_then(loudness);
        if picture_here {
            return Changes {
                effects,
                loudness,
                ..Changes::default()
            };
        }
        let settings = cx.global::<Settings>();
        Changes {
            audio_delay: player.audio_delay(),
            subtitle_delay: player.subtitle_delay(),
            subtitle_speed: player.subtitle_speed().ratio(),
            adjustments: info
                .and_then(|info| picture_adjustments(adjustments, info, settings, bars(player))),
            picture: *adjustments,
            tone: self.tone_mapping(),
            filters: self.filters(),
            effects,
            loudness,
        }
    }

    /// What the block does to `info`'s file as it plays it, for a clip of it
    /// to have too.
    pub(super) fn clip_changes(&self, info: &MediaInfo, cx: &App) -> Changes {
        self.cast_changes(&self.casts(Some(info)), false, cx)
    }

    /// Have a device playing the picture do what the block now does to
    /// it: its delays, adjustments, gamma and tone mapping. One that plays
    /// the sound alone has none of them.
    pub(in crate::block) fn send_cast_changes(&mut self, cx: &App) {
        if !self.playback.casts_sound_only() {
            self.send_cast_effects(cx);
        }
    }

    /// Have the device do what the block now does to the sound too, whether
    /// it plays the picture or not.
    pub(in crate::block) fn send_cast_effects(&mut self, cx: &App) {
        let info = self.playback.local().info();
        let picture_here = self.playback.casts_sound_only();
        let changes = self.cast_changes(&self.casts(info.as_deref()), picture_here, cx);
        self.playback.set_cast_changes(changes);
    }

    /// Ends the cast, and continues here from the position of the device.
    ///
    /// Playback continues if the device played. If the device never played a
    /// block that was paused, the block stays paused. Returns `true` if the
    /// block was casting.
    pub fn end_cast(&mut self, cx: &mut Context<Self>) -> bool {
        let ended = self.playback.end_cast();
        if ended {
            cx.notify();
        }
        ended
    }

    /// Stops the cast when the app quits, and returns the task to wait for.
    ///
    /// The local player moves to the position of the device, so the file
    /// resumes there the next time. Returns `None` if there is nothing to wait
    /// for.
    pub fn stop_cast(&mut self) -> Option<Task<()>> {
        self.playback.stop_cast()
    }

    /// Show what the device does, say what went wrong, and end the cast
    /// once it's over. Whether it goes on.
    fn follow_cast(&mut self, cx: &mut Context<Self>) -> bool {
        self.follow_on(cx);
        let Some(cast) = &mut self.playback.cast else {
            return false;
        };
        let name = cast.link.device().name.clone();
        if let Some(why) = cast.link.take_failure() {
            self.note(format!("{name}: {why}"), cx);
        }
        let Some(cast) = &mut self.playback.cast else {
            return false;
        };
        if cast.link.is_moving() {
            cast.waited = false;
        }
        match cast.link.phase() {
            Phase::Connecting => {}
            Phase::On { .. } if !cast.on => {
                cast.on = true;
                if cast.picture_here {
                    self.note_change(format!("Sound on {name}"), cx);
                }
            }
            Phase::On { .. } => {}
            Phase::Over(Error::NeedsPin | Error::NeedsPassword) => {
                let device = cast.link.device().clone();
                self.end_cast(cx);
                self.send_run(pair_and_cast(&device), cx);
                return false;
            }
            Phase::Over(Error::Changed) => {
                let device = cast.link.device().clone();
                self.end_cast(cx);
                self.send_run(trust_and_cast(&device), cx);
                return false;
            }
            Phase::Over(Error::Forgotten) => {
                let id = cast.link.device().id.clone();
                self.end_cast(cx);
                crate::cast::plays::forgotten_by(&id, cx);
                self.note(format!("{name} forgot this Plays"), cx);
                return false;
            }
            Phase::Over(err) => {
                let note = match err {
                    Error::Gone if cast.on => format!("{name} went away"),
                    Error::Replaced if cast.on => format!("{name} plays something else now"),
                    Error::Stopped if cast.on => format!("{name} stopped playing it"),
                    err => format!("Can't play on {name}: {err}"),
                };
                self.end_cast(cx);
                self.note(note, cx);
                return false;
            }
        }
        // While the slider is dragged the picture shows where the slider
        // is, the device seeking only once it's let go.
        if self.scrub.is_none() {
            self.playback.follow_sound();
        }
        cx.notify();
        true
    }

    /// Returns `true` if the block stays paused when its cast ends now.
    #[cfg(test)]
    pub fn would_wait(&self) -> bool {
        (self.playback.cast.as_ref()).is_some_and(|cast| cast.waited)
    }

    /// Returns what the device cannot do, so that it stays on this computer.
    /// Each entry is a sentence for the user.
    ///
    /// The list is empty if the block does not cast.
    #[cfg(test)]
    pub fn cast_stays_here(&self, cx: &App) -> Vec<&'static str> {
        self.playback
            .cast
            .as_ref()
            .map_or_else(Vec::new, |cast| self.stays_here(&cast.link.phase(), cx))
    }

    pub(in crate::block) fn stays_here(&self, phase: &Phase, cx: &App) -> Vec<&'static str> {
        // What goes is known once it plays there.
        let Phase::On {
            draws_subtitles: drawn,
            adjusts_picture: adjusted,
            deblocks: deblocked,
            debands: debanded,
            delays_sound: delayed,
            changes_sound: changed,
            skips_silence: skips,
            ..
        } = *phase
        else {
            return Vec::new();
        };
        let info = self.playback.local().info();
        let adjusts = info.as_ref().is_some_and(|info| {
            picture_adjustments(
                &self.adjustments,
                info,
                cx.global::<Settings>(),
                bars(self.playback.local()),
            )
            .is_some()
        });
        let bitmap_subtitles = !drawn
            && info.as_ref().is_some_and(|info| {
                info.subtitle_track.is_some_and(|index| {
                    info.tracks(TrackKind::Subtitle)
                        .any(|track| track.index == index && !track.is_text())
                })
            });
        let has_video = self.playback.local().has_video();
        let deblocks = has_video && self.deblocking() != Deblocking::Off;
        let debands = has_video && self.debanding() != Debanding::Off;
        let delays = self.playback.local().audio_delay() != 0.0;
        let pauses = self.effects().skip_silence && self.can_skip_silence();
        [
            (adjusts && !adjusted)
                .then_some("Gamma, crop, rotation, flips and aspect ratio stay on this computer"),
            (deblocks && !deblocked).then_some("Deblocking stays on this computer"),
            (debands && !debanded).then_some("Debanding stays on this computer"),
            bitmap_subtitles.then_some("Bitmap subtitles stay on this computer"),
            (delays && !delayed).then_some("The audio delay stays on this computer"),
            (self.changes_sound() && !changed).then_some("The sound effects stay on this computer"),
            (pauses && !skips).then_some("Skip Silence stays on this computer"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Whether the block plays elsewhere: cast to a device (or about to go
    /// on casting with the file just opened), through an output of its own,
    /// or through the app's, an AirPlay speaker.
    pub(in crate::block) fn plays_elsewhere(&self, cx: &App) -> bool {
        let app = cx.global::<Settings>().audio_output.device.as_ref();
        self.casting().is_some()
            || self.sound_device().is_some()
            || app.is_some_and(|device| output_kind(&device.id).is_some())
    }
}

/// Which track of a kind to cast: the one playing here, but a sound
/// file's, which the media served doesn't have.
pub(in crate::block) fn pick(info: Option<&MediaInfo>, kind: TrackKind) -> Pick {
    info.and_then(|info| {
        let index = info.selected(kind)?;
        let track = info.tracks.iter().find(|track| track.index == index);
        track
            .is_none_or(|track| track.file.is_none())
            .then_some(index)
    })
    .map_or(Pick::Best, Pick::Stream)
}

/// How loud the sound that is cast (`pick`) is, if it's known: that of the
/// track playing, but not where a file of its own has it.
pub(in crate::block) fn loudness(info: &MediaInfo) -> Option<Measured> {
    let track = info.audio_track?;
    let mut tracks = info.tracks(TrackKind::Audio);
    let playing = tracks.find(|playing| playing.index == track && playing.file.is_none())?;
    Some(Measured {
        track,
        loudness: playing.loudness?,
    })
}

/// What draws text subtitles into a cast's video, as screenshots draw
/// them: the app's text system, in the UI font. Made once, so subtitles
/// drawn the same are sent along the same, and the video isn't served
/// again for them.
pub(crate) struct CastTypesetter(Arc<dyn Typesetter>);

impl Global for CastTypesetter {}

impl CastTypesetter {
    /// Sets the typesetter for the app. It uses the text system of the app,
    /// and `font`.
    pub fn set(font: SharedString, cx: &mut App) {
        let typesetter = subtitles::render::Typesetter::new(cx.text_system().clone(), font);
        cx.set_global(Self(Arc::new(typesetter)));
    }
}

/// The subtitles showing, to send along: text ones, the captions the
/// video's packets carry, and bitmap ones, the media's or a file's, which
/// the stream server draws into video it re-encodes, as it draws text
/// ones there too, as they show here.
pub(in crate::block) fn subtitle_choice(info: &MediaInfo, cx: &App) -> Option<SubtitleChoice> {
    let index = info.subtitle_track?;
    let (number, track) = info
        .tracks(TrackKind::Subtitle)
        .enumerate()
        .find(|(_, track)| track.index == index)?;
    let source = match &track.file {
        Some(file) if !track.is_text() => SubtitleSource::Bitmaps {
            path: file.path.clone(),
            stream: file.stream,
            forced: info.forced_subtitles,
        },
        Some(file) => SubtitleSource::File {
            path: file.path.clone(),
            stream: file.stream,
            encoding: None,
            class: track.class.clone(),
        },
        None => match track.captions {
            Some((video, kind)) => SubtitleSource::Captions(video, kind),
            None if info.forced_subtitles => SubtitleSource::Forced(index),
            None => SubtitleSource::Track(index),
        },
    };
    let settings = cx.global::<Settings>();
    Some(SubtitleChoice {
        source,
        language: track.language.clone(),
        name: track.label(number + 1),
        style: settings.subtitles.clone(),
        // Drawn as screenshots draw them.
        text: cx
            .try_global::<CastTypesetter>()
            .map(|typesetter| TextDrawing {
                typesetter: Arc::clone(&typesetter.0),
                style: settings.subtitles.clone(),
                always: settings.casting.draw_text_subtitles,
            }),
    })
}

/// `source`, `live` or not, its server proving itself with one of the
/// `certificates` where it's there, as the stream server is given it.
fn served(source: &Source, certificates: &Certificates, live: bool) -> stream_server::Source {
    match source {
        Source::File(path) => stream_server::Source::File(path.clone()),
        Source::Url(url) => stream_server::Source::Stream {
            url: url.clone(),
            certificate: certificates.of(url).map(str::to_owned),
            live,
        },
    }
}

/// The part of the frame the shot `player` shows fills, where Dolby
/// Vision's level 5 says it has bars.
fn bars(player: &Player) -> Option<ActiveArea> {
    player.frame().and_then(|frame| frame.active_area())
}

/// What the viewer does to the picture, for a device re-encoding it to do
/// too: turned and mirrored after the file's own orientation, at its
/// aspect ratio and crop, read as the color format picked, and bent by the
/// gamma for its kind of video.
/// Cutting the bars (`BARS_CUT`), it's cropped to the shape of the shot's
/// picture on screen, which fills `bars` of the frame, and not at all
/// without. `None` while it shows as it is, or without a picture.
fn picture_adjustments(
    adjustments: &Adjustments,
    info: &MediaInfo,
    settings: &Settings,
    bars: Option<ActiveArea>,
) -> Option<stream_server::Adjustments> {
    if !info.has_video {
        return None;
    }
    // The gamma for the video as it shows here.
    let hdr = match adjustments.colors {
        Some(colors) => colors.transfer().is_some(),
        None => info.video_details.as_ref().is_some_and(VideoDetails::hdr),
    };
    let gamma = settings.gamma()[usize::from(hdr)];
    let crop = match adjustments.crop {
        Some(BARS_CUT) => info
            .video_size
            .and_then(|size| Framing::new(size, info.orientation, adjustments))
            .and_then(|whole| {
                let cut = whole.with_bars(bars);
                (cut != whole).then(|| f64::from(cut.size.0 / cut.size.1))
            }),
        crop => crop.map(|ratio| f64::from(ratio.value)),
    };
    let uncropped = Adjustments {
        crop: None,
        // The device gets 360° video as it is.
        projection: None,
        ..*adjustments
    };
    if uncropped == Adjustments::default() && crop.is_none() && gamma == 1.0 {
        return None;
    }
    let orientation = adjustments.orientation.after(info.orientation);
    Some(stream_server::Adjustments {
        turns: orientation.clockwise_turns(),
        mirrored: orientation.is_mirrored(),
        aspect: adjustments.aspect.map(|ratio| f64::from(ratio.value)),
        crop,
        gamma: f64::from(gamma),
        colors: adjustments.colors,
    })
}

/// Returns the command that casts the block in front to `device`, or that
/// plays it here again.
///
/// The commands are `cast.to` and, if `device` is `None`, `cast.stop`.
pub fn cast_to(device: Option<&Device>) -> Run {
    match device {
        Some(device) => Run::with("cast.to", json!({"device": device.id, "kind": device.kind})),
        None => Run::command("cast.stop"),
    }
}

/// Returns the command `cast.pair`, which pairs with `device` and then casts
/// the block in front to it.
pub fn pair_and_cast(device: &Device) -> Run {
    Run::with(
        "cast.pair",
        json!({"device": device.id, "kind": device.kind}),
    )
}

/// Returns the command `cast.trust`, which asks the user whether to trust
/// `device`.
///
/// This is for a device that shows a different certificate than before. If the
/// user agrees, the block in front is cast to it.
pub fn trust_and_cast(device: &Device) -> Run {
    Run::with(
        "cast.trust",
        json!({"device": device.id, "kind": device.kind}),
    )
}

#[cfg(test)]
#[path = "tests/cast.rs"]
mod tests;
