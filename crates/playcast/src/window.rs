//! PlayCast's window: on the left what it acts as, who it is and what
//! senders do; on the right the video, black till there's a picture.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    App, AppContext, Bounds, Context, Div, Entity, IntoElement, ParentElement, Render, Styled,
    Task, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};

use crate::airplay::{AirPlay, paired_ids};
use crate::device::{Device, SignIn};
use crate::kept::{self, Folder, Settings};
use crate::session::{Session, Shown};
use crate::widgets::{TextField, Typed, button, choices, colors};

/// Where it keeps its files, where it takes connections, and whether it's
/// announced over mDNS: the user's folder, every address, and announced,
/// but in tests.
pub struct Setup {
    pub folder: Option<Folder>,
    pub at: IpAddr,
    pub announces: bool,
}

impl Setup {
    /// The app's.
    pub fn app() -> Self {
        Self {
            folder: Folder::user(),
            at: Ipv4Addr::UNSPECIFIED.into(),
            announces: true,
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
    nudge: mpsc::UnboundedSender<()>,
    _nudged: Task<()>,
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
        let mut this = Self {
            session: Shown::new(Session::default(), nudge.clone()),
            setup,
            settings,
            airplay: Err(String::new()),
            unannounced: None,
            name,
            password,
            nudge,
            _nudged: redraw,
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
        match session.playing() {
            Some(item) => section
                .child(row("URL", item.url.clone()))
                .child(row("Rate", format!("{}", session.rate)))
                .child(row("Position", position(item.position)))
                .child(row("Picture", "Waiting: nothing is fetched yet".to_owned())),
            None => section.child(row("URL", none())),
        }
    }
}

impl Render for PlayCast {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(self.session_section());
        div()
            .size_full()
            .flex()
            .bg(colors::background())
            .text_color(colors::text())
            .text_sm()
            .child(left)
            .child(div().id("video").flex_1().h_full().bg(gpui::black()))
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
