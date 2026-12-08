//! What a player window holds: its blocks and their order, the one keys go
//! to, the sheets open over it, where it is and where its sound goes.
//! Nothing here draws: a `PlayerWindowView` draws a window, and the API, the
//! menus and the palette reach it through its `PlayerWindow`.

use std::sync::Arc;

use anyhow::Result;
use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, DisplayId, Entity, EntityId, EventEmitter, FocusHandle,
    Pixels, SharedString, Size, Subscription, TitlebarOptions, Window, WindowBounds, WindowOptions,
};

use super::arrangement::Node;
use super::fit::Fitting;
use super::open_url_view::OpenUrlDialog;
use super::pairing::Pairing;
use super::place::{Home, Place};
use super::{PlayerWindowHandle, PlayerWindowView, TITLE};
use crate::app::{AudioEngine, FocusHistory, note_front, refresh_menus};
use crate::block::Block;
use crate::cast::{self, Casting};
use crate::id::Id;
use crate::media::picture::Tone;
use crate::media::{Mixer, picture};
use crate::palette::PaletteView;
use crate::progress;
use crate::screens;
use crate::settings::{AudioDevice, OverVideo, Settings, VideoFit};
use crate::ui::APP_ID;
use crate::ui::components::name_sheet::NameSheet;
use crate::ui::theme;
use crate::ui::theme::layout::{PLAYER_TRAFFIC_LIGHTS, WINDOW_MIN_SIZE};

/// What a window tells what draws it.
pub enum PlayerWindowEvent {
    /// It let go of `block`: closed (`closed`), so what it drew goes with
    /// it, or moved to another window, which draws it from now on.
    LetGo { block: Entity<Block>, closed: bool },
    /// Show the "Open URL" form in place of the empty window's buttons,
    /// its field taking the keys.
    ShowUrlForm,
}

/// A window: its blocks, one per open file, in the order its grid shows
/// them, and how they're arranged. Every window is one of these; a block
/// can move to another and keep playing.
pub struct PlayerWindow {
    /// What the API knows it by.
    pub(super) id: Id,
    /// What it's called, besides its id, if it's been named.
    pub(super) label: Option<String>,
    /// What its title bar was last given (`update_title`), none till it's
    /// first drawn.
    pub(super) titled: SharedString,
    /// What takes the keys while no sheet over it does.
    pub(super) focus_handle: FocusHandle,
    /// Its own window, to size for the videos opened in it.
    pub(super) window: AnyWindowHandle,
    /// Files just opened, whose sizes the window waits for.
    pub(super) fitting: Option<Fitting>,
    pub(super) blocks: Vec<Entity<Block>>,
    /// How its blocks were put beside each other by hand, if they were;
    /// else they're in rows as Settings' columns say.
    pub(super) arranged: Option<Node>,
    /// How big it is inside, as last drawn: what a block's cell is split
    /// along the longer side of, and blocks are beside each other in.
    pub(super) room: Size<Pixels>,
    /// Gamma for SDR and HDR video, as last applied to the blocks.
    pub(super) gamma: [f32; 2],
    /// The tone mapping Settings start blocks on, as last applied to them.
    pub(super) tone: Tone,
    /// How Settings start blocks fitting their pictures, as last applied
    /// to them.
    pub(super) fit: VideoFit,
    pub(super) maximized: Option<EntityId>,
    /// The block the mouse was last over, or clicked, or the keys went to,
    /// which shortcuts go to.
    pub(super) active: Option<EntityId>,
    /// It was put in front from the keyboard, and the mouse hasn't moved
    /// since: it shows a ring.
    pub(super) keyboard_focus: bool,
    /// When each block was last clicked or put in front from the keyboard.
    pub(super) block_history: FocusHistory<EntityId>,
    /// The "Open URL" sheet, over a window playing.
    pub(super) open_url: Option<(Entity<OpenUrlDialog>, Subscription)>,
    /// The sheet asking what to call the window.
    pub(super) naming: Option<(Entity<NameSheet>, Subscription)>,
    /// The command palette.
    pub(super) palette: Option<(Entity<PaletteView>, Subscription)>,
    /// The sheet asking for the PIN a TV a block was cast to shows.
    pub(super) pairing: Option<Pairing>,
    /// A sheet closed: the window takes the keys back when next drawn.
    pub(super) refocus: bool,
    /// Floating above other apps' windows, as last set.
    pub(super) on_top: bool,
    /// The panels its blocks show over their videos, as those opened in it
    /// start out.
    pub(super) over_video: OverVideo,
    /// It shows its video and nothing else: none of its panels, nor the
    /// window's own buttons and toolbar, whatever they're set to.
    pub(super) video_only: bool,
    /// The height it shed, the toolbar's, as it showed its video only, to
    /// take back after.
    pub(super) toolbar_shed: Pixels,
    /// The screen it is moving to, full screen, once out of full screen
    /// where it is.
    pub(super) moving_to: Option<u32>,
    /// Where it is, out of full screen.
    pub(super) place: Option<Place>,
    /// Where it was before Output Device put it full screen elsewhere.
    pub(super) home: Option<Home>,
    /// The screen it was on as it last moved, but while Output Device had
    /// it away, its sound following it from there (`note_screen`).
    pub(super) on_screen: Option<u32>,
    /// The speakers of the screen Output Device sent it to, which its
    /// blocks without an output of their own play through instead of the
    /// app's, and that output's mixer.
    pub(super) screen_sound: Option<(AudioDevice, Arc<Mixer>)>,
    _settings_subscription: Subscription,
    /// Blocks show a cast button while there are devices to cast to.
    _casting_subscription: Subscription,
    _activation_subscription: Subscription,
    _bounds_subscription: Subscription,
}

impl EventEmitter<PlayerWindowEvent> for PlayerWindow {}

impl PlayerWindow {
    /// Open an empty window of the given size, centered on the screen in
    /// use. On X11, where one screen spans every monitor, the window
    /// manager places it.
    pub fn open_window(window_size: Size<Pixels>, cx: &mut App) -> Result<PlayerWindowHandle> {
        let screen = screens::in_use(cx);
        let bounds = Bounds::centered(screen, window_size, cx);
        Self::open(screen, bounds, false, cx)
    }

    /// Open an empty window at `bounds` on `screen`, relative to it (the
    /// main screen when `None`), and keep it there, X11 too.
    pub(crate) fn open_window_at(
        screen: Option<DisplayId>,
        bounds: Bounds<Pixels>,
        cx: &mut App,
    ) -> Result<PlayerWindowHandle> {
        Self::open(screen, bounds, true, cx)
    }

    fn open(
        screen: Option<DisplayId>,
        bounds: Bounds<Pixels>,
        keep_position: bool,
        cx: &mut App,
    ) -> Result<PlayerWindowHandle> {
        let window = cx.open_window(
            Self::options(screen, bounds, keep_position),
            |window, cx| {
                let player_window = cx.new(|cx| Self::new(window, cx));
                cx.new(|cx| PlayerWindowView::new(player_window, window, cx))
            },
        )?;
        Ok(PlayerWindowHandle::from(window))
    }

    /// What a window opens with: at `bounds` on `screen`, kept there if
    /// `keep_position`, its title bar see-through, the traffic lights
    /// over it (`PLAYER_TRAFFIC_LIGHTS`).
    pub(super) fn options(
        screen: Option<DisplayId>,
        bounds: Bounds<Pixels>,
        keep_position: bool,
    ) -> WindowOptions {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: screen,
            keep_position,
            titlebar: Some(TitlebarOptions {
                title: Some(TITLE.into()),
                appears_transparent: true,
                traffic_light_position: Some(PLAYER_TRAFFIC_LIGHTS),
            }),
            window_min_size: Some(WINDOW_MIN_SIZE),
            app_id: Some(APP_ID.into()),
            focus: true,
            ..Default::default()
        }
    }

    /// What it keeps up with as it's drawn: floating on top, its title and
    /// moving to another screen; and whether to take the keys back.
    pub(super) fn drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.room = window.viewport_size();
        self.update_on_top(window, cx);
        self.update_title(window, cx);
        self.finish_moving(window, cx);
        std::mem::take(&mut self.refocus)
    }

    /// Settings changed: how it goes full screen, the volume, and its
    /// blocks' pictures for the gamma, their tone mapping and how they
    /// fit.
    fn settings_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.global::<Settings>();
        window.set_fullscreen_style(settings.full_screen.style());
        let (volume, gamma) = (settings.master_volume(), settings.gamma());
        let (tone, fit) = (settings.tone_mapping, settings.video_fit);
        AudioEngine::set_master_volume(volume, cx);
        if gamma != self.gamma {
            self.gamma = gamma;
            picture::set_gamma(gamma[0], gamma[1]);
            for block in &self.blocks {
                block.update(cx, |block, cx| block.picture_settings_changed(cx));
            }
        }
        // Every block starts again as Settings now say.
        if tone != self.tone {
            self.tone = tone;
            for block in &self.blocks {
                block.update(cx, |block, cx| block.set_tone_quietly(tone, cx));
            }
        }
        if fit != self.fit {
            self.fit = fit;
            for block in &self.blocks {
                block.update(cx, |block, cx| block.set_fit_quietly(fit, cx));
            }
        }
        cx.notify();
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle);
        window.set_fullscreen_style(cx.global::<Settings>().full_screen.style());
        let settings_subscription =
            cx.observe_global_in::<Settings>(window, Self::settings_changed);
        let casting_subscription = cx.observe_global::<Casting>(|_, cx| cx.notify());
        // Picks up an accent color changed in System Settings meanwhile.
        // The one in front is where the next launch opens, and where
        // Window → Go Back One Window comes back to.
        let activation_subscription = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                theme::refresh_system_colors(cx);
                this.note_place(window, cx);
                note_front(window.window_handle(), cx);
            }
        });
        let bounds_subscription = cx.observe_window_bounds(window, |this, window, cx| {
            this.note_place(window, cx);
            this.note_screen(window, cx);
        });
        cx.on_release(|this, cx| {
            this.closed(cx);
            this.let_go_of_sound(cx);
            let notes = this.progress(cx);
            progress::note(notes, true, cx);
            // Closing the last window quits, which waits for these.
            let stopping = this.stop_casts(cx);
            cast::Stopping::add(stopping, cx);
            // Window → Move Window To has a number fewer.
            refresh_menus(cx);
        })
        .detach();
        Self {
            id: Id::next(),
            label: None,
            titled: SharedString::default(),
            focus_handle,
            window: window.window_handle(),
            fitting: None,
            blocks: Vec::new(),
            arranged: None,
            room: window.viewport_size(),
            maximized: None,
            active: None,
            keyboard_focus: false,
            block_history: FocusHistory::default(),
            open_url: None,
            naming: None,
            palette: None,
            pairing: None,
            refocus: false,
            over_video: cx.global::<Settings>().over_video,
            video_only: false,
            toolbar_shed: Pixels::ZERO,
            on_top: false,
            moving_to: None,
            place: Place::of(window, cx),
            home: None,
            on_screen: screens::of(window, cx),
            screen_sound: None,
            gamma: cx.global::<Settings>().gamma(),
            tone: cx.global::<Settings>().tone_mapping,
            fit: cx.global::<Settings>().video_fit,
            _settings_subscription: settings_subscription,
            _casting_subscription: casting_subscription,
            _activation_subscription: activation_subscription,
            _bounds_subscription: bounds_subscription,
        }
    }
}

/// What the API reads.
impl PlayerWindow {
    pub fn id(&self) -> Id {
        self.id
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// The blocks, in the order the grid shows them.
    pub fn players(&self) -> Vec<Entity<Block>> {
        self.blocks.clone()
    }

    /// The block keys go to.
    pub fn active_player(&self) -> Option<Entity<Block>> {
        self.active_block()
    }
}

/// What smoke runs check.
#[cfg(feature = "smoke")]
impl PlayerWindow {
    /// Whether the window waits for its files' sizes, to fit them.
    pub fn is_fitting(&self) -> bool {
        self.fitting.is_some()
    }
}
