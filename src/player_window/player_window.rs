//! The state of a player window.
//!
//! This is its blocks and their order, the block that gets the keys, the place
//! of the window, and the output for its sound. Nothing here draws.
//! [`PlayerWindowView`] draws the window, and holds the sheets that open over
//! it. The API, the menus and the palette use the [`PlayerWindow`].
//!
//! The fields are private to this file and its submodules, which are in
//! separate files. The view reads them through methods.

#[path = "all.rs"]
pub mod all;
#[path = "arranging.rs"]
pub(super) mod arranging;
#[path = "blocks.rs"]
pub(super) mod blocks;
#[path = "command_palette.rs"]
pub(super) mod command_palette;
#[path = "fit.rs"]
pub(super) mod fit;
#[path = "floating.rs"]
pub(super) mod floating;
#[path = "focus.rs"]
pub(super) mod focus;
#[path = "inspect.rs"]
pub(super) mod inspect;
#[path = "locking.rs"]
pub(super) mod locking;
#[path = "naming.rs"]
pub(super) mod naming;
#[path = "on_top.rs"]
pub(super) mod on_top;
#[path = "opening.rs"]
pub(super) mod opening;
#[path = "over_video.rs"]
pub(super) mod over_video;
#[path = "pairing.rs"]
pub(super) mod pairing;
#[path = "place.rs"]
pub(super) mod place;
#[path = "saved.rs"]
pub mod saved;
#[path = "screen.rs"]
pub(super) mod screen;
#[path = "sound.rs"]
pub(super) mod sound;

use anyhow::Result;
use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, DisplayId, Entity, EntityId, EventEmitter, FocusHandle,
    Pixels, SharedString, Size, Subscription, TitlebarOptions, Window, WindowBounds, WindowOptions,
};

use self::locking::Lock;
use super::arrangement::Node;
use super::fit::Fitting;
use super::float::Float;
use super::pairing::Pin;
use super::place::{Home, Place};
use super::{PlayerWindowHandle, PlayerWindowView, TITLE};
use crate::app::{FocusHistory, note_front};
use crate::audio::{AudioEngine, OutputLease};
use crate::block::Block;
use crate::cast::{self, Casting};
use crate::id::Id;
use crate::palette::Listing;
use crate::progress;
use crate::resources::Resources;
use crate::screens;
use crate::settings::{Debanding, Deblocking, OverVideo, Settings, Upscaling, VideoFit};
use media::Equalizer;
use media::picture::Tone;
use ui::APP_ID;
use ui::theme;
use ui::theme::layout::{PLAYER_TRAFFIC_LIGHTS, WINDOW_MIN_SIZE};

/// An event for the view that draws the window.
pub enum PlayerWindowEvent {
    /// The window no longer holds `block`.
    ///
    /// If `closed` is `true`, the block is closed, and the view drops what it
    /// drew for it. Otherwise the block moved to another window, which draws
    /// it from now on.
    LetGo { block: Entity<Block>, closed: bool },
    /// The window needs an answer from the user. The view opens a sheet for
    /// it.
    Ask(Ask),
}

/// A question that the window asks the user in a sheet.
pub enum Ask {
    /// Which command to run, or which place to go to. The palette shows this
    /// list.
    Palette(Listing),
    /// Which URLs and paths to open.
    OpenUrl,
    /// The label of the window.
    Label,
    /// The label of the block with this id.
    BlockLabel(EntityId),
    /// The PIN that a TV or a speaker shows, or its password.
    Pin(Pin),
}

/// A player window, with its blocks and their arrangement.
///
/// There is one block for each open file. The blocks in the grid come first,
/// in the order in which the grid shows them. The blocks that float over the
/// grid come after them. A block can move to another window and continue to
/// play.
pub struct PlayerWindow {
    /// What the API knows it by.
    id: Id,
    /// What it's called, besides its id, if it's been named.
    label: Option<String>,
    /// What its title bar was last given (`update_title`), none till it's
    /// first drawn.
    titled: SharedString,
    /// What takes the keys while no sheet over it does.
    focus_handle: FocusHandle,
    /// Its own window, to size for the videos opened in it.
    window: AnyWindowHandle,
    /// Files just opened, whose sizes the window waits for.
    fitting: Option<Fitting>,
    blocks: Vec<Entity<Block>>,
    /// How its blocks were put beside each other by hand, if they were;
    /// else they're in rows as Settings' columns say.
    arranged: Option<Node>,
    /// Those that float over the others, the lowest first, which come
    /// after them in `blocks`.
    floating: Vec<Float>,
    /// What it keeps, locked to its media.
    lock: Lock,
    /// How big it is inside, as last drawn: what a block's cell is split
    /// along the longer side of, and blocks are beside each other in.
    room: Size<Pixels>,
    /// What Settings start blocks with, as last applied to them.
    applied: Starting,
    maximized: Option<EntityId>,
    /// The block the mouse was last over, or clicked, or the keys went to,
    /// which shortcuts go to.
    active: Option<EntityId>,
    /// It was put in front from the keyboard, and the mouse hasn't moved
    /// since: it shows a ring.
    keyboard_focus: bool,
    /// The block put in front as it opened, until another is: the mouse
    /// resting on another then brings that one in front only once it's
    /// left it and come back.
    opened: Option<EntityId>,
    /// When each block was last clicked or put in front from the keyboard.
    block_history: FocusHistory<EntityId>,
    /// When each block was last put in front, or opened or moved in: the
    /// one of those left that was last comes in front as the one in front
    /// closes.
    close_order: FocusHistory<EntityId>,
    /// Floating above other apps' windows, as last set.
    on_top: bool,
    /// The panels its blocks show over their videos, as those opened in it
    /// start out.
    over_video: OverVideo,
    /// It shows its video and nothing else: none of its panels, nor the
    /// window's own buttons and toolbar, whatever they're set to.
    video_only: bool,
    /// The height it shed, the toolbar's, as it showed its video only, to
    /// take back after.
    toolbar_shed: Pixels,
    /// The screen it is moving to, full screen, once out of full screen
    /// where it is.
    moving_to: Option<u32>,
    /// Where it is, out of full screen.
    place: Option<Place>,
    /// Where it was before Output Device put it full screen elsewhere.
    home: Option<Home>,
    /// The screen it was on as it last moved, but while Output Device had
    /// it away, its sound following it from there (`note_screen`): none
    /// till it's known what plays where, as it opens.
    on_screen: Option<u32>,
    /// The speakers of the screen Output Device sent it to, which its
    /// blocks without an output of their own play through instead of the
    /// app's.
    screen_sound: Option<OutputLease>,
    _settings_subscription: Subscription,
    /// Blocks show a cast button while there are devices to cast to.
    _casting_subscription: Subscription,
    _activation_subscription: Subscription,
    _bounds_subscription: Subscription,
    /// Its screen's speakers looked at again as the outputs, or the app's,
    /// change: as it opens, before they're known.
    _outputs_subscription: Subscription,
}

/// What Settings start blocks with: how their pictures look, whether they
/// preview frames over the seek bar, how loud they can be, and the equalizer
/// of those without one of their own.
#[derive(Clone, Copy, PartialEq)]
struct Starting {
    /// Gamma for SDR and HDR video.
    gamma: [f32; 2],
    tone: Tone,
    fit: VideoFit,
    upscaling: Upscaling,
    deinterlace: bool,
    deblocking: Deblocking,
    debanding: Debanding,
    previews: bool,
    max_volume: f32,
    equalizer: Equalizer,
}

impl Starting {
    fn of(settings: &Settings) -> Self {
        Self {
            gamma: settings.gamma(),
            tone: settings.tone_mapping,
            fit: settings.video_fit,
            upscaling: settings.upscaling,
            deinterlace: settings.deinterlace,
            deblocking: settings.deblocking,
            debanding: settings.debanding,
            previews: settings.seek_preview,
            max_volume: settings.max_volume(),
            equalizer: settings.equalizer,
        }
    }

    /// Start `block` again with what of it isn't as it `was`: the rest it
    /// keeps, as changed since.
    fn apply(self, was: Self, block: &mut Block, cx: &mut Context<Block>) {
        if self.gamma != was.gamma {
            block.picture_settings_changed(cx);
        }
        if self.tone != was.tone {
            block.set_tone_quietly(self.tone, cx);
        }
        if self.fit != was.fit {
            block.set_fit_quietly(self.fit, cx);
        }
        if self.upscaling != was.upscaling {
            block.set_upscaling_quietly(self.upscaling, cx);
        }
        if self.deinterlace != was.deinterlace {
            block.set_deinterlace_quietly(self.deinterlace, cx);
        }
        if self.deblocking != was.deblocking {
            block.set_deblocking_quietly(self.deblocking, cx);
        }
        if self.debanding != was.debanding {
            block.set_debanding_quietly(self.debanding, cx);
        }
        if self.previews != was.previews {
            block.set_previews(self.previews);
        }
        if self.max_volume != was.max_volume {
            block.set_max_volume_quietly(self.max_volume, cx);
        }
        if self.equalizer != was.equalizer {
            block.follow_settings_equalizer(cx);
        }
    }
}

impl EventEmitter<PlayerWindowEvent> for PlayerWindow {}

impl PlayerWindow {
    /// Opens an empty window of the given size in the center of the current
    /// screen.
    ///
    /// On Linux, the window manager or the compositor chooses the position.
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
    /// over it (`PLAYER_TRAFFIC_LIGHTS`). The system doesn't move it by
    /// its title bar, over the blocks' headers and their buttons: Plays
    /// does (`drag_view`), so a press that moves it is no click.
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
            moved_by_title_bar: false,
            ..Default::default()
        }
    }

    /// What it keeps up with as it's drawn: the shape of its media, floating
    /// on top, its title and moving to another screen.
    pub(super) fn drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.room = window.viewport_size();
        self.follow_lock(window, cx);
        self.update_on_top(window, cx);
        self.update_title(window, cx);
        self.finish_moving(window, cx);
    }

    /// Settings changed: how it goes full screen, and what blocks start with,
    /// which each starts again as it changes.
    fn settings_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.global::<Settings>();
        window.set_fullscreen_style(settings.full_screen.style());
        let now = Starting::of(settings);
        let was = std::mem::replace(&mut self.applied, now);
        if now.gamma != was.gamma {
            Resources::of(cx).gamma.set(now.gamma);
        }
        if now != was {
            for block in &self.blocks {
                block.update(cx, |block, cx| now.apply(was, block, cx));
            }
        }
        // The output the app plays through may be known now.
        self.note_screen(window, cx);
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
        let outputs_subscription = cx
            .observe_global_in::<AudioEngine>(window, |this, window, cx| {
                this.note_screen(window, cx)
            });
        // Where it opens, once it's made.
        let this = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            this.update(cx, |this, cx| this.note_screen(window, cx))
                .ok();
        });
        cx.on_release(|this, cx| {
            this.closed(cx);
            this.let_go_of_sound(cx);
            let notes = this.progress(cx);
            progress::note(notes, true, cx);
            // Closing the last window quits, which waits for these.
            let stopping = this.stop_casts(cx);
            cast::Stopping::add(stopping, cx);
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
            floating: Vec::new(),
            lock: Lock::default(),
            room: window.viewport_size(),
            maximized: None,
            active: None,
            keyboard_focus: false,
            opened: None,
            block_history: FocusHistory::default(),
            close_order: FocusHistory::default(),
            over_video: cx.global::<Settings>().over_video,
            video_only: false,
            toolbar_shed: Pixels::ZERO,
            on_top: false,
            moving_to: None,
            place: Place::of(window, cx),
            home: None,
            on_screen: None,
            screen_sound: None,
            applied: Starting::of(cx.global::<Settings>()),
            _settings_subscription: settings_subscription,
            _casting_subscription: casting_subscription,
            _activation_subscription: activation_subscription,
            _bounds_subscription: bounds_subscription,
            _outputs_subscription: outputs_subscription,
        }
    }
}

/// What the API reads.
impl PlayerWindow {
    /// Returns the id of the window, which the API uses.
    pub fn id(&self) -> Id {
        self.id
    }

    /// Returns the label that the user gave the window, if any.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// Returns the blocks: first those in the grid, in its order, and then
    /// those that float.
    pub fn all_blocks(&self) -> Vec<Entity<Block>> {
        self.blocks.clone()
    }

    /// The blocks, as `all_blocks` has them, to read.
    pub(super) fn blocks(&self) -> &[Entity<Block>] {
        &self.blocks
    }

    /// The block maximized, if one is.
    pub(super) fn maximized(&self) -> Option<EntityId> {
        self.maximized
    }

    /// Whether it was put in front from the keyboard, the mouse not moved
    /// since: it shows a ring.
    pub(super) fn keyboard_focus(&self) -> bool {
        self.keyboard_focus
    }

    /// The block put in front as it opened, until another is, while it's
    /// here.
    pub(super) fn opened(&self) -> Option<EntityId> {
        self.opened.filter(|&id| self.place_of(id).is_some())
    }

    /// What takes the keys while no sheet over it does.
    pub(super) fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// The screen it's on its way to, full screen, if it is.
    #[cfg(test)]
    pub(super) fn moving_to(&self) -> Option<u32> {
        self.moving_to
    }

    /// Have it on its way to `screen`, as moving there has it.
    #[cfg(test)]
    pub(super) fn set_moving_to(&mut self, screen: Option<u32>) {
        self.moving_to = screen;
    }

    /// Take `gamma` as what it last applied to its blocks, so it isn't
    /// applied as Settings change to it.
    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn take_gamma_as_applied(&mut self, gamma: [f32; 2]) {
        self.applied.gamma = gamma;
    }

    /// Returns the block that gets the keys, or `None` if the window is empty.
    pub fn active_player(&self) -> Option<Entity<Block>> {
        self.active_block()
    }

    /// Returns `true` if the window gets the keys, and no sheet over it does.
    #[cfg(test)]
    pub fn takes_keys(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }
}

/// What smoke runs check.
#[cfg(feature = "smoke")]
impl PlayerWindow {
    /// Returns `true` if the window waits for the sizes of its videos, to fit
    /// its own size to them.
    pub fn is_fitting(&self) -> bool {
        self.fitting.is_some()
    }
}
