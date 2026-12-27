//! The window of PlayCast, with three columns.
//!
//! - The left column has the settings of the device. These are its kind, its
//!   capabilities as a Plays, its identity, the paired senders and the
//!   emulated network.
//! - The center column has the video, which is black until there is a picture.
//!   The log is under it, and can slide out of view.
//! - The right column has the actions of the senders, the graphs of the last 2
//!   minutes, the stream and the list of fetches.
//!
//! The user can fold each group of a column to its heading.

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, Corner, Div, ElementId, Entity, FocusHandle,
    Focusable, Hsla, IntoElement, KeyBinding, KeyDownEvent, ParentElement, Pixels, Render,
    ScrollStrategy, SharedString, Styled, Task, TitlebarOptions, UniformListScrollHandle, Window,
    WindowBounds, WindowOptions, actions, div, point, prelude::*, px, size, uniform_list,
};
use log::Level;
use network::clock::Clock;
use peers::{Capabilities, Codec, Hdr};
use ui::components::{
    Badge, Button, ComponentSize, FormGroup, FormRow, Icon, MenuFade, MenuRow, Meter, Panel,
    Popover, Segmented, Sizable, Slide, Slider, Switch,
};
use ui::fade::{Fade, Fades};
use ui::focus::{self, KeyFocus};
use ui::text_input::{self, TextInput};
use ui::theme::controls::BUTTON_ICON;
use ui::theme::text::TextStyle;
use ui::theme::{
    Theme, UiFont, controls, menu, pick_ui_font, radius, refresh_system_colors, system,
};

use crate::airplay::{AirPlay, paired_ids};
use crate::chromecast::Chromecast;
use crate::decode::{SoundStream, VideoStream};
use crate::device::{Device, Kind, SignIn};
use crate::dlna::Dlna;
use crate::fetch::Fetched;
use crate::graphs::{self, History, Sample};
use crate::kept::{self, CastIdentity, Folder, Layout, Pane, PlaysIdentity, Settings};
use crate::loader::Version;
use crate::loader::{self, Playback};
use crate::logged::{Line, Logged};
use crate::plays::Plays;
use crate::session::{Given, Session, Shared, Shown, Taken};
use crate::speaker::{self, Speaker};
use crate::speed::{Late, MAX_SPEED, MIN_SPEED, Network, Speed, rate};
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

/// The window's app_id on Wayland and WM_CLASS on X11, by which Linux
/// finds its desktop file, `resources/linux/playcast.desktop`, and its
/// icon.
const APP_ID: &str = "playcast";

/// How wide the left column is, what it acts as and on what network.
const LEFT_WIDTH: Pixels = px(340.);

/// How wide the right column is, what it plays.
const RIGHT_WIDTH: Pixels = px(380.);

/// How near a mark on the speed's slider it lands on the mark.
const SNAP: Pixels = px(6.);

/// How wide a text field is, and the device's dropdown.
const FIELD_WIDTH: Pixels = px(200.);

/// How wide the device's menu is.
const DEVICE_MENU_WIDTH: Pixels = px(280.);

/// How wide a value is at most, which leaves its label room.
const VALUE_WIDTH: Pixels = px(220.);

/// How wide a meter is before what it measures.
const METER_WIDTH: Pixels = px(64.);

/// How tall the log's heading is, which stays, and its lines, which slide
/// down out of view.
const LOG_HEADING: Pixels = px(30.);
const LOG_HEIGHT: Pixels = px(200.);

/// How tall the bar along the window's bottom is, with the buttons that
/// show and hide the panels.
const STATUS_BAR: Pixels = px(28.);

/// How wide a log line's time is, its level, and what logged it at most.
const LOG_TIME_WIDTH: Pixels = px(64.);
const LOG_LEVEL_WIDTH: Pixels = px(40.);
const LOG_TARGET_WIDTH: Pixels = px(160.);

/// What a text field's in, where Return and Escape leave it.
const FIELD: &str = "PlayCastField";

/// The screens a Plays can say it has, as the Plays group offers them.
const SCREENS: [(Option<(u32, u32)>, &str); 5] = [
    (None, "None"),
    (Some((1280, 720)), "720p"),
    (Some((1920, 1080)), "1080p"),
    (Some((3840, 2160)), "4K"),
    (Some((7680, 4320)), "8K"),
];

/// The sound a Plays can say it has, by its channels.
const CHANNELS: [(Option<u16>, &str); 4] = [
    (None, "None"),
    (Some(2), "Stereo"),
    (Some(6), "5.1"),
    (Some(8), "7.1"),
];

actions!(playcast, [Leave]);

/// Prepares the user interface. Call this function once, before [`open`].
///
/// It sets the font, the system colors, the fades and the keys of the text
/// fields as in Plays. It also lets Return and Escape leave a text field,
/// which applies the text.
pub fn set_up(cx: &mut App) {
    cx.set_global(UiFont(pick_ui_font(cx)));
    refresh_system_colors(cx);
    Fades::UI.set(cx);
    text_input::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("enter", Leave, Some(FIELD)),
        KeyBinding::new("escape", Leave, Some(FIELD)),
    ]);
}

/// The options to open the window with. [`Setup::app`] returns the options of
/// the program, and tests use their own.
pub struct Setup {
    /// The folder for the files of PlayCast. With `None`, nothing is saved.
    pub folder: Option<Folder>,
    /// The address that accepts connections.
    pub at: IpAddr,
    /// Whether the device is announced on the network.
    pub announces: bool,
    /// Whether sound plays through the default output.
    pub sound: bool,
    /// The lines for the log in the window.
    pub logged: Arc<Logged>,
}

impl Setup {
    /// Returns the options of the program, with `logged` as its log.
    ///
    /// They use the folder of the user and all network addresses. The device
    /// is announced, and sound plays.
    pub fn app(logged: Arc<Logged>) -> Self {
        Self {
            folder: Folder::user(),
            at: Ipv4Addr::UNSPECIFIED.into(),
            announces: true,
            sound: true,
            logged,
        }
    }
}

/// The device it is on the network.
enum Running {
    AirPlay(AirPlay),
    Dlna(Dlna),
    Chromecast(Chromecast),
    Plays(Plays),
}

/// `set` with `item` in it, or out of it.
fn toggle<T: Ord>(set: &mut std::collections::BTreeSet<T>, item: T, on: bool) {
    if on {
        set.insert(item);
    } else {
        set.remove(&item);
    }
}

/// Opens the window. A failure is only logged.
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
            app_id: Some(APP_ID.into()),
            focus: true,
            ..Default::default()
        },
        |window, cx| cx.new(|cx| PlayCast::new(setup, window, cx)),
    );
    if let Err(err) = opened {
        log::error!("could not open PlayCast's window: {err:#}");
    }
}

/// The view of the window, which also runs the emulated device.
pub struct PlayCast {
    setup: Setup,
    settings: Settings,
    session: Arc<Shown<Session>>,
    /// The device on the network, or why it isn't.
    device: Result<Running, String>,
    /// Who it was on AirPlay, on DLNA, on Google Cast and as a Plays, while
    /// it's another.
    airplay_identity: Option<airplay::receiver::Identity>,
    udn: Option<String>,
    cast_identity: Option<CastIdentity>,
    plays_identity: Option<PlaysIdentity>,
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
    /// Whether the slider of how late it answers is dragged.
    late_dragging: Rc<Cell<bool>>,
    /// Whether the menu of devices is open.
    device_menu: MenuFade,
    /// The groups folded, and which panels show.
    layout: Layout,
    /// How far each panel, in `Pane::ALL`'s order, is slid into view.
    slides: [Fade; 3],
    /// The lines the log shows, as of how many changes of what's logged.
    log_lines: Rc<Vec<Line>>,
    log_changes: Option<u64>,
    log_scroll: UniformListScrollHandle,
    /// Whether the mouse is over the log's heading, which lights it.
    log_over: bool,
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
    /// Creates the view, reads the saved settings, and starts the device.
    pub fn new(setup: Setup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = setup
            .folder
            .as_ref()
            .map(Settings::read)
            .unwrap_or_default();
        let layout = setup.folder.as_ref().map(Layout::read).unwrap_or_default();
        let (nudge, mut nudged) = mpsc::unbounded();
        setup.logged.watch(nudge.clone());
        let redraw = cx.spawn(async move |this, cx| {
            while nudged.next().await.is_some() {
                if this.update(cx, |this, cx| this.nudged(cx)).is_err() {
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
        let network = Network::new(settings.speed);
        network.set_late(settings.late);
        let mut this = Self {
            rate: speaker.as_ref().map_or(speaker::RATE, Speaker::rate),
            video: Video::new(speaker),
            session: Shown::new(Session::default(), nudge.clone()),
            network: Arc::new(network),
            setup,
            settings,
            history: History::default(),
            device: Err(String::new()),
            airplay_identity: None,
            udn: None,
            cast_identity: None,
            plays_identity: None,
            unannounced: None,
            focus,
            name,
            password,
            dragging: Rc::default(),
            late_dragging: Rc::default(),
            device_menu: MenuFade::default(),
            slides: Pane::ALL.map(|pane| Fade::new(layout.shows(pane))),
            layout,
            log_lines: Rc::default(),
            log_changes: None,
            log_scroll: UniformListScrollHandle::new(),
            log_over: false,
            nudge,
            _nudged: redraw,
            _ticks: ticks,
        };
        this.start();
        this
    }

    /// What plays changed: its sound plays, and it's drawn. The sound
    /// doesn't wait for that, as a window that's covered isn't drawn.
    fn nudged(&mut self, cx: &mut Context<Self>) {
        self.video.hear(&self.session.get());
        cx.notify();
    }

    /// Returns the current settings.
    #[cfg(test)]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Returns the running device if it is an AirPlay device.
    #[cfg(test)]
    pub fn airplay(&self) -> Option<&AirPlay> {
        match &self.device {
            Ok(Running::AirPlay(airplay)) => Some(airplay),
            _ => None,
        }
    }

    /// Returns the running device if it is a DLNA renderer.
    #[cfg(test)]
    pub fn dlna(&self) -> Option<&Dlna> {
        match &self.device {
            Ok(Running::Dlna(dlna)) => Some(dlna),
            _ => None,
        }
    }

    /// Returns the running device if it is a Google Cast device.
    #[cfg(test)]
    pub fn chromecast(&self) -> Option<&Chromecast> {
        match &self.device {
            Ok(Running::Chromecast(chromecast)) => Some(chromecast),
            _ => None,
        }
    }

    /// Returns the running device if it is a Plays.
    #[cfg(test)]
    pub fn plays(&self) -> Option<&Plays> {
        match &self.device {
            Ok(Running::Plays(plays)) => Some(plays),
            _ => None,
        }
    }

    /// Returns the emulated network that the device fetches media through.
    #[cfg(test)]
    pub fn network(&self) -> &Arc<Network> {
        &self.network
    }

    /// Adds a sample at the time `now` to the graphs, and draws the window
    /// again.
    ///
    /// The call has no effect if nothing plays.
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

    /// Returns the samples that the graphs show.
    #[cfg(test)]
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Go on the network as the settings say, in place of how it was: who
    /// it is on AirPlay, on DLNA, on Google Cast and as a Plays stays.
    fn start(&mut self) {
        match std::mem::replace(&mut self.device, Err(String::new())) {
            Ok(Running::AirPlay(airplay)) => self.airplay_identity = Some(airplay.identity()),
            Ok(Running::Dlna(dlna)) => self.udn = Some(dlna.udn().to_owned()),
            Ok(Running::Chromecast(chromecast)) => {
                self.cast_identity = Some(chromecast.identity().clone());
            }
            Ok(Running::Plays(plays)) => self.plays_identity = Some(plays.identity()),
            Err(_) => {}
        }
        self.session = Shown::new(Session::default(), self.nudge.clone());
        let folder = self.setup.folder.clone();
        let session = Arc::clone(&self.session);
        let network = Arc::clone(&self.network);
        let started = match self.settings.device.kind() {
            Kind::AirPlay(_) => {
                let identity = self.airplay_identity.take().unwrap_or_else(|| {
                    folder
                        .as_ref()
                        .map_or_else(airplay::receiver::Identity::new, kept::airplay_identity)
                });
                let at = self.setup.at;
                AirPlay::start(
                    &self.settings,
                    identity,
                    at,
                    folder,
                    session,
                    network,
                    self.rate,
                )
                .map(Running::AirPlay)
            }
            Kind::Dlna(_) => {
                let udn = self
                    .udn
                    .take()
                    .unwrap_or_else(|| folder.as_ref().map_or_else(kept::new_udn, kept::udn));
                let at = self.setup.at;
                let clock = Clock::system();
                Dlna::start(&self.settings, udn, at, session, network, self.rate, clock)
                    .map(Running::Dlna)
            }
            Kind::Chromecast => {
                let identity = match (self.cast_identity.take(), &folder) {
                    (Some(identity), _) => Ok(identity),
                    (None, Some(folder)) => CastIdentity::read(folder),
                    (None, None) => CastIdentity::new(),
                };
                let at = self.setup.at;
                let clock = Clock::system();
                identity
                    .and_then(|identity| {
                        Chromecast::start(
                            &self.settings,
                            identity,
                            at,
                            session,
                            network,
                            self.rate,
                            clock,
                        )
                    })
                    .map(Running::Chromecast)
            }
            Kind::Plays => {
                let identity = self.plays_identity.take().unwrap_or_else(|| {
                    folder
                        .as_ref()
                        .map_or_else(PlaysIdentity::new, kept::plays_identity)
                });
                let capabilities = self.settings.plays.clone();
                let at = self.setup.at;
                let clock = Clock::system();
                Plays::start(
                    identity,
                    capabilities,
                    at,
                    folder,
                    session,
                    network,
                    self.rate,
                    clock,
                )
                .map(Running::Plays)
            }
        };
        self.device = started.map_err(|err| format!("could not listen: {err}"));
        self.announce();
    }

    /// Announce it as it's named now.
    fn announce(&mut self) {
        self.unannounced = None;
        if !self.setup.announces {
            return;
        }
        let name = &self.settings.name;
        let announced = match &mut self.device {
            Ok(Running::AirPlay(airplay)) => airplay.announce(name).map_err(|err| err.to_string()),
            Ok(Running::Dlna(dlna)) => dlna.announce(name).map_err(|err| err.to_string()),
            Ok(Running::Chromecast(chromecast)) => {
                chromecast.announce(name).map_err(|err| err.to_string())
            }
            Ok(Running::Plays(plays)) => plays.announce(name).map_err(|err| err.to_string()),
            Err(_) => Ok(()),
        };
        if let Err(err) = announced {
            log::warn!("could not announce PlayCast: {err}");
            self.unannounced = Some(err);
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

    /// Changes the device to emulate. This saves the setting and restarts the
    /// device.
    pub fn pick_device(&mut self, device: Device, cx: &mut Context<Self>) {
        if device == self.settings.device {
            return;
        }
        self.settings.device = device;
        self.keep();
        self.start();
        cx.notify();
    }

    /// Changes the way senders sign in. This saves the setting and restarts
    /// the device.
    pub fn pick_sign_in(&mut self, sign_in: SignIn, cx: &mut Context<Self>) {
        if sign_in == self.settings.sign_in {
            return;
        }
        self.settings.sign_in = sign_in;
        self.keep();
        self.start();
        cx.notify();
    }

    /// Changes the name of the device. This saves the setting and announces
    /// the device again.
    ///
    /// If `name` is empty, the old name stays and the text field shows it
    /// again.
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

    /// Changes the password and saves it. A running AirPlay device that uses a
    /// password asks for the new one from now on.
    pub fn set_password(&mut self, password: &str, cx: &mut Context<Self>) {
        if password == self.settings.password {
            return;
        }
        password.clone_into(&mut self.settings.password);
        self.keep();
        if let Ok(Running::AirPlay(airplay)) = &self.device
            && self.settings.sign_in == SignIn::Password
        {
            airplay.change_password(password);
        }
        cx.notify();
    }

    /// Changes the speed limit of the emulated network.
    ///
    /// The setting is saved only if `done` is `true`. Pass `false` while the
    /// user drags the slider.
    pub fn set_speed(&mut self, speed: Speed, done: bool, cx: &mut Context<Self>) {
        self.network.set_speed(speed);
        self.settings.speed = speed;
        if done {
            self.keep();
        }
        cx.notify();
    }

    /// Changes the delay of the answers to senders.
    ///
    /// The setting is saved only if `done` is `true`. Pass `false` while the
    /// user drags the slider.
    pub fn set_late(&mut self, late: Late, done: bool, cx: &mut Context<Self>) {
        self.network.set_late(late);
        self.settings.late = late;
        if done {
            self.keep();
        }
        cx.notify();
    }

    /// Cuts the emulated network, or connects it again. This is not saved, so
    /// the network is connected at the next start.
    pub fn set_cut(&mut self, cut: bool, cx: &mut Context<Self>) {
        self.network.set_cut(cut);
        cx.notify();
    }

    /// Removes the pairing with the sender `id`. Only AirPlay devices and a
    /// Plays have paired senders.
    pub fn forget(&mut self, id: &str, cx: &mut Context<Self>) {
        match &self.device {
            Ok(Running::AirPlay(airplay)) => airplay.forget(id),
            Ok(Running::Plays(plays)) => plays.forget(id),
            // None pairs with a DLNA renderer or a Google Cast device.
            Ok(Running::Dlna(_) | Running::Chromecast(_)) | Err(_) => {}
        }
        cx.notify();
    }

    /// Gives the Google Cast device a new certificate and restarts it.
    ///
    /// The device keeps its id. To a sender that knows the old certificate, it
    /// now looks like a device after a reset, or like another device that uses
    /// its id. The call has no effect for other kinds of device.
    pub fn change_certificate(&mut self, cx: &mut Context<Self>) {
        let Ok(Running::Chromecast(chromecast)) = &self.device else {
            return;
        };
        match CastIdentity::new() {
            Ok(new) => {
                let identity = CastIdentity {
                    id: chromecast.id().to_owned(),
                    ..new
                };
                if let Some(folder) = &self.setup.folder {
                    identity.keep(folder);
                }
                // Let go of here, so it isn't who it's again.
                self.device = Err(String::new());
                self.cast_identity = Some(identity);
                self.start();
            }
            Err(err) => log::warn!("could not make a certificate: {err}"),
        }
        cx.notify();
    }

    /// Changes the capabilities that the device reports as a Plays, and saves
    /// them.
    ///
    /// If the device cannot report them, it logs this and keeps the old ones.
    pub fn set_capabilities(&mut self, capabilities: Capabilities, cx: &mut Context<Self>) {
        if capabilities == self.settings.plays {
            return;
        }
        if let Ok(Running::Plays(plays)) = &mut self.device
            && let Err(err) = plays.set_capabilities(capabilities.clone())
        {
            log::warn!("could not say what PlayCast can do: {err}");
            // Shown as it still says it.
            cx.notify();
            return;
        }
        self.settings.plays = capabilities;
        self.keep();
        cx.notify();
    }

    /// Change what it says it can do as a Plays with `change`.
    fn change_capabilities(
        &mut self,
        change: impl FnOnce(&mut Capabilities),
        cx: &mut Context<Self>,
    ) {
        let mut capabilities = self.settings.plays.clone();
        change(&mut capabilities);
        self.set_capabilities(capabilities, cx);
    }

    /// `input`, where Return or Escape leaves it, which gives what's typed.
    fn field(&self, input: &Entity<TextInput>, cx: &mut Context<Self>) -> Div {
        div()
            .key_context(FIELD)
            .on_action(cx.listener(|this, _: &Leave, window, _| window.focus(&this.focus)))
            .w(FIELD_WIDTH)
            .child(input.clone())
    }

    /// Returns `true` if the device menu is open.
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
        match self.device_menu.is_visible(cx) {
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
        Panel::menu()
            .small()
            .w(DEVICE_MENU_WIDTH)
            .max_h(menu::MAX_HEIGHT)
            .scrollable()
            .py(menu::PADDING)
            .children(rows.collect::<Vec<_>>())
    }

    /// What it acts as, by what name, and how AirPlay senders sign in: a
    /// Plays always shows a PIN, and the others take anyone.
    fn device_section(&self, cx: &mut Context<Self>) -> FormGroup {
        let group = self
            .group("Device", cx)
            .child(FormRow::new("Name", self.field(&self.name, cx)).small())
            .child(FormRow::new("Device", self.device_picker(cx)).small());
        if self.settings.device.airplay().is_none() {
            return group;
        }
        let this = cx.entity().downgrade();
        let sign_ins = SignIn::ALL.map(|sign_in| (sign_in, sign_in.name()));
        let sign_in = Segmented::new("sign-in", &sign_ins, self.settings.sign_in)
            .small()
            .on_select(move |&sign_in, _, cx| {
                let _ = this.update(cx, |this, cx| this.pick_sign_in(sign_in, cx));
            });
        let password = (self.settings.sign_in == SignIn::Password)
            .then(|| FormRow::new("Password", self.field(&self.password, cx)).small());
        group
            .child(FormRow::new("Sign-in", sign_in).small())
            .children(password)
    }

    /// What it says it can do as a Plays, which senders cast by: the codecs
    /// it decodes, the HDR its screen shows, its screen and its sound.
    /// None as any other device.
    fn plays_section(&self, cx: &mut Context<Self>) -> Option<FormGroup> {
        (self.settings.device == Device::Plays).then_some(())?;
        let told = &self.settings.plays;
        let codecs = Codec::ALL.into_iter().map(|codec| {
            let on = told.decodes(codec);
            let id = ElementId::Name(format!("decodes-{}", codec.key()).into());
            let switch =
                Switch::new(id, on).on_toggle(cx.listener(move |this, &on: &bool, _, cx| {
                    this.change_capabilities(|told| toggle(&mut told.decodes, codec, on), cx);
                }));
            FormRow::new(codec.name(), switch).small()
        });
        let codecs: Vec<FormRow> = codecs.collect();
        let hdr = Hdr::ALL.into_iter().map(|hdr| {
            let on = told.hdr.contains(&hdr);
            let id = ElementId::Name(format!("hdr-{}", hdr.key()).into());
            let switch =
                Switch::new(id, on).on_toggle(cx.listener(move |this, &on: &bool, _, cx| {
                    this.change_capabilities(|told| toggle(&mut told.hdr, hdr, on), cx);
                }));
            FormRow::new(hdr.name(), switch).small()
        });
        let hdr: Vec<FormRow> = hdr.collect();
        let this = cx.entity().downgrade();
        let screen = Segmented::new("screen", &SCREENS, told.screen)
            .small()
            .on_select(move |&screen, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.change_capabilities(|told| told.screen = screen, cx);
                });
            });
        let this = cx.entity().downgrade();
        let channels = Segmented::new("channels", &CHANNELS, told.channels)
            .small()
            .on_select(move |&channels, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.change_capabilities(|told| told.channels = channels, cx);
                });
            });
        Some(
            self.group("Plays", cx)
                .children(codecs)
                .children(hdr)
                .child(FormRow::new("Screen", screen).small())
                .child(FormRow::new("Sound", channels).small()),
        )
    }

    fn identity_section(&self, theme: &Theme, cx: &mut Context<Self>) -> FormGroup {
        let device = format!(
            "{} ({})",
            self.settings.device.name(),
            self.settings.device.model()
        );
        let mut group = self
            .group("Identity", cx)
            .child(info(theme, "Name", self.settings.name.clone()))
            .child(info(theme, "Device", device));
        let on = match &self.device {
            Ok(Running::AirPlay(airplay)) => Ok((airplay.identity().id, airplay.address().port())),
            Ok(Running::Dlna(dlna)) => Ok((dlna.udn().to_owned(), dlna.address().port())),
            Ok(Running::Chromecast(chromecast)) => {
                Ok((chromecast.id().to_owned(), chromecast.address().port()))
            }
            Ok(Running::Plays(plays)) => Ok((plays.id().to_owned(), plays.port())),
            Err(err) => Err(err.clone()),
        };
        match on {
            Ok((id, port)) => {
                group = group
                    .child(info(theme, "Id", id))
                    .child(info(
                        theme,
                        "Addresses",
                        addresses(self.setup.at).join(", "),
                    ))
                    .child(info(theme, "Port", port.to_string()));
            }
            Err(err) => group = group.child(warning(theme, err)),
        }
        if let Ok(Running::Chromecast(chromecast)) = &self.device {
            let change = Button::new("change-certificate", "Change")
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.change_certificate(cx)));
            group = group
                .child(info(
                    theme,
                    "Certificate",
                    chromecast.fingerprint().to_string(),
                ))
                .child(FormRow::new("New certificate", change).small());
        }
        match &self.unannounced {
            Some(err) => group.child(warning(theme, format!("Not announced: {err}"))),
            None if !self.setup.announces => group.child(warning(theme, "Not announced".into())),
            None => group,
        }
    }

    /// The senders paired with it, each by its id, or a Plays by the name
    /// it said, each with a button to forget it. None as a DLNA renderer or
    /// a Google Cast device, which none pairs with.
    fn paired_section(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<FormGroup> {
        let paired: Vec<(String, String)> = match &self.device {
            Ok(Running::AirPlay(airplay)) => paired_ids(&airplay.identity())
                .into_iter()
                .map(|id| (id.clone(), id))
                .collect(),
            Ok(Running::Plays(plays)) => plays
                .identity()
                .senders
                .into_iter()
                .map(|(sender, name)| (sender.id.clone(), name.unwrap_or(sender.id)))
                .collect(),
            Ok(Running::Dlna(_) | Running::Chromecast(_)) => return None,
            Err(_) => Vec::new(),
        };
        let group = self.group("Paired senders", cx);
        if paired.is_empty() {
            return Some(group.child(note(theme, "None")));
        }
        Some(
            group.children(paired.into_iter().enumerate().map(|(at, (id, shown))| {
                let forget = Button::new(("forget", at), "Forget")
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| this.forget(&id, cx)));
                FormRow::new(shown, forget).small()
            })),
        )
    }

    fn session_section(&self, theme: &Theme, cx: &mut Context<Self>) -> FormGroup {
        let session = self.session.get();
        let mut group = self.group("Session", cx);
        if let Some(pin) = &session.pin {
            let pin = div()
                .text_size(px(32.))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme.accent)
                .child(pin.clone());
            group = group.child(FormRow::new("PIN", pin).small());
        }
        if let Some(pairing) = &session.pairing {
            group = group.child(info(theme, "Pairing", pairing.clone()));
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
                format!("{width}×{height}, {}", light.label()),
            )
        });
        let taken = session.taken.iter().flat_map(Taken::rows);
        let given = session.given.iter().flat_map(Given::rows);
        group
            .children(picture)
            .children(given.map(|(what, said)| info(theme, what, said)))
            .children(taken.map(|(what, said)| info(theme, what, said)))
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
        let marks = Rc::new(self.speed_marks());
        let notches: Vec<f32> = marks.iter().map(|mark| mark.at).collect();
        let slider = Slider::new(
            "speed",
            self.settings.speed.share() as f32,
            Rc::clone(&self.dragging),
        )
        .small()
        .notches(notches.clone())
        .snap(notches, SNAP)
        .tip({
            let marks = Rc::clone(&marks);
            move |at| {
                Some(
                    Mark::find(&marks, at)
                        .map_or_else(|| Speed::at(f64::from(at)).name(), |mark| mark.said.clone())
                        .into(),
                )
            }
        })
        .on_change(move |slid, _, cx| {
            let speed = Mark::find(&marks, slid.value).map_or_else(
                || Speed::at(f64::from(slid.value)),
                |mark| Speed::Limited(mark.bits),
            );
            let done = slid.slide == Slide::End;
            let _ = this.update(cx, |this, cx| this.set_speed(speed, done, cx));
        });
        let cut = Button::new("cut", if cut { "Connect" } else { "Cut" })
            .small()
            .on_click(cx.listener(move |this, _, _, cx| this.set_cut(!cut, cx)));
        let late = self.settings.late;
        let this = cx.entity().downgrade();
        let late_slider = Slider::new("late", late.share() as f32, Rc::clone(&self.late_dragging))
            .small()
            .on_change(move |slid, _, cx| {
                let late = Late::at(f64::from(slid.value));
                let done = slid.slide == Slide::End;
                let _ = this.update(cx, |this, cx| this.set_late(late, done, cx));
            });
        self.group("Network", cx)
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
            .child(info(theme, "Answers", late.name()))
            .child(row().child(late_slider))
    }

    /// The marks on the speed's slider: each version's bitrate in what
    /// plays, or its own where it has none, as far as the slider goes.
    fn speed_marks(&self) -> Vec<Mark> {
        let session = self.session.get();
        let Some(playback) = &session.playback else {
            return Vec::new();
        };
        let marks: Vec<(f64, String)> = if playback.versions.is_empty() {
            playback
                .bitrate
                .map(|bits| (bits, rate(bits)))
                .into_iter()
                .collect()
        } else {
            playback
                .versions
                .iter()
                .enumerate()
                .map(|(at, version)| (version.bandwidth as f64, mark_said(at, version)))
                .collect()
        };
        marks
            .into_iter()
            .filter(|&(bits, _)| (MIN_SPEED..MAX_SPEED).contains(&bits))
            .map(|(bits, said)| Mark {
                at: Speed::Limited(bits).share() as f32,
                bits,
                said,
            })
            .collect()
    }

    fn graphs_section(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        if self.history.samples().is_empty() {
            return None;
        }
        let graphs = self.history.graphs(Instant::now());
        let group = self
            .group("Graphs", cx)
            .children(graphs.map(|graph| row().child(graph.view(theme))))
            .child(row().child(graphs::axis(theme)));
        Some(div().debug_selector(|| "graphs".into()).child(group))
    }

    /// The stream: its versions, the one playing marked; what's decoded;
    /// and the pictures dropped.
    fn stream_section(&self, theme: &Theme, cx: &mut Context<Self>) -> FormGroup {
        let session = self.session.get();
        let group = self.group("Stream", cx);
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

    fn fetches_section(&self, theme: &Theme, cx: &mut Context<Self>) -> FormGroup {
        let session = self.session.get();
        let mut group = self.group("Fetched", cx);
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

    /// A group of a column's, under `title`, which folds to it.
    fn group(&self, title: &'static str, cx: &mut Context<Self>) -> FormGroup {
        let this = cx.entity().downgrade();
        FormGroup::new().title(title).small().foldable(
            SharedString::from(format!("fold-{title}")),
            !self.layout.folded.contains(title),
            move |&open, _, cx| {
                let _ = this.update(cx, |this, cx| this.fold(title, open, cx));
            },
        )
    }

    /// Opens the group with the heading `title`, or folds it to its heading.
    /// This is saved with the layout.
    pub fn fold(&mut self, title: &str, open: bool, cx: &mut Context<Self>) {
        let changed = match open {
            true => self.layout.folded.remove(title),
            false => self.layout.folded.insert(title.to_owned()),
        };
        if changed {
            self.keep_layout();
            cx.notify();
        }
    }

    /// Slides `pane` into view or out of view. This is saved with the layout.
    pub fn show(&mut self, pane: Pane, shown: bool, cx: &mut Context<Self>) {
        if !self.layout.show(pane, shown) {
            return;
        }
        self.slides[pane as usize].show(shown, ui::now(cx), Fades::get(cx));
        self.keep_layout();
        cx.notify();
    }

    /// Show `pane` if it's hidden, or hide it.
    fn toggle(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.show(pane, !self.layout.shows(pane), cx);
    }

    /// How far `pane` is slid into view, from none to all of it.
    fn slid(&self, pane: Pane, now: Instant) -> f32 {
        self.slides[pane as usize].at(now)
    }

    /// Keep how the window's laid out, as it's changed.
    fn keep_layout(&self) {
        if let Some(folder) = &self.setup.folder
            && let Err(err) = self.layout.write(folder)
        {
            log::warn!("could not keep PlayCast's layout: {err}");
        }
    }

    /// The log, under the video: its heading, which stays, and its lines,
    /// slid up into view as far as they are.
    fn log_panel(&mut self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.sync_log();
        let shown = self.slid(Pane::Log, ui::now(cx));
        div()
            .debug_selector(|| "log".into())
            .flex_none()
            .flex()
            .flex_col()
            .bg(theme.background)
            .child(self.log_heading(theme, window, cx))
            .children((shown > 0.).then(|| self.log_body(theme, shown)))
    }

    /// Take the lines logged, if they changed: the newest come into view,
    /// unless the log's scrolled up from them.
    fn sync_log(&mut self) {
        let since = self.log_changes.unwrap_or(u64::MAX);
        let Some((changes, lines)) = self.setup.logged.since(since) else {
            return;
        };
        let scrolled = self.log_scroll.0.borrow().base_handle.clone();
        let at_end = -scrolled.offset().y >= scrolled.max_offset().height - px(1.);
        self.log_changes = Some(changes);
        self.log_lines = Rc::new(lines);
        if at_end && let Some(last) = self.log_lines.len().checked_sub(1) {
            self.log_scroll.scroll_to_item(last, ScrollStrategy::Bottom);
        }
    }

    /// The log's heading: a click on its title slides the lines down out
    /// of view, or up into it. It says how many there are, and how many
    /// are errors and warnings, with Copy and Clear.
    fn log_heading(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let count = |level| {
            self.log_lines
                .iter()
                .filter(|line| line.level == level)
                .count()
        };
        let (errors, warnings) = (count(Level::Error), count(Level::Warn));
        let stop = focus::tab_stop_handle("log-toggle", window, cx);
        // Dim till the mouse is over it, which lights it, as a group's.
        let color = if self.log_over {
            theme.text
        } else {
            theme.text_muted
        };
        let lit = theme.surface_hover;
        let chevron = Icon::new(if self.layout.log {
            "chevron-down"
        } else {
            "chevron-up"
        })
        .size(ComponentSize::Small.pick(BUTTON_ICON))
        .color(color);
        let toggle = div()
            .id("log-toggle")
            .debug_selector(|| "log-toggle".into())
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .py_0p5()
            .rounded(ComponentSize::Small.pick(radius::CONTROL))
            .cursor_pointer()
            .hover(move |style| style.bg(lit))
            .on_hover(cx.listener(|this, &over, _, cx| {
                this.log_over = over;
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Pane::Log, cx)))
            .child(chevron)
            .child(div().text_label().text_color(color).child("Log"))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(counted(self.log_lines.len(), "line")),
            )
            .key_focus(
                stop.as_ref(),
                Some(ComponentSize::Small.pick(radius::CONTROL)),
                window,
                cx,
            );
        let tally = |said: String, color: Hsla| div().text_xs().text_color(color).child(said);
        let empty = self.log_lines.is_empty();
        div()
            .h(LOG_HEADING)
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .border_t_1()
            .border_color(theme.border)
            .child(toggle)
            .when(errors > 0, |this| {
                this.child(tally(counted(errors, "error"), theme.danger))
            })
            .when(warnings > 0, |this| {
                this.child(tally(counted(warnings, "warning"), warning_color()))
            })
            .child(div().flex_1())
            .child(
                Button::new("log-copy", "Copy")
                    .small()
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let copied: Vec<String> =
                            this.log_lines.iter().map(Line::to_text).collect();
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.join("\n")));
                    })),
            )
            .child(
                Button::new("log-clear", "Clear")
                    .small()
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, _, _| this.setup.logged.clear())),
            )
    }

    /// The log's lines, `shown` of the way up into view: the newest last,
    /// each on a line of its own.
    fn log_body(&self, theme: &Theme, shown: f32) -> Div {
        let colors = LogColors {
            text: theme.text,
            muted: theme.text_muted,
            error: theme.danger,
            warning: warning_color(),
        };
        let lines = Rc::clone(&self.log_lines);
        let list = match lines.is_empty() {
            true => note(theme, "Nothing logged").into_any_element(),
            false => uniform_list("log-lines", lines.len(), move |range, _, _| {
                range.map(|at| log_line(&lines[at], at, colors)).collect()
            })
            .track_scroll(self.log_scroll.clone())
            .size_full()
            .into_any_element(),
        };
        div()
            .debug_selector(|| "log-body".into())
            .h(LOG_HEIGHT * shown)
            .flex_none()
            .overflow_hidden()
            .child(div().h(LOG_HEIGHT).py_1().child(list))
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
/// A mark on the speed's slider: where along it, the bits a second it
/// sets, and what it says.
struct Mark {
    at: f32,
    bits: f64,
    said: String,
}

impl Mark {
    /// The mark at `at`, as the slider lands on it, if one is there.
    fn find(marks: &[Mark], at: f32) -> Option<&Mark> {
        marks.iter().find(|mark| mark.at == at)
    }
}

/// The version `at` in the list, as a mark says it: its picture's size,
/// or its number where it says none, and its bitrate.
fn mark_said(at: usize, version: &Version) -> String {
    let what = match version.resolution {
        Some((width, height)) => format!("{width}×{height}"),
        None => format!("Version {}", at + 1),
    };
    format!("{what}, {}", rate(version.bandwidth as f64))
}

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

/// The colors of a log line's parts: its text, its time and what logged
/// it, and its level where it's an error or a warning.
#[derive(Clone, Copy)]
struct LogColors {
    text: Hsla,
    muted: Hsla,
    error: Hsla,
    warning: Hsla,
}

/// The line `at` of the log, on one line: when, how bad, what logged it,
/// and what it said, cut short where it doesn't fit.
fn log_line(line: &Line, at: usize, colors: LogColors) -> Div {
    let level = match line.level {
        Level::Error => colors.error,
        Level::Warn => colors.warning,
        Level::Info => colors.text,
        Level::Debug | Level::Trace => colors.muted,
    };
    div()
        .debug_selector(move || format!("log-line-{at}"))
        .flex()
        .gap_2()
        .px_3()
        .text_xs()
        .whitespace_nowrap()
        .child(
            div()
                .flex_none()
                .w(LOG_TIME_WIDTH)
                .text_right()
                .text_color(colors.muted)
                .text_figures_even()
                .child(format!("{:.3}", line.at.as_secs_f64())),
        )
        .child(
            div()
                .flex_none()
                .w(LOG_LEVEL_WIDTH)
                .text_color(level)
                .child(line.level.as_str()),
        )
        .child(
            div()
                .flex_none()
                .max_w(LOG_TARGET_WIDTH)
                .truncate()
                .text_color(colors.muted)
                .child(line.target.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(colors.text)
                .child(one_line(&line.text)),
        )
}

/// What a warning's said in.
fn warning_color() -> Hsla {
    gpui::rgb(system::light::ORANGE).into()
}

/// `text` on one line, its lines one after another.
fn one_line(text: &str) -> String {
    text.lines().collect::<Vec<_>>().join(" ")
}

/// `count` of `what`, as it's said: "1 error", "2 errors".
fn counted(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        _ => format!("{count} {what}s"),
    }
}

impl Render for PlayCast {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let now = ui::now(cx);
        if self.slides.iter().any(|slide| slide.is_fading(now)) {
            window.request_animation_frame();
        }
        let center = div()
            .debug_selector(|| "center-column".into())
            .flex_1()
            // As wide as the window leaves it, not as its picture.
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                self.video
                    .render(&self.session.get(), Instant::now(), window),
            )
            .child(self.log_panel(&theme, window, cx));
        let left = (self.slid(Pane::Left, now) > 0.).then(|| {
            column("left", LEFT_WIDTH)
                .child(self.device_section(cx))
                .children(self.plays_section(cx))
                .child(self.identity_section(&theme, cx))
                .children(self.paired_section(&theme, cx))
                .child(self.network_section(&theme, cx))
        });
        let right = (self.slid(Pane::Right, now) > 0.).then(|| {
            column("right", RIGHT_WIDTH)
                .child(self.session_section(&theme, cx))
                .children(self.graphs_section(&theme, cx))
                .child(self.stream_section(&theme, cx))
                .child(self.fetches_section(&theme, cx))
        });
        let panes = div()
            .flex_1()
            .min_h_0()
            .flex()
            .children(left.map(|left| slid(Pane::Left, self.slid(Pane::Left, now), left)))
            .child(center)
            .children(right.map(|right| slid(Pane::Right, self.slid(Pane::Right, now), right)));
        div()
            .key_context("PlayCast")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            // The mouse takes the focus ring away till keys move again.
            .capture_any_mouse_down(|_, window, cx| focus::hide_ring(window, cx))
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .text_sm()
            .flex_col()
            .child(panes)
            .child(self.status_bar(&theme, cx))
    }
}

impl PlayCast {
    /// The bar along the window's bottom: at its start the button that
    /// shows and hides the left column, and at its end the log's and the
    /// right column's. Each is lit while its panel shows.
    fn status_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let button = |pane: Pane| {
            let (id, icon, said) = match pane {
                Pane::Left => ("show-left", "panel-left", "the left column"),
                Pane::Log => ("show-log", "panel-bottom", "the log"),
                Pane::Right => ("show-right", "panel-right", "the right column"),
            };
            let shown = self.layout.shows(pane);
            let does = if shown { "Hide" } else { "Show" };
            Button::icon(id, icon)
                .small()
                .selected(shown)
                .tooltip(format!("{does} {said}"))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(pane, cx)))
        };
        div()
            .debug_selector(|| "status-bar".into())
            .h(STATUS_BAR)
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .border_t_1()
            .border_color(theme.border)
            .child(button(Pane::Left))
            .child(div().flex_1())
            .child(button(Pane::Log))
            .child(button(Pane::Right))
    }
}

/// A column beside the video, `shown` of it slid into view: the rest is
/// out past the window's edge on its side, which cuts it.
fn slid(pane: Pane, shown: f32, column: gpui::Stateful<Div>) -> Div {
    let (id, width) = match pane {
        Pane::Left => ("left-panel", LEFT_WIDTH),
        _ => ("right-panel", RIGHT_WIDTH),
    };
    let column = column.absolute().top_0();
    let column = match pane {
        Pane::Left => column.right_0(),
        _ => column.left_0(),
    };
    div()
        .debug_selector(move || id.into())
        .relative()
        .w(width * shown)
        .h_full()
        .flex_none()
        .child(column)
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
