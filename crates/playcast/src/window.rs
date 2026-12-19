//! PlayCast's window, in three columns. On the left, what it acts as, who
//! it is, the senders paired with it, and the network it fetches through.
//! In the center, the video, black till there's a picture. On the right,
//! what senders do, graphs of the last 2 minutes, the stream and what it
//! fetched.

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    App, AppContext, Bounds, Context, Corner, Div, Entity, FocusHandle, Focusable, IntoElement,
    KeyBinding, KeyDownEvent, ParentElement, Pixels, Render, Styled, Task, TitlebarOptions, Window,
    WindowBounds, WindowOptions, actions, div, point, prelude::*, px, size,
};
use ui::components::{
    Badge, Button, ComponentSize, FormGroup, FormRow, MenuFade, MenuRow, Meter, Panel, Popover,
    Segmented, Sizable, Slide, Slider,
};
use ui::focus;
use ui::text_input::{self, TextInput};
use ui::theme::{Theme, UiFont, controls, menu, pick_ui_font, refresh_system_colors, system};

use crate::airplay::{AirPlay, paired_ids};
use crate::decode::{SoundStream, VideoStream};
use crate::device::{Device, SignIn};
use crate::fetch::Fetched;
use crate::graphs::{self, History, Sample};
use crate::hls::Version;
use crate::kept::{self, Folder, Settings};
use crate::loader::{self, Playback};
use crate::session::{Session, Shared, Shown};
use crate::speaker::{self, Speaker};
use crate::speed::{Network, Speed, rate};
use crate::video::Video;

/// How often it takes a sample for the graphs, and draws again, while
/// something plays, so where it is moves on.
const TICK: Duration = Duration::from_millis(250);

/// How many fetches it lists.
const LISTED: usize = 12;

/// How wide the window is as it opens, and how tall; and how small it
/// can be: room for both side columns and some video between them.
const WINDOW_SIZE: (f32, f32) = (1440., 820.);
const WINDOW_MIN_SIZE: (f32, f32) = (1040., 480.);

/// How wide the left column is, what it acts as and on what network.
const LEFT_WIDTH: Pixels = px(340.);

/// How wide the right column is, what it plays.
const RIGHT_WIDTH: Pixels = px(380.);

/// How wide a text field is, and the device's dropdown.
const FIELD_WIDTH: Pixels = px(200.);

/// How wide the device's menu is.
const DEVICE_MENU_WIDTH: Pixels = px(280.);

/// How wide a value is at most, which leaves its label room.
const VALUE_WIDTH: Pixels = px(220.);

/// How wide a meter is before what it measures.
const METER_WIDTH: Pixels = px(64.);

/// What a text field's in, where Return and Escape leave it.
const FIELD: &str = "PlayCastField";

actions!(playcast, [Leave]);

/// The UI set up as Plays sets it up, its font, the system's colors and
/// the text field's keys; and Return and Escape leaving a text field,
/// which gives what's typed.
pub fn set_up(cx: &mut App) {
    cx.set_global(UiFont(pick_ui_font(cx)));
    refresh_system_colors(cx);
    text_input::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("enter", Leave, Some(FIELD)),
        KeyBinding::new("escape", Leave, Some(FIELD)),
    ]);
}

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
    let bounds = Bounds::centered(None, size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("PlayCast".into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(WINDOW_MIN_SIZE.0), px(WINDOW_MIN_SIZE.1))),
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
    /// What Tab goes from, and a field is left for.
    focus: FocusHandle,
    name: Entity<TextInput>,
    password: Entity<TextInput>,
    /// The network what plays is fetched through.
    network: Arc<Network>,
    /// Whether the speed's slider is dragged.
    dragging: Rc<Cell<bool>>,
    /// Whether the menu of devices is open.
    device_menu: MenuFade,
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
        let focus = cx.focus_handle();
        window.focus(&focus);
        focus::navigate(window, cx);
        let name = cx.new(|cx| field(&settings.name, "Name", cx));
        let password = cx.new(|cx| field(&settings.password, "Password", cx).masked());
        // Left, a field gives what's typed in it.
        cx.on_blur(&name.focus_handle(cx), window, |this, _, cx| {
            let typed = this.name.read(cx).text().to_owned();
            this.rename(&typed, cx);
        })
        .detach();
        cx.on_blur(&password.focus_handle(cx), window, |this, _, cx| {
            let typed = this.password.read(cx).text().to_owned();
            this.set_password(&typed, cx);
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
            focus,
            name,
            password,
            dragging: Rc::default(),
            device_menu: MenuFade::default(),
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

    /// `input`, where Return or Escape leaves it, which gives what's typed.
    fn field(&self, input: &Entity<TextInput>, cx: &mut Context<Self>) -> Div {
        div()
            .key_context(FIELD)
            .on_action(cx.listener(|this, _: &Leave, window, _| window.focus(&this.focus)))
            .w(FIELD_WIDTH)
            .child(input.clone())
    }

    /// Whether the menu of devices is open.
    #[cfg(test)]
    pub fn device_menu_open(&self) -> bool {
        self.device_menu.is_open()
    }

    /// The button that says the device it acts as, which opens the menu of
    /// them.
    fn device_picker(&self, cx: &mut Context<Self>) -> Popover {
        let button = Button::new("device", self.settings.device.name())
            .icon_right("chevron-up-down")
            .small()
            .w(FIELD_WIDTH)
            .on_click(cx.listener(|this, _, _, cx| {
                this.device_menu.set_open(true, cx);
                cx.notify();
            }));
        let below = ComponentSize::Small.pick(controls::HEIGHT) + menu::GAP;
        let picker = Popover::new("device-backdrop", button)
            .anchor(Corner::TopRight, point(FIELD_WIDTH, below))
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.device_menu.set_open(false, cx);
                cx.notify();
            }));
        match self.device_menu.drawn(cx) {
            true => picker.menu(self.device_menu(cx), self.device_menu),
            false => picker,
        }
    }

    /// Every device it can act as, with its model, the one it acts as
    /// checked: one clicked is picked, and the menu closes.
    fn device_menu(&self, cx: &mut Context<Self>) -> Panel {
        let rows = Device::ALL.into_iter().enumerate().map(|(at, device)| {
            MenuRow::new(("device", at), device.name())
                .checked(device == self.settings.device)
                .detail(device.model())
                .small()
                .mx_1()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.device_menu.set_open(false, cx);
                    this.pick_device(device, cx);
                    cx.notify();
                }))
        });
        Panel::new()
            .occlude()
            .small()
            .w(DEVICE_MENU_WIDTH)
            .max_h(menu::MAX_HEIGHT)
            .scrollable()
            .py(menu::PADDING)
            .children(rows.collect::<Vec<_>>())
    }

    fn device_section(&self, cx: &mut Context<Self>) -> FormGroup {
        let this = cx.entity().downgrade();
        let sign_ins = SignIn::ALL.map(|sign_in| (sign_in, sign_in.name()));
        let sign_in = Segmented::new("sign-in", &sign_ins, self.settings.sign_in)
            .small()
            .on_select(move |&sign_in, _, cx| {
                let _ = this.update(cx, |this, cx| this.pick_sign_in(sign_in, cx));
            });
        let password = (self.settings.sign_in == SignIn::Password)
            .then(|| FormRow::new("Password", self.field(&self.password, cx)).small());
        group("Device")
            .child(FormRow::new("Name", self.field(&self.name, cx)).small())
            .child(FormRow::new("Device", self.device_picker(cx)).small())
            .child(FormRow::new("Sign-in", sign_in).small())
            .children(password)
    }

    fn identity_section(&self, theme: &Theme) -> FormGroup {
        let device = format!(
            "{} ({})",
            self.settings.device.name(),
            self.settings.device.model()
        );
        let mut group = group("Identity")
            .child(info(theme, "Name", self.settings.name.clone()))
            .child(info(theme, "Device", device));
        match &self.airplay {
            Ok(airplay) => {
                let at = airplay.address();
                group = group
                    .child(info(theme, "Id", airplay.identity().id))
                    .child(info(theme, "Addresses", addresses(at.ip()).join(", ")))
                    .child(info(theme, "Port", at.port().to_string()));
            }
            Err(err) => group = group.child(warning(theme, err.clone())),
        }
        match &self.unannounced {
            Some(err) => group.child(warning(theme, format!("Not announced: {err}"))),
            None if !self.setup.announces => group.child(warning(theme, "Not announced".into())),
            None => group,
        }
    }

    fn paired_section(&self, theme: &Theme, cx: &mut Context<Self>) -> FormGroup {
        let ids = self
            .airplay
            .as_ref()
            .map(|airplay| paired_ids(&airplay.identity()))
            .unwrap_or_default();
        let group = group("Paired senders");
        if ids.is_empty() {
            return group.child(note(theme, "None"));
        }
        group.children(ids.into_iter().enumerate().map(|(at, id)| {
            let forgotten = id.clone();
            let forget = Button::new(("forget", at), "Forget")
                .small()
                .on_click(cx.listener(move |this, _, _, cx| this.forget(&forgotten, cx)));
            FormRow::new(id, forget).small()
        }))
    }

    fn session_section(&self, theme: &Theme) -> FormGroup {
        let session = self.session.get();
        let mut group = group("Session");
        if let Some(pin) = &session.pin {
            let pin = div()
                .text_size(px(32.))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme.accent)
                .child(pin.clone());
            group = group.child(FormRow::new("PIN", pin).small());
        }
        let none = || "None".to_owned();
        group = group
            .child(info(
                theme,
                "Sender",
                session.sender.clone().unwrap_or_else(none),
            ))
            .child(info(theme, "Connections", session.connections.to_string()));
        let Some(item) = session.playing() else {
            return group.child(info(theme, "URL", none()));
        };
        group = group
            .child(info(theme, "URL", item.url.clone()))
            .child(info(theme, "Rate", format!("{}", session.rate)));
        let group = match &session.playback {
            Some(playback) => played(group, theme, playback, Instant::now()),
            None => group
                .child(info(theme, "Told", position(item.position)))
                .child(FormRow::new("State", badge("Loading")).small()),
        };
        let picture = self.video.picture().map(|(width, height, light)| {
            info(
                theme,
                "Picture",
                format!("{width}×{height}, {}", light.said()),
            )
        });
        group.children(picture)
    }

    fn network_section(&self, theme: &Theme, cx: &mut Context<Self>) -> FormGroup {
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
        let this = cx.entity().downgrade();
        let slider = Slider::new(
            "speed",
            self.settings.speed.share() as f32,
            Rc::clone(&self.dragging),
        )
        .small()
        .on_change(move |slid, _, cx| {
            let speed = Speed::at(f64::from(slid.value));
            let done = slid.slide == Slide::End;
            let _ = this.update(cx, |this, cx| this.set_speed(speed, done, cx));
        });
        let cut = Button::new("cut", if cut { "Connect" } else { "Cut" })
            .small()
            .on_click(cx.listener(move |this, _, _, cx| this.set_cut(!cut, cx)));
        group("Network")
            .child(info(theme, "Speed", speed))
            .child(
                row()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(slider))
                    .child(cut),
            )
            .child(info(theme, "Throughput", measured))
    }

    fn graphs_section(&self, theme: &Theme) -> Option<Div> {
        if self.history.samples().is_empty() {
            return None;
        }
        let graphs = self.history.graphs(Instant::now());
        let group = group("Graphs")
            .children(graphs.map(|graph| row().child(graph.view(theme))))
            .child(row().child(graphs::axis(theme)));
        Some(div().debug_selector(|| "graphs".into()).child(group))
    }

    /// The stream: its versions, the one playing marked; what's decoded;
    /// and the pictures dropped.
    fn stream_section(&self, theme: &Theme) -> FormGroup {
        let session = self.session.get();
        let group = group("Stream");
        let Some(playback) = &session.playback else {
            return group.child(note(theme, "None"));
        };
        let screen = session.screen.as_ref().map(|Shared(screen)| screen);
        let playing = screen.and_then(|screen| screen.playing());
        let streams = screen.map(|screen| screen.streams()).unwrap_or_default();
        let accent = theme.accent;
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
                .when(shown, |line| line.text_color(accent))
                .child(mark)
                .child(div().flex_1().min_w_0().child(version_said(version)))
        });
        group
            .child(
                row()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .text_xs()
                    .children(versions),
            )
            .children(
                streams
                    .video
                    .map(|video| info(theme, "Video", video_said(&video))),
            )
            .children(
                streams
                    .sound
                    .map(|sound| info(theme, "Sound", sound_said(&sound))),
            )
            .children(screen.map(|screen| info(theme, "Dropped", frames(screen.dropped()))))
    }

    fn fetches_section(&self, theme: &Theme) -> FormGroup {
        let session = self.session.get();
        let mut group = group("Fetched");
        if let Some(Shared(screen)) = &session.screen {
            group = group.children(screen.skipped().iter().map(|skipped| {
                warning(
                    theme,
                    format!("{}: not decoded, {}", skipped.name, skipped.why),
                )
            }));
        }
        let Some(playback) = session.playback else {
            return group.child(note(theme, "None"));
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
        let fetched = playback
            .fetches
            .iter()
            .take(LISTED)
            .map(|fetched| fetch_line(theme, fetched, &playback));
        group.child(
            row()
                .flex()
                .flex_col()
                .gap_0p5()
                .children(fetching)
                .children(fetched),
        )
    }

    /// A key the window has, as no control took it: Tab and ⇧Tab go
    /// through its controls.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.key == "tab" && !(key.modifiers.secondary() || key.modifiers.alt) {
            focus::tab(!key.modifiers.shift, window, cx);
            cx.stop_propagation();
        }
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

/// What `playback` does at `now`, in `group`: its state, where it is of
/// how long it is, and how much is loaded ahead of the most it loads.
fn played(group: FormGroup, theme: &Theme, playback: &Playback, now: Instant) -> FormGroup {
    let state = state(playback, now);
    let at = playback.position(now);
    let length = playback
        .duration
        .map_or_else(|| "?".to_owned(), |duration| format!("{duration:.1} s"));
    let ahead = playback.ahead(now);
    let mut group = group
        .child(FormRow::new("State", badge(state)).small())
        .child(
            FormRow::new(
                "Position",
                gauge(
                    theme,
                    format!("{at:.1} of {length}"),
                    through(playback, now),
                ),
            )
            .small(),
        )
        .child(
            FormRow::new(
                "Ahead",
                gauge(theme, format!("{ahead:.1} s"), Some(loaded(playback, now))),
            )
            .small(),
        );
    if let Some(version) = playback.version.and_then(|at| playback.versions.get(at)) {
        let mut said = rate(version.bandwidth as f64);
        if let Some((width, height)) = version.resolution {
            said = format!("{width}×{height}, {said}");
        }
        group = group.child(info(theme, "Version", said));
    } else if let Some(bitrate) = playback.bitrate {
        group = group.child(info(theme, "Bitrate", rate(bitrate)));
    }
    match &playback.failed {
        Some(failed) => group.child(warning(theme, failed.to_string())),
        None => group,
    }
}

/// How far through what plays it is at `now`, as a share of how long it
/// is: none where that isn't known.
fn through(playback: &Playback, now: Instant) -> Option<f64> {
    playback
        .duration
        .filter(|duration| *duration > 0.0)
        .map(|duration| playback.position(now) / duration)
}

/// How much is loaded ahead at `now`, as a share of the most it loads.
fn loaded(playback: &Playback, now: Instant) -> f64 {
    playback.ahead(now) / loader::AHEAD
}

/// The color of the badge of a state, as `state` says it: green playing,
/// red failed, gray paused or ended, and orange loading or waiting.
fn state_color(state: &str) -> u32 {
    match state {
        "Playing" => system::light::GREEN,
        "Failed" => system::light::RED,
        "Paused" | "Ended" => system::light::GRAY,
        _ => system::light::ORANGE,
    }
}

/// A state, as `state` says it, in its badge.
fn badge(state: &'static str) -> Badge {
    Badge::label(state, gpui::rgb(state_color(state))).small()
}

/// `said`, after a meter filled `share` of the way, if there's one.
fn gauge(theme: &Theme, said: String, share: Option<f64>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .children(share.map(|share| Meter::new(share as f32).small().w(METER_WIDTH)))
        .child(value(theme, said))
}

/// A fetch, as it's listed: what, of which version, how much, how long
/// and how fast; or why it failed.
fn fetch_line(theme: &Theme, fetched: &Fetched, playback: &Playback) -> Div {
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
        Some(_) => line.text_color(theme.danger),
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
        .child(cell(76., speed))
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
        let theme = Theme::get(window, cx);
        let left = column("left", LEFT_WIDTH)
            .child(self.device_section(cx))
            .child(self.identity_section(&theme))
            .child(self.paired_section(&theme, cx))
            .child(self.network_section(&theme, cx));
        let right = column("right", RIGHT_WIDTH)
            .child(self.session_section(&theme))
            .children(self.graphs_section(&theme))
            .child(self.stream_section(&theme))
            .child(self.fetches_section(&theme));
        div()
            .key_context("PlayCast")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            // The mouse takes the focus ring away till keys move again.
            .capture_any_mouse_down(|_, window, cx| focus::pressed(window, cx))
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .text_sm()
            .child(left)
            .child(
                self.video
                    .render(&self.session.get(), Instant::now(), window),
            )
            .child(right)
    }
}

/// A column beside the video, `width` wide, its groups one under another,
/// scrolled where they're taller than the window.
fn column(id: &'static str, width: Pixels) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || format!("{id}-column"))
        .w(width)
        .h_full()
        .flex_none()
        .overflow_y_scroll()
        .p_3()
        .flex()
        .flex_col()
        .gap_4()
}

/// A group of the left column's, under `title`.
fn group(title: &'static str) -> FormGroup {
    FormGroup::new().title(title).small()
}

/// A row of a group's that isn't a form's: as much room around it.
fn row() -> Div {
    div().px_2p5().py_1p5()
}

/// What `label` is: `value`.
fn info(theme: &Theme, label: &'static str, said: String) -> FormRow {
    FormRow::new(label, value(theme, said)).small()
}

/// A value, at the end of its row: no wider than leaves its label room.
fn value(theme: &Theme, said: String) -> Div {
    div()
        .min_w_0()
        .max_w(VALUE_WIDTH)
        .text_right()
        .text_xs()
        .text_color(theme.text_muted)
        .child(said)
}

/// A row that says there's nothing.
fn note(theme: &Theme, said: &'static str) -> Div {
    row().text_xs().text_color(theme.text_muted).child(said)
}

/// A row that says what's wrong.
fn warning(theme: &Theme, said: String) -> Div {
    row().text_xs().text_color(theme.danger).child(said)
}

/// A text field of one line, small, saying `text`, and `placeholder`
/// while empty.
fn field(text: &str, placeholder: &'static str, cx: &mut Context<TextInput>) -> TextInput {
    let mut field = TextInput::new(placeholder, cx).small();
    field.set_text(text.to_owned(), cx);
    field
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
