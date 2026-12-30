//! Casts to DLNA renderers, which are TVs and speakers that are controlled
//! with UPnP.
//!
//! This adapts the `dlna` crate. When a renderer is found, Plays asks it once
//! which formats it plays. This decides whether it shows video, and what the
//! stream server sends to it. A renderer gets a file as it is if it lists the
//! file type. Otherwise it gets a continuous MPEG-TS stream, which more TVs
//! support than HLS. A renderer that lists nothing is used as a TV that plays
//! H.264 and AAC in MPEG-TS.
//!
//! # HDR
//!
//! Some renderers list types of video files but no codecs. An example is the
//! built-in player of a Google TV. Such a renderer plays what its TV can
//! decode, which DLNA does not tell. Plays therefore asks for the screen of
//! the TV over AirPlay, at the same address:
//!
//! - If the screen shows HDR10 or HLG, the renderer gets 10-bit HEVC with this
//!   HDR, up to the size of the screen.
//! - Dolby Vision goes as it is if the screen lists its profile. Otherwise it
//!   is sent as HDR10.
//!
//! In all other cases, HDR video is converted to SDR.
//!
//! # Subtitles and volume
//!
//! Subtitles go as an SRT file beside the media. A renderer accepts them only
//! together with the media, so other subtitles make it load the media again at
//! the current position.
//!
//! DLNA has no separate volume for the media, so the volume of the block
//! scales the volume of the renderer. The volume of the renderer does not
//! change when the cast starts.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use ::airplay::Screen;
use ::dlna::{
    Browser, Capability, Ended, Event, Fault, Found, Kind, Media, Picture, TransportState,
};
use network::Devices;
use network::events::Receiver;
use parking_lot::Mutex;
use stream_server::{AudioCodec, Container, FULL_HD, Hdr, Profile, UHD, VideoCodec};

use super::listed::Bell;
use super::loudness::Loudness;
use super::session::{Core, Remote};
use super::target::{
    Device, Error, Load, Protocol, Session, Shows, State, Status, Subtitles, Target,
};
use crate::hooks::{Count, Counting as _, Unhooked, changed};
use crate::time::Seconds;
use media::Tags;

/// What subtitles go as.
const SRT: &str = "text/srt";

/// How long it's not asked where it is again, where no picture follows it:
/// a bit under a second, so each second time the block asks for its status,
/// twice a second.
const POLL: Duration = Duration::from_millis(900);

/// How many times a seek put off until the renderer plays is tried then,
/// as it's asked what it's doing, twice a second.
const CATCH_UP_TRIES: u32 = 6;

/// The names renderers know each container by, for video and for sound,
/// the stream server's first.
const MIMES: &[(Container, &[&str])] = &[
    (Container::Mp4, &["video/mp4", "video/x-m4v", "video/mpeg4"]),
    (
        Container::Mp4,
        &["audio/mp4", "audio/m4a", "audio/x-m4a", "audio/mp4a"],
    ),
    (
        Container::MpegTs,
        &["video/mp2t", "video/mpeg", "video/vnd.dlna.mpeg-tts"],
    ),
    (
        Container::Matroska,
        &["video/x-matroska", "video/x-mkv", "video/mkv"],
    ),
    (Container::Matroska, &["audio/x-matroska"]),
    (Container::WebM, &["video/webm"]),
    (Container::WebM, &["audio/webm"]),
    (
        Container::Avi,
        &["video/x-msvideo", "video/avi", "video/divx"],
    ),
    (
        Container::Mp3,
        &[
            "audio/mpeg",
            "audio/mp3",
            "audio/mpeg3",
            "audio/x-mpeg",
            "audio/x-mpeg3",
            "audio/mpga",
        ],
    ),
    (
        Container::Aac,
        &[
            "audio/aac",
            "audio/x-aac",
            "audio/vnd.dlna.adts",
            "audio/aacp",
        ],
    ),
    (Container::Flac, &["audio/flac", "audio/x-flac"]),
    (
        Container::Ogg,
        &["audio/ogg", "application/ogg", "audio/x-ogg"],
    ),
    (
        Container::Wav,
        &["audio/wav", "audio/x-wav", "audio/wave", "audio/vnd.wave"],
    ),
];

/// Threads that ask renderers what they play, at most: as each can wait
/// 13 s on one, a few, so a renderer slow to answer holds up no other.
const MAX_ASKING: usize = 4;

/// The renderers found, and what each plays, by its UDN: `None` where it
/// doesn't say. And those to ask, each once, as last found, in the order found;
/// those being asked, and whether found again or gone since, so what they
/// say doesn't count; and how many threads ask them; and, for a test, how
/// many answers counted. Each change is one a test may wait for.
#[derive(Default)]
struct Known {
    found: Devices<::dlna::Device>,
    plays: HashMap<String, Option<Vec<Capability>>>,
    waiting: VecDeque<::dlna::Device>,
    asking: HashMap<String, bool>,
    askers: usize,
    counted: Count,
}

impl Known {
    /// The first renderer waiting that isn't being asked, now being asked.
    fn next(&mut self) -> Option<::dlna::Device> {
        let at = self
            .waiting
            .iter()
            .position(|device| !self.asking.contains_key(&device.id))?;
        let device = self.waiting.remove(at)?;
        self.asking.insert(device.id.clone(), false);
        Some(device)
    }
}

/// Finds DLNA renderers, and connects to them.
pub struct DlnaTarget {
    /// Looking for renderers until dropped.
    _browser: Browser,
    known: Arc<Mutex<Known>>,
    /// The port AirPlay at a renderer's address is asked on what its screen
    /// shows: none in tests, where this computer's own may answer.
    screens_on: Option<u16>,
}

impl DlnaTarget {
    /// Starts to look for renderers on all networks of this computer.
    ///
    /// `bell` rings each time that the renderers change, or what is known of
    /// them.
    pub fn start(bell: Bell) -> Result<Self, ::dlna::Error> {
        let (browser, found) = Browser::start()?;
        Ok(Self {
            screens_on: Some(Screen::PORT),
            ..Self::with(browser, found, bell)?
        })
    }

    fn with(browser: Browser, found: Receiver<Found>, bell: Bell) -> Result<Self, ::dlna::Error> {
        let known = Arc::new(Mutex::new(Known::default()));
        let learning = Arc::clone(&known);
        // Asking a renderer waits on the network, so it's done apart, as
        // each is found, until the browser goes.
        thread::Builder::new()
            .name("dlna capabilities".into())
            .spawn(move || futures::executor::block_on(learn(found, &learning, &bell)))?;
        Ok(Self {
            _browser: browser,
            known,
            screens_on: None,
        })
    }
}

/// Keep the renderers found, and ask each what it plays, ringing `bell` as
/// what's known changes.
async fn learn(mut found: Receiver<Found>, known: &Arc<Mutex<Known>>, bell: &Bell) {
    while let Some(found) = found.recv().await {
        known.lock().found.take(found.clone());
        match found {
            Found::Added(device) | Found::Changed(device) => ask(device, known, bell),
            Found::Removed(device) => {
                let mut known = known.lock();
                known.plays.remove(&device.id);
                known.waiting.retain(|waiting| waiting.id != device.id);
                if let Some(since) = known.asking.get_mut(&device.id) {
                    *since = true;
                }
            }
        }
        bell.ring();
    }
}

/// Ask `device` what it plays, apart, so one slow to answer holds up no
/// other: once it's asked, if it's being asked now, and as it's found
/// last; by a thread of those asking, another if there are fewer than the
/// most. What it says counts unless it's found again since, or gone.
fn ask(device: ::dlna::Device, known: &Arc<Mutex<Known>>, bell: &Bell) {
    let mut lock = known.lock();
    if let Some(since) = lock.asking.get_mut(&device.id) {
        *since = true;
    }
    match lock
        .waiting
        .iter_mut()
        .find(|waiting| waiting.id == device.id)
    {
        Some(waiting) => *waiting = device,
        None => lock.waiting.push_back(device),
    }
    if lock.askers >= MAX_ASKING {
        return;
    }
    lock.askers += 1;
    drop(lock);
    let (asking, rings) = (Arc::clone(known), bell.clone());
    let spawned = thread::Builder::new()
        .name("dlna asking".into())
        .spawn(move || ask_each(&asking, &rings));
    if let Err(err) = spawned {
        known.lock().askers -= 1;
        log::warn!("dlna: can't ask a renderer what it plays: {err}");
    }
}

/// Ask each renderer waiting that isn't being asked what it plays, till
/// there are none.
fn ask_each(known: &Mutex<Known>, bell: &Bell) {
    loop {
        let device = {
            let mut known = known.lock();
            match known.next() {
                Some(device) => device,
                None => {
                    known.askers -= 1;
                    drop(known);
                    return changed();
                }
            }
        };
        let capabilities = device
            .capabilities()
            .inspect_err(|err| {
                log::info!("dlna: {} doesn't say what it plays: {err}", device.name);
            })
            .ok()
            .filter(|capabilities| !capabilities.is_empty());
        let mut known = known.lock();
        if known.asking.remove(&device.id) == Some(false) {
            known.plays.insert(device.id, capabilities);
            known.counted.up();
        }
        drop(known);
        bell.ring();
        changed();
    }
}

impl Target for DlnaTarget {
    fn kind(&self) -> Protocol {
        Protocol::Dlna
    }

    /// Those asked what they play, so each is offered for what it shows
    /// from the first.
    fn devices(&self) -> Vec<Device> {
        let known = self.known.lock();
        (known.found.iter())
            .filter_map(|device| {
                let shows = shows(known.plays.get(&device.id)?.as_deref())?;
                Some(Device {
                    kind: Protocol::Dlna,
                    address: device.address()?,
                    id: device.id.clone(),
                    name: device.name.clone(),
                    shows,
                })
            })
            .collect()
    }

    fn connect(&self, device: &Device) -> Result<Box<dyn Session>, Error> {
        Ok(Box::new(self.session_with(device)?))
    }
}

impl DlnaTarget {
    /// A session with `device`, which it has found.
    fn session_with(&self, device: &Device) -> Result<DlnaSession, Error> {
        let (renderer, capabilities) = {
            let known = self.known.lock();
            let renderer = known.found.get(&device.id).cloned().ok_or(Error::Gone)?;
            (renderer, known.plays.get(&device.id).cloned().flatten())
        };
        let screen = self
            .screens_on
            .filter(|_| names_no_codecs(capabilities.as_deref()))
            .zip(renderer.address())
            .and_then(|(port, at)| Screen::ask_at(&[SocketAddr::new(at.ip(), port)]));
        let session =
            ::dlna::Session::connect(&renderer).map_err(|err| Error::Failed(err.to_string()))?;
        Ok(DlnaSession {
            core: Core::new(session),
            asked: None,
            followed: false,
            hooks: Hooked::default(),
            capabilities,
            screen,
            media: None,
            starts_at_url: false,
            sent: (0.0, Instant::now()),
            playing: false,
            played: false,
            finished: false,
            pending_seek: None,
            tries: 0,
            loudness: None,
            next: None,
            called_off: Vec::new(),
            strayed: false,
            takes_next: true,
            went_on: false,
        })
    }
}

/// `media` from `start`, by its URL, as the stream server makes it.
fn starting_at(media: &Media, start: f64) -> Media {
    if start <= 0.0 {
        return media.clone();
    }
    let separator = if media.url.contains('?') { '&' } else { '?' };
    Media {
        url: format!("{}{separator}start={start:.3}", media.url),
        duration: media.duration.map(|duration| (duration - start).max(0.0)),
        ..media.clone()
    }
}

/// HTTP's entries of what a renderer plays.
fn http(capabilities: Option<&[Capability]>) -> impl Iterator<Item = &Capability> {
    capabilities
        .unwrap_or_default()
        .iter()
        .filter(|capability| capability.is_http())
}

fn is_video(capability: &Capability) -> bool {
    capability.mime == "*" || capability.mime.to_ascii_lowercase().starts_with("video/")
}

fn is_sound(capability: &Capability) -> bool {
    let mime = capability.mime.to_ascii_lowercase();
    mime.starts_with("audio/") || mime == "application/ogg"
}

/// What a renderer shows, by what it plays. One that doesn't say is taken
/// for a TV; one that plays neither video nor sound, as a picture frame,
/// is left out.
fn shows(capabilities: Option<&[Capability]>) -> Option<Shows> {
    if capabilities.is_none() || http(capabilities).any(is_video) {
        Some(Shows::Video)
    } else if http(capabilities).any(is_sound) {
        Some(Shows::Sound)
    } else {
        None
    }
}

/// Whether a renderer lists kinds of video file but names no codec in
/// them, and so plays what its TV decodes.
fn names_no_codecs(capabilities: Option<&[Capability]>) -> bool {
    let listed: Vec<&Capability> = http(capabilities).collect();
    listed.iter().any(|capability| is_video(capability))
        && listed
            .iter()
            .all(|capability| capability.mime != "*" && capability.profile.is_none())
}

/// The HDR a screen shows that's sent as it is: Dolby Vision only where it
/// lists profiles it decodes.
fn shown_hdr(screen: &Screen) -> Vec<Hdr> {
    screen
        .hdr
        .iter()
        .filter_map(|hdr| match hdr {
            ::airplay::Hdr::Hdr10 => Some(Hdr::Hdr10),
            ::airplay::Hdr::Hlg => Some(Hdr::Hlg),
            ::airplay::Hdr::DolbyVision => {
                (!screen.dolby_vision.is_empty()).then_some(Hdr::DolbyVision)
            }
        })
        .collect()
}

/// How the stream server serves a renderer that plays `capabilities`, on
/// a TV whose `screen` AirPlay there describes.
fn profile(capabilities: Option<&[Capability]>, screen: Option<&Screen>) -> Profile {
    let listed: Vec<&Capability> = http(capabilities).collect();
    if listed.is_empty() || listed.iter().any(|capability| capability.mime == "*") {
        return Profile {
            files: vec![Container::MpegTs],
            ..stream_of_h264()
        };
    }
    let takes = |mime: &str| listed.iter().any(|capability| capability.takes(mime));
    let takes_any = |mimes: &[&str]| mimes.iter().any(|mime| takes(mime));
    let profiles: Vec<String> = listed
        .iter()
        .filter_map(|capability| capability.profile.as_deref())
        .map(str::to_ascii_uppercase)
        .collect();
    let named = |part: &str| profiles.iter().any(|profile| profile.contains(part));
    let shows_video = listed.iter().any(|capability| is_video(capability));

    let mut files = Vec::new();
    for (container, mimes) in MIMES {
        if !files.contains(container) && takes_any(mimes) {
            files.push(*container);
        }
    }

    let mut video = vec![VideoCodec::H264];
    if named("HEVC") || takes_any(&["video/hevc", "video/h265"]) {
        video.push(VideoCodec::Hevc);
    }
    if ["MPEG_TS", "MPEG_PS", "MPEG1", "MPEG2"]
        .iter()
        .any(|part| named(part))
    {
        video.push(VideoCodec::Mpeg2);
    }
    if files.contains(&Container::WebM) {
        video.extend([VideoCodec::Vp9, VideoCodec::Vp8]);
    }

    let mut audio = Vec::new();
    let has = |container| files.contains(&container);
    if shows_video || has(Container::Mp4) || has(Container::Aac) {
        audio.push(AudioCodec::Aac);
    }
    if has(Container::Mp3) || named("MP3") {
        audio.push(AudioCodec::Mp3);
    }
    if named("AC3") || takes_any(&["audio/ac3", "audio/x-ac3", "audio/vnd.dolby.dd-raw"]) {
        audio.push(AudioCodec::Ac3);
    }
    if named("EAC3") || named("DDP") || takes_any(&["audio/eac3", "audio/x-eac3"]) {
        audio.push(AudioCodec::Eac3);
    }
    if has(Container::Flac) {
        audio.push(AudioCodec::Flac);
    }
    if has(Container::Wav) || takes("audio/l16") {
        audio.push(AudioCodec::Pcm);
    }
    if has(Container::Ogg) || has(Container::WebM) || takes("audio/x-vorbis") {
        audio.push(AudioCodec::Vorbis);
    }
    if has(Container::WebM) || takes("audio/opus") {
        audio.push(AudioCodec::Opus);
    }
    if audio.is_empty() {
        audio.push(AudioCodec::Aac);
    }
    // A speaker takes files, and a stream of the sound as internet radio
    // sends it, AAC or FLAC, where it takes those.
    let sound_stream: Vec<Container> = [Container::Aac, Container::Flac]
        .into_iter()
        .filter(|container| !shows_video && has(*container))
        .collect();
    let surround = audio
        .iter()
        .any(|codec| matches!(codec, AudioCodec::Ac3 | AudioCodec::Eac3))
        || named("MULT5");

    let listed = Profile {
        files,
        // A TV takes a stream of MPEG-TS whether it lists one or not.
        stream: shows_video,
        sound_stream,
        max_size: Some(if named("UHD") || named("2160") {
            UHD
        } else {
            FULL_HD
        }),
        max_channels: if surround { 6 } else { 2 },
        video,
        audio,
        ..stream_of_h264()
    };
    on_screen(listed, capabilities, screen)
}

/// `profile`, for a renderer that plays `capabilities`, on a TV whose
/// `screen` shows HDR: one naming no codecs plays what its TV decodes, and
/// a screen showing HDR decodes HEVC at 10 bits, so it gets that HDR in
/// HEVC, up to the screen's largest picture, and Dolby Vision of the
/// profiles the screen decodes.
fn on_screen(
    mut profile: Profile,
    capabilities: Option<&[Capability]>,
    screen: Option<&Screen>,
) -> Profile {
    let Some(screen) = screen.filter(|_| names_no_codecs(capabilities)) else {
        return profile;
    };
    let hdr = shown_hdr(screen);
    if hdr.is_empty() {
        return profile;
    }
    if !profile.video.contains(&VideoCodec::Hevc) {
        profile.video.insert(1, VideoCodec::Hevc);
    }
    profile.max_size = screen.max_size.or(profile.max_size);
    profile.max_bit_depth = 10;
    profile.hdr = hdr;
    profile.dolby_vision = Some(screen.dolby_vision.clone());
    profile
}

/// H.264 and AAC in a stream of MPEG-TS, which a TV that says nothing of
/// what it plays most likely plays. It fetches only what this computer
/// serves it, as many can't fetch HTTPS, and few show the subtitles it's
/// given.
fn stream_of_h264() -> Profile {
    Profile {
        files: Vec::new(),
        hls: None,
        text_subtitles: false,
        stream: true,
        fetches_urls: false,
        video: vec![VideoCodec::H264],
        audio: vec![AudioCodec::Aac],
        ..Profile::default()
    }
}

/// `mime` as the renderer calls it, where it lists it by another name:
/// Samsung's and LG's TVs list MPEG-TS as `video/mpeg`, not `video/mp2t`.
fn named_as(mime: &str, capabilities: Option<&[Capability]>) -> String {
    let takes = |mime: &str| http(capabilities).any(|capability| capability.takes(mime));
    if capabilities.is_none() || takes(mime) {
        return mime.to_owned();
    }
    MIMES
        .iter()
        .find(|(_, names)| names.iter().any(|name| name.eq_ignore_ascii_case(mime)))
        .and_then(|(_, names)| names.iter().find(|name| takes(name)))
        .map_or_else(|| mime.to_owned(), |name| (*name).to_owned())
}

fn kind_of(mime: &str) -> Kind {
    let mime = mime.to_ascii_lowercase();
    if mime.starts_with("audio/") || mime == "application/ogg" {
        Kind::Audio
    } else if mime.starts_with("image/") {
        Kind::Image
    } else {
        Kind::Video
    }
}

fn srt(subtitles: &Subtitles) -> ::dlna::Subtitles {
    ::dlna::Subtitles {
        url: subtitles.srt_url.clone(),
        mime: SRT.into(),
    }
}

impl Remote for ::dlna::Session {
    type Error = ::dlna::Error;

    fn ended(event: &Event) -> Option<Error> {
        match event {
            Event::Ended(Ended::Gone) => Some(Error::Gone),
            Event::Ended(Ended::Replaced) => Some(Error::Replaced),
            Event::Status(_) | Event::Volume(_) => None,
        }
    }

    fn failed(err: ::dlna::Error) -> Option<Error> {
        match err {
            ::dlna::Error::Ended => None,
            err => Some(Error::Failed(err.to_string())),
        }
    }

    fn end(self) {
        self.stop();
    }
}

/// What a renderer is given to play next.
struct Next {
    media: Media,
    starts_at_url: bool,
    /// Whether it has it: it's given it once it plays what's before, as
    /// some take nothing next till then.
    given: bool,
}

struct DlnaSession {
    core: Core<::dlna::Session>,
    /// When it was last asked where it is, since it was given what it plays.
    asked: Option<Instant>,
    /// Whether a picture here follows it: it's asked each time then.
    followed: bool,
    capabilities: Option<Vec<Capability>>,
    /// What its TV's screen shows, as AirPlay there says, where it names no
    /// codecs.
    screen: Option<Screen>,
    /// What it was last given, to give it again with other subtitles, or
    /// from elsewhere where it starts at its URL.
    media: Option<Media>,
    /// It's given what starts at its URL (`Load::starts_at_url`).
    starts_at_url: bool,
    /// Where in the media it was last sent, given media or told to seek,
    /// and when: where it said it was before then, it was before.
    sent: (f64, Instant),
    /// Whether it was told to play.
    playing: bool,
    /// Whether it has played what it was given, so that stopping is the
    /// end of it.
    played: bool,
    finished: bool,
    /// Where it was told to go while it couldn't, as many can't while
    /// stopped, to go once it plays.
    pending_seek: Option<f64>,
    /// How many times that was tried since.
    tries: u32,
    /// Once it's given media; `None` there too where it has no volume.
    loudness: Option<Option<Loudness>>,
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
    hooks: Hooked,
}

impl DlnaSession {
    /// What it does, with all it said till now taken in: its end is heard of
    /// along with that it's stopped.
    fn does(&mut self) -> Result<::dlna::Status, Error> {
        self.hear();
        Ok(self.core.remote()?.status().clone())
    }

    /// Ask it where it is, if it's time to, or if what it said is to be asked
    /// about.
    fn ask(&mut self) -> Result<(), Error> {
        let now = self.hooks.now();
        let is_due = (self.asked).is_none_or(|asked| now.saturating_duration_since(asked) >= POLL);
        let remote = self.core.remote()?;
        if self.followed || is_due || remote.needs_poll() {
            self.asked = Some(now);
            remote.poll();
        }
        Ok(())
    }

    /// Take in what it said since last asked, if anything.
    fn hear(&mut self) {
        while let Some(event) = self.core.heard() {
            match event {
                Event::Status(status) if self.strays(&status) => {
                    self.finished = true;
                    self.strayed = status.state == TransportState::Playing;
                }
                Event::Status(status) => {
                    self.go_on_with(&status);
                    match status.state {
                        // Again after its end too, as from its remote.
                        TransportState::Playing => {
                            self.played = true;
                            self.finished = false;
                        }
                        TransportState::Stopped | TransportState::NoMedia if self.played => {
                            self.finished = true;
                        }
                        _ => {}
                    }
                }
                Event::Volume(volume) => {
                    if let Some(Some(loudness)) = &mut self.loudness {
                        loudness.heard(volume.level, volume.muted);
                    }
                }
                Event::Ended(_) => {}
            }
        }
    }

    /// Whether `status` is of what it was to play next till that was called
    /// off.
    fn strays(&self, status: &::dlna::Status) -> bool {
        (status.url.as_ref()).is_some_and(|url| self.called_off.contains(url))
    }

    /// Take what was next for what it plays, once `status` is of that.
    fn go_on_with(&mut self, status: &::dlna::Status) {
        let plays = |next: &mut Next| next.given && status.url.as_ref() == Some(&next.media.url);
        let Some(next) = self.next.take_if(plays) else {
            return;
        };
        self.media = Some(next.media);
        self.starts_at_url = next.starts_at_url;
        self.sent = (0.0, status.url_at.unwrap_or_else(Instant::now));
        self.pending_seek = None;
        self.playing = true;
        self.played = false;
        self.finished = false;
        self.went_on = true;
    }

    /// The URL it was given what it plays by.
    fn given_url(&self) -> Option<String> {
        let media = self.media.as_ref()?;
        Some(match self.starts_at_url {
            true => starting_at(media, self.sent.0).url,
            false => media.url.clone(),
        })
    }

    /// Give it what's next, if it hasn't that. A renderer that refuses it
    /// plays on, and isn't given that again; nor anything, where it says it
    /// can't take it at all.
    fn give_next(&mut self) -> Result<(), Error> {
        let Some(next) = self.next.as_mut().filter(|next| !next.given) else {
            return Ok(());
        };
        next.given = true;
        let media = next.media.clone();
        match self.core.live()?.set_next(Some(&media)) {
            Err(::dlna::Error::Upnp { fault, .. }) => {
                log::info!("dlna: it doesn't take what's next: {fault:?}");
                self.next = None;
                self.takes_next = !matches!(fault, Fault::InvalidAction | Fault::NotImplemented);
                Ok(())
            }
            given => given.map_err(|err| self.core.failed(err)),
        }
    }

    /// Give it `media` to play from `start`, and play it with `play`.
    fn give(&mut self, media: Media, play: bool, start: f64) -> Result<(), Error> {
        // What it said till now is of what it played before.
        self.hear();
        self.pending_seek = None;
        let given = if self.starts_at_url {
            starting_at(&media, start)
        } else {
            media.clone()
        };
        let at = Instant::now();
        self.core.tell(|session| session.load(&given))?;
        self.sent = (if self.starts_at_url { start } else { 0.0 }, at);
        self.media = Some(media);
        self.playing = false;
        // Some forget what's next along with what they played.
        if let Some(next) = &mut self.next {
            next.given = false;
        }
        // Nor does what it said till it took this count.
        self.hear();
        self.played = false;
        self.finished = false;
        self.strayed = false;
        if start > 0.0 && !self.starts_at_url {
            self.seek(Seconds(start))?;
        }
        if play {
            self.play()?;
        }
        Ok(())
    }

    /// Go where it was told to while it couldn't, now it can.
    fn catch_up(&mut self) -> Result<(), Error> {
        let Some(time) = self.pending_seek else {
            return Ok(());
        };
        let at = Instant::now();
        let sought = self.core.remote()?.seek(time);
        match sought {
            Ok(()) => {
                self.pending_seek = None;
                self.sent = (time, at);
            }
            // Still on its way, likely.
            Err(::dlna::Error::Upnp { .. }) if self.tries + 1 < CATCH_UP_TRIES => self.tries += 1,
            Err(err) => {
                log::debug!("dlna: seeking once it plays: {err}");
                self.pending_seek = None;
            }
        }
        Ok(())
    }

    /// Where it is in the media, as `status` says, and whether it was heard
    /// there since it was last sent somewhere: till then, it's where it was
    /// sent.
    fn place(&self, status: &::dlna::Status) -> (f64, bool) {
        let (sent, sent_at) = self.sent;
        let heard = status.position_at.is_some_and(|at| at >= sent_at);
        let position = status.position.filter(|_| heard);
        let place = match self.starts_at_url {
            // It says where it is in what it was given, which starts there.
            true => sent + position.unwrap_or(0.0),
            false => position.unwrap_or(sent),
        };
        (place, heard)
    }

    /// What it's given to play `load`.
    fn media_of(&self, load: &Load) -> Media {
        let mime = named_as(&load.mime, self.capabilities.as_deref());
        let song = if load.sound {
            load.tags.clone()
        } else {
            Tags::default()
        };
        Media {
            url: load.url.clone(),
            kind: kind_of(&mime),
            mime,
            // The fourth field of `http-get:*:{mime}:{features}`.
            features: load
                .protocol_info
                .splitn(4, ':')
                .nth(3)
                .filter(|features| !features.is_empty() && *features != "*")
                .map(str::to_owned),
            title: load.tags.title.clone(),
            artist: song.artist_or_album_artist().map(str::to_owned),
            album: song.album,
            album_artist: song.album_artist,
            cover: load.cover.clone().map(|cover| Picture {
                url: cover.url,
                png: cover.png,
                size: cover.size,
            }),
            duration: load.duration,
            size: None,
            subtitles: load.subtitles.as_ref().map(srt),
        }
    }
}

impl Session for DlnaSession {
    fn profile(&self) -> Profile {
        profile(self.capabilities.as_deref(), self.screen.as_ref())
    }

    fn shows_cover(&self) -> bool {
        true
    }

    fn load(&mut self, load: &Load) -> Result<(), Error> {
        let media = self.media_of(load);
        if self.loudness.is_none() {
            let session = self.core.remote()?;
            let mut loudness = session
                .volume()
                .inspect_err(|err| log::info!("dlna: no volume to set: {err}"))
                .ok()
                .map(|heard| Loudness::new(heard.level, heard.muted, load.volume));
            if let Some(loudness) = &mut loudness
                && load.muted
                && loudness.mute(true)
            {
                let muted = session.set_muted(true);
                muted.map_err(|err| self.core.failed(err))?;
            }
            self.loudness = Some(loudness);
        }
        self.starts_at_url = load.starts_at_url;
        self.give(media, load.autoplay, load.start)?;
        // Where it went on just before, that's over too.
        self.went_on = false;
        // Asked at once now it has the media, and often while a picture
        // follows it.
        self.asked = None;
        self.followed = load.picture_here;
        self.core.remote()?.set_polled_often(self.followed);
        Ok(())
    }

    fn play(&mut self) -> Result<(), Error> {
        self.core.tell(|session| session.play())?;
        self.playing = true;
        self.finished = false;
        self.catch_up()
    }

    fn pause(&mut self) -> Result<(), Error> {
        let playing = std::mem::take(&mut self.playing);
        let paused = self.core.remote()?.pause();
        match paused {
            // It takes that only as it plays, though it may be paused
            // before it's heard to. What it said till then, as that it's
            // stopped, is from before it played.
            Ok(()) => {
                self.hear();
                self.played |= playing;
                Ok(())
            }
            // Stopped, or not started: as good as paused.
            Err(::dlna::Error::Upnp {
                fault: Fault::TransitionNotAvailable,
                ..
            }) => Ok(()),
            Err(err) => Err(self.core.failed(err)),
        }
    }

    fn seek(&mut self, Seconds(time): Seconds) -> Result<(), Error> {
        if self.starts_at_url {
            let Some(media) = self.media.clone() else {
                return Ok(());
            };
            let play = self.playing && !self.finished;
            return self.give(media, play, time);
        }
        // Where it's heard after, not between seconds.
        let time = ::dlna::sought(time);
        let does = self.does()?;
        let waiting = !self.played
            || self.finished
            || matches!(
                does.state,
                TransportState::Stopped | TransportState::NoMedia | TransportState::Transitioning
            );
        self.finished = false;
        let at = Instant::now();
        let sought = self.core.remote()?.seek(time);
        match sought {
            Ok(()) => {
                self.pending_seek = None;
                self.sent = (time, at);
                Ok(())
            }
            // Many won't before they play, each refusing its own way
            // (Rygel's say 711), and some not while they get going: it
            // goes there once it plays.
            Err(::dlna::Error::Upnp { fault, .. })
                if waiting || fault == Fault::TransitionNotAvailable =>
            {
                self.pending_seek = Some(time);
                self.tries = 0;
                Ok(())
            }
            Err(err) => Err(self.core.failed(err)),
        }
    }

    fn set_volume(&mut self, volume: f32, muted: bool) -> Result<(), Error> {
        self.hear();
        let Some(Some(loudness)) = &mut self.loudness else {
            return Ok(());
        };
        let session = self.core.remote()?;
        let mut done = Ok(());
        if loudness.mute(muted) {
            done = session.set_muted(muted);
        }
        if done.is_ok()
            && let Some(level) = loudness.set(volume, |level| level)
        {
            done = session.set_volume(level);
        }
        done.map_err(|err| self.core.failed(err))
    }

    fn set_subtitles(&mut self, subtitles: Option<&Subtitles>) -> Result<(), Error> {
        let Some(mut media) = self.media.clone() else {
            return Ok(());
        };
        let subtitles = subtitles.map(srt);
        if subtitles.is_none() && media.subtitles.is_none() {
            return Ok(());
        }
        // Even at the same URL, they may be another track's now.
        media.subtitles = subtitles;
        let does = self.does()?;
        let position = self.pending_seek.unwrap_or(self.place(&does).0);
        let playing = self.playing && !self.finished;
        self.give(media, playing, position)
    }

    fn takes_next(&self) -> bool {
        self.takes_next
    }

    fn set_next(&mut self, next: Option<&Load>) -> Result<(), Error> {
        self.hear();
        let next = next.map(|load| Next {
            media: self.media_of(load),
            starts_at_url: load.starts_at_url,
            given: false,
        });
        let before = std::mem::replace(&mut self.next, next);
        let Some(before) = before.filter(|before| before.given) else {
            return Ok(());
        };
        self.called_off.push(before.media.url);
        if self.next.is_some() {
            // Which it's given in its place.
            return Ok(());
        }
        match self.core.live()?.set_next(None) {
            Err(::dlna::Error::Upnp { fault, .. }) => {
                log::info!("dlna: it doesn't take back what's next: {fault:?}");
                Ok(())
            }
            taken => taken.map_err(|err| self.core.failed(err)),
        }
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
        if let Some(over) = self.core.over() {
            return Err(over);
        }
        self.ask()?;
        let status = self.does()?;
        if let Some(over) = self.core.over() {
            return Err(over);
        }
        // Whether that was heard before it was asked, or along with it.
        if std::mem::take(&mut self.strayed) {
            self.pause()?;
        }
        if !self.strays(&status) {
            self.go_on_with(&status);
        }
        if matches!(
            status.state,
            TransportState::Playing | TransportState::Paused
        ) {
            self.catch_up()?;
        }
        // One that doesn't say what it plays wouldn't say it went on.
        if status.state == TransportState::Playing
            && !self.finished
            && status.url.is_some()
            && status.url == self.given_url()
        {
            self.give_next()?;
        }
        let media_duration = self.media.as_ref().and_then(|media| media.duration);
        // A speaker says how long a stream is as how much it has played.
        let duration = match self.starts_at_url {
            true => media_duration,
            false => status
                .duration
                .filter(|duration| *duration > 0.0)
                .or(media_duration),
        };
        let (said, heard_there) = self.place(&status);
        let state = if self.finished {
            State::Ended
        } else {
            match status.state {
                TransportState::Playing if status.placed_since_state() => State::Playing,
                // Getting going, or said by event to play and yet to be
                // heard where.
                TransportState::Playing | TransportState::Transitioning => State::Buffering,
                TransportState::Paused => State::Paused,
                _ if self.playing => State::Buffering,
                _ => State::Paused,
            }
        };
        let position = match state {
            State::Ended => duration.unwrap_or(said),
            _ => self.pending_seek.unwrap_or(said),
        };
        // Where it was heard to be, not where it's to go, was sent or has
        // ended.
        let heard = state != State::Ended && self.pending_seek.is_none() && heard_there;
        Ok(Status {
            state,
            position: Seconds(position),
            at: status.position_at.filter(|_| heard),
            duration: duration.map(Seconds),
            loaded: None,
            speed: 1.0,
        })
    }
}

/// The hooks a session with a renderer calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a test has a session with a renderer go by.
trait Hooks {
    /// The time that says whether it's to be asked where it is.
    fn now(&mut self) -> Instant {
        Instant::now()
    }
}

#[cfg(test)]
#[path = "tests/dlna_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/dlna.rs"]
mod tests;
