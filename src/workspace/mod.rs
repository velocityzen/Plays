//! A window: the toolbar, and a grid with one block per open file, or the
//! empty window's ring. Each part is in its own file.

pub mod all;
mod blocks;
mod command_palette;
mod display;
mod empty;
mod fit;
mod focus;
mod grid;
mod inspect;
mod mouse;
mod naming;
mod on_top;
mod opening;
mod over_video;
mod pairing;
mod place;
mod screensaver;
mod sound;
#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
mod toolbar;

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, Background, Bounds, Context, DisplayId, Div, Entity, EntityId,
    ExternalPaths, FocusHandle, Hsla, KeyDownEvent, Pixels, Size, Subscription, TitlebarOptions,
    Window, WindowBounds, WindowHandle, WindowOptions, black, div, linear_color_stop,
    linear_gradient, px,
};
pub use opening::Opening;
use serde_json::json;

use crate::api::Id;
use crate::app::updates;
use crate::app::{AudioEngine, FocusHistory, note_front, refresh_menus};
use crate::cast::{self, Casting};
use crate::media::{Mixer, picture};
use crate::player::{Block, BlockView, Graveyard, update_note};
use crate::progress;
use crate::settings::{AudioDevice, OverVideo, Settings};
use crate::ui::APP_ID;
use crate::ui::displays;
use crate::ui::frame::framed;
use crate::ui::name_sheet::NameSheet;
use crate::ui::open_url::{OpenUrlDialog, OpenUrlEvent, UrlForm};
use crate::ui::palette::Palette;
use crate::ui::theme::layout::{DROP_GLOW, TOOLBAR_HEIGHT, TRAFFIC_LIGHTS, WINDOW_MIN_SIZE};
use crate::ui::theme::motion::DROP_GLOW_FADE;
use crate::ui::theme::player::NOTE_TOP;
use crate::ui::theme::{self, Theme};

pub use focus::Toward;
pub use naming::block_label_taken;
pub use on_top::float_with_players;
pub use over_video::follow_settings as follow_over_video_settings;
#[cfg(test)]
pub use place::forget_settings_place;
pub use place::{note_settings_place, save_place_on_quit, save_settings_place, settings_place};
pub use sound::display_speakers;

/// A window's title, until it's given a label.
const TITLE: &str = "Plays";

/// macOS has the menu bar for what the toolbar does, so its windows show
/// just the video, with the traffic lights over it like other video players.
/// Linux has no menu bar, and the toolbar is what moves the window there
/// when it draws its own decorations.
const TOOLBAR: bool = cfg!(not(target_os = "macos"));
/// The height the toolbar takes over the blocks, out of full screen. The
/// line under it is inside its height, as gpui sizes boxes with their
/// borders.
pub const TOOLBAR_SPACE: Pixels = if TOOLBAR { TOOLBAR_HEIGHT } else { px(0.) };

/// The height the toolbar takes over the blocks in `window`: none in full
/// screen, where it shows over them.
pub fn toolbar_space(window: &Window) -> Pixels {
    if window.is_fullscreen() {
        px(0.)
    } else {
        TOOLBAR_SPACE
    }
}
/// The area under the toolbar, which files are dropped on.
const CONTENT_GROUP: &str = "content";

/// A block in the window: what it plays, and what draws it here.
struct Slot {
    block: Entity<Block>,
    view: Entity<BlockView>,
    _subscription: Subscription,
}

impl Slot {
    /// What the window knows the block by: its `Block`'s entity.
    fn id(&self) -> EntityId {
        self.block.entity_id()
    }
}

/// A window: a toolbar and a grid with one block per open file. Every window
/// is one of these; a block can move to a new one and keep playing.
pub struct Workspace {
    /// What the API knows it by.
    id: Id,
    /// What it's called, besides its id, if it's been named.
    label: Option<String>,
    focus_handle: FocusHandle,
    /// Its own window, to size for the videos opened in it.
    window: AnyWindowHandle,
    /// Files just opened, whose sizes the window waits for.
    fitting: Option<fit::Fitting>,
    blocks: Vec<Slot>,
    /// Gamma for SDR and HDR video, as last applied to the blocks.
    gamma: [f32; 2],
    maximized: Option<EntityId>,
    /// The block the mouse was last over, or clicked, or the keys went to,
    /// which shortcuts go to.
    active: Option<EntityId>,
    /// It was put in front from the keyboard, and the mouse hasn't moved
    /// since: it shows a ring.
    keyboard_focus: bool,
    /// When each block was last clicked or put in front from the keyboard.
    block_history: FocusHistory<EntityId>,
    graveyard: Graveyard,
    /// How far the glow in from its edges is, as files are dragged over
    /// it.
    drop_glow: Fade,
    open_url: Option<(Entity<OpenUrlDialog>, Subscription)>,
    /// The sheet asking what to call the window.
    naming: Option<(Entity<NameSheet>, Subscription)>,
    /// The command palette.
    palette: Option<(Entity<Palette>, Subscription)>,
    /// The sheet asking for the PIN a TV a block was cast to shows.
    pairing: Option<pairing::Pairing>,
    /// A sheet closed: the window takes the keys back when next drawn.
    refocus: bool,
    /// The "Open URL" form, which takes the place of the empty window's
    /// buttons while `url_form_open`.
    url_form: Entity<UrlForm>,
    url_form_open: bool,
    /// Where the empty window was pressed, while that may yet move it.
    empty_press: Option<gpui::Point<Pixels>>,
    /// Left alone, the empty window's logo bounces about.
    screensaver: screensaver::Screensaver,
    /// How many times the empty window has been moved by pressing it.
    #[cfg(test)]
    window_moves: usize,
    /// The mouse is over the window, so the controls and traffic lights show,
    /// unless it has been resting there (`mouse_idle`).
    mouse_inside: bool,
    mouse_idle: bool,
    mouse_moved_at: Instant,
    /// The window's size changed since the mouse last moved or rested: its
    /// blocks show their controls meanwhile, as a resize sends no mouse
    /// moves, and grabbing an edge takes the mouse out of the window.
    resizing: bool,
    /// How big it is inside, as last drawn.
    viewport: Size<Pixels>,
    /// A timer is waiting to see whether the mouse rests.
    watching_idle: bool,
    traffic_lights_shown: bool,
    /// In full screen, the toolbar shows over the video: the mouse reached
    /// the screen's top edge and hasn't left the toolbar since.
    toolbar_over_video: bool,
    /// Floating above other apps' windows, as last set.
    on_top: bool,
    /// The panels its blocks show over their videos, as those opened in it
    /// start out.
    over_video: OverVideo,
    /// The display it is moving to, full screen, once out of full screen
    /// where it is.
    moving_to: Option<u32>,
    /// Where it is, out of full screen.
    place: Option<place::Place>,
    /// Where it was before Output Device put it full screen elsewhere.
    home: Option<place::Home>,
    /// The display it was on as it last moved, but while Output Device had
    /// it away, its sound following it from there (`note_display`).
    on_display: Option<u32>,
    /// The speakers of the display Output Device sent it to, which its
    /// blocks without an output of their own play through instead of the
    /// app's, and that output's mixer.
    display_sound: Option<(AudioDevice, Arc<Mixer>)>,
    _settings_subscription: Subscription,
    /// Blocks show a cast button while there are devices to cast to.
    _casting_subscription: Subscription,
    _activation_subscription: Subscription,
    _bounds_subscription: Subscription,
    _url_form_events: Subscription,
}

impl Workspace {
    /// Open an empty window of the given size, centered on the display in
    /// use. On X11, where one display spans every monitor, the window
    /// manager places it.
    pub fn open_window(window_size: Size<Pixels>, cx: &mut App) -> Result<WindowHandle<Self>> {
        let display = displays::in_use(cx);
        let bounds = Bounds::centered(display, window_size, cx);
        Self::open(display, bounds, false, cx)
    }

    /// Open an empty window at `bounds` on `display`, relative to it (the
    /// main display when `None`), and keep it there, X11 too.
    pub(crate) fn open_window_at(
        display: Option<DisplayId>,
        bounds: Bounds<Pixels>,
        cx: &mut App,
    ) -> Result<WindowHandle<Self>> {
        Self::open(display, bounds, true, cx)
    }

    fn open(
        display: Option<DisplayId>,
        bounds: Bounds<Pixels>,
        keep_position: bool,
        cx: &mut App,
    ) -> Result<WindowHandle<Self>> {
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: display,
                keep_position,
                titlebar: Some(TitlebarOptions {
                    title: Some(TITLE.into()),
                    appears_transparent: true,
                    traffic_light_position: Some(TRAFFIC_LIGHTS),
                }),
                window_min_size: Some(WINDOW_MIN_SIZE),
                app_id: Some(APP_ID.into()),
                focus: true,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Self::new(window, cx)),
        )
    }

    /// Settings changed: how it goes full screen, the screensaver, the
    /// volume, and its blocks' pictures for the gamma.
    fn settings_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.global::<Settings>();
        window.set_fullscreen_style(settings.full_screen.style());
        self.screensaver_settings_changed();
        let (volume, gamma) = (settings.master_volume(), settings.gamma());
        AudioEngine::set_master_volume(volume, cx);
        if gamma != self.gamma {
            self.gamma = gamma;
            picture::set_gamma(gamma[0], gamma[1]);
            for slot in &self.blocks {
                slot.block
                    .update(cx, |block, cx| block.picture_settings_changed(cx));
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
            this.note_size(window, cx);
            this.note_display(window, cx);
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
        let url_form = cx.new(|cx| UrlForm::new(cx).centered());
        let url_form_events =
            cx.subscribe_in(&url_form, window, |this, form, event, window, cx| {
                if let OpenUrlEvent::Open(source) = event {
                    this.send("app.open", json!({"urls": [source.address()]}), cx);
                }
                form.update(cx, |form, cx| form.clear(cx));
                this.url_form_open = false;
                window.focus(&this.focus_handle);
                cx.notify();
            });
        keep_ticking(window, cx);
        Self {
            id: Id::next(),
            label: None,
            focus_handle,
            window: window.window_handle(),
            fitting: None,
            blocks: Vec::new(),
            maximized: None,
            active: None,
            keyboard_focus: false,
            block_history: FocusHistory::default(),
            graveyard: Graveyard::default(),
            drop_glow: Fade::default(),
            open_url: None,
            naming: None,
            palette: None,
            pairing: None,
            refocus: false,
            url_form,
            url_form_open: false,
            empty_press: None,
            screensaver: screensaver::Screensaver::new(cx.background_executor().now()),
            #[cfg(test)]
            window_moves: 0,
            mouse_inside: true,
            mouse_idle: false,
            mouse_moved_at: cx.background_executor().now(),
            resizing: false,
            viewport: window.viewport_size(),
            watching_idle: false,
            traffic_lights_shown: true,
            toolbar_over_video: false,
            over_video: cx.global::<Settings>().over_video,
            on_top: false,
            moving_to: None,
            place: place::Place::of(window, cx),
            home: None,
            on_display: displays::of(window, cx),
            display_sound: None,
            gamma: cx.global::<Settings>().gamma(),
            _settings_subscription: settings_subscription,
            _casting_subscription: casting_subscription,
            _activation_subscription: activation_subscription,
            _bounds_subscription: bounds_subscription,
            _url_form_events: url_form_events,
        }
    }
}

/// How often a window ticks (`keep_ticking`) while something in it plays
/// or it's on its way to another display, and while not.
const TICK_BUSY: Duration = Duration::from_millis(200);
const TICK_IDLE: Duration = Duration::from_secs(1);

/// Rendering stops while the window is hidden; keep players moving anyway,
/// and the window floating while they play.
fn keep_ticking(window: &mut Window, cx: &mut Context<Workspace>) {
    cx.spawn_in(window, async move |this, cx| {
        let mut wait = TICK_BUSY;
        loop {
            cx.background_executor().timer(wait).await;
            let busy = this.update_in(cx, |this, window, cx| {
                for slot in &this.blocks {
                    slot.view.update(cx, |view, cx| view.background_tick(cx));
                }
                this.update_on_top(window, cx);
                this.finish_moving(window, cx);
                this.busy(cx)
            });
            let Ok(busy) = busy else {
                break;
            };
            wait = if busy { TICK_BUSY } else { TICK_IDLE };
        }
    })
    .detach();
}

/// What the API reads.
impl Workspace {
    pub fn id(&self) -> Id {
        self.id
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// The blocks, in the order the grid shows them.
    pub fn players(&self) -> Vec<Entity<Block>> {
        self.blocks.iter().map(|slot| slot.block.clone()).collect()
    }

    /// The block keys go to.
    pub fn active_player(&self) -> Option<Entity<Block>> {
        self.active_block()
    }

    /// What draws the blocks, in the order the grid shows them.
    #[cfg(test)]
    pub(crate) fn views(&self) -> Vec<Entity<BlockView>> {
        self.blocks.iter().map(|slot| slot.view.clone()).collect()
    }

    /// How many times the empty window has been moved by pressing it.
    #[cfg(test)]
    pub(crate) fn window_moves(&self) -> usize {
        self.window_moves
    }
}

/// What smoke runs check.
#[cfg(feature = "smoke")]
impl Workspace {
    /// Whether the window waits for its files' sizes, to fit them.
    pub fn is_fitting(&self) -> bool {
        self.fitting.is_some()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.graveyard.collect(window) {
            window.request_animation_frame();
        }
        self.tend_screensaver(window, cx);
        self.update_traffic_lights(window, cx);
        self.update_on_top(window, cx);
        self.finish_moving(window, cx);
        let theme = Theme::get(window, cx);
        let drop_highlight = theme.drop_highlight;
        let dropping = window.active_drag_value::<ExternalPaths>(cx).is_some();
        let empty = self.blocks.is_empty();
        let full_screen = window.is_fullscreen();
        if !full_screen {
            self.toolbar_over_video = false;
        }
        let now = Instant::now();
        self.drop_glow.show(dropping, now);
        let glow = self.drop_glow.at(now);
        if self.drop_glow.fading(now) {
            window.request_animation_frame();
        }
        // Something was opened another way while the empty window's form was
        // up; it goes away with the ring, and so does its focus.
        if !empty && self.url_form_open {
            self.url_form_open = false;
            window.focus(&self.focus_handle);
        }
        if std::mem::take(&mut self.refocus) {
            window.focus(&self.focus_handle);
        }

        // The dialog sits next to the workspace rather than inside it, so the
        // workspace's single-key shortcuts (space, j, k, l, m) don't fire while
        // typing a URL.
        let workspace = div()
            .id("workspace")
            // Its shortcuts are for players, and single keys such as space and
            // j would otherwise go to them while typing in the ring's field.
            .when(!empty, |this| this.key_context("Workspace"))
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .when(TOOLBAR && !full_screen, |this| {
                this.child(self.render_toolbar(window, cx, &theme))
            })
            .child(
                div()
                    .id("content")
                    .group(CONTENT_GROUP)
                    .flex_1()
                    .min_h_0()
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                        this.open_paths(paths.paths().to_vec(), cx);
                    }))
                    .map(|this| {
                        if empty {
                            this.child(self.render_empty(&theme, window, cx))
                        } else {
                            this.child(self.render_grid(drop_highlight, cx))
                        }
                    }),
            );

        let root = div()
            .relative()
            .size_full()
            .bg(if empty { theme.background } else { black() })
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .capture_key_down(cx.listener(|this, _: &KeyDownEvent, _, cx| this.used(cx)))
            .child(mouse::track_mouse(cx.entity().downgrade()))
            .child(workspace)
            .when(self.toolbar_over_video, |this| {
                this.child(self.render_toolbar_over_video(window, cx, &theme))
            })
            .when(glow > 0., |this| {
                this.child(drop_glow(theme.drop_glow).opacity(glow))
            })
            // With no block to say it over, an update ready is said where a
            // block's note would be.
            .when_some(updates::notice(cx).filter(|_| empty), |this, notice| {
                this.child(
                    div()
                        .absolute()
                        .top(toolbar_space(window) + NOTE_TOP)
                        .left_0()
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(update_note(&notice)),
                )
            })
            .when_some(self.open_url.as_ref(), |this, (dialog, _)| {
                this.child(dialog.clone())
            })
            .when_some(self.naming.as_ref(), |this, (sheet, _)| {
                this.child(sheet.clone())
            })
            .when_some(self.palette.as_ref(), |this, (palette, _)| {
                this.child(palette.clone())
            })
            .when_some(self.pairing.as_ref(), |this, pairing| {
                this.child(pairing.dialog.clone())
            });
        framed(root, true, window, &theme)
    }
}

/// The glow in from each of a window's edges while files are dragged over
/// it, top, right, bottom and left: `color` at the edge, gone `DROP_GLOW`
/// in.
fn drop_glow_edges(color: Hsla) -> [Background; 4] {
    [0., 90., 180., 270.].map(|toward_edge| {
        linear_gradient(
            toward_edge,
            linear_color_stop(color.opacity(0.), 0.),
            linear_color_stop(color, 1.),
        )
    })
}

/// A glow in from the window's edges, over what's in it, leaving that as
/// it is.
fn drop_glow(color: Hsla) -> Div {
    let [top, right, bottom, left] = drop_glow_edges(color);
    let across = || div().absolute().left_0().w_full().h(DROP_GLOW);
    let down = || div().absolute().top_0().h_full().w(DROP_GLOW);
    div()
        .absolute()
        .inset_0()
        .child(across().top_0().bg(top))
        .child(down().right_0().bg(right))
        .child(across().bottom_0().bg(bottom))
        .child(down().left_0().bg(left))
}

/// How far something is in, from 0 (gone) to 1, as it fades in or out
/// over `DROP_GLOW_FADE`.
#[derive(Clone, Copy, Debug, Default)]
struct Fade {
    /// Whether it's fading in, or out.
    shown: bool,
    /// How far in it was as it set off that way, and when; none before it
    /// first does.
    from: f32,
    since: Option<Instant>,
}

impl Fade {
    /// How far in it is at `now`.
    fn at(&self, now: Instant) -> f32 {
        let since = self
            .since
            .map_or(Duration::MAX, |since| now.saturating_duration_since(since));
        faded(self.from, self.shown, since)
    }

    /// Fade in, or out, from as far as it's got at `now`.
    fn show(&mut self, shown: bool, now: Instant) {
        if shown != self.shown {
            *self = Self {
                shown,
                from: self.at(now),
                since: Some(now),
            };
        }
    }

    /// Whether it's still on its way in or out at `now`.
    fn fading(&self, now: Instant) -> bool {
        self.at(now) != if self.shown { 1. } else { 0. }
    }
}

/// How far in something is that set off from `from` toward in (`shown`)
/// or out `elapsed` ago: the whole way takes `DROP_GLOW_FADE`, and part of
/// it that part.
fn faded(from: f32, shown: bool, elapsed: Duration) -> f32 {
    let step = elapsed.as_secs_f32() / DROP_GLOW_FADE.as_secs_f32();
    if shown {
        (from + step).min(1.)
    } else {
        (from - step).max(0.)
    }
}
