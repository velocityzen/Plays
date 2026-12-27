//! Casts to Google Cast devices.
//!
//! This adapts the `chromecast` crate. Chromecasts, Google TVs and TVs with
//! Google Cast show video. Nest speakers and speaker groups play sound. The
//! model of a device decides which formats it gets. Devices from Google get
//! the formats that Google lists for them. All other devices get H.264 and
//! AAC, which every Cast device plays.
//!
//! Subtitles go as a WebVTT track beside the media, in the style of the
//! Settings. The device can hide and show the track, and change its style,
//! without loading the media again. Other subtitles make it load the media
//! again at the current position.
//!
//! The volume of the block is the volume of the media stream, so the volume of
//! the device does not change.

use std::sync::Arc;

use ::chromecast::{
    Browser, Color, Edge, Ended, Event, FontFamily, HlsSegments, IdleReason, Image, Media,
    MediaStatus, PlayerState, Song, StreamType, TextTrack, TextTrackStyle,
};
use stream_server::{
    AudioCodec, Container, FULL_HD, Hdr, Profile, Segments, SubtitleSource, UHD, VideoCodec,
};

use super::certificates::Certificates;
use super::session::{Core, Playback, Remote};
use super::target::{
    Device, Error, Load, Protocol, Session, Shows, State, Status, Subtitles, Target,
};
use crate::hooks::Unhooked;
use crate::settings::{Rgb, SubtitleEdge, SubtitleStyle, SubtitleWeight};
use crate::time::Seconds;
use media::Tags;
use media::tracks::language_tag;

/// The subtitle track's id among what's cast.
const TRACK: u32 = 1;

/// What subtitles go as.
const WEBVTT: &str = "text/vtt";

/// The containers every Cast device plays as files.
const FILES: [Container; 7] = [
    Container::Mp4,
    Container::WebM,
    Container::Mp3,
    Container::Aac,
    Container::Flac,
    Container::Ogg,
    Container::Wav,
];

/// The sound every Cast device decodes, AAC first.
const SOUND: [AudioCodec; 6] = [
    AudioCodec::Aac,
    AudioCodec::Mp3,
    AudioCodec::Opus,
    AudioCodec::Vorbis,
    AudioCodec::Flac,
    AudioCodec::Pcm,
];

/// Finds Google Cast devices, and connects to them.
pub struct ChromecastTarget {
    /// Looking for devices until dropped; tests have their fakes instead.
    browser: Option<Browser>,
    /// What each device is known by.
    certificates: Arc<Certificates>,
    /// What a test has it find: nothing outside tests.
    hooks: Hooked,
}

impl ChromecastTarget {
    /// Starts to look for devices on all networks of this computer.
    ///
    /// `certificates` identifies the devices of earlier casts. Each connection
    /// updates it.
    pub fn start(certificates: Arc<Certificates>) -> ::chromecast::Result<Self> {
        // What's found is asked for when wanted, so news of it goes unheard.
        let (browser, _found) = Browser::start()?;
        Ok(Self {
            browser: Some(browser),
            certificates,
            hooks: Hooked::default(),
        })
    }

    fn found(&self) -> Vec<::chromecast::Device> {
        let mut found = self
            .browser
            .as_ref()
            .map(Browser::devices)
            .unwrap_or_default();
        found.extend(self.hooks.found());
        found
    }
}

/// What a device shows: a group of speakers, or one, sound only; one that
/// does neither isn't offered.
fn shows(device: &::chromecast::Device) -> Option<Shows> {
    if device.shows_video() {
        Some(Shows::Video)
    } else if device.plays_audio() {
        Some(Shows::Sound)
    } else {
        None
    }
}

impl Target for ChromecastTarget {
    fn kind(&self) -> Protocol {
        Protocol::Chromecast
    }

    fn devices(&self) -> Vec<Device> {
        self.found()
            .into_iter()
            .filter_map(|device| {
                Some(Device {
                    kind: Protocol::Chromecast,
                    shows: shows(&device)?,
                    address: *device.addresses.first()?,
                    id: device.id,
                    name: device.name,
                })
            })
            .collect()
    }

    fn connect(&self, device: &Device) -> Result<Box<dyn Session>, Error> {
        let device = self
            .found()
            .into_iter()
            .find(|found| found.id == device.id)
            .ok_or(Error::Gone)?;
        let profile = profile(&device.model, device.shows_video());
        let known = self.certificates.known(&device.id);
        let (session, events) = match ::chromecast::Session::connect(&device, known) {
            Ok(connected) => connected,
            Err(::chromecast::Error::CertificateChanged) => return Err(Error::Changed),
            Err(err) => return Err(Error::Failed(err.to_string())),
        };
        (self.certificates).keep(&device.id, &device.name, session.identity());
        Ok(Box::new(ChromecastSession {
            core: Core::new(session, events),
            profile,
            media: None,
            subtitles: None,
            style: None,
            given: 0,
            media_session: None,
            state: PlayerState::Idle(None),
            position: 0.0,
            duration: None,
            volume: 1.0,
            muted: false,
            playback: Playback::Paused,
            next: None,
            called_off: Vec::new(),
            strayed: false,
            takes_next: true,
            went_on: false,
            turns: false,
        }))
    }

    /// Know `device` no longer, so whatever it is next is taken and kept.
    fn trust(&self, device: &Device) {
        self.certificates.forget(&device.id);
    }
}

/// How the stream server serves a device, by the model it says it is: a
/// speaker, sound only; Google's own, what Google lists for each; any
/// other, H.264 and AAC. A Chromecast takes its subtitles beside HLS, not
/// in it.
fn profile(model: &str, shows_video: bool) -> Profile {
    let unknown = Profile {
        hls_subtitles: false,
        ..Profile::default()
    };
    // The first three, which say no more than this.
    let first = Profile {
        files: FILES.to_vec(),
        video: vec![VideoCodec::H264, VideoCodec::Vp8],
        audio: SOUND.to_vec(),
        ..unknown.clone()
    };
    // HEVC, VP9 and HDR, which take HLS of fragmented MP4.
    let newer = |size, video: &[VideoCodec], hdr: &[Hdr]| Profile {
        hls: Some(Segments::Fmp4),
        video: video.to_vec(),
        max_size: Some(size),
        max_bit_depth: 10,
        hdr: hdr.to_vec(),
        ..first.clone()
    };
    const ULTRA: [VideoCodec; 4] = [
        VideoCodec::H264,
        VideoCodec::Hevc,
        VideoCodec::Vp9,
        VideoCodec::Vp8,
    ];
    const STREAMER: [VideoCodec; 5] = [
        VideoCodec::H264,
        VideoCodec::Hevc,
        VideoCodec::Vp9,
        VideoCodec::Av1,
        VideoCodec::Vp8,
    ];
    const GOOGLE_TV: [Hdr; 2] = [Hdr::Hdr10, Hdr::Hlg];

    if !shows_video {
        return Profile {
            files: FILES.to_vec(),
            audio: SOUND.to_vec(),
            ..unknown
        };
    }
    if model == "Chromecast" {
        first
    } else if model.contains("Ultra") {
        newer(UHD, &ULTRA, &[Hdr::Hdr10])
    } else if model.contains("Streamer") {
        newer(UHD, &STREAMER, &GOOGLE_TV)
    } else if model == "Chromecast HD" || model.contains("Google TV (HD)") {
        newer(FULL_HD, &ULTRA, &GOOGLE_TV)
    } else if model.contains("Google TV") {
        newer(UHD, &ULTRA, &GOOGLE_TV)
    } else {
        unknown
    }
}

/// Subtitles as Settings say they look.
fn style(style: &SubtitleStyle) -> TextTrackStyle {
    let color = |rgb: Rgb, opacity: f32| {
        let [_, red, green, blue] = rgb.0.to_be_bytes();
        // Within 0 to 255 once clamped.
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color([red, green, blue, alpha])
    };
    TextTrackStyle {
        foreground: color(style.color, 1.0),
        background: color(style.background, style.background_opacity),
        edge: match style.edge {
            SubtitleEdge::None => Edge::None,
            SubtitleEdge::Outline => Edge::Outline,
            SubtitleEdge::Shadow => Edge::DropShadow,
        },
        edge_color: color(style.edge_color, 1.0),
        font_scale: style.size,
        font_family: Some(style.font.clone()).filter(|font| !font.is_empty()),
        generic_family: FontFamily::SansSerif,
        bold: style.weight == SubtitleWeight::Bold,
        italic: false,
    }
}

/// What the receiver is given to load, as `load` says.
fn media_of(load: &Load) -> Media {
    Media {
        url: load.url.clone(),
        content_type: load.mime.clone(),
        stream_type: if load.live {
            StreamType::Live
        } else {
            StreamType::Buffered
        },
        title: load.tags.title.clone(),
        song: song(load.sound, &load.tags),
        cover: load.cover.clone().map(|cover| Image {
            url: cover.url,
            size: cover.size,
        }),
        duration: load.duration,
        text_tracks: load
            .subtitles
            .iter()
            .map(|subtitles| track(subtitles, 0))
            .collect(),
        hls_segments: load.segments.map(|segments| match segments {
            Segments::Ts => HlsSegments::Ts,
            Segments::Fmp4 => HlsSegments::Fmp4,
        }),
    }
}

/// What a song says of itself besides its title, as `tags` do; none of a
/// video, or of sound that says nothing of an artist or an album, as a
/// film's or a radio's.
fn song(sound: bool, tags: &Tags) -> Option<Song> {
    let song = Song {
        artist: tags.artist_or_album_artist().map(str::to_owned),
        album: tags.album.clone(),
        album_artist: tags.album_artist.clone(),
    };
    (sound && song != Song::default()).then_some(song)
}

/// The subtitles as a track, given anew the `given`th time at a URL of
/// their own, as the device keeps what it fetched.
fn track(subtitles: &Subtitles, given: u32) -> TextTrack {
    TextTrack {
        id: TRACK,
        url: if given == 0 {
            subtitles.webvtt_url.clone()
        } else {
            format!("{}?{given}", subtitles.webvtt_url)
        },
        content_type: WEBVTT.into(),
        name: subtitles.name.clone(),
        language: subtitles.language.as_deref().map(language_tag),
    }
}

impl Remote for ::chromecast::Session {
    type Event = Event;
    type Error = ::chromecast::Error;

    fn ended(event: &Event) -> Option<Error> {
        match event {
            Event::Ended(Ended::Gone) => Some(Error::Gone),
            Event::Ended(Ended::Stopped) => Some(Error::Stopped),
            Event::Ended(Ended::Replaced) => Some(Error::Replaced),
            Event::Media(_) | Event::Volume(_) => None,
        }
    }

    fn failed(err: ::chromecast::Error) -> Option<Error> {
        match err {
            ::chromecast::Error::Ended => None,
            err => Some(Error::Failed(err.to_string())),
        }
    }

    fn end(self) {
        self.stop();
    }
}

/// What a device is given to play next.
struct Next {
    media: Media,
    /// Where its subtitles come from, which show, and how they look.
    subtitles: Option<SubtitleSource>,
    style: Option<TextTrackStyle>,
    start: f64,
    /// Whether it has it: it's given it once it plays what's before.
    given: bool,
}

struct ChromecastSession {
    core: Core<::chromecast::Session>,
    profile: Profile,
    /// What it was last given, to give it again.
    media: Option<Media>,
    /// Where the subtitles it was given come from, and whether they show.
    subtitles: Option<(SubtitleSource, bool)>,
    style: Option<TextTrackStyle>,
    /// How many times it was given other subtitles.
    given: u32,
    /// The device's id for what it was last given.
    media_session: Option<u64>,
    /// What it said it does with that, last.
    state: PlayerState,
    position: f64,
    duration: Option<f64>,
    /// The block's volume, which is the stream's.
    volume: f32,
    muted: bool,
    playback: Playback,
    next: Option<Next>,
    /// What it was given to play next and isn't to, by its URL: it may go
    /// on to it still, where it doesn't take that back or already had. And
    /// whether it did, and plays it.
    called_off: Vec<String>,
    strayed: bool,
    /// Whether it takes what's next, till it's seen not to.
    takes_next: bool,
    /// Whether it went on to what was next, not yet said.
    went_on: bool,
    /// Whether what it went on to is yet to be as loud as the block is.
    turns: bool,
}

impl ChromecastSession {
    /// Take in what it said since last asked.
    fn hear(&mut self) {
        while let Some(event) = self.core.heard() {
            if let Event::Media(status) = event {
                self.heard(&status);
            }
        }
    }

    /// Take in what it says of what it plays; what it was given before
    /// doesn't count.
    fn heard(&mut self, status: &MediaStatus) {
        if (status.url.as_ref()).is_some_and(|url| self.called_off.contains(url)) {
            self.playback.finish();
            self.strayed = status.state == PlayerState::Playing;
            return;
        }
        self.go_on_with(status);
        if Some(status.media_session) != self.media_session {
            return;
        }
        self.state = status.state;
        self.position = status.position;
        if status.duration.is_some() {
            self.duration = status.duration;
        }
        if status.state == PlayerState::Idle(Some(IdleReason::Finished)) {
            self.playback.finish();
        }
    }

    /// Take what was next for what it plays, once `status` is of that.
    fn go_on_with(&mut self, status: &MediaStatus) {
        let plays = |next: &mut Next| next.given && status.url.as_ref() == Some(&next.media.url);
        let Some(next) = self.next.take_if(plays) else {
            return;
        };
        self.media_session = Some(status.media_session);
        self.duration = next.media.duration;
        self.media = Some(next.media);
        self.subtitles = next.subtitles.map(|source| (source, true));
        self.style = next.style;
        self.given = 0;
        self.playback = Playback::Playing;
        self.went_on = true;
        self.turns = true;
    }

    /// Give it what's next, if it hasn't that. A device that refuses it
    /// plays on, and is given nothing more to play next: nor is it to go on
    /// to that, where it took it but didn't say so in time.
    fn give_next(&mut self) -> Result<(), Error> {
        let Some(next) = self.next.as_mut().filter(|next| !next.given) else {
            return Ok(());
        };
        next.given = true;
        let load = ::chromecast::Load {
            start: next.start,
            autoplay: true,
            active_tracks: if next.media.text_tracks.is_empty() {
                Vec::new()
            } else {
                vec![TRACK]
            },
            style: next.style.clone(),
        };
        let media = next.media.clone();
        if let Err(err) = self.core.live()?.queue_next(&media, &load) {
            log::info!("chromecast: it doesn't take what's next: {err}");
            self.takes_next = false;
            self.next = None;
            self.called_off.push(media.url);
        }
        Ok(())
    }

    /// How the cast is over, if it is: it went, stopped, or couldn't play
    /// what it was given.
    fn over(&mut self) -> Option<Error> {
        self.core.over().or(match self.state {
            PlayerState::Idle(Some(IdleReason::Error)) => Some(Error::Unplayable),
            PlayerState::Idle(Some(IdleReason::Cancelled)) => Some(Error::Stopped),
            _ => None,
        })
    }

    /// Have it do `command`, and take in its answer.
    fn answered(
        &mut self,
        command: impl FnOnce(&mut ::chromecast::Session) -> ::chromecast::Result<MediaStatus>,
    ) -> Result<(), Error> {
        let status = self.core.tell(command)?;
        self.heard(&status);
        Ok(())
    }

    /// Give it `media` to play from `start`, and play it with `play`.
    fn give(&mut self, media: Media, play: bool, start: f64) -> Result<(), Error> {
        // What it said till now is of what it played before.
        self.hear();
        let shown = self.subtitles.as_ref().is_some_and(|(_, shown)| *shown)
            && !media.text_tracks.is_empty();
        let load = ::chromecast::Load {
            start,
            autoplay: play,
            active_tracks: if shown { vec![TRACK] } else { Vec::new() },
            style: self.style.clone(),
        };
        let status = self.core.tell(|session| session.load(&media, &load))?;
        self.media_session = Some(status.media_session);
        self.duration = media.duration;
        self.media = Some(media);
        self.playback = Playback::given(play);
        // What was next went with what it played, and so did what was called
        // off: it may be heard of still, but only as it was before.
        self.called_off.clear();
        self.strayed = false;
        if let Some(next) = &mut self.next {
            next.given = false;
        }
        self.heard(&status);
        // Each starts at full volume.
        if self.volume < 1.0 || self.muted {
            self.turn()?;
        }
        Ok(())
    }

    /// Set the stream's volume to the block's.
    fn turn(&mut self) -> Result<(), Error> {
        self.turns = false;
        let (volume, muted) = (self.volume, self.muted);
        self.answered(|session| session.set_stream_volume(volume, muted))
    }

    /// Show the subtitles track or not, looking as `style` says.
    fn show(&mut self, shown: bool) -> Result<(), Error> {
        if let Some((_, showing)) = &mut self.subtitles {
            *showing = shown;
        }
        if self.playback.is_finished() {
            return Ok(());
        }
        let active = if shown { vec![TRACK] } else { Vec::new() };
        let style = self.style.clone();
        self.answered(|session| session.set_tracks(&active, style.as_ref()))
    }
}

impl Session for ChromecastSession {
    fn profile(&self) -> Profile {
        self.profile.clone()
    }

    fn shows_cover(&self) -> bool {
        true
    }

    fn load(&mut self, load: &Load) -> Result<(), Error> {
        self.volume = load.volume;
        self.muted = load.muted;
        self.subtitles = load
            .subtitles
            .as_ref()
            .map(|subtitles| (subtitles.source.clone(), true));
        self.style = load
            .subtitles
            .as_ref()
            .map(|subtitles| style(&subtitles.style));
        self.give(media_of(load), load.autoplay, load.start)?;
        // Where it went on just before, that's over too.
        self.went_on = false;
        Ok(())
    }

    fn play(&mut self) -> Result<(), Error> {
        self.hear();
        if let Some(start) = self.playback.start_over()
            && let Some(media) = self.media.clone()
        {
            return self.give(media, true, start);
        }
        self.answered(|session| session.play())?;
        self.playback.play();
        Ok(())
    }

    fn pause(&mut self) -> Result<(), Error> {
        self.hear();
        if self.playback.is_finished() {
            return Ok(());
        }
        self.playback = Playback::Paused;
        self.answered(|session| session.pause())
    }

    fn seek(&mut self, Seconds(time): Seconds) -> Result<(), Error> {
        self.hear();
        if let Playback::Finished { start_over } = &mut self.playback {
            *start_over = Some(time);
            return Ok(());
        }
        self.answered(|session| session.seek(time))
    }

    fn set_volume(&mut self, volume: f32, muted: bool) -> Result<(), Error> {
        self.hear();
        self.volume = volume;
        self.muted = muted;
        if self.media_session.is_none() || self.playback.is_finished() {
            return Ok(());
        }
        self.turn()
    }

    fn set_subtitles(&mut self, subtitles: Option<&Subtitles>) -> Result<(), Error> {
        self.hear();
        let Some(mut media) = self.media.clone() else {
            return Ok(());
        };
        let Some(subtitles) = subtitles else {
            return match self.subtitles {
                Some((_, true)) => self.show(false),
                _ => Ok(()),
            };
        };
        self.style = Some(style(&subtitles.style));
        if self
            .subtitles
            .as_ref()
            .is_some_and(|(source, _)| *source == subtitles.source)
        {
            return self.show(true);
        }
        // A track can't be given other subtitles, so it's loaded again with
        // them, from where it is.
        self.given += 1;
        media.text_tracks = vec![track(subtitles, self.given)];
        self.subtitles = Some((subtitles.source.clone(), true));
        if self.playback.is_finished() {
            self.media = Some(media);
            return Ok(());
        }
        if let Some(status) = self.core.tell(|session| session.status())? {
            self.heard(&status);
        }
        let (playing, position) = (self.playback == Playback::Playing, self.position);
        self.give(media, playing, position)
    }

    fn takes_next(&self) -> bool {
        self.takes_next
    }

    fn set_next(&mut self, next: Option<&Load>) -> Result<(), Error> {
        self.hear();
        let next = next.map(|load| Next {
            media: media_of(load),
            subtitles: (load.subtitles.as_ref()).map(|subtitles| subtitles.source.clone()),
            style: (load.subtitles.as_ref()).map(|subtitles| style(&subtitles.style)),
            start: load.start,
            given: false,
        });
        let before = std::mem::replace(&mut self.next, next);
        if let Some(before) = before.filter(|before| before.given) {
            self.called_off.push(before.media.url);
            if let Err(err) = self.core.live()?.take_back_next() {
                log::info!("chromecast: it doesn't take back what's next: {err}");
            }
        }
        Ok(())
    }

    fn take_went_on(&mut self) -> bool {
        self.hear();
        std::mem::take(&mut self.went_on)
    }

    fn stop(&mut self) -> Result<(), Error> {
        self.core.stop();
        Ok(())
    }

    fn status(&mut self) -> Result<Status, Error> {
        self.hear();
        if self.over().is_none()
            && !self.playback.is_finished()
            && let Some(status) = self.core.tell(|session| session.status())?
        {
            self.heard(&status);
        }
        if let Some(over) = self.over() {
            return Err(over);
        }
        if std::mem::take(&mut self.strayed) {
            self.core.tell(|session| session.pause())?;
        }
        if self.state == PlayerState::Playing && !self.playback.is_finished() {
            // Each starts at full volume.
            if self.turns && (self.volume < 1.0 || self.muted) {
                self.turn()?;
            }
            self.give_next()?;
        }
        let end = self.duration.unwrap_or(self.position);
        let (state, position) = self.playback.at_end(end).unwrap_or_else(|| {
            let state = match self.state {
                PlayerState::Playing => State::Playing,
                PlayerState::Paused => State::Paused,
                PlayerState::Buffering => State::Buffering,
                PlayerState::Idle(_) if self.playback == Playback::Playing => State::Buffering,
                PlayerState::Idle(_) => State::Paused,
            };
            (state, self.position)
        });
        Ok(Status {
            state,
            position: Seconds(position),
            at: None,
            duration: self.duration.map(Seconds),
            loaded: None,
            speed: 1.0,
        })
    }
}

/// The hooks Chromecast casting calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a test has Chromecast casting find.
trait Hooks {
    /// The devices found besides those looked for: none.
    fn found(&self) -> Vec<::chromecast::Device> {
        Vec::new()
    }
}

#[cfg(test)]
#[path = "tests/chromecast_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/chromecast.rs"]
mod tests;
