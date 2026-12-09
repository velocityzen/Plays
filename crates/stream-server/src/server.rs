//! The server: each cast is served under a path of its own, a random
//! token, so a device can reach what it was told to play and nothing else.
//! Only a cast's device is served at all, and only while a cast has a URL
//! of the server's is it listened for.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ::hdr::ToneMapping;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use network::lock;
use socket2::{Domain, Protocol, Socket, Type};

use crate::adjust::Adjustments;
use crate::encode::{Colors, VideoEncoder, VideoSettings};
use crate::http::{self, Body, Request, Response};
use crate::job::{self, Live, Media, Vod};
use crate::media::{self, MediaInfo, Source, StreamKind};
use crate::mux::{Format, OFFSET};
use crate::plan::{self, AudioPlan, Delivery, Pick, Plan, VideoPlan};
use crate::playlist::{self, SubtitlesRendition, Variant};
use crate::profile::{AudioCodec, Container, HLS_MIME, Profile, Segments, VideoCodec};
use crate::subtitles::{self, Cue, Reading, SubtitleSource};
use crate::text::{DrawnText, TextDrawing};
use crate::{Error, hvcc, segments};

/// How long segments are, about, in seconds.
const SEGMENT: f64 = 6.0;
/// The most MPEG-TS streams of a cast made at once. Each is encoded apart,
/// and a TV may ask over a few connections at once: past this, the oldest
/// still made is stopped, so they don't take every hardware encoder.
const MOST_STREAMS: usize = 2;
/// The DLNA flags for media: streamed, in the background, and allowed to
/// stall, by DLNA 1.5.
const DLNA_FLAGS: &str = "01700000000000000000000000000000";

/// What to cast, and what the device it goes to plays.
#[derive(Clone, Debug)]
pub struct CastRequest {
    pub source: Source,
    pub profile: Profile,
    pub video: Pick,
    pub audio: Pick,
    pub subtitles: Option<SubtitleSource>,
    /// Seconds the sound plays after the picture (negative: before it),
    /// where the media isn't sent as it is.
    pub audio_delay: f64,
    /// Seconds subtitles show after their times (negative: before them).
    pub subtitle_delay: f64,
    /// What's done to the picture, where the video can be re-encoded for
    /// it.
    pub adjustments: Option<Adjustments>,
    /// How HDR is fitted to SDR as it's re-encoded: by the video's own
    /// curves, where it gives them and this says (Dolby Vision's for each
    /// shot, with its trims, else HDR10+'s for each scene), else by one of
    /// Plays' curves.
    pub tone: ToneMapping,
    /// How text subtitles are drawn into the video, where they are: where
    /// it's re-encoded, and re-encoding it for them where the device can't
    /// show them as here, or always, if it says so. Without it, they're
    /// served beside it.
    pub text: Option<TextDrawing>,
}

impl CastRequest {
    /// The source's default video and sound, as they are, without
    /// subtitles.
    pub fn new(source: Source, profile: Profile) -> Self {
        Self {
            source,
            profile,
            video: Pick::Best,
            audio: Pick::Best,
            subtitles: None,
            audio_delay: 0.0,
            subtitle_delay: 0.0,
            adjustments: None,
            tone: ToneMapping::default(),
            text: None,
        }
    }
}

pub struct Server {
    shared: Arc<Shared>,
    /// Where it listens, while it does.
    address: SocketAddr,
    /// Listening, while a cast has a URL of the server's: media it sends,
    /// or subtitles beside media the device fetches itself.
    listening: Mutex<Option<Listening>>,
    /// The port it last listened on, which casts' URLs have.
    port: Arc<AtomicU16>,
}

struct Shared {
    casts: Mutex<HashMap<String, Arc<CastState>>>,
    segment: f64,
}

impl Server {
    /// To serve at `address` once a cast has a URL of it: at IPv6's
    /// unspecified address, over IPv4 too; at port 0, a port the system
    /// picks, each time it starts listening.
    pub fn on(address: SocketAddr) -> Self {
        Self::segmented(address, SEGMENT)
    }

    /// With segments about `segment` seconds long.
    pub(crate) fn segmented(address: SocketAddr, segment: f64) -> Self {
        Self {
            shared: Arc::new(Shared {
                casts: Mutex::default(),
                segment,
            }),
            address,
            listening: Mutex::default(),
            port: Arc::default(),
        }
    }

    /// The port it listens on, while it does.
    pub fn port(&self) -> Option<u16> {
        lock(&self.listening)
            .as_ref()
            .map(|listening| listening.address.port())
    }

    /// Start listening, for a cast to have a URL of it.
    fn listen(&self, listening: &mut Option<Listening>) -> Result<(), Error> {
        let started = Listening::start(self.address, &self.shared)?;
        self.port.store(started.address.port(), Ordering::Relaxed);
        *listening = Some(started);
        Ok(())
    }

    /// Stop listening once no cast has a URL of the server's; till then,
    /// close the connections from devices no cast is for.
    fn settle(&self, listening: &mut Option<Listening>) {
        let (served, devices): (bool, Vec<IpAddr>) = {
            let casts = lock(&self.shared.casts);
            (
                casts.values().any(|state| state.served()),
                casts.values().map(|state| state.device).collect(),
            )
        };
        match listening {
            Some(_) if !served => *listening = None,
            Some(listening) => listening
                .connections
                .close_unless(|peer| devices.contains(&peer)),
            None => {}
        }
    }

    /// Get media ready for a device at `device`, in its zone where it's
    /// link-local (on whatever port), and the URL to tell it. Opens the
    /// source to see what is in it, so it may take a moment.
    pub fn add(&self, request: CastRequest, device: SocketAddr) -> Result<Cast, Error> {
        self.add_unless(request, device, &Arc::new(AtomicBool::new(false)))
    }

    /// As `add`, given up on soon once `cancel` is set: a file with no
    /// index of its keyframes, far away, is read a while to find the first.
    pub fn add_unless(
        &self,
        request: CastRequest,
        device: SocketAddr,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Cast, Error> {
        crate::init();
        let stop = Arc::new(AtomicBool::new(false));
        let mut input = media::open(&request.source, Arc::clone(cancel))?;
        let info = MediaInfo::read(&input, &request.source.location());
        let mut plan = plan::plan(&info, &request)?;
        let live = request.source.is_live() || info.duration.is_none();
        let segment = self.shared.segment;
        let cuts = match plan.delivery {
            Delivery::Hls(_) if !live => {
                let source = &request.source;
                let mut cuts = segments::cuts(&mut input, &info, &plan, segment, source);
                let copied = matches!(plan.video, Some(VideoPlan::Copy { .. }));
                let longest = cuts.longest_at_first(cancel);
                if copied && longest > segment * segments::LONGEST_COPIED {
                    match plan::re_encode_video(&mut plan, &info, &request) {
                        Ok(()) => cuts = segments::cuts(&mut input, &info, &plan, segment, source),
                        Err(err) => log::warn!(
                            "{}: keyframes {longest:.0} s apart, copied as they are: {err}",
                            source.location(),
                        ),
                    }
                }
                Some(cuts)
            }
            _ => None,
        };
        log::info!("casting {}: {}", request.source.location(), plan.describe());
        let variant = variant(&input, &info, &plan);
        let hvcc = completed_hvcc(&mut input, &plan);
        drop(input);
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Source(format!(
                "casting {} was called off",
                request.source.location()
            )));
        }
        let text = drawn_text(&info, &plan, &request, &stop);
        let media = Arc::new(Media {
            source: request.source.clone(),
            kind: plan.segments(),
            info,
            plan,
            segment,
            subtitle_delay: request.subtitle_delay,
            hvcc,
            text,
        });
        let output = match (media.plan.delivery, cuts) {
            (Delivery::Direct, _) => Output::Direct,
            (Delivery::File, _) => match &media.source {
                Source::File(path) => Output::File(path.clone()),
                Source::Stream { .. } => Output::Direct,
            },
            (Delivery::Hls(_), Some(cuts)) => Output::Vod(Vod::new(Arc::clone(&media), cuts)),
            (Delivery::Hls(_), None) => Output::Live(Live::new(Arc::clone(&media))),
            (Delivery::Stream, _) => Output::Stream,
            (Delivery::Sound(container), _) => Output::Sound(container),
        };
        // What's read for it stops, should it not be served after all.
        let given_up = |err: Error| {
            stop.store(true, Ordering::Relaxed);
            err
        };
        let token = token().map_err(|err| given_up(err.into()))?;
        let mut listening = lock(&self.listening);
        // Its URLs have the port listened on, and the way back from the
        // device is over the IP version listened on.
        let fetched = matches!(output, Output::Direct) && request.subtitles.is_none();
        if listening.is_none() && !fetched {
            self.listen(&mut listening).map_err(given_up)?;
        }
        let at = listening
            .as_ref()
            .map_or(self.address, |listening| listening.address);
        let host = match local_address(device, at) {
            Ok(host) => host,
            Err(err) => {
                // Not listening for it after all.
                self.settle(&mut listening);
                return Err(given_up(err));
            }
        };
        let state = Arc::new(CastState {
            host,
            port: Arc::clone(&self.port),
            file_name: file_name(&media.source),
            token: token.clone(),
            device: device.ip(),
            media,
            output,
            variant,
            hls_subtitles: request.profile.hls_subtitles,
            request,
            stop,
            streams: Mutex::default(),
            subtitles: Mutex::default(),
        });
        state.set_subtitles(state.request.subtitles.clone());
        lock(&self.shared.casts).insert(token, Arc::clone(&state));
        // Listened for subtitles that go into the picture after all.
        self.settle(&mut listening);
        Ok(Cast { state })
    }

    /// Stop serving a cast: listening, once no cast has a URL of the
    /// server's, and the connections from its device, unless another cast
    /// is for it.
    pub fn remove(&self, cast: &Cast) {
        let mut listening = lock(&self.listening);
        let removed = lock(&self.shared.casts).remove(&cast.state.token);
        if let Some(state) = removed {
            state.close();
        }
        self.settle(&mut listening);
    }

    /// The casts being served.
    pub fn casts(&self) -> Vec<Cast> {
        lock(&self.shared.casts)
            .values()
            .map(|state| Cast {
                state: Arc::clone(state),
            })
            .collect()
    }

    /// Serve other subtitles with a cast, or none. Bitmap subtitles go
    /// only drawn into the video, as the cast was planned, and so do text
    /// ones it draws: for others drawn in, or to stop drawing them, the
    /// media is served again with them (see [`Cast::draws`]). Beside
    /// media the device fetches itself, they're listened for, which may
    /// fail: then it has none.
    pub fn set_subtitles(
        &self,
        cast: &Cast,
        subtitles: Option<SubtitleSource>,
    ) -> Result<(), Error> {
        let mut listening = lock(&self.listening);
        cast.state.set_subtitles(subtitles);
        if listening.is_none()
            && cast.state.served()
            && let Err(err) = self.listen(&mut listening)
        {
            cast.state.set_subtitles(None);
            return Err(err);
        }
        self.settle(&mut listening);
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let listening = lock(&self.listening).take();
        drop(listening);
        for (_, state) in lock(&self.shared.casts).drain() {
            state.close();
        }
    }
}

/// Listening for casts' devices, and the connections taken from them.
struct Listening {
    /// Where, at the port the system picked.
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    connections: Arc<http::Connections>,
}

impl Listening {
    fn start(address: SocketAddr, shared: &Arc<Shared>) -> Result<Self, Error> {
        let listener = listen(address)?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(http::Connections::default());
        let handler: http::Handler = {
            let shared = Arc::clone(shared);
            Arc::new(move |request: &Request| shared.handle(request))
        };
        let thread = {
            let shared = Arc::clone(shared);
            let stop = Arc::clone(&stop);
            let connections = Arc::clone(&connections);
            thread::Builder::new()
                .name("stream-server".into())
                .spawn(move || {
                    let admit = |peer| shared.serves(peer);
                    http::serve(listener, handler, admit, connections, stop);
                })?
        };
        log::info!("stream server on port {}", address.port());
        Ok(Self {
            address,
            stop,
            thread: Some(thread),
            connections,
        })
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake the listener to see it's to stop.
        // IPv6's unspecified address takes IPv4 too.
        let wake = SocketAddr::new(
            if self.address.ip().is_unspecified() {
                IpAddr::V4(Ipv4Addr::LOCALHOST)
            } else {
                self.address.ip()
            },
            self.address.port(),
        );
        let _ = TcpStream::connect_timeout(&wake, Duration::from_secs(1));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        // None is taken now: those open, sending or waiting, close.
        self.connections.close_unless(|_| false);
        log::info!("stream server on port {} stopped", self.address.port());
    }
}

/// A cast being served.
#[derive(Clone)]
pub struct Cast {
    state: Arc<CastState>,
}

impl std::fmt::Debug for Cast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cast").field("url", &self.url()).finish()
    }
}

impl Cast {
    /// The URL to tell the device to play.
    pub fn url(&self) -> String {
        let state = &self.state;
        match &state.output {
            Output::Direct => state.media.source.location(),
            Output::File(_) => format!("{}{}", state.base(), state.file_name),
            Output::Vod(_) | Output::Live(_) => format!("{}master.m3u8", state.base()),
            Output::Stream => format!("{}stream.ts", state.base()),
            Output::Sound(container) => format!("{}{}", state.base(), sound_name(*container)),
        }
    }

    /// The MIME type to tell the device.
    pub fn mime(&self) -> &'static str {
        self.state.mime()
    }

    /// What the device gets, and what is done to it on the way.
    pub fn plan(&self) -> &Plan {
        &self.state.media.plan
    }

    /// What is in the source.
    pub fn media(&self) -> &MediaInfo {
        &self.state.media.info
    }

    /// What of `subtitles` a cast of its streams with them would have
    /// drawn into the video: bitmap subtitles, of the media or a file,
    /// where the video is, or can be, re-encoded, and text ones where it's
    /// asked to draw them (`CastRequest::text`). While it differs from what
    /// the plan draws, other subtitles need the media served again.
    pub fn draws(&self, subtitles: Option<&SubtitleSource>) -> Option<SubtitleSource> {
        let request = CastRequest {
            subtitles: subtitles.cloned(),
            ..self.state.request.clone()
        };
        self.planned(&request).and_then(|plan| plan.subtitles)
    }

    /// How a cast of its streams would be planned, asked otherwise as
    /// `request` asks: where its delay or adjustments differ from this
    /// one's, the media needs serving again for them.
    pub fn planned(&self, request: &CastRequest) -> Option<Plan> {
        let media = &self.state.media;
        let picked = |stream: Option<usize>| stream.map_or(Pick::Off, Pick::Stream);
        let request = CastRequest {
            video: picked(media.plan.video_stream()),
            audio: picked(media.plan.audio_stream()),
            ..request.clone()
        };
        plan::plan(&media.info, &request).ok()
    }

    /// What this cast was asked for.
    pub fn request(&self) -> &CastRequest {
        &self.state.request
    }

    /// Seconds, when the media has an end.
    pub fn duration(&self) -> Option<f64> {
        self.state.media.info.duration
    }

    /// The subtitles as WebVTT, for a device that takes them beside the
    /// media; HLS lists them in its playlist too.
    pub fn webvtt_url(&self) -> Option<String> {
        self.state
            .has_subtitles()
            .then(|| format!("{}subs.vtt", self.state.base()))
    }

    /// The subtitles as SRT, as DLNA TVs take them.
    pub fn srt_url(&self) -> Option<String> {
        self.state
            .has_subtitles()
            .then(|| format!("{}subs.srt", self.state.base()))
    }

    /// UPnP's `protocolInfo` for the media: `http-get:*:{mime}:{features}`.
    pub fn protocol_info(&self) -> String {
        format!("http-get:*:{}:{}", self.mime(), self.state.features())
    }
}

enum Output {
    /// The device fetches the source's own URL.
    Direct,
    File(PathBuf),
    Vod(Arc<Vod>),
    Live(Arc<Live>),
    Stream,
    /// The sound alone, AAC with ADTS headers or FLAC.
    Sound(Container),
}

/// A stream of sound's name in its URL, which speakers may go by.
fn sound_name(container: Container) -> &'static str {
    match container {
        Container::Flac => "sound.flac",
        _ => "sound.aac",
    }
}

struct CastState {
    token: String,
    /// The device it's for, the only one it's served to.
    device: IpAddr,
    /// Where the device reaches this computer.
    host: IpAddr,
    /// The port the server listens on, as its URLs have it.
    port: Arc<AtomicU16>,
    /// The file's name in its URL, keeping its extension for devices that
    /// go by it.
    file_name: String,
    media: Arc<Media>,
    output: Output,
    variant: Variant,
    /// Whether the HLS playlist lists the subtitles.
    hls_subtitles: bool,
    /// What it was asked for, to plan the media again by.
    request: CastRequest,
    stop: Arc<AtomicBool>,
    /// What stops each MPEG-TS stream made, oldest first.
    streams: Mutex<Vec<Arc<AtomicBool>>>,
    subtitles: Mutex<Option<Arc<Subtitles>>>,
}

/// A cast's subtitles, served beside its media.
struct Subtitles {
    name: String,
    language: Option<String>,
    reading: Arc<Reading>,
    /// What stops reading them: set as others take their place, or the
    /// cast closes.
    stop: Arc<AtomicBool>,
    /// The cues last delayed, delayed again only once others are read.
    delayed: Mutex<Option<Delayed>>,
}

/// Cues delayed, and what from.
struct Delayed {
    /// The cues they were delayed from, held weakly: while they're read,
    /// more are added to them in place where nothing else holds them.
    from: Weak<Vec<Cue>>,
    by: f64,
    cues: Arc<Vec<Cue>>,
}

impl Subtitles {
    /// `cues` delayed `delay` seconds: as they were last, if they're the
    /// cues delayed then, by as much.
    fn delayed(&self, cues: Arc<Vec<Cue>>, delay: f64) -> Arc<Vec<Cue>> {
        if delay == 0.0 {
            return cues;
        }
        let mut kept = lock(&self.delayed);
        if let Some(kept) = &*kept
            && std::ptr::eq(kept.from.as_ptr(), Arc::as_ptr(&cues))
            && kept.by == delay
        {
            return Arc::clone(&kept.cues);
        }
        let delayed = Arc::new(subtitles::delayed(&cues, delay));
        *kept = Some(Delayed {
            from: Arc::downgrade(&cues),
            by: delay,
            cues: Arc::clone(&delayed),
        });
        delayed
    }
}

impl CastState {
    /// `http://host:port/token/`.
    fn base(&self) -> String {
        let port = self.port.load(Ordering::Relaxed);
        let at = SocketAddr::new(self.host, port);
        format!("http://{at}/{}/", self.token)
    }

    /// Whether the device gets anything from the server: all but media it
    /// fetches itself, and subtitles beside that.
    fn served(&self) -> bool {
        !matches!(self.output, Output::Direct) || self.has_subtitles()
    }

    fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
        for stream in lock(&self.streams).iter() {
            stream.store(true, Ordering::Relaxed);
        }
        if let Some(subtitles) = &*lock(&self.subtitles) {
            subtitles.stop.store(true, Ordering::Relaxed);
        }
        match &self.output {
            Output::Vod(vod) => vod.close(),
            Output::Live(live) => live.close(),
            _ => {}
        }
    }

    fn mime(&self) -> &'static str {
        let info = &self.media.info;
        let has_video = self.media.plan.video.is_some();
        match self.output {
            Output::Direct | Output::File(_) => info.container.mime(has_video),
            Output::Vod(_) | Output::Live(_) => HLS_MIME,
            Output::Stream => "video/mp2t",
            Output::Sound(container) => container.mime(false),
        }
    }

    /// DLNA's content features: whether it can be fetched by bytes or by
    /// time, and whether it is made as it is sent.
    fn features(&self) -> String {
        match self.output {
            Output::File(_) => format!("DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS={DLNA_FLAGS}"),
            Output::Stream | Output::Sound(_) => {
                format!("DLNA.ORG_OP=10;DLNA.ORG_CI=1;DLNA.ORG_FLAGS={DLNA_FLAGS}")
            }
            _ => "*".into(),
        }
    }

    fn has_subtitles(&self) -> bool {
        lock(&self.subtitles).is_some()
    }

    fn set_subtitles(&self, source: Option<SubtitleSource>) {
        let mut slot = lock(&self.subtitles);
        if let Some(replaced) = slot.take() {
            replaced.stop.store(true, Ordering::Relaxed);
        }
        // Bitmap subtitles have no text to serve; the video has them, if
        // anything, and has text the plan draws into it.
        let bitmaps = |source: &SubtitleSource| match source {
            SubtitleSource::Track(index) => matches!(
                self.media.info.stream(*index).map(|stream| &stream.kind),
                Some(StreamKind::Subtitle { text: false, .. })
            ),
            SubtitleSource::File { .. } | SubtitleSource::Captions(..) => false,
            SubtitleSource::Bitmaps { .. } | SubtitleSource::Forced(_) => true,
        };
        let drawn = |source: &SubtitleSource| self.media.plan.subtitles.as_ref() == Some(source);
        let Some(source) = source.filter(|source| !bitmaps(source) && !drawn(source)) else {
            *slot = None;
            return;
        };
        let (name, language) = match &source {
            SubtitleSource::Track(index) | SubtitleSource::Forced(index) => {
                let stream = self.media.info.stream(*index);
                (
                    stream
                        .and_then(|stream| stream.title.clone())
                        .unwrap_or_else(|| "Subtitles".into()),
                    stream.and_then(|stream| stream.language.clone()),
                )
            }
            SubtitleSource::Captions(..) => ("Closed captions".into(), None),
            SubtitleSource::File { path, .. } | SubtitleSource::Bitmaps { path, .. } => (
                path.file_stem().map_or_else(
                    || "Subtitles".into(),
                    |stem| stem.to_string_lossy().into_owned(),
                ),
                None,
            ),
        };
        // Read under the lock: a `close` that's taken it has set this.
        let stop = Arc::new(AtomicBool::new(self.stop.load(Ordering::Relaxed)));
        let reading = Reading::start(source, self.media.source.clone(), Arc::clone(&stop), false);
        *slot = Some(Arc::new(Subtitles {
            name,
            language,
            reading,
            stop,
            delayed: Mutex::default(),
        }));
    }

    fn respond(&self, name: &str, request: &Request) -> Response {
        if let Some(response) = self.respond_subtitles(name) {
            return response;
        }
        match &self.output {
            Output::File(path) if name == self.file_name => {
                match File::open(path).and_then(|file| file.metadata()) {
                    Ok(metadata) => {
                        let body = Body::File {
                            path: path.clone(),
                            len: metadata.len(),
                        };
                        let response = Response::new(200, body).with("Content-Type", self.mime());
                        self.media_response(response, request)
                    }
                    Err(err) => {
                        log::warn!("can't serve {}: {err}", path.display());
                        Response::status(404)
                    }
                }
            }
            Output::Vod(vod) => self.respond_vod(vod, name, request.method == http::Method::Head),
            Output::Live(live) => {
                self.respond_live(live, name, request.method == http::Method::Head)
            }
            Output::Stream if name == "stream.ts" => self.respond_stream(request),
            Output::Sound(container) if name == sound_name(*container) => {
                self.respond_stream(request)
            }
            _ => Response::status(404),
        }
    }

    /// The headers DLNA TVs look for on media.
    fn media_response(&self, response: Response, request: &Request) -> Response {
        let mut response = response
            .with(
                "transferMode.dlna.org",
                request
                    .header("transferMode.dlna.org")
                    .unwrap_or("Streaming"),
            )
            .with("contentFeatures.dlna.org", self.features());
        // Samsung TVs ask for subtitles this way.
        if request.header("getcaptionInfo.sec").is_some() && self.has_subtitles() {
            response = response.with("CaptionInfo.sec", format!("{}subs.srt", self.base()));
        }
        response
    }

    fn master(&self) -> Response {
        let subtitles = match &self.output {
            Output::Vod(_) if self.hls_subtitles => {
                lock(&self.subtitles)
                    .as_ref()
                    .map(|subtitles| SubtitlesRendition {
                        language: subtitles.language.clone(),
                        name: subtitles.name.clone(),
                    })
            }
            _ => None,
        };
        Response::text(
            HLS_MIME,
            playlist::master(&self.variant, subtitles.as_ref()),
        )
    }

    /// What `name` of a cast in segments is; of a segment asked after,
    /// as `head` says a HEAD does, what's made of it, which a GET makes.
    fn respond_vod(&self, vod: &Arc<Vod>, name: &str, head: bool) -> Response {
        let kind = self.media.kind;
        match name {
            "master.m3u8" => self.master(),
            "video.m3u8" => listing(vod.playlist()),
            "init.mp4" if kind == Segments::Fmp4 && head => made(vod.made_init(), "video/mp4"),
            "init.mp4" if kind == Segments::Fmp4 => answer(vod.init(), "video/mp4"),
            _ => match segment_number(name, kind) {
                Some(segment) if segment < vod.cuts().listed() && head => {
                    made(vod.made(segment), segment_mime(kind))
                }
                Some(segment) if segment < vod.cuts().listed() => {
                    answer(vod.segment(segment), segment_mime(kind))
                }
                _ => Response::status(404),
            },
        }
    }

    /// What `name` of a live cast is, as `respond_vod` has it.
    fn respond_live(&self, live: &Arc<Live>, name: &str, head: bool) -> Response {
        let kind = self.media.kind;
        match name {
            "master.m3u8" => self.master(),
            "video.m3u8" => match live.window() {
                Ok(window) => {
                    let listed = playlist::live(&window, kind, self.media.segment);
                    Response::text(HLS_MIME, listed)
                }
                .with("Cache-Control", "no-cache"),
                Err(err) => failure(&err),
            },
            "init.mp4" if kind == Segments::Fmp4 && head => made(live.made_init(), "video/mp4"),
            "init.mp4" if kind == Segments::Fmp4 => answer(live.init(), "video/mp4"),
            _ => match segment_number(name, kind) {
                Some(sequence) if head => made(live.made(sequence), segment_mime(kind)),
                Some(sequence) => answer(live.segment(sequence), segment_mime(kind)),
                None => Response::status(404),
            },
        }
    }

    /// What stops a stream about to be made: the cast closing, or
    /// `MOST_STREAMS` newer ones. A stream that's ended has let go of it.
    fn new_stream(&self) -> Arc<AtomicBool> {
        let mut streams = lock(&self.streams);
        // Read under the lock: a `close` that's taken it has set this.
        let stop = Arc::new(AtomicBool::new(self.stop.load(Ordering::Relaxed)));
        streams.retain(|stream| Arc::strong_count(stream) > 1);
        if streams.len() >= MOST_STREAMS {
            streams.remove(0).store(true, Ordering::Relaxed);
        }
        streams.push(Arc::clone(&stop));
        stop
    }

    fn respond_stream(&self, request: &Request) -> Response {
        let duration = self.media.info.duration;
        let seek = request
            .header("TimeSeekRange.dlna.org")
            .and_then(npt_start)
            .map(|start| (start, true))
            .or_else(|| {
                request
                    .param("start")
                    .and_then(|start| start.parse::<f64>().ok())
                    .filter(|start| start.is_finite())
                    .map(|start| (start, false))
            });
        let start = seek.map_or(0.0, |(start, _)| start.max(0.0));
        let body = if request.method == http::Method::Head {
            Body::Stream(sync_channel(0).1)
        } else {
            Body::Stream(job::stream(
                Arc::clone(&self.media),
                self.media.info.start + start,
                self.new_stream(),
            ))
        };
        let mut response = Response::new(200, body).with("Content-Type", self.mime());
        if let Some((_, true)) = seek {
            response = response.with(
                "TimeSeekRange.dlna.org",
                match duration {
                    Some(duration) => format!("npt={start:.3}-{duration:.3}/{duration:.3}"),
                    None => format!("npt={start:.3}-"),
                },
            );
        }
        self.media_response(response, request)
    }

    /// Subtitles, by any of their names.
    fn respond_subtitles(&self, name: &str) -> Option<Response> {
        let is_segment = name
            .strip_prefix('s')
            .and_then(|rest| rest.strip_suffix(".vtt"))
            .and_then(|number| number.parse::<usize>().ok());
        if !matches!(name, "subs.vtt" | "subs.srt" | "subs.m3u8") && is_segment.is_none() {
            return None;
        }
        let Some(subtitles) = lock(&self.subtitles).clone() else {
            return Some(Response::status(404));
        };
        let vod = match &self.output {
            Output::Vod(vod) => Some(vod),
            _ => None,
        };
        if name == "subs.m3u8" {
            return Some(match vod {
                Some(vod) => listing(vod.subtitles_playlist()),
                None => Response::status(404),
            });
        }
        let delay = self.media.subtitle_delay;
        let delayed = |cues: Result<Arc<Vec<Cue>>, String>| match cues {
            Ok(cues) => Ok(subtitles.delayed(cues, delay)),
            Err(err) => {
                log::warn!("can't serve subtitles: {err}");
                Err(Response::status(500))
            }
        };
        const VTT: &str = "text/vtt; charset=utf-8";
        let answer = match (name, is_segment, vod) {
            ("subs.vtt", _, _) => delayed(subtitles.reading.cues())
                .map(|cues| Response::text(VTT, subtitles::webvtt(&cues, None, None))),
            ("subs.srt", _, _) => delayed(subtitles.reading.cues()).map(|cues| {
                Response::text("application/x-subrip; charset=utf-8", subtitles::srt(&cues))
            }),
            (_, Some(segment), Some(vod)) => match vod.cuts().span(segment) {
                Some((from, to)) => {
                    let start = self.media.info.start;
                    let range = (from - start, to - start);
                    let mpegts = ((OFFSET + start) * 90_000.0).round() as u64;
                    // Once read past its end.
                    let read = subtitles.reading.read_past(range.1 - delay);
                    delayed(read.map(|read| read.cues)).map(|cues| {
                        Response::text(VTT, subtitles::webvtt(&cues, Some(range), Some(mpegts)))
                    })
                }
                None => Ok(Response::status(404)),
            },
            _ => Ok(Response::status(404)),
        };
        Some(answer.unwrap_or_else(|failed| failed))
    }
}

impl Shared {
    /// Whether `peer` is the device of a cast.
    fn serves(&self, peer: IpAddr) -> bool {
        lock(&self.casts).values().any(|state| state.device == peer)
    }

    fn handle(&self, request: &Request) -> Response {
        let path = request.path.trim_start_matches('/');
        let Some((token, name)) = path.split_once('/') else {
            return Response::status(404);
        };
        let Some(state) = lock(&self.casts).get(token).cloned() else {
            return Response::status(404);
        };
        // Its URL may be seen on the network, but only its device gets it.
        if let Some(peer) = request.peer.filter(|peer| *peer != state.device) {
            log::warn!("{peer} asked for a cast to {}", state.device);
            return Response::status(404);
        }
        log::debug!("{:?} {name}", request.method);
        state.respond(name, request)
    }
}

/// A playlist, and whether it's its last: one that may yet grow is asked
/// for again each time.
fn listing((playlist, last): (Arc<Vec<u8>>, bool)) -> Response {
    let response = Response::bytes(HLS_MIME, playlist);
    if last {
        response
    } else {
        response.with("Cache-Control", "no-cache")
    }
}

fn answer(result: Result<Arc<Vec<u8>>, Error>, mime: &str) -> Response {
    match result {
        Ok(bytes) => Response::bytes(mime, bytes),
        Err(err) => failure(&err),
    }
}

/// What a HEAD of a segment is answered with: as a GET is, if it's made;
/// else of no length known, as making it is what a GET does.
fn made(made: Option<Arc<Vec<u8>>>, mime: &str) -> Response {
    made.map_or_else(
        || Response::unmade(mime),
        |bytes| Response::bytes(mime, bytes),
    )
}

fn failure(err: &Error) -> Response {
    log::warn!("can't serve a segment: {err}");
    Response::status(500)
}

fn segment_mime(kind: Segments) -> &'static str {
    match kind {
        Segments::Fmp4 => "video/mp4",
        Segments::Ts => "video/mp2t",
    }
}

/// The number of a segment's name, `12.ts` or `12.m4s`.
fn segment_number(name: &str, kind: Segments) -> Option<usize> {
    name.strip_suffix(playlist::extension(kind))?
        .strip_suffix('.')?
        .parse()
        .ok()
}

/// Where a DLNA time seek starts: `npt=12.5-`, `npt=0:01:02.5-30`.
fn npt_start(header: &str) -> Option<f64> {
    let spec = header.trim().strip_prefix("npt=")?;
    let start = spec.split('-').next()?.trim();
    if start.is_empty() {
        return Some(0.0);
    }
    let mut seconds = 0.0;
    for part in start.split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    seconds.is_finite().then_some(seconds)
}

/// A listener at `address`. At IPv6's unspecified address it's IPv4's
/// too, or where this computer has no IPv6, IPv4's alone.
fn listen(address: SocketAddr) -> io::Result<TcpListener> {
    if address.ip() != IpAddr::V6(Ipv6Addr::UNSPECIFIED) {
        return TcpListener::bind(address);
    }
    let both = || -> io::Result<TcpListener> {
        let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
        socket.set_only_v6(false)?;
        // As the standard library's own listeners are.
        #[cfg(unix)]
        socket.set_reuse_address(true)?;
        socket.bind(&address.into())?;
        socket.listen(128)?;
        Ok(socket.into())
    };
    both().or_else(|err| {
        log::info!("serving over IPv4 alone: {err}");
        TcpListener::bind((Ipv4Addr::UNSPECIFIED, address.port()))
    })
}

/// The address the device reaches this computer at: the one a packet to
/// it goes out from, without the zone it's in, which is this computer's
/// own.
fn local_address(device: SocketAddr, listening: SocketAddr) -> Result<IpAddr, Error> {
    if device.is_ipv6() && listening.is_ipv4() {
        return Err(Error::Unsupported(
            "the device has an IPv6 address, and media is served over IPv4".into(),
        ));
    }
    if device.ip().is_loopback() {
        return Ok(device.ip());
    }
    let any = match device {
        SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        SocketAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    let socket = UdpSocket::bind(SocketAddr::new(any, 0))?;
    // Connecting a UDP socket sends nothing; it only picks the route, which
    // for a link-local address is its zone's.
    let mut to = device;
    to.set_port(9);
    socket.connect(to)?;
    Ok(socket.local_addr()?.ip())
}

/// 16 random bytes, in hex.
fn token() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn file_name(source: &Source) -> String {
    match source {
        Source::File(path) => match Path::new(path).extension() {
            Some(extension) => format!("media.{}", extension.to_string_lossy().to_lowercase()),
            None => "media".into(),
        },
        Source::Stream { .. } => "media".into(),
    }
}

/// Packets read for the first keyframe's parameter sets, at the most.
const READ_FOR_PARAMETER_SETS: usize = 1000;

/// The text subtitles `plan` draws into the video, read from now, as
/// `request` has them drawn, till `stop`.
fn drawn_text(
    info: &MediaInfo,
    plan: &Plan,
    request: &CastRequest,
    stop: &Arc<AtomicBool>,
) -> Option<DrawnText> {
    let (source, drawing) = plan.subtitles.as_ref().zip(request.text.as_ref())?;
    plan::is_text(info, source).then(|| DrawnText {
        reading: Reading::start(
            source.clone(),
            request.source.clone(),
            Arc::clone(stop),
            true,
        ),
        drawing: drawing.clone(),
    })
}

/// The copied HEVC video's record with the parameter sets its first
/// keyframe carries, where its own lacks them and it goes in fragmented
/// MP4, whose `hvc1` and `dvh1` say the record has them. Read from the
/// start, up to that keyframe.
fn completed_hvcc(input: &mut Input, plan: &Plan) -> Option<Vec<u8>> {
    let Some(VideoPlan::Copy { stream, .. }) = plan.video else {
        return None;
    };
    let parameters = input.stream(stream)?.parameters();
    let record = ffmpeg_safe::extradata(&parameters).to_vec();
    if plan.format() != Format::Fmp4
        || parameters.id() != ffmpeg::codec::Id::HEVC
        || !hvcc::lacks_parameter_sets(&record)
    {
        return None;
    }
    drop(parameters);
    let _ = input.seek(0, ..);
    let mut packet = ffmpeg::Packet::empty();
    for _ in 0..READ_FOR_PARAMETER_SETS {
        packet.read(input).ok()?;
        if packet.stream() == stream && packet.is_key() {
            return hvcc::completed(&record, packet.data()?);
        }
    }
    None
}

/// A copied video's codec as the master playlist names it, and what it
/// names beside it: Dolby Vision kept is named as its own codec, or beside
/// its base layer's where that shows without it. None where it can't be.
fn copied_video(
    parameters: &ffmpeg::codec::Parameters,
    dolby_vision: bool,
) -> Option<(String, Option<String>)> {
    let kept = dolby_vision
        .then(|| playlist::dolby_vision(parameters))
        .flatten();
    match (playlist::video_codec(parameters), kept) {
        (_, Some((name, None))) => Some((name, None)),
        (Some(codec), Some((name, Some(brand)))) => Some((codec, Some(format!("{name}/{brand}")))),
        (codec, None) => codec.map(|codec| (codec, None)),
        (None, Some(_)) => None,
    }
}

/// What an encoded video's codec name is found by: its encoder, codec,
/// size, depth, bit rate and frame rate.
type Encoding = (
    &'static str,
    VideoCodec,
    (u32, u32),
    bool,
    u64,
    Option<(i32, i32)>,
);

/// The most encoded codecs' names kept, of every size and rate cast,
/// forgotten all at once past it.
const MOST_NAMED: usize = 64;

/// The encoded codecs' names found so far.
fn named_codecs() -> &'static Mutex<HashMap<Encoding, String>> {
    static NAMED: OnceLock<Mutex<HashMap<Encoding, String>>> = OnceLock::new();
    NAMED.get_or_init(Mutex::default)
}

/// What `key` is named, as `names` has it, or as `name` names it, and
/// kept, if it does: looked for without `names` held, which it's kept in
/// no more than `MOST_NAMED` of.
fn named<K: std::hash::Hash + Eq>(
    names: &Mutex<HashMap<K, String>>,
    key: K,
    name: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if let Some(named) = lock(names).get(&key) {
        return Some(named.clone());
    }
    let named = name()?;
    let mut names = lock(names);
    if names.len() >= MOST_NAMED {
        names.clear();
    }
    names.insert(key, named.clone());
    Some(named)
}

/// An encoded video's codec as the master playlist names it: as the
/// encoder's parameter sets name its profile and level, an encoder opened
/// to find them once for what it's encoded as, as each takes a session of
/// the hardware.
fn encoded_video(plan: &VideoPlan, frame_rate: Option<f64>) -> Option<String> {
    let VideoPlan::Encode {
        to,
        encoder,
        width,
        height,
        ten_bit,
        bit_rate,
        ..
    } = plan
    else {
        return None;
    };
    let settings = VideoSettings {
        encoder,
        codec: *to,
        width: *width,
        height: *height,
        ten_bit: *ten_bit,
        bit_rate: *bit_rate,
        time_base: ffmpeg::Rational::new(1, 90_000),
        frame_rate: frame_rate
            .map(|rate| ffmpeg::Rational::new((rate * 1000.0).round() as i32, 1000)),
        colors: (*ten_bit).then(Colors::default),
        reshapes: false,
        global_header: true,
    };
    let rate = settings
        .frame_rate
        .map(|rate| (rate.numerator(), rate.denominator()));
    let key = (*encoder, *to, (*width, *height), *ten_bit, *bit_rate, rate);
    named(named_codecs(), key, || {
        VideoEncoder::open(&settings)
            .ok()
            .and_then(|encoder| playlist::video_codec(&encoder.parameters()))
    })
}

/// What the master playlist says: bandwidth, codecs, size and rate.
fn variant(input: &Input, info: &MediaInfo, plan: &Plan) -> Variant {
    let mut codecs = Vec::new();
    let mut known = true;
    let mut copied = false;
    let mut encoded = 0;
    let mut supplemental = None;
    let mut resolution = None;
    let mut frame_rate = None;
    match &plan.video {
        Some(VideoPlan::Copy {
            stream,
            dolby_vision,
            ..
        }) => {
            copied = true;
            match input
                .stream(*stream)
                .and_then(|s| copied_video(&s.parameters(), *dolby_vision))
            {
                Some((codec, beside)) => {
                    codecs.push(codec);
                    supplemental = beside;
                }
                None => known = false,
            }
            if let Some(video) = info.video(*stream) {
                resolution = Some((video.width, video.height));
                frame_rate = video.frame_rate;
            }
        }
        Some(
            video @ VideoPlan::Encode {
                stream,
                width,
                height,
                bit_rate,
                ..
            },
        ) => {
            encoded += bit_rate * 2;
            resolution = Some((*width, *height));
            frame_rate = info.video(*stream).and_then(|video| video.frame_rate);
            match encoded_video(video, frame_rate) {
                Some(codec) => codecs.push(codec),
                None => known = false,
            }
        }
        None => {}
    }
    match &plan.audio {
        Some(AudioPlan::Copy { stream, .. }) => {
            copied = true;
            match input
                .stream(*stream)
                .and_then(|s| playlist::audio_codec(&s.parameters()))
            {
                Some(codec) => codecs.push(codec),
                None => known = false,
            }
        }
        Some(AudioPlan::Encode { to, bit_rate, .. }) => {
            encoded += bit_rate;
            codecs.push(
                match to {
                    AudioCodec::Ac3 => "ac-3",
                    AudioCodec::Eac3 => "ec-3",
                    _ => "mp4a.40.2",
                }
                .into(),
            );
        }
        None => {}
    }
    let copied = if copied {
        info.bit_rate.unwrap_or(8_000_000)
    } else {
        0
    };
    Variant {
        bandwidth: (copied + encoded) * 11 / 10,
        codecs: (known && !codecs.is_empty()).then(|| codecs.join(",")),
        supplemental,
        resolution,
        frame_rate,
        hdr: plan.shown_hdr(info),
    }
}

#[cfg(test)]
#[path = "tests/server.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/server_samples.rs"]
mod samples;
