//! The HTTP server, and the casts that it serves.
//!
//! Each cast has URLs with a random token, so a device can reach only the
//! media that it was told to play. The server answers only the device of a
//! cast. It listens only while a cast has a URL of the server. Media for a
//! complete media player goes over TLS only, see [`Profile::player()`].

use std::fs::File;
use std::io::{self, Read};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ::hdr::ToneMapping;
use ::subtitles::SubtitleStyle;
use decoders::pool::Pool;
use effects::Effects;
use filters::Filters;

use crate::adjust::Adjustments;
use crate::encode::Encoders;
use crate::http::{self, Body, Request, Response};
use crate::job::{self, Live, Media, Vod};
use crate::listening::{Kept, Places, Told, listen, local_address};
use crate::media::{MediaInfo, Opened, Opener, Source, StreamKind, open};
use crate::mux::OFFSET;
use crate::plan::{self, Delivery, Pick, Plan, VideoPlan};
use crate::playlist::{self, SubtitlesRendition, Variant};
use crate::profile::{Container, HLS_MIME, Profile, Segments};
use crate::relay::Relay;
use crate::served::{Served, Serving, Table};
use crate::subtitles::{self, Reading, SubtitleSource, Timing};
use crate::text::{DrawnText, TextDrawing};
use crate::wav::Wav;
use crate::{Error, hvcc, segments};

/// How long segments are, about, in seconds.
const SEGMENT: f64 = 6.0;
/// The DLNA flags for media: streamed, in the background, and allowed to
/// stall, by DLNA 1.5.
const DLNA_FLAGS: &str = "01700000000000000000000000000000";

/// The media to cast, the device that plays it, and the options.
#[derive(Clone, Debug)]
pub struct CastRequest {
    /// The source of the media.
    pub source: Source,
    /// The capabilities of the device.
    pub profile: Profile,
    /// The video stream to send.
    pub video: Pick,
    /// The audio stream to send.
    pub audio: Pick,
    /// The subtitles to show, or `None` for no subtitles.
    pub subtitles: Option<SubtitleSource>,
    /// The delay of the sound after the picture, in seconds.
    ///
    /// A negative value plays the sound before the picture. The server cannot
    /// delay the sound of media that it sends as it is.
    pub audio_delay: f64,
    /// The sound effects.
    ///
    /// The server re-encodes the sound to apply them. If it cannot, it sends
    /// the sound without them. The dialogue boost does nothing in sound
    /// without a center channel. Pauses always play as long as they are.
    pub effects: Effects,
    /// The loudness of the sound in LUFS, or `None` if it is not known.
    ///
    /// The effect "same loudness" does nothing without it.
    pub loudness: Option<f32>,
    /// The delay of the subtitles in seconds.
    ///
    /// A negative value shows the subtitles earlier. The server first
    /// multiplies their times by [`subtitle_speed`](Self::subtitle_speed), and
    /// then adds this delay.
    pub subtitle_delay: f64,
    /// The factor for the times of the subtitles, where 1 changes nothing.
    ///
    /// Use another factor for subtitles that were made for a video with
    /// another frame rate.
    pub subtitle_speed: f64,
    /// The changes to the picture, or `None` for no changes.
    ///
    /// The server re-encodes the video to make the changes. If it cannot, it
    /// sends the video without them.
    pub adjustments: Option<Adjustments>,
    /// The tone mapping for HDR video that the server converts to SDR.
    ///
    /// If [`ToneMapping::own`] is `true`, the server uses the brightness
    /// curves from the metadata of the video. The curves of Dolby Vision come
    /// first, then those of HDR10+. Without them, it uses
    /// [`ToneMapping::curve`].
    pub tone: ToneMapping,
    /// The filters for the frames of video that the server re-encodes.
    ///
    /// The server applies them before all other changes, and it deinterlaces
    /// only interlaced video. Filters alone never cause re-encoding.
    pub filters: Filters,
    /// The way in which the server draws text subtitles into the video.
    ///
    /// `None` sends text subtitles only beside the media.
    pub text: Option<TextDrawing>,
    /// The pool that supplies the video decoders for re-encoding.
    ///
    /// The decoders use the GPU if it can decode the video. Give the pool of a
    /// video player here to share its decoders. With `None`, the server makes
    /// a pool that keeps no decoders each time it needs one.
    pub decoders: Option<Arc<Pool>>,
    /// The hardware encoders for re-encoding.
    ///
    /// Give the same value to all casts and clips of an app. See [`Encoders`].
    pub encoders: Arc<Encoders>,
}

impl CastRequest {
    /// Creates a request for the default video and sound of a source.
    ///
    /// The request has no subtitles, no delays and no changes to the picture.
    /// To change an option, set its field.
    pub fn new(source: Source, profile: Profile) -> Self {
        Self {
            source,
            profile,
            video: Pick::Best,
            audio: Pick::Best,
            subtitles: None,
            audio_delay: 0.0,
            effects: Effects::default(),
            loudness: None,
            subtitle_delay: 0.0,
            subtitle_speed: 1.0,
            adjustments: None,
            tone: ToneMapping::default(),
            filters: Filters::default(),
            text: None,
            decoders: None,
            encoders: Arc::default(),
        }
    }
}

/// An HTTP server that sends media to devices.
///
/// The app holds the table of the casts, see [`Served`]. If you drop the
/// server, it stops its casts, and removes them from the table.
pub struct Server {
    table: Table,
    /// How long segments are, about, in seconds.
    segment: f64,
    /// Where it listens: at an unspecified address, at each of this
    /// computer's a cast's device reaches it at, of that IP version; else
    /// at this one alone.
    address: SocketAddr,
    /// Where it listens, while a cast there has a URL of the server's:
    /// media it sends, or subtitles beside media the device fetches itself.
    places: Places,
    /// What opens each cast's source.
    openers: Box<dyn Fn() -> Opener + Send + Sync>,
}

impl Server {
    /// Creates a server that listens at an address when a cast needs it.
    ///
    /// This function does not open the port. If the address is unspecified
    /// (`0.0.0.0` or `[::]`), the server listens only at the local addresses
    /// that its devices can reach. `[::]` also serves devices with an IPv4
    /// address. If the port is 0, the system selects a free port each time
    /// that the server starts to listen.
    ///
    /// The server calls `reach` each time that it needs the table of the casts,
    /// also from the threads that answer devices. `reach` must call the
    /// function that it gets with the table, and hold the lock of the table
    /// only for that call. If `reach` does not call the function, the server
    /// has no casts. More than one server can use the same table.
    pub fn on(
        address: SocketAddr,
        reach: impl Fn(&mut dyn FnMut(&mut Served)) + Send + Sync + 'static,
    ) -> Self {
        Self::segmented(address, SEGMENT, Table::new(reach))
    }

    /// With segments about `segment` seconds long, its casts in `table`.
    pub(crate) fn segmented(address: SocketAddr, segment: f64, table: Table) -> Self {
        Self {
            table,
            segment,
            address,
            places: Places::default(),
            openers: Box::new(Opener::default),
        }
    }

    /// Sets the function that supplies an [`Opener`] for each cast.
    ///
    /// The server calls `openers` once for each cast. Without this call,
    /// FFmpeg opens the sources.
    #[must_use]
    pub fn with_openers(mut self, openers: impl Fn() -> Opener + Send + Sync + 'static) -> Self {
        self.openers = Box::new(openers);
        self
    }

    /// Returns the addresses at which the server listens now, with their real
    /// ports.
    pub fn listening(&self) -> Vec<SocketAddr> {
        self.places.listening()
    }

    /// Where a cast to `device` is listened for, and the address its URLs
    /// have: the server's own, or at an unspecified one where the device
    /// reaches this computer.
    fn place(&self, device: SocketAddr) -> Result<(SocketAddr, IpAddr), Error> {
        let mut reached = local_address(device, self.address)?;
        if !self.address.ip().is_unspecified() {
            // Alone listened at, though the device may be reached from
            // another of this computer's.
            return Ok((self.address, self.address.ip()));
        }
        reached.set_port(self.address.port());
        Ok((reached, reached.ip()))
    }

    /// Start listening at `at`, unless it's listened at, for a cast there
    /// that tells its device `told` to have a URL of it.
    fn listen(&mut self, at: SocketAddr, told: &Arc<Told>) -> Result<(), Error> {
        let table = &self.table;
        self.places.listen(at, told, |at| {
            let answering = Answering {
                table: table.clone(),
                told: Arc::clone(told),
            };
            let admitting = answering.clone();
            let handler: http::Handler =
                Arc::new(move |request: &Request| answering.handle(request));
            listen(at, Arc::clone(told), handler, move |peer| {
                admitting.serves(peer)
            })
        })
    }

    /// Stop listening where no cast has a URL of the server's; till then,
    /// close the connections from devices no cast there is for.
    fn settle(&mut self) {
        let places = &self.places;
        // Not held as listening stops: what's listening asks for the table.
        let casts: Vec<Kept> = (self.table)
            .with(|served| {
                (served.casts.values())
                    .filter(|serving| places.has(&serving.state.told))
                    .map(|serving| Kept {
                        at: serving.state.at,
                        served: serving.served(),
                        device: serving.state.device,
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.places.settle(&casts);
    }

    /// Starts a cast to the device at an address, and returns a handle to it.
    ///
    /// The server opens the source and reads information from it, so this call
    /// blocks. Only the IP address of `device` counts, not its port. For a
    /// link-local IPv6 address, set the scope ID too.
    ///
    /// This function does not contact the device. Tell it to play
    /// [`Cast::url`]. The cast continues until you call
    /// [`remove`](Self::remove).
    ///
    /// # Errors
    ///
    /// Returns an error in these cases:
    ///
    /// - The server cannot open or read the source.
    /// - The device cannot play the media in any form that the server can
    ///   make.
    /// - The video needs a hardware encoder that this computer does not have.
    /// - The server cannot reach the device or listen for it.
    pub fn add(&mut self, request: CastRequest, device: SocketAddr) -> Result<Cast, Error> {
        self.add_cancellable(request, device, &Arc::new(AtomicBool::new(false)))
    }

    /// Starts a cast like [`add`](Self::add), and stops early if `cancel`
    /// becomes `true`.
    ///
    /// Set `cancel` from another thread if the source is slow to read.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`add`](Self::add). If `cancel` is `true`,
    /// the error is [`Error::Source`].
    pub fn add_cancellable(
        &mut self,
        request: CastRequest,
        device: SocketAddr,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Cast, Error> {
        crate::init();
        let stop = Arc::new(AtomicBool::new(false));
        let opener = (self.openers)();
        let (mut opened, info) = open(&opener, &request.source, cancel)?;
        let mut plan = plan::plan(&info, &request)?;
        let live = request.source.is_live() || info.duration.is_none();
        let segment = self.segment;
        let hls = matches!(plan.delivery, Delivery::Hls(_)) && !live;
        let read = (&request, &opener);
        let cuts = hls.then(|| cut(&mut opened, &info, &mut plan, read, segment, cancel));
        let input = &mut opened.input;
        let versions = versions(&info, &request, &plan, cuts.is_some());
        let variants = std::iter::once(&plan)
            .chain(&versions)
            .map(|plan| playlist::variant(input, &info, plan, &request.encoders))
            .collect();
        let hvcc = hvcc::of_copied(input, &plan);
        drop(opened);
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Source(format!(
                "casting {} was called off",
                request.source.location()
            )));
        }
        let relay = relay(&request.source, plan.delivery, cancel)?;
        let text = drawn_text(&info, &plan, &request, &opener, &stop);
        let subtitle_style = subtitle_style(&request);
        let media_of = |info: MediaInfo, plan: Plan, hvcc: Option<Vec<u8>>| {
            Arc::new(Media {
                source: request.source.clone(),
                opener: opener.clone(),
                kind: plan.segments(),
                info,
                plan,
                segment,
                subtitle_delay: request.subtitle_delay,
                subtitle_speed: request.subtitle_speed,
                hvcc,
                text: text.clone(),
                subtitle_style: subtitle_style.clone(),
                decoders: request.decoders.clone(),
            })
        };
        // Versions re-encode the video, which has no record to add.
        let versions: Vec<Arc<Media>> = (versions.into_iter())
            .map(|version| media_of(info.clone(), version, None))
            .collect();
        let media = media_of(info, plan, hvcc);
        let output = output(&media, versions, cuts, relay);
        // What's read for it stops, should it not be served after all.
        let given_up = |err: Error| {
            stop.store(true, Ordering::Relaxed);
            err
        };
        let token = token().map_err(|err| given_up(err.into()))?;
        let (at, host) = self.place(device).map_err(given_up)?;
        // Its URLs have the port listened on there.
        let told = self.places.told(at);
        let secure = request.profile.is_player;
        if secure && let Err(err) = told.certify(host) {
            self.settle();
            return Err(given_up(err));
        }
        let fetched = matches!(output, Output::Direct) && request.subtitles.is_none();
        if !fetched && let Err(err) = self.listen(at, &told) {
            // Not listening for it after all.
            self.settle();
            return Err(given_up(err));
        }
        let state = Arc::new(CastState {
            at,
            host,
            told,
            secure,
            file_name: file_name(&media.source),
            token: token.clone(),
            device: device.ip(),
            media,
            output,
            variants,
            hls_subtitles: request.profile.hls_subtitles,
            request,
            stop: Arc::clone(&stop),
        });
        let subtitles = state.subtitles_from(state.request.subtitles.clone());
        let serving = Serving::new(state, subtitles);
        let cast = serving.cast();
        let kept = self
            .table
            .with(|served| served.casts.insert(token, serving));
        // Listened for subtitles that go into the picture after all.
        self.settle();
        match kept {
            Some(_) => Ok(cast),
            None => Err(given_up(Error::Source("nothing is cast anymore".into()))),
        }
    }

    /// Stops a cast.
    ///
    /// The server stops the jobs of the cast. It also closes the connections
    /// from its device, unless another cast goes to the same device. If no
    /// other cast needs the address of the cast, the server stops listening
    /// there. This function has no effect for a cast of another server.
    pub fn remove(&mut self, cast: &Cast) {
        let state = &cast.state;
        if self.places.has(&state.told) {
            // Closed as it's dropped here, not where the table is held.
            drop(self.table.with(|served| served.casts.remove(&state.token)));
            self.settle();
        }
    }

    /// Replaces the subtitles that the server sends beside the media of a
    /// cast.
    ///
    /// `None` removes them. The server cannot change subtitles that it draws
    /// into the video. To change those, compare [`Cast::drawn_subtitles`] with
    /// [`Plan::subtitles`]. If they are different, remove the cast and add it
    /// again.
    ///
    /// This function has no effect for a complete media player, which reads
    /// the subtitles itself, see [`Profile::player()`].
    ///
    /// `cast` then has the URLs of the new subtitles. Another handle of the
    /// same cast has those of the subtitles that it knew.
    ///
    /// # Errors
    ///
    /// Returns an error if the server cannot listen for the device. The cast
    /// then has no subtitles.
    pub fn set_subtitles(
        &mut self,
        cast: &mut Cast,
        subtitles: Option<SubtitleSource>,
    ) -> Result<(), Error> {
        let state = Arc::clone(&cast.state);
        cast.has_subtitles = false;
        if !self.places.has(&state.told) {
            return Ok(());
        }
        let subtitles = state.subtitles_from(subtitles);
        let has_subtitles = subtitles.is_some();
        let served = self.table.of(&state.token, |serving| {
            serving.set_subtitles(subtitles);
            serving.served()
        });
        let listening = match served {
            Some(true) => self.listen(state.at, &state.told),
            _ => Ok(()),
        };
        match listening {
            Ok(()) => cast.has_subtitles = has_subtitles && served.is_some(),
            Err(_) => {
                (self.table).of(&state.token, |serving| serving.set_subtitles(None));
            }
        }
        self.settle();
        listening
    }

    /// Serves a file beside the media of a cast, and returns its URL.
    ///
    /// Only the device of the cast can get the file. A VobSub `.idx` file also
    /// makes its `.sub` file available, under the same name. If you add the
    /// same path again, you get the same URL.
    ///
    /// # Errors
    ///
    /// Returns an error if the path is not a file, if the cast is not active,
    /// or if the server cannot listen for the device.
    pub fn add_beside(&mut self, cast: &Cast, path: &Path) -> Result<String, Error> {
        if !path.is_file() {
            return Err(Error::Source(format!("{} isn't a file", path.display())));
        }
        self.serve_beside(cast, Beside::File(path.to_owned()), companion(path))
    }

    /// Serves a JPEG or PNG picture beside the media of a cast, and returns
    /// its URL.
    ///
    /// Use it, for example, for cover art. Only the device of the cast can get
    /// the picture.
    ///
    /// # Errors
    ///
    /// Returns an error if the data is not a JPEG or PNG picture. Also returns
    /// an error if the cast is not active, or if the server cannot listen for
    /// the device.
    pub fn add_picture(&mut self, cast: &Cast, picture: &[u8]) -> Result<String, Error> {
        if picture_extension(picture).is_none() {
            return Err(Error::Source("the picture isn't a JPEG or a PNG".into()));
        }
        self.serve_beside(cast, Beside::Picture(Arc::new(picture.to_vec())), None)
    }

    fn serve_beside(
        &mut self,
        cast: &Cast,
        asked: Beside,
        sub: Option<PathBuf>,
    ) -> Result<String, Error> {
        let state = &cast.state;
        let name = (self.places.has(&state.told))
            .then(|| {
                let add = |serving: &mut Serving| serving.add_beside(asked, sub);
                self.table.of(&state.token, add)
            })
            .flatten();
        let Some(name) = name else {
            self.settle();
            return Err(Error::Source("the cast isn't served".into()));
        };
        let listening = self.listen(state.at, &state.told);
        if listening.is_err() {
            (self.table).of(&state.token, |serving| serving.remove_beside(&name));
        }
        self.settle();
        listening.map(|()| format!("{}{name}", state.base()))
    }
}

/// What is served as it is beside a cast's media.
#[derive(Clone, PartialEq)]
pub(crate) enum Beside {
    File(PathBuf),
    /// A JPEG or a PNG.
    Picture(Arc<Vec<u8>>),
}

/// The extension of `picture`, a JPEG or a PNG; none if it's neither.
fn picture_extension(picture: &[u8]) -> Option<&'static str> {
    if picture.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else if picture.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else {
        None
    }
}

/// The file that goes with the one at `path`, where it's there: a VobSub
/// `.idx`'s `.sub`.
fn companion(path: &Path) -> Option<PathBuf> {
    if extension_in_url(path)? != "idx" {
        return None;
    }
    (["sub", "SUB", "Sub"].into_iter())
        .map(|sub| path.with_extension(sub))
        .find(|sub| sub.is_file())
}

/// The names `asked` is served by, with `served` files beside a cast's
/// media already, and what each serves: `beside1.srt`, its extension kept,
/// as a player may go by it; `sub`, which goes with it, as `beside1.sub`.
pub(crate) fn beside_names(
    asked: Beside,
    sub: Option<PathBuf>,
    served: usize,
) -> Vec<(String, Beside)> {
    let stem = format!("beside{}", served + 1);
    let extension = match &asked {
        Beside::File(path) => extension_in_url(path),
        Beside::Picture(picture) => picture_extension(picture).map(str::to_owned),
    };
    let name = match extension {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem.clone(),
    };
    let sub = sub.map(|sub| (format!("{stem}.sub"), Beside::File(sub)));
    std::iter::once((name, asked)).chain(sub).collect()
}

/// `name` without its extension.
pub(crate) fn name_stem(name: &str) -> &str {
    name.split_once('.').map_or(name, |(stem, _)| stem)
}

/// The MIME type of a file beside media named `name`.
fn beside_mime(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some("srt") => "application/x-subrip; charset=utf-8",
        Some("vtt") => "text/vtt; charset=utf-8",
        Some("ass" | "ssa") => "text/x-ssa; charset=utf-8",
        Some("jpg") => "image/jpeg",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let places = std::mem::take(&mut self.places);
        let gone: Vec<Serving> = (self.table)
            .with(|served| {
                (served.casts)
                    .extract_if(|_, serving| places.has(&serving.state.told))
                    .map(|(_, serving)| serving)
                    .collect()
            })
            .unwrap_or_default();
        // Not where the table is held: what's listening asks for it.
        drop(places);
        drop(gone);
    }
}

/// A handle to a cast of a [`Server`].
///
/// A clone refers to the same cast. If you drop a handle, the cast continues.
/// To stop it, call [`Server::remove`].
#[derive(Clone)]
pub struct Cast {
    pub(crate) state: Arc<CastState>,
    /// Whether it has subtitles beside its media, as this handle knows.
    pub(crate) has_subtitles: bool,
}

impl std::fmt::Debug for Cast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cast").field("url", &self.url()).finish()
    }
}

impl Cast {
    /// Returns the URL that the device must play.
    ///
    /// This is the URL of the source if the device fetches the stream itself,
    /// see [`Delivery::Direct`].
    pub fn url(&self) -> String {
        let state = &self.state;
        match &state.output {
            Output::Direct => state.media.source.location(),
            Output::File(_) | Output::Relay(_) => format!("{}{}", state.base(), state.file_name),
            Output::Vod(_) | Output::Live(_) => format!("{}master.m3u8", state.base()),
            Output::Stream => format!("{}stream.ts", state.base()),
            Output::Sound(container) => format!("{}{}", state.base(), sound_name(*container)),
            Output::Wav(_) => format!("{}{WAV_NAME}", state.base()),
        }
    }

    /// Returns the certificate of the server for one of the URLs of this cast,
    /// in PEM format.
    ///
    /// A complete media player gets its media over TLS, see
    /// [`Profile::player()`]. Give it this certificate, and let it trust no
    /// other. Returns `None` for other devices, and for a URL that is not part
    /// of this cast.
    pub fn certificate_of(&self, url: &str) -> Option<&str> {
        let state = &self.state;
        let ours = state.secure && url.starts_with(&state.base());
        let certificate = state.told.certificate().filter(|_| ours)?;
        Some(certificate.pem())
    }

    /// Returns the MIME type of the media at [`url`](Self::url).
    pub fn mime(&self) -> &'static str {
        self.state.mime()
    }

    /// Returns the plan of the cast: what the server sends, and how it makes
    /// it.
    pub fn plan(&self) -> &Plan {
        &self.state.media.plan
    }

    /// Returns the information about the source.
    pub fn media(&self) -> &MediaInfo {
        &self.state.media.info
    }

    /// Returns the subtitles that a new cast of the same streams draws into
    /// its video.
    ///
    /// `subtitles` are the subtitles that you want to show. The result is
    /// `None` if the server sends them beside the media, or if there are none.
    /// If the result differs from [`Plan::subtitles`] of this cast, add the
    /// cast again to show them.
    pub fn drawn_subtitles(&self, subtitles: Option<&SubtitleSource>) -> Option<SubtitleSource> {
        let request = CastRequest {
            subtitles: subtitles.cloned(),
            ..self.state.request.clone()
        };
        self.plan_for(&request).and_then(|plan| plan.subtitles)
    }

    /// Returns the plan for a new cast of the same streams with another
    /// request.
    ///
    /// The function takes the video and audio streams from this cast, not from
    /// `request`. Compare the result with [`plan`](Self::plan) to find out if
    /// a change needs a new cast. Returns `None` if the device cannot play the
    /// media with this request.
    pub fn plan_for(&self, request: &CastRequest) -> Option<Plan> {
        let media = &self.state.media;
        let picked = |stream: Option<usize>| stream.map_or(Pick::Off, Pick::Stream);
        let request = CastRequest {
            video: picked(media.plan.video_stream()),
            audio: picked(media.plan.audio_stream()),
            ..request.clone()
        };
        plan::plan(&media.info, &request).ok()
    }

    /// Returns the request that started this cast.
    pub fn request(&self) -> &CastRequest {
        &self.state.request
    }

    /// Returns the duration of the media in seconds, or `None` if it is not
    /// known.
    pub fn duration(&self) -> Option<f64> {
        self.state.media.info.duration
    }

    /// Returns the URL of the subtitles in the WebVTT format.
    ///
    /// Returns `None` if the cast has no subtitles beside its media. An HLS
    /// playlist can also list these subtitles, see [`Profile::hls_subtitles`].
    pub fn webvtt_url(&self) -> Option<String> {
        self.has_subtitles
            .then(|| format!("{}subs.vtt", self.state.base()))
    }

    /// Returns the URL of the subtitles in the SRT format, which DLNA TVs use.
    ///
    /// Returns `None` if the cast has no subtitles beside its media.
    pub fn srt_url(&self) -> Option<String> {
        self.has_subtitles
            .then(|| format!("{}subs.srt", self.state.base()))
    }

    /// Returns the UPnP `protocolInfo` value of the media, for a DLNA device.
    ///
    /// The format is `http-get:*:{mime}:{features}`.
    pub fn protocol_info(&self) -> String {
        format!("http-get:*:{}:{}", self.mime(), self.state.features())
    }
}

#[cfg(test)]
impl Cast {
    /// The job making its segments, where it's live.
    pub(crate) fn live(&self) -> Option<&Arc<Live>> {
        match &self.state.output {
            Output::Live(live) => Some(live),
            _ => None,
        }
    }
}

enum Output {
    /// The device fetches the source's own URL.
    Direct,
    File(PathBuf),
    /// Another server's stream, passed on as it is.
    Relay(Relay),
    /// A file's segments: of each version of its video, the cast's own
    /// first, then lighter ones.
    Vod(Vec<Vod>),
    Live(Arc<Live>),
    Stream,
    /// The sound alone, AAC with ADTS headers or FLAC.
    Sound(Container),
    /// The sound alone, a WAV made as it's sent.
    Wav(Wav),
}

/// A WAV's name in its URL.
const WAV_NAME: &str = "sound.wav";

/// A stream of sound's name in its URL, which speakers may go by.
fn sound_name(container: Container) -> &'static str {
    match container {
        Container::Flac => "sound.flac",
        _ => "sound.aac",
    }
}

/// A cast, but for what changes while it's served (`Serving`).
pub(crate) struct CastState {
    token: String,
    /// The device it's for, the only one it's served to.
    device: IpAddr,
    /// Where it's listened for.
    at: SocketAddr,
    /// Where the device reaches this computer.
    host: IpAddr,
    /// What its URLs have of there: the port, and the certificate that
    /// proves it's this server.
    pub(crate) told: Arc<Told>,
    /// Served only over TLS, as to another Plays, which is told the
    /// certificate.
    secure: bool,
    /// The file's name in its URL, keeping its extension for devices that
    /// go by it.
    file_name: String,
    media: Arc<Media>,
    output: Output,
    /// What the master playlist says of each version of the video.
    variants: Vec<Variant>,
    /// Whether the HLS playlist lists the subtitles.
    hls_subtitles: bool,
    /// What it was asked for, to plan the media again by.
    request: CastRequest,
    /// Stops what's read for it.
    pub(crate) stop: Arc<AtomicBool>,
}

/// A cast's subtitles, served beside its media.
pub(crate) struct Subtitles {
    name: String,
    language: Option<String>,
    reading: Arc<Reading>,
    /// What stops reading them: set as others take their place, or the
    /// cast closes.
    stop: Arc<AtomicBool>,
}

impl Subtitles {
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Whether they're read no more.
    #[cfg(test)]
    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// Read for nobody anymore.
impl Drop for Subtitles {
    fn drop(&mut self) {
        self.stop();
    }
}

impl CastState {
    /// `http://host:port/token/`, or `https` where it's served over TLS.
    fn base(&self) -> String {
        let at = SocketAddr::new(self.host, self.told.port());
        let scheme = if self.secure { "https" } else { "http" };
        format!("{scheme}://{at}/{}/", self.token)
    }

    /// Whether the device fetches the media itself.
    pub(crate) fn is_direct(&self) -> bool {
        matches!(self.output, Output::Direct)
    }

    /// How many jobs make its segments now.
    pub(crate) fn jobs(&self) -> usize {
        match &self.output {
            Output::Vod(versions) => versions.iter().filter(|vod| vod.running()).count(),
            Output::Live(live) => usize::from(live.running()),
            _ => 0,
        }
    }

    /// Stops making its segments.
    pub(crate) fn close(&self) {
        match &self.output {
            Output::Vod(versions) => versions.iter().for_each(Vod::close),
            Output::Live(live) => live.close(),
            _ => {}
        }
    }

    fn mime(&self) -> &'static str {
        let info = &self.media.info;
        let has_video = self.media.plan.video.is_some();
        match self.output {
            Output::Direct | Output::File(_) | Output::Relay(_) => info.container.mime(has_video),
            Output::Vod(_) | Output::Live(_) => HLS_MIME,
            Output::Stream => "video/mp2t",
            Output::Sound(container) => container.mime(false),
            Output::Wav(_) => Container::Wav.mime(false),
        }
    }

    /// DLNA's content features: whether it can be fetched by bytes or by
    /// time, and whether it is made as it is sent.
    fn features(&self) -> String {
        match self.output {
            Output::File(_) | Output::Relay(_) => {
                format!("DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS={DLNA_FLAGS}")
            }
            Output::Wav(_) => format!("DLNA.ORG_OP=01;DLNA.ORG_CI=1;DLNA.ORG_FLAGS={DLNA_FLAGS}"),
            Output::Stream | Output::Sound(_) => {
                format!("DLNA.ORG_OP=10;DLNA.ORG_CI=1;DLNA.ORG_FLAGS={DLNA_FLAGS}")
            }
            _ => "*".into(),
        }
    }

    /// What's served beside the media of the subtitles `source`, read from
    /// now on: nothing where the video has them, or the device shows them
    /// itself.
    fn subtitles_from(&self, source: Option<SubtitleSource>) -> Option<Arc<Subtitles>> {
        // A player shows its subtitles itself.
        let source = source.filter(|_| !self.request.profile.is_player)?;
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
        if bitmaps(&source) || drawn(&source) {
            return None;
        }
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
        let stop = Arc::<AtomicBool>::default();
        let (media, opener) = (self.media.source.clone(), self.media.opener.clone());
        let reading = Reading::start(source, media, opener, Arc::clone(&stop), None);
        Some(Arc::new(Subtitles {
            name,
            language,
            reading,
            stop,
        }))
    }
}

/// What a cast has for a request, as the table had it: it's answered without
/// that, as making what's asked for takes a while.
struct Asked {
    state: Arc<CastState>,
    subtitles: Option<Arc<Subtitles>>,
    /// The file or picture beside the media it asks for.
    beside: Option<Beside>,
    table: Table,
}

impl Asked {
    fn respond(&self, name: &str, request: &Request) -> Response {
        if let Some(response) = self.respond_subtitles(name) {
            return response;
        }
        match &self.beside {
            Some(Beside::File(path)) => {
                return file_response(path, beside_mime(name))
                    .unwrap_or_else(|| Response::status(404));
            }
            // A picture isn't streamed: DLNA has it fetched in the
            // foreground, or as the TV asks.
            Some(Beside::Picture(picture)) => {
                let mode = request.header("transferMode.dlna.org");
                return Response::bytes(beside_mime(name), Arc::clone(picture))
                    .with("transferMode.dlna.org", mode.unwrap_or("Interactive"));
            }
            None => {}
        }
        let state = &self.state;
        match &state.output {
            Output::File(path) if name == state.file_name => {
                match file_response(path, state.mime()) {
                    Some(response) => self.media_response(response, request),
                    None => Response::status(404),
                }
            }
            Output::Relay(relay) if name == state.file_name => {
                self.media_response(self.relay_response(relay), request)
            }
            Output::Vod(versions) => {
                self.respond_vod(versions, name, request.method == http::Method::Head)
            }
            Output::Live(live) => {
                self.respond_live(live, name, request.method == http::Method::Head)
            }
            Output::Stream if name == "stream.ts" => self.respond_stream(request),
            Output::Sound(container) if name == sound_name(*container) => {
                self.respond_stream(request)
            }
            Output::Wav(wav) if name == WAV_NAME => {
                self.media_response(self.wav_response(*wav), request)
            }
            _ => Response::status(404),
        }
    }

    /// `wav`, made from where it's asked for once it's sent.
    fn wav_response(&self, wav: Wav) -> Response {
        let (state, table) = (Arc::clone(&self.state), self.table.clone());
        let make = move |from, count| {
            let media = Arc::clone(&state.media);
            let chunks = job::wav(media, wav, (from, count), table.new_stream(&state.token));
            Box::new(chunks) as Box<dyn Iterator<Item = Vec<u8>>>
        };
        let body = Body::Made {
            len: wav.len(),
            make: Box::new(make),
        };
        Response::new(200, body).with("Content-Type", self.state.mime())
    }

    /// The stream of `relay`, fetched from where it's asked for as it's sent,
    /// till the cast ends.
    fn relay_response(&self, relay: &Relay) -> Response {
        let (relay, stop) = (relay.clone(), Arc::clone(&self.state.stop));
        let body = Body::Made {
            len: relay.len(),
            make: Box::new(move |from, count| Box::new(relay.bytes(from, count, stop))),
        };
        Response::new(200, body).with("Content-Type", self.state.mime())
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
            .with("contentFeatures.dlna.org", self.state.features());
        // Samsung TVs ask for subtitles this way.
        if request.header("getcaptionInfo.sec").is_some() && self.subtitles.is_some() {
            response = response.with("CaptionInfo.sec", format!("{}subs.srt", self.state.base()));
        }
        response
    }

    fn master(&self) -> Response {
        let state = &self.state;
        let listed = matches!(state.output, Output::Vod(_)) && state.hls_subtitles;
        let subtitles = self.subtitles.as_ref().filter(|_| listed);
        let subtitles = subtitles.map(|subtitles| SubtitlesRendition {
            language: subtitles.language.clone(),
            name: subtitles.name.clone(),
        });
        let master = playlist::master(&state.variants, subtitles.as_ref());
        log::debug!("the master playlist:\n{master}");
        Response::text(HLS_MIME, master)
    }

    /// What `name` of a cast in segments is, of the cast's own version of
    /// its video or, under a version's number, of a lighter one; of a
    /// segment asked after, as `head` says a HEAD does, what's made of it,
    /// which a GET makes.
    fn respond_vod(&self, versions: &[Vod], name: &str, head: bool) -> Response {
        let Some((version, name)) = version_of(name) else {
            return Response::status(404);
        };
        let Some(vod) = versions.get(version) else {
            return Response::status(404);
        };
        let kind = self.state.media.kind;
        match name {
            "master.m3u8" if version == 0 => self.master(),
            "video.m3u8" => listing(vod.playlist()),
            "init.mp4" if kind == Segments::Fmp4 && head => made(vod.made_init(), "video/mp4"),
            "init.mp4" if kind == Segments::Fmp4 => answer(vod.init(), "video/mp4"),
            _ => match segment_number(name, kind) {
                Some(segment) if segment < vod.cuts().listed() && head => {
                    made(vod.made(segment), segment_mime(kind))
                }
                Some(segment) if segment < vod.cuts().listed() => {
                    if vod.plays(segment)
                        && let Some(variant) = self.state.variants.get(version)
                    {
                        log::info!("{} plays the video {variant}", self.state.device);
                    }
                    answer(vod.segment(segment), segment_mime(kind))
                }
                _ => Response::status(404),
            },
        }
    }

    /// What `name` of a live cast is, as `respond_vod` has it.
    fn respond_live(&self, live: &Arc<Live>, name: &str, head: bool) -> Response {
        let kind = self.state.media.kind;
        match name {
            "master.m3u8" => self.master(),
            "video.m3u8" => match live.window() {
                Ok(window) => {
                    let listed = playlist::live(&window, kind, self.state.media.segment);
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

    fn respond_stream(&self, request: &Request) -> Response {
        let media = &self.state.media;
        let duration = media.info.duration;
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
            Body::Stream(job::Chunks::none())
        } else {
            Body::Stream(job::stream(
                Arc::clone(media),
                media.info.start + start,
                self.table.new_stream(&self.state.token),
            ))
        };
        let mut response = Response::new(200, body).with("Content-Type", self.state.mime());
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
        let Some(subtitles) = &self.subtitles else {
            return Some(Response::status(404));
        };
        let media = &self.state.media;
        let vod = match &self.state.output {
            Output::Vod(versions) => versions.first(),
            _ => None,
        };
        if name == "subs.m3u8" {
            return Some(match vod {
                Some(vod) => listing(vod.subtitles_playlist()),
                None => Response::status(404),
            });
        }
        let timing = Timing {
            delay: media.subtitle_delay,
            speed: media.subtitle_speed,
        };
        let unread = |err: String| {
            log::warn!("can't serve subtitles: {err}");
            Response::status(500)
        };
        const VTT: &str = "text/vtt; charset=utf-8";
        let answer = match (name, is_segment, vod) {
            ("subs.vtt", _, _) => (subtitles.reading.cues())
                .map(|cues| Response::text(VTT, subtitles::webvtt(&cues, timing, None, None))),
            ("subs.srt", _, _) => subtitles.reading.cues().map(|cues| {
                let srt = subtitles::srt(&cues, timing);
                Response::text("application/x-subrip; charset=utf-8", srt)
            }),
            (_, Some(segment), Some(vod)) => match vod.cuts().span(segment) {
                Some((from, to)) => {
                    let start = media.info.start;
                    let range = (from - start, to - start);
                    let mpegts = ((OFFSET + start) * 90_000.0).round() as u64;
                    // Once read past its end, by their times as they're read:
                    // before their speed and delay.
                    let read = subtitles
                        .reading
                        .read_past((range.1 - timing.delay) / timing.speed);
                    read.map(|read| {
                        let vtt = subtitles::webvtt(&read.cues, timing, Some(range), Some(mpegts));
                        Response::text(VTT, vtt)
                    })
                }
                None => Ok(Response::status(404)),
            },
            _ => Ok(Response::status(404)),
        };
        Some(answer.unwrap_or_else(unread))
    }
}

/// What answers the requests a listener takes: for the casts there alone,
/// which tell their devices `told`.
#[derive(Clone)]
struct Answering {
    table: Table,
    told: Arc<Told>,
}

impl Answering {
    /// Whether a cast is served here.
    fn has(&self, cast: &CastState) -> bool {
        Arc::ptr_eq(&cast.told, &self.told)
    }

    /// Whether `peer` is the device of a cast.
    fn serves(&self, peer: IpAddr) -> bool {
        let served = self.table.with(|served| {
            let mut casts = served.casts.values().map(|serving| &serving.state);
            casts.any(|cast| cast.device == peer && self.has(cast))
        });
        served.unwrap_or(false)
    }

    fn handle(&self, request: &Request) -> Response {
        let path = request.path.trim_start_matches('/');
        let Some((token, name)) = path.split_once('/') else {
            log::debug!("{:?} of no cast's file: 404", request.method);
            return Response::status(404);
        };
        let asked = self.table.of(token, |serving| Asked {
            state: Arc::clone(&serving.state),
            subtitles: serving.subtitles.clone(),
            beside: serving.beside(name).cloned(),
            table: self.table.clone(),
        });
        let Some(asked) = asked.filter(|asked| self.has(&asked.state)) else {
            log::debug!(
                "{:?} {name} of a cast that's over or never was: 404",
                request.method
            );
            return Response::status(404);
        };
        let state = &asked.state;
        // Its URL may be seen on the network, but only its device gets it.
        if let Some(peer) = request.peer.filter(|peer| *peer != state.device) {
            log::warn!("{peer} asked for a cast to {}", state.device);
            return Response::status(404);
        }
        // What's sent in the clear can be read on the way.
        if state.secure && !request.secure {
            log::warn!("{} asked for a cast to it without TLS", state.device);
            return Response::status(404);
        }
        let response = asked.respond(name, request);
        log::debug!(
            "{:?} {name} by {}: {}",
            request.method,
            state.device,
            response.status
        );
        response
    }
}

/// Which version of a cast's video `name` is of, and its name in it: the
/// cast's own, or one under the number of a lighter one.
fn version_of(name: &str) -> Option<(usize, &str)> {
    let Some((number, name)) = name.split_once('/') else {
        return Some((0, name));
    };
    let version: usize = number.parse().ok()?;
    // One name for each: 1, not +1 or 01; and the cast's own has none.
    (version > 0 && version.to_string() == number).then_some((version, name))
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

/// The file at `path` as it is, of `mime`, if it can be read.
fn file_response(path: &Path, mime: &str) -> Option<Response> {
    match File::open(path).and_then(|file| file.metadata()) {
        Ok(metadata) => {
            let body = Body::File {
                path: path.to_owned(),
                len: metadata.len(),
            };
            Some(Response::new(200, body).with("Content-Type", mime))
        }
        Err(err) => {
            log::warn!("can't serve {}: {err}", path.display());
            None
        }
    }
}

/// 16 random bytes, in hex.
fn token() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The name `source` is served by: the extension of a file, or of the path of
/// a stream's URL, kept.
fn file_name(source: &Source) -> String {
    let extension = match source {
        Source::File(path) => extension_in_url(path),
        Source::Stream { url, .. } => path_of(url).and_then(|path| extension_in_url(path.as_ref())),
    };
    match extension {
        Some(extension) => format!("media.{extension}"),
        None => "media".into(),
    }
}

/// The path of `url`, without the first slash and what follows the path.
fn path_of(url: &str) -> Option<&str> {
    let (_, path) = url.split_once("://")?.1.split_once('/')?;
    path.split(['?', '#']).next()
}

/// The extension of the file at `path`, to go into a URL as it is: a short
/// one of letters and digits alone, as a device may not read another.
fn extension_in_url(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    let plain =
        (1..=8).contains(&extension.len()) && extension.chars().all(|c| c.is_ascii_alphanumeric());
    plain.then_some(extension)
}

/// Where a file sent in HLS is cut into segments `segment` long: at its
/// video's keyframes where it's copied, unless they're too far apart,
/// where `plan` re-encodes it instead, if it can.
fn cut(
    opened: &mut Opened,
    info: &MediaInfo,
    plan: &mut Plan,
    (request, opener): (&CastRequest, &Opener),
    segment: f64,
    cancel: &AtomicBool,
) -> Arc<segments::Cuts> {
    let source = &request.source;
    let input = &mut opened.input;
    if let Some(listed) = &opened.listed
        && let Some(cuts) = segments::listed(input, listed, info, plan, segment)
    {
        return cuts;
    }
    let cuts = segments::cuts(input, info, plan, segment, (source, opener));
    let copied = matches!(plan.video, Some(VideoPlan::Copy { .. }));
    let longest = cuts.longest_at_first(cancel);
    if !copied || longest <= segment * segments::LONGEST_COPIED {
        return cuts;
    }
    match plan::re_encode_video(plan, info, request) {
        Ok(()) => segments::cuts(input, info, plan, segment, (source, opener)),
        Err(err) => {
            log::warn!(
                "{}: keyframes {longest:.0} s apart, copied as they are: {err}",
                source.location(),
            );
            cuts
        }
    }
}

/// Lighter versions of `plan`'s video, for the device to pick from, where
/// it's `cut` into segments; the cast logged, with how many there are.
fn versions(info: &MediaInfo, request: &CastRequest, plan: &Plan, cut: bool) -> Vec<Plan> {
    let versions = if cut {
        plan::ladder(info, request, plan)
    } else {
        Vec::new()
    };
    let lighter = match versions.len() {
        0 => String::new(),
        1 => ", with a lighter version".to_owned(),
        count => format!(", with {count} lighter versions"),
    };
    log::info!(
        "casting {}: {}{lighter}",
        request.source.location(),
        plan.describe(),
    );
    versions
}

/// How `request` has subtitles drawn in go: as its text is drawn, else as
/// they go by default.
fn subtitle_style(request: &CastRequest) -> SubtitleStyle {
    (request.text.as_ref()).map_or_else(SubtitleStyle::default, |drawing| drawing.style.clone())
}

/// What passes the stream at `source` on, if it goes to a player as it is
/// (`Delivery::File`). It asks the stream's server, till `cancel` is set.
fn relay(
    source: &Source,
    delivery: Delivery,
    cancel: &Arc<AtomicBool>,
) -> Result<Option<Relay>, Error> {
    match (source, delivery) {
        (
            Source::Stream {
                url,
                certificate: Some(certificate),
                ..
            },
            Delivery::File,
        ) => Relay::open(url, certificate, cancel).map(Some),
        _ => Ok(None),
    }
}

/// How `media` is served: over HLS cut where `cuts` says, its lighter
/// `versions` with it, or live without them; a stream passed on as it is by
/// `relay`.
fn output(
    media: &Arc<Media>,
    versions: Vec<Arc<Media>>,
    cuts: Option<Arc<segments::Cuts>>,
    relay: Option<Relay>,
) -> Output {
    match (media.plan.delivery, cuts) {
        (Delivery::Direct, _) => Output::Direct,
        (Delivery::File, _) => match &media.source {
            Source::File(path) => Output::File(path.clone()),
            Source::Stream { .. } => relay.map_or(Output::Direct, Output::Relay),
        },
        (Delivery::Hls(_), Some(cuts)) => Output::Vod(Vod::versions(
            std::iter::once(Arc::clone(media)).chain(versions),
            &cuts,
        )),
        (Delivery::Hls(_), None) => Output::Live(Live::new(Arc::clone(media))),
        (Delivery::Stream, _) => Output::Stream,
        (Delivery::Sound(container), _) => Wav::of(&media.plan, &media.info)
            .filter(|_| container == Container::Wav)
            .map_or(Output::Sound(container), Output::Wav),
    }
}

/// The text subtitles `plan` draws into the video, read from now, as
/// `request` has them drawn, till `stop`.
fn drawn_text(
    info: &MediaInfo,
    plan: &Plan,
    request: &CastRequest,
    opener: &Opener,
    stop: &Arc<AtomicBool>,
) -> Option<DrawnText> {
    let (source, drawing) = plan.subtitles.as_ref().zip(request.text.as_ref())?;
    let media = request.source.clone();
    plan::is_text(info, source).then(|| DrawnText {
        reading: Reading::start(
            source.clone(),
            media,
            opener.clone(),
            Arc::clone(stop),
            Some(drawing.typesetter.clone()),
        ),
        drawing: drawing.clone(),
    })
}

#[cfg(test)]
#[path = "tests/server.rs"]
mod tests;
