//! What draws a player window: its toolbar (`ToolbarView`), its grid of
//! blocks, each drawn by a `BlockView` (`GridView`), or the empty window
//! (`EmptyView`), with the mouse in and out of it and the traffic lights
//! fading with the controls, and the sheets over it (`sheets_view`). It
//! draws the window's `PlayerWindow`, and turns what's done to it into
//! calls on that.

use std::time::Duration;

use futures::future::select;

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, Background, Context, Div, Entity, ExternalPaths, Hsla, KeyDownEvent,
    Subscription, Window, WindowBackgroundAppearance, black, div, linear_color_stop,
    linear_gradient,
};
use serde_json::{Value, json};

use super::empty_view::EmptyView;
use super::grid_view::{Dropping, GridView};
use super::mouse_view::{Mouse, track_mouse};
use super::open_url_view::{OpenUrlEvent, UrlForm};
use super::sheets_view::Sheets;
use super::toolbar_view::ToolbarView;
use super::{CONTENT_GROUP, PlayerWindow, PlayerWindowEvent, TOOLBAR, toolbar_space};
use crate::api::{self, Invocation};
use crate::app::updates;
#[cfg(test)]
use crate::block::{Block, BlockView};
use crate::block::{Graveyard, update_note};
use crate::media::nudge::Nudge;
use crate::settings::Settings;
use crate::ui;
use crate::ui::fade::{Fade, Fades};
use crate::ui::frame::{framed, handles_only};
use crate::ui::theme::Theme;
use crate::ui::theme::layout::DROP_GLOW;
use crate::ui::theme::motion::QUICK;
use crate::ui::theme::panel;

/// Draws a player window, its root view.
pub struct PlayerWindowView {
    /// What the window holds.
    pub(super) player_window: Entity<PlayerWindow>,
    /// The window it draws.
    pub(super) window: AnyWindowHandle,
    /// Frames let go of, kept till the GPU is done with them.
    pub(super) graveyard: Graveyard,
    pub(super) toolbar: ToolbarView,
    pub(super) grid: GridView,
    pub(super) empty: EmptyView,
    pub(super) mouse: Mouse,
    /// Whether the traffic lights show, as last set.
    pub(super) traffic_lights_shown: bool,
    /// Whether what's behind the window shows where a block clears it to,
    /// as last set.
    see_through: bool,
    /// How far the glow in from its edges is, as files are dragged over
    /// it.
    drop_glow: Fade,
    /// The sheets up over it, which its `PlayerWindow` asked for.
    pub(super) sheets: Sheets,
    /// How many times it ticked to keep what's in it going, for tests.
    #[cfg(test)]
    pub(super) ticks: usize,
    _subscriptions: Vec<Subscription>,
}

impl PlayerWindowView {
    /// What draws `player_window` in `window`.
    pub(super) fn new(
        player_window: Entity<PlayerWindow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url_form = cx.new(|cx| UrlForm::new(cx).centered());
        let subscriptions = vec![
            cx.observe(&player_window, |this, _, cx| this.blocks_changed(cx)),
            cx.subscribe_in(&player_window, window, |this, _, event, window, cx| {
                this.on_player_window_event(event, window, cx);
            }),
            cx.observe_global::<Settings>(|this, _| this.screensaver_settings_changed()),
            // Its blocks and sheets are drawn again only as they change, and
            // the system's look changes their colors.
            cx.observe_window_appearance(window, |_, window, _| window.refresh()),
            cx.observe_window_bounds(window, |this, window, cx| this.note_size(window, cx)),
            cx.subscribe_in(&url_form, window, |this, form, event, window, cx| {
                if let OpenUrlEvent::Open(source) = event {
                    this.send("app.open", json!({"urls": [source.address()]}), cx);
                }
                form.update(cx, |form, cx| form.clear(cx));
                this.empty.url_form_open = false;
                this.take_keys_back(window, cx);
            }),
        ];
        keep_ticking(window, cx);
        let now = ui::now(cx);
        Self {
            player_window,
            window: window.window_handle(),
            graveyard: Graveyard::new(cx.background_executor()),
            toolbar: ToolbarView::default(),
            grid: GridView::default(),
            empty: EmptyView::new(url_form, now),
            mouse: Mouse::new(window.viewport_size(), now),
            traffic_lights_shown: true,
            see_through: false,
            drop_glow: Fade::default(),
            sheets: Sheets::default(),
            #[cfg(test)]
            ticks: 0,
            _subscriptions: subscriptions,
        }
    }

    /// Let what's behind the window show through it, where a block clears
    /// it to, while one does: it's opaque otherwise, which the system draws
    /// faster.
    fn update_see_through(&mut self, window: &mut Window, cx: &App) {
        let empty = self.player_window.read(cx).blocks().is_empty();
        let see_through =
            !empty && (self.grid.slots.iter()).any(|slot| slot.view.read(cx).see_through());
        if see_through != self.see_through {
            self.see_through = see_through;
            window.set_background_appearance(if see_through {
                WindowBackgroundAppearance::Transparent
            } else {
                WindowBackgroundAppearance::Opaque
            });
        }
    }

    fn on_player_window_event(
        &mut self,
        event: &PlayerWindowEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PlayerWindowEvent::LetGo { block, closed } => {
                self.let_go(block, *closed, cx);
                // Where Plays runs on with no window, a window closes with
                // the last file closed in it.
                let emptied = *closed && self.player_window.read(cx).blocks().is_empty();
                if emptied && !cx.global::<Settings>().quit_with_last_window {
                    window.remove_window();
                }
                cx.notify();
            }
            PlayerWindowEvent::Ask(ask) => self.ask(ask, window, cx),
        }
    }

    /// Run `command` in this window, given `args` (null for none), once the
    /// event is handled: what its controls do.
    pub(super) fn send(&self, command: &str, args: Value, cx: &mut App) {
        let invocation = Invocation::new(command)
            .with_args(args)
            .in_window(self.player_window.read(cx).id().to_string());
        api::dispatch(invocation, cx);
    }

    /// What draws the blocks, in the order the grid shows them.
    #[cfg(test)]
    pub(crate) fn views(&self) -> Vec<Entity<BlockView>> {
        self.grid
            .slots
            .iter()
            .map(|slot| slot.view.clone())
            .collect()
    }

    /// What draws `block`.
    #[cfg(test)]
    pub(crate) fn view_of(&self, block: &Entity<Block>) -> Option<Entity<BlockView>> {
        self.grid
            .slots
            .iter()
            .find(|slot| slot.block == *block)
            .map(|slot| slot.view.clone())
    }

    /// How many times the empty window has been moved by pressing it.
    #[cfg(test)]
    pub(crate) fn window_moves(&self) -> usize {
        self.empty.window_moves
    }
}

/// How often a window ticks (`keep_ticking`): often while something in it
/// plays or it's on its way to another screen; now and then while
/// something in it changes by itself, as a block waits for what it's to
/// show or casts, or sooner as a player changes (`Nudge`); and else not at
/// all, till a player changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::player_window) enum Ticking {
    Often,
    NowAndThen,
    Not,
}

pub(super) const TICK_OFTEN: Duration = Duration::from_millis(200);
const TICK_NOW_AND_THEN: Duration = Duration::from_secs(1);

/// Rendering stops while the window is hidden; keep players moving anyway,
/// and the window floating while they play.
fn keep_ticking(window: &mut Window, cx: &mut Context<PlayerWindowView>) {
    let nudges = Nudge::of(cx);
    cx.spawn_in(window, async move |this, cx| {
        let mut ticking = Ticking::Often;
        let mut nudged = nudges.next();
        loop {
            match ticking {
                Ticking::Often => cx.background_executor().timer(TICK_OFTEN).await,
                Ticking::NowAndThen => {
                    let timer = cx.background_executor().timer(TICK_NOW_AND_THEN);
                    select(timer, nudged).await;
                }
                Ticking::Not => nudged.await,
            }
            // Taken before it looks, so a player changing meanwhile wakes
            // it once nothing in it changes by itself.
            nudged = nudges.next();
            let ticked = this.update_in(cx, |this, window, cx| {
                #[cfg(test)]
                {
                    this.ticks += 1;
                }
                for slot in &this.grid.slots {
                    slot.view.update(cx, |view, cx| view.background_tick(cx));
                }
                this.player_window.update(cx, |player_window, cx| {
                    player_window.update_on_top(window, cx);
                    player_window.finish_moving(window, cx);
                    player_window.ticking(cx)
                })
            });
            let Ok(next) = ticked else {
                break;
            };
            ticking = next;
            if ticking == Ticking::NowAndThen {
                // What it changed as it ticked doesn't cut its wait short.
                nudged = nudges.next();
            }
        }
    })
    .detach();
}

impl Render for PlayerWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.graveyard.collect(window) {
            window.request_animation_frame();
        }
        self.player_window
            .update(cx, |player_window, cx| player_window.drawn(window, cx));
        self.tend_screensaver(window, cx);
        self.update_traffic_lights(window, cx);
        self.update_see_through(window, cx);
        let theme = Theme::get(window, cx);
        let drop_highlight = theme.drop_highlight;
        let entity = self.player_window.clone();
        let empty = entity.read(cx).blocks().is_empty();
        // Files dragged over it, or, empty, a block from another window.
        let dropping = window.active_drag_value::<ExternalPaths>(cx).is_some()
            || (empty && self.grid.dropping == Some(Dropping::Into));
        let video_only = entity.read(cx).video_only();
        let full_screen = window.is_fullscreen();
        if !full_screen {
            self.toolbar.over_video = false;
        }
        let now = ui::now(cx);
        // Quick, both ways.
        let fades = Fades::both(QUICK);
        self.drop_glow.show(dropping, now, fades);
        let glow = self.drop_glow.at(now);
        if self.drop_glow.fading(now) {
            window.request_animation_frame();
        }
        let focus_handle = entity.read(cx).focus_handle().clone();
        // Something was opened another way while the empty window's form was
        // up; it goes away with the ring, and so does its focus.
        if !empty && self.empty.url_form_open {
            self.empty.url_form_open = false;
            window.focus(&focus_handle);
        }
        let content = if empty {
            self.render_empty(&theme, window, cx).into_any_element()
        } else {
            self.render_grid(drop_highlight, cx).into_any_element()
        };
        let sheets = self.sheets_up();

        // The dialog sits next to the window's content rather than inside
        // it, so its single-key shortcuts (space, j, k, l, m) don't fire
        // while typing a URL.
        let main = div()
            .id("player_window")
            // Its shortcuts are for players, and single keys such as space and
            // j would otherwise go to them while typing in the ring's field.
            .when(!empty, |this| this.key_context("PlayerWindow"))
            .track_focus(&focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .when(TOOLBAR && !full_screen && !video_only, |this| {
                this.child(self.render_toolbar(window, cx, &theme))
            })
            .child(
                div()
                    .id("content")
                    .group(CONTENT_GROUP)
                    .flex_1()
                    .min_h_0()
                    // What's dropped is in front, and its window (gpui brings
                    // Plays), for the keys to go to it.
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        window.activate_window();
                        let paths = paths.paths().to_vec();
                        this.player_window
                            .update(cx, |player_window, cx| player_window.open_paths(paths, cx));
                    }))
                    .child(content),
            );

        let root = div()
            .relative()
            .size_full()
            // Black between blocks, but clear while one shows what's
            // behind the window.
            .when(!self.see_through, |this| {
                this.bg(if empty { theme.background } else { black() })
            })
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .capture_key_down(cx.listener(|this, _: &KeyDownEvent, _, cx| this.used(cx)))
            .child(track_mouse(cx.entity().downgrade()))
            .child(main)
            .when(self.toolbar.over_video && !video_only, |this| {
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
                        .top(toolbar_space(window) + panel::TOP)
                        .left_0()
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(update_note(&notice)),
                )
            })
            .children(sheets);
        if video_only {
            handles_only(root, window)
        } else {
            framed(root, true, window, &theme)
        }
    }
}

/// The glow in from each of a window's edges while files are dragged over
/// it, top, right, bottom and left: `color` at the edge, gone `DROP_GLOW`
/// in.
pub(super) fn drop_glow_edges(color: Hsla) -> [Background; 4] {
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

#[cfg(test)]
#[path = "tests/player_window_view.rs"]
mod tests;
