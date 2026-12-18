//! What the commands for many blocks do: to every block in a window, or in
//! every player window, so a block popped out onto another screen stays
//! with the others, whether it plays here or on a device it casts to.

use gpui::{App, Context, Entity, Window, WindowId};

use crate::app::player_windows;
use crate::block::Block;
use crate::media::tracks::TrackKind;
use crate::player_window::player_window_view::Ticking;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::settings::VideoFit;
use crate::time::Seconds;

impl PlayerWindow {
    /// Whether a block in this window plays.
    pub(in crate::player_window) fn any_playing(&self, cx: &App) -> bool {
        self.blocks.iter().any(|block| block.read(cx).is_playing())
    }

    /// Whether it ticks often: something in it plays, or it's on its way
    /// to another screen.
    pub(in crate::player_window) fn busy(&self, cx: &App) -> bool {
        self.any_playing(cx) || self.moving_to.is_some()
    }

    /// How often it ticks, to keep what's in it going while it doesn't
    /// draw: often as `busy`, now and then while a block changes by itself,
    /// and else not.
    pub(in crate::player_window) fn ticking(&self, cx: &App) -> Ticking {
        if self.busy(cx) {
            Ticking::Often
        } else if self.blocks.iter().any(|block| block.read(cx).changes()) {
            Ticking::NowAndThen
        } else {
            Ticking::Not
        }
    }
}

/// The blocks in every player window but `except`, window by window as
/// ⌥⌘1 to ⌥⌘9 count them.
fn views_but(except: Option<WindowId>, cx: &App) -> Vec<Entity<Block>> {
    let mut views = Vec::new();
    for window in player_windows(cx) {
        if Some(window.window_id()) == except {
            continue;
        }
        if let Some(Ok(player_window)) =
            PlayerWindowHandle::of(window).map(|window| window.read(cx))
        {
            views.extend(player_window.blocks.iter().cloned());
        }
    }
    views
}

/// The blocks in every player window.
pub fn views(cx: &App) -> Vec<Entity<Block>> {
    views_but(None, cx)
}

/// Whether a block plays in a player window other than `window`: as that
/// window draws, its own can't be read through it.
pub fn playing_elsewhere(window: WindowId, cx: &App) -> bool {
    views_but(Some(window), cx)
        .iter()
        .any(|view| view.read(cx).is_playing())
}

/// Some blocks, each with its window, to do the same to them all: those in
/// a window, or in every player window.
pub struct Blocks(Vec<(PlayerWindowHandle, Entity<Block>)>);

impl Blocks {
    /// Those in every player window, window by window as ⌥⌘1 to ⌥⌘9 count
    /// them.
    pub fn everywhere(cx: &App) -> Self {
        Self(
            player_windows(cx)
                .into_iter()
                .filter_map(PlayerWindowHandle::of)
                .flat_map(|window| Self::of(window, cx).0)
                .collect(),
        )
    }

    /// Those in `window`, in its grid's order.
    pub fn of(window: PlayerWindowHandle, cx: &App) -> Self {
        let blocks = window
            .read(cx)
            .map(PlayerWindow::players)
            .unwrap_or_default();
        Self(blocks.into_iter().map(|block| (window, block)).collect())
    }

    /// Do `f` to each.
    pub fn each(&self, cx: &mut App, mut f: impl FnMut(&mut Block, &mut Context<Block>)) {
        for (_, view) in &self.0 {
            view.update(cx, |view, cx| f(view, cx));
        }
    }

    /// Do `f` to each, in its window: for what it draws there, as a
    /// screenshot's subtitles.
    pub fn each_in_window(
        &self,
        cx: &mut App,
        mut f: impl FnMut(&mut Block, &mut Window, &mut Context<Block>),
    ) {
        for (handle, view) in &self.0 {
            let done = handle.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| f(view, window, cx));
            });
            if let Err(err) = done {
                log::warn!("a block's window has gone: {err}");
            }
        }
    }

    /// Whether `f` holds for each: for none, it does.
    fn all(&self, cx: &App, f: impl Fn(&Block) -> bool) -> bool {
        self.0.iter().all(|(_, view)| f(view.read(cx)))
    }

    /// Play each, or pause each (`false`).
    pub fn set_playing(&self, playing: bool, cx: &mut App) {
        self.each(cx, |view, cx| {
            if playing {
                view.play();
            } else {
                view.pause();
            }
            cx.notify();
        });
    }

    /// Pause them all if any plays, else play them all.
    pub fn play_pause(&self, cx: &mut App) {
        let play = self.all(cx, |view| !view.is_playing());
        self.set_playing(play, cx);
    }

    /// Play each that has chapter `index` from its start; whether any has
    /// it.
    pub fn go_to_chapter(&self, index: usize, cx: &mut App) -> bool {
        let mut any = false;
        self.each(cx, |view, cx| {
            if index < view.chapters().len() {
                view.go_to_chapter(index, cx);
                any = true;
            }
        });
        any
    }

    /// Play each one's track `number` of a kind, from 1, or no subtitles
    /// (`None`); whether any has that track.
    pub fn select_track_number(
        &self,
        kind: TrackKind,
        number: Option<usize>,
        cx: &mut App,
    ) -> bool {
        let mut any = false;
        self.each(cx, |view, cx| {
            any |= view.select_track_number(kind, number, cx)
        });
        any
    }

    /// Loop them all, or stop them all looping, as `turn` has it, given
    /// whether all loop.
    pub fn turn_loop(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let looping = turn(self.all(cx, Block::is_looping));
        self.each(cx, |view, cx| view.turn_loop(|_| looping, cx));
    }

    /// Fill each with its picture, unless every one showing video does
    /// already; else show each's whole.
    pub fn toggle_fit(&self, cx: &mut App) {
        let filled = self.all(cx, |view| !view.player().has_video() || view.fills());
        let fit = if filled {
            VideoFit::Fit
        } else {
            VideoFit::Fill
        };
        self.each(cx, |view, cx| view.set_fit(fit, cx));
    }

    /// Show subtitles in them all, or hide them in all, as `turn` has it,
    /// given whether every one that has subtitles shows them.
    pub fn turn_subtitles(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let shown = turn(self.all(cx, |view| !view.has_subtitles() || view.shows_subtitles()));
        self.each(cx, |view, cx| view.turn_subtitles(|_| shown, cx));
    }

    /// Show the forced events alone of the bitmap subtitles showing in
    /// them all, or all their events in all, as `turn` has it, given
    /// whether each showing bitmap subtitles shows their forced alone.
    pub fn turn_forced(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let alone = turn(self.all(cx, |view| {
            !view.shows_pictures() || view.shows_forced_alone()
        }));
        self.each(cx, |view, cx| {
            if view.shows_pictures() {
                view.turn_forced(|_| alone, cx);
            }
        });
    }

    /// Deinterlace the video of them all, or of none, as `turn` has it,
    /// given whether each showing video deinterlaces it.
    pub fn turn_deinterlace(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let on = turn(self.all(cx, |view| !view.player().has_video() || view.deinterlaces()));
        self.each(cx, |view, cx| {
            if view.player().has_video() {
                view.turn_deinterlace(|_| on, cx);
            }
        });
    }

    /// Mute them all, or unmute them all, as `turn` has it, given whether
    /// all are muted.
    pub fn turn_mute(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let muted = turn(self.all(cx, Block::is_muted));
        self.each(cx, |view, cx| view.turn_mute(|_| muted, cx));
    }
}

/// Every block to where `to` is, playing or paused as it is. It seeks
/// there too, so they all go on from the same time.
pub fn sync_to(to: &Entity<Block>, cx: &mut App) {
    let (time, playing) = {
        let to = to.read(cx);
        (to.position(), to.is_playing())
    };
    Blocks::everywhere(cx).each(cx, |view, cx| {
        view.seek(Seconds(time));
        if playing {
            view.play();
        } else {
            view.pause();
        }
        cx.notify();
    });
}
