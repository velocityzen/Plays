//! PlayCast's window: on the left what it acts as, who it is, what
//! senders do, the network it fetches through, graphs of the last 2
//! minutes, the stream and what it fetched; on the right the video, black
//! till there's a picture.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    App, AppContext, Bounds, Context, Div, Entity, IntoElement, ParentElement, Render, Styled,
    Task, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};

use crate::airplay::{AirPlay, paired_ids};
use crate::decode::{SoundStream, VideoStream};
use crate::device::{Device, SignIn};
use crate::fetch::Fetched;
use crate::graphs::{self, Graph, History, Sample};
use crate::hls::Version;
use crate::kept::{self, Folder, Settings};
use crate::loader::Playback;
use crate::session::{Session, Shared, Shown};
use crate::speaker::{self, Speaker};
use crate::speed::{Network, Speed, rate};
use crate::video::Video;
use crate::widgets::{Slid, Slider, TextField, Typed, button, choices, colors};

/// How often it takes a sample for the graphs, and draws again, while
/// something plays, so where it is moves on.
const TICK: Duration = Duration::from_millis(250);

/// How many fetches it lists.
const LISTED: usize = 12;

/// Where it keeps its files, where it takes connections, and whether it's
/// announced over mDNS: the user's folder, every address, and announced,
/// but in tests.
pub struct Setup {
    pub folder: Option<Folder>,
    pub at: IpAddr,
    pub announces: bool,
    /// Whether it plays sound through the default output.
    pub sound: bool,
}

impl Setup {
    /// The app's.
    pub fn app() -> Self {
        Self {
            folder: Folder::user(),
            at: Ipv4Addr::UNSPECIFIED.into(),
            announces: true,
            sound: true,
        }
    }
}

/// Open the window.
pub fn open(setup: Setup, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("PlayCast".into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(720.), px(480.))),
            app_id: Some("playcast".into()),
            focus: true,
            ..Default::default()
        },
        |window, cx| cx.new(|cx| PlayCast::new(setup, window, cx)),
    );
    if let Err(err) = opened {
        log::error!("could not open PlayCast's window: {err:#}");
    }
}

/// The window's view.
pub struct PlayCast {
    setup: Setup,
    settings: Settings,
    session: Arc<Shown<Session>>,
    /// The device on the network, or why it isn't.
    airplay: Result<AirPlay, String>,
    /// Why it isn't announced, when it isn't.
    unannounced: Option<String>,
    name: Entity<TextField>,
    password: Entity<TextField>,
    /// The network what plays is fetched through.
    network: Arc<Network>,
    speed: Entity<Slider>,
    /// The rate its sound is decoded at: its speaker's.
    rate: u32,
    /// What the graphs show.
    history: History,
    video: Video,
    nudge: mpsc::UnboundedSender<()>,
    _nudged: Task<()>,
    _ticks: Task<()>,
}

impl PlayCast {
    pub fn new(setup: Setup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = setup
            .folder
            .as_ref()
            .map(Settings::read)
            .unwrap_or_default();
        let (nudge, mut nudged) = mpsc::unbounded();
        let redraw = cx.spawn(async move |this, cx| {
            while nudged.next().await.is_some() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let name = cx.new(|cx| TextField::new(&settings.name, "Name", false, window, cx));
        let password =
            cx.new(|cx| TextField::new(&settings.password, "Password", true, window, cx));
        cx.subscribe(&name, |this, _, Typed(name), cx| this.rename(name, cx))
            .detach();
        cx.subscribe(&password, |this, _, Typed(password), cx| {
            this.set_password(password, cx);
        })
        .detach();
        let speed = cx.new(|_| Slider::new(settings.speed.share()));
        cx.subscribe(&speed, |this, _, slid: &Slid, cx| {
            this.set_speed(Speed::at(slid.share), slid.done, cx);
        })
        .detach();
        let ticks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let ticked = this.update(cx, |this, cx| this.tick(Instant::now(), cx));
                if ticked.is_err() {
                    break;
                }
            }
        });
        let speaker = if setup.sound { Speaker::open() } else { None };
        let mut this = Self {
            rate: speaker.as_ref().map_or(speaker::RATE, Speaker::rate),
            video: Video::new(speaker),
            session: Shown::new(Session::default(), nudge.clone()),
            network: Arc::new(Network::new(settings.speed)),
            setup,
            settings,
            history: History::default(),
            airplay: Err(String::new()),
            unannounced: None,
            name,
            password,
            speed,
            nudge,
            _nudged: redraw,
            _ticks: ticks,
        };
        this.start();
        this
    }

    /// What it acts as.
    #[cfg(test)]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The device on the network.
    #[cfg(test)]
    pub fn airplay(&self) -> Option<&AirPlay> {
        self.airplay.as_ref().ok()
    }

    /// The network what plays is fetched through.
    #[cfg(test)]
    pub fn network(&self) -> &Arc<Network> {
        &self.network
    }

    #[cfg(test)]
    pub fn speed(&self) -> &Entity<Slider> {
        &self.speed
    }

    /// Take a sample of what plays at `now` for the graphs, and draw it
    /// again, if something plays.
    pub fn tick(&mut self, now: Instant, cx: &mut Context<Self>) {
        let Some(playback) = self.session.get().playback else {
            return;
        };
        let set = self.network.get();
        self.history.record(Sample {
            at: now,
            throughput: playback
                .throughput
                .filter(|throughput| throughput.is_finite()),
            limit: match set.speed {
                Speed::Limited(bits) => Some(bits),
                Speed::Unlimited => None,
            },
            cut: set.cut,
            ahead: playback.ahead(now),
            version: playback.version,
            bandwidth: playback
                .version
                .and_then(|at| playback.versions.get(at))
                .map(|version| version.bandwidth as f64)
                .or(playback.bitrate),
        });
        cx.notify();
    }

    /// What the graphs show.
    #[cfg(test)]
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Go on the network as the settings say, in place of how it was: who
    /// it is stays.
    fn start(&mut self) {
        let identity = match std::mem::replace(&mut self.airplay, Err(String::new())) {
            Ok(airplay) => airplay.identity(),
            Err(_) => match &self.setup.folder {
                Some(folder) => kept::airplay_identity(folder),
                None => airplay::receiver::Identity::new(),
            },
        };
        self.session = Shown::new(Session::default(), self.nudge.clone());
        self.airplay = AirPlay::start(
            &self.settings,
            identity,
            self.setup.at,
            self.setup.folder.clone(),
            Arc::clone(&self.session),
            Arc::clone(&self.network),
            self.rate,
        )
        .map_err(|err| format!("could not listen: {err}"));
        self.announce();
    }

    /// Announce it as it's named now.
    fn announce(&mut self) {
        self.unannounced = None;
        if !self.setup.announces {
            return;
        }
        if let Ok(airplay) = &mut self.airplay
            && let Err(err) = airplay.announce(&self.settings.name)
        {
            log::warn!("could not announce PlayCast: {err}");
            self.unannounced = Some(err.to_string());
        }
    }

    /// Keep the settings, as they're changed.
    fn keep(&self) {
        if let Some(folder) = &self.setup.folder
            && let Err(err) = self.settings.write(folder)
        {
            log::warn!("could not keep PlayCast's settings: {err}");
        }
    }

    pub fn pick_device(&mut self, device: Device, cx: &mut Context<Self>) {
        if device == self.settings.device {
            return;
        }
        self.settings.device = device;
        self.keep();
        self.start();
        cx.notify();
    }

    pub fn pick_sign_in(&mut self, sign_in: SignIn, cx: &mut Context<Self>) {
        if sign_in == self.settings.sign_in {
            return;
        }
        self.settings.sign_in = sign_in;
        self.keep();
        self.start();
        cx.notify();
    }

    pub fn rename(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        if name.is_empty() {
            let kept = self.settings.name.clone();
            self.name.update(cx, |field, cx| field.set_text(kept, cx));
            return;
        }
        if name == self.settings.name {
            return;
        }
        name.clone_into(&mut self.settings.name);
        self.keep();
        self.announce();
        cx.notify();
    }

    pub fn set_password(&mut self, password: &str, cx: &mut Context<Self>) {
        if password == self.settings.password {
            return;
        }
        password.clone_into(&mut self.settings.password);
        self.keep();
        if let Ok(airplay) = &self.airplay
            && self.settings.sign_in == SignIn::Password
        {
            airplay.change_password(password);
        }
        cx.notify();
    }

    /// Fetch at `speed` from now on; kept once it's `done` sliding.
    pub fn set_speed(&mut self, speed: Speed, done: bool, cx: &mut Context<Self>) {
        self.network.set_speed(speed);
        self.settings.speed = speed;
        if done {
            self.keep();
        }
        cx.notify();
    }

    /// Cut the network, or connect it again: it's connected again as it
    /// starts.
    pub fn set_cut(&mut self, cut: bool, cx: &mut Context<Self>) {
        self.network.set_cut(cut);
        cx.notify();
    }

    pub fn forget(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Ok(airplay) = &self.airplay {
            airplay.forget(id);
        }
        cx.notify();
    }

    fn device_section(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity().downgrade();
        let device = choices(
            "device",
            &Device::ALL,
            self.settings.device,
            Device::name,
            move |device, _, cx| {
                let _ = this.update(cx, |this, cx| this.pick_device(device, cx));
            },
        );
        let this = cx.entity().downgrade();
        let sign_in = choices(
            "sign-in",
            &SignIn::ALL,
            self.settings.sign_in,
            SignIn::name,
            move |sign_in, _, cx| {
                let _ = this.update(cx, |this, cx| this.pick_sign_in(sign_in, cx));
            },
        );
        let mut section = section("Device")
            .child(labeled("Name", self.name.clone()))
            .child(device)
            .child(div().text_color(colors::muted()).child("Sign-in"))
            .child(sign_in);
        if self.settings.sign_in == SignIn::Password {
            section = section.child(labeled("Password", self.password.clone()));
        }
        section
    }

    fn identity_section(&self) -> Div {
        let mut section = section("Identity")
            .child(row("Name", self.settings.name.clone()))
            .child(row(
                "Device",
                format!(
                    "{} ({})",
                    self.settings.device.name(),
                    self.settings.device.model()
                ),
            ));
        match &self.airplay {
            Ok(airplay) => {
                let at = airplay.address();
                section = section
                    .child(row("Id", airplay.identity().id))
                    .child(row("Addresses", addresses(at.ip()).join(", ")))
                    .child(row("Port", at.port().to_string()));
            }
            Err(err) => section = section.child(warning(err.clone())),
        }
        match &self.unannounced {
            Some(err) => section.child(warning(format!("Not announced: {err}"))),
            None if !self.setup.announces => section.child(warning("Not announced".into())),
            None => section,
        }
    }

    fn paired_section(&self, cx: &mut Context<Self>) -> Div {
        let ids = self
            .airplay
            .as_ref()
            .map(|airplay| paired_ids(&airplay.identity()))
            .unwrap_or_default();
        let section = section("Paired senders");
        if ids.is_empty() {
            return section.child(div().text_color(colors::muted()).child("None"));
        }
        section.children(ids.into_iter().enumerate().map(|(at, id)| {
            let forgotten = id.clone();
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().overflow_hidden().child(id))
                .child(
                    button(("forget", at), "Forget")
                        .on_click(cx.listener(move |this, _, _, cx| this.forget(&forgotten, cx))),
                )
        }))
    }

    fn session_section(&self) -> Div {
        let session = self.session.get();
        let mut section = section("Session");
        if let Some(pin) = &session.pin {
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_color(colors::muted()).child("PIN"))
                    .child(
                        div()
                            .text_size(px(32.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(colors::accent())
                            .child(pin.clone()),
                    ),
            );
        }
        let none = || "None".to_owned();
        section = section
            .child(row("Sender", session.sender.clone().unwrap_or_else(none)))
            .child(row("Connections", session.connections.to_string()));
        let Some(item) = session.playing() else {
            return section.child(row("URL", none()));
        };
        section = section
            .child(row("URL", item.url.clone()))
            .child(row("Rate", format!("{}", session.rate)));
        let section = match &session.playback {
            Some(playback) => played(section, playback, Instant::now()),
            None => section
                .child(row("Told", position(item.position)))
                .child(row("State", "Loading".to_owned())),
        };
        let picture = self.video.picture().map(|(width, height, light)| {
            row("Picture", format!("{width}×{height}, {}", light.said()))
        });
        section.children(picture)
    }

    fn network_section(&self, cx: &mut Context<Self>) -> Div {
        let set = self.network.get();
        let cut = set.cut;
        let speed = match set.cut {
            true => format!("Cut ({})", set.speed.name()),
            false => set.speed.name(),
        };
        let measured = self
            .session
            .get()
            .playback
            .and_then(|playback| playback.throughput)
            .filter(|throughput| throughput.is_finite())
            .map_or_else(|| "None".to_owned(), rate);
        section("Network")
            .child(row("Speed", speed))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(self.speed.clone()))
                    .child(
                        button("cut", if cut { "Connect" } else { "Cut" })
                            .debug_selector(|| "cut".into())
                            .on_click(cx.listener(move |this, _, _, cx| this.set_cut(!cut, cx))),
                    ),
            )
            .child(row("Throughput", measured))
    }

    fn graphs_section(&self) -> Option<Div> {
        if self.history.samples().is_empty() {
            return None;
        }
        let graphs = self.history.graphs(Instant::now());
        Some(
            section("Graphs")
                .debug_selector(|| "graphs".into())
                .gap_2()
                .children(graphs.map(Graph::view))
                .child(graphs::axis()),
        )
    }

    /// The stream: its versions, the one playing marked; what's decoded;
    /// and the pictures dropped.
    fn stream_section(&self) -> Div {
        let session = self.session.get();
        let section = section("Stream");
        let Some(playback) = &session.playback else {
            return section.child(div().text_color(colors::muted()).child("None"));
        };
        let screen = session.screen.as_ref().map(|Shared(screen)| screen);
        let playing = screen.and_then(|screen| screen.playing());
        let streams = screen.map(|screen| screen.streams()).unwrap_or_default();
        let versions = playback.versions.iter().enumerate().map(|(at, version)| {
            let shown = playing == Some(at);
            let mark = div().w(px(12.)).flex_none();
            let mark = match shown {
                true => mark.debug_selector(|| "playing".into()).child("▶"),
                false => mark,
            };
            div()
                .debug_selector(move || format!("version-{at}"))
                .flex()
                .gap_1()
                .text_xs()
                .when(shown, |line| line.text_color(colors::accent()))
                .child(mark)
                .child(div().flex_1().min_w_0().child(version_said(version)))
        });
        section
            .children(versions)
            .children(streams.video.map(|video| row("Video", video_said(&video))))
            .children(streams.sound.map(|sound| row("Sound", sound_said(&sound))))
            .children(screen.map(|screen| row("Dropped", frames(screen.dropped()))))
    }

    fn fetches_section(&self) -> Div {
        let session = self.session.get();
        let mut section = section("Fetched");
        if let Some(Shared(screen)) = &session.screen {
            section =
                section.children(screen.skipped().iter().map(|skipped| {
                    warning(format!("{}: not decoded, {}", skipped.name, skipped.why))
                }));
        }
        let Some(playback) = session.playback else {
            return section.child(div().text_color(colors::muted()).child("None"));
        };
        let fetching = playback.fetching.as_ref().map(|(name, bytes)| {
            line(
                format!("{name}…"),
                String::new(),
                self::bytes(*bytes),
                String::new(),
                String::new(),
            )
        });
        section.children(fetching).children(
            playback
                .fetches
                .iter()
                .take(LISTED)
                .map(|fetched| fetch_line(fetched, &playback)),
        )
    }
}

/// What `playback` does at `now`, as it's said.
fn state(playback: &Playback, now: Instant) -> &'static str {
    match () {
        () if playback.failed.is_some() => "Failed",
        () if playback.loaded.all().is_empty() => "Loading",
        () if !playback.ready() || playback.empty(now) => "Waiting for more",
        () if playback.playhead.rate == 0.0 => "Paused",
        () if playback
            .duration
            .is_some_and(|duration| playback.position(now) >= duration) =>
        {
            "Ended"
        }
        () => "Playing",
    }
}

/// What `playback` does at `now`, under `section`.
fn played(section: Div, playback: &Playback, now: Instant) -> Div {
    let state = state(playback, now);
    let at = playback.position(now);
    let length = playback
        .duration
        .map_or_else(|| "?".to_owned(), |duration| format!("{duration:.1} s"));
    let mut section = section
        .child(row("State", state.to_owned()))
        .child(row("Position", format!("{at:.1} of {length}")))
        .child(row("Ahead", format!("{:.1} s", playback.ahead(now))));
    if let Some(version) = playback.version.and_then(|at| playback.versions.get(at)) {
        let mut said = rate(version.bandwidth as f64);
        if let Some((width, height)) = version.resolution {
            said = format!("{width}×{height}, {said}");
        }
        section = section.child(row("Version", said));
    } else if let Some(bitrate) = playback.bitrate {
        section = section.child(row("Bitrate", rate(bitrate)));
    }
    match &playback.failed {
        Some(failed) => section.child(warning(failed.to_string())),
        None => section,
    }
}

/// A fetch, as it's listed: what, of which version, how much, how long
/// and how fast; or why it failed.
fn fetch_line(fetched: &Fetched, playback: &Playback) -> Div {
    let version = fetched
        .version
        .and_then(|at| playback.versions.get(at))
        .map(|version| rate(version.bandwidth as f64))
        .unwrap_or_default();
    let took = format!("{:.2} s", fetched.took.as_secs_f64());
    let speed = match &fetched.failed {
        Some(why) => why.clone(),
        None => fetched.throughput().map(rate).unwrap_or_default(),
    };
    let line = line(
        fetched.name.clone(),
        version,
        bytes(fetched.bytes),
        took,
        speed,
    );
    match fetched.failed {
        Some(_) => line.text_color(colors::warning()),
        None => line,
    }
}

fn line(name: String, version: String, size: String, took: String, speed: String) -> Div {
    let cell = |width: f32, text: String| div().w(px(width)).flex_none().child(text);
    div()
        .flex()
        .gap_1()
        .text_xs()
        .child(div().flex_1().min_w_0().overflow_hidden().child(name))
        .child(cell(64., version))
        .child(cell(60., size))
        .child(cell(44., took))
        .child(cell(80., speed))
}

/// A version, as the stream list says it: its size, frame rate, light,
/// codecs and bandwidth.
fn version_said(version: &Version) -> String {
    let mut said = Vec::new();
    if let Some((width, height)) = version.resolution {
        said.push(format!("{width}×{height}"));
    }
    if let Some(rate) = version.frame_rate {
        said.push(fps(rate));
    }
    said.push(match version.range.as_deref() {
        None | Some("SDR") => "SDR".to_owned(),
        Some(range) => format!("HDR {range}"),
    });
    if let Some(codecs) = &version.codecs {
        said.push(
            codecs
                .split(',')
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    said.push(rate(version.bandwidth as f64));
    said.join(", ")
}

/// Video decoded, as it's said: its codec, size and frame rate.
fn video_said(video: &VideoStream) -> String {
    let mut said = vec![video.codec.clone()];
    if let Some((width, height)) = video.size {
        said.push(format!("{width}×{height}"));
    }
    said.extend(video.frame_rate.map(fps));
    said.join(", ")
}

/// Sound decoded, as it's said: its codec, channels and rate.
fn sound_said(sound: &SoundStream) -> String {
    let channels = match sound.channels {
        1 => "1 channel".to_owned(),
        channels => format!("{channels} channels"),
    };
    let kilohertz = format!("{:.1}", f64::from(sound.rate) / 1e3);
    let kilohertz = kilohertz.trim_end_matches(".0");
    format!("{}, {channels}, {kilohertz} kHz", sound.codec)
}

/// A frame rate, as it's said: to three places, as many as it needs.
fn fps(rate: f64) -> String {
    let said = format!("{rate:.3}");
    let said = said.trim_end_matches('0').trim_end_matches('.');
    format!("{said} fps")
}

/// `count` frames, as it's said.
fn frames(count: u64) -> String {
    match count {
        1 => "1 frame".to_owned(),
        count => format!("{count} frames"),
    }
}

/// `bytes`, in the unit that says it best.
fn bytes(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} kB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

impl Render for PlayCast {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let left = div()
            .id("left")
            .w(px(380.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_4()
            .bg(colors::panel())
            .child(self.device_section(cx))
            .child(self.identity_section())
            .child(self.paired_section(cx))
            .child(self.session_section())
            .child(self.network_section(cx))
            .children(self.graphs_section())
            .child(self.stream_section())
            .child(self.fetches_section());
        div()
            .size_full()
            .flex()
            .bg(colors::background())
            .text_color(colors::text())
            .text_sm()
            .child(left)
            .child(
                self.video
                    .render(&self.session.get(), Instant::now(), window),
            )
    }
}

fn section(title: &str) -> Div {
    div().flex().flex_col().gap_1().child(
        div()
            .text_xs()
            .text_color(colors::muted())
            .child(title.to_uppercase()),
    )
}

fn row(label: &'static str, value: String) -> Div {
    div()
        .flex()
        .gap_2()
        .child(
            div()
                .w(px(90.))
                .flex_none()
                .text_color(colors::muted())
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value))
}

fn labeled(label: &'static str, field: Entity<TextField>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(90.))
                .flex_none()
                .text_color(colors::muted())
                .child(label),
        )
        .child(div().flex_1().child(field))
}

fn warning(text: String) -> Div {
    div().text_color(colors::warning()).child(text)
}

/// Where it was told to go in what plays.
fn position(position: airplay::receiver::Start) -> String {
    match position {
        airplay::receiver::Start::Seconds(seconds) => format!("{seconds:.1} s"),
        airplay::receiver::Start::Share(share) => format!("{:.1}% in", share * 100.0),
    }
}

/// The addresses senders reach it at: `at`, or every address of this
/// computer's but loopback where it takes connections at all of them.
fn addresses(at: IpAddr) -> Vec<String> {
    if !at.is_unspecified() {
        return vec![at.to_string()];
    }
    let mut found: Vec<String> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|interface| !interface.is_loopback() && interface.ip().is_ipv4())
        .map(|interface| interface.ip().to_string())
        .collect();
    found.dedup();
    found
}

#[cfg(test)]
#[path = "tests/window.rs"]
mod tests;
