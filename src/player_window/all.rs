//! Commands for many blocks at once: all blocks of a window, or of all player
//! windows.
//!
//! They also work for blocks that cast to a device.

use gpui::{App, Context, Entity, Window, WindowId};

use crate::app::player_windows;
use crate::block::Block;
use crate::player_window::player_window_view::Ticking;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::settings::VideoFit;
use crate::time::Seconds;
use media::tracks::TrackKind;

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

    /// Have its blocks take in what their players found out: whether that was
    /// anything.
    pub(in crate::player_window) fn hear(&self, cx: &mut App) -> bool {
        let mut heard = false;
        for block in &self.blocks {
            heard |= block.update(cx, |block, cx| block.hear(cx));
        }
        heard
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

/// Returns the blocks of all player windows.
pub fn blocks(cx: &App) -> Vec<Entity<Block>> {
    views_but(None, cx)
}

/// Returns `true` if a block plays in a player window other than `window`.
///
/// Use this while `window` draws, because its own state cannot be read then.
pub fn playing_elsewhere(window: WindowId, cx: &App) -> bool {
    views_but(Some(window), cx)
        .iter()
        .any(|view| view.read(cx).is_playing())
}

/// A set of blocks with their windows, to do the same to all of them.
pub struct Blocks(Vec<(PlayerWindowHandle, Entity<Block>)>);

impl Blocks {
    /// Returns the blocks of all player windows. The windows are in the order
    /// of the shortcuts ⌥⌘1 to ⌥⌘9.
    pub fn everywhere(cx: &App) -> Self {
        Self(
            player_windows(cx)
                .into_iter()
                .filter_map(PlayerWindowHandle::of)
                .flat_map(|window| Self::of(window, cx).0)
                .collect(),
        )
    }

    /// Returns the blocks of `window`, in the order of its grid. The result is
    /// empty if the window is closed.
    pub fn of(window: PlayerWindowHandle, cx: &App) -> Self {
        let blocks = window
            .read(cx)
            .map(PlayerWindow::all_blocks)
            .unwrap_or_default();
        Self(blocks.into_iter().map(|block| (window, block)).collect())
    }

    /// Calls `f` for each block.
    pub fn each(&self, cx: &mut App, mut f: impl FnMut(&mut Block, &mut Context<Block>)) {
        for (_, view) in &self.0 {
            view.update(cx, |view, cx| f(view, cx));
        }
    }

    /// Calls `f` for each block with sound.
    pub fn each_with_sound(
        &self,
        cx: &mut App,
        mut f: impl FnMut(&mut Block, &mut Context<Block>),
    ) {
        self.each(cx, |view, cx| {
            if view.player().has_audio() {
                f(view, cx);
            }
        });
    }

    /// Calls `f` for each block, together with its window.
    ///
    /// Use this if `f` needs the window to draw, for example the subtitles of
    /// a screenshot. A block is skipped if its window is closed.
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

    /// Plays all blocks, or pauses them if `playing` is `false`.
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

    /// Pauses all blocks if at least one plays. Otherwise plays all of them.
    pub fn play_pause(&self, cx: &mut App) {
        let play = self.all(cx, |view| !view.is_playing());
        self.set_playing(play, cx);
    }

    /// Moves each block to the start of the chapter `index`, which counts from
    /// 0.
    ///
    /// Blocks without this chapter do not change. Returns `true` if at least
    /// one block has it.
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

    /// Selects a track of this `kind` by its number in each block. Numbers
    /// count from 1.
    ///
    /// `None` turns off the subtitles. Returns `true` if at least one block
    /// has the track.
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

    /// Turns looping on or off for all blocks.
    ///
    /// `turn` gets `true` if all blocks loop, and returns the new state.
    pub fn turn_loop(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let looping = turn(self.all(cx, Block::is_looping));
        self.each(cx, |view, cx| view.turn_loop(|_| looping, cx));
    }

    /// Turns the A-B loop on or off for all blocks.
    ///
    /// `turn` gets `true` if the loop is on in all blocks that have both
    /// points, and there is one. It returns the new state. A block without
    /// both points stays as it is, and shows a note if the loop is turned on.
    pub fn turn_ab_loop(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let is_set = |view: &Block| view.ab_loop().is_set();
        let every = self.all(cx, |view| !is_set(view) || view.ab_loop().is_on());
        let on = turn(every && !self.all(cx, |view| !is_set(view)));
        self.each(cx, |view, cx| {
            if on || is_set(view) {
                // The note says why not.
                let _ = view.turn_ab_loop(|_| on, cx);
            }
        });
    }

    /// Changes how all blocks fit their pictures.
    ///
    /// If all videos already fill their blocks, each block shows the whole
    /// picture. Otherwise each picture fills its block.
    pub fn toggle_fit(&self, cx: &mut App) {
        let filled = self.all(cx, |view| !view.player().has_video() || view.fills());
        let fit = if filled {
            VideoFit::Fit
        } else {
            VideoFit::Fill
        };
        self.each(cx, |view, cx| view.set_fit(fit, cx));
    }

    /// Shows or hides the subtitles in all blocks.
    ///
    /// `turn` gets `true` if all blocks that have subtitles show them, and
    /// returns the new state.
    pub fn turn_subtitles(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let shown = turn(self.all(cx, |view| !view.has_subtitles() || view.shows_subtitles()));
        self.each(cx, |view, cx| view.turn_subtitles(|_| shown, cx));
    }

    /// Sets whether bitmap subtitles show only their forced events, in all
    /// blocks that show bitmap subtitles.
    ///
    /// `turn` gets `true` if all these blocks show only the forced events, and
    /// returns the new state.
    pub fn turn_forced(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let alone = turn(self.all(cx, |view| {
            !view.can_show_forced_alone() || view.shows_forced_alone()
        }));
        self.each(cx, |view, cx| {
            if view.can_show_forced_alone() {
                view.turn_forced(|_| alone, cx);
            }
        });
    }

    /// Turns deinterlacing on or off for all blocks with video.
    ///
    /// `turn` gets `true` if all these blocks deinterlace, and returns the new
    /// state.
    pub fn turn_deinterlace(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let on = turn(self.all(cx, |view| !view.player().has_video() || view.deinterlaces()));
        self.each(cx, |view, cx| {
            if view.player().has_video() {
                view.turn_deinterlace(|_| on, cx);
            }
        });
    }

    /// Turns night mode on or off for all blocks with sound.
    ///
    /// `turn` gets `true` if it is on for all these blocks, and returns the
    /// new state.
    pub fn turn_night_mode(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let on = turn(self.all(cx, |view| {
            !view.player().has_audio() || view.effects().night_mode
        }));
        self.each_with_sound(cx, |view, cx| view.turn_night_mode(|_| on, cx));
    }

    /// Turns the same loudness on or off for all blocks with sound.
    ///
    /// `turn` gets `true` if it is on for all these blocks, and returns the
    /// new state.
    pub fn turn_same_loudness(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let on = turn(self.all(cx, |view| {
            !view.player().has_audio() || view.effects().same_loudness
        }));
        self.each_with_sound(cx, |view, cx| view.turn_same_loudness(|_| on, cx));
    }

    /// Turns skip silence on or off for all blocks with sound, except live
    /// streams.
    ///
    /// `turn` gets `true` if it is on for all these blocks, and returns the
    /// new state.
    pub fn turn_skip_silence(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let on = turn(self.all(cx, |view| {
            !view.can_skip_silence() || view.effects().skip_silence
        }));
        self.each(cx, |view, cx| {
            if view.can_skip_silence() {
                view.turn_skip_silence(|_| on, cx);
            }
        });
    }

    /// Turns the equalizer on or off for all blocks with sound.
    ///
    /// `turn` gets `true` if it is on for all these blocks, and returns the
    /// new state.
    pub fn turn_equalizer(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let on = turn(self.all(cx, |view| {
            !view.player().has_audio() || view.effects().equalizer.on
        }));
        self.each_with_sound(cx, |view, cx| view.turn_equalizer(|_| on, cx));
    }

    /// Gives all blocks with sound the equalizer in Settings in place of their
    /// own.
    pub fn use_settings_equalizer(&self, cx: &mut App) {
        self.each_with_sound(cx, |view, cx| view.use_settings_equalizer(cx));
    }

    /// Turns the dialogue boost on or off for all blocks whose sound has a
    /// center channel.
    ///
    /// `turn` gets `true` if it is on for all these blocks, and returns the
    /// new state.
    pub fn turn_dialogue_boost(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let on = turn(self.all(cx, |view| {
            !view.has_center_channel() || view.effects().dialogue_boost
        }));
        self.each(cx, |view, cx| {
            if view.has_center_channel() {
                view.turn_dialogue_boost(|_| on, cx);
            }
        });
    }

    /// Mutes or unmutes all blocks.
    ///
    /// `turn` gets `true` if all blocks are muted, and returns the new state.
    pub fn turn_mute(&self, turn: impl FnOnce(bool) -> bool, cx: &mut App) {
        let muted = turn(self.all(cx, Block::is_muted));
        self.each(cx, |view, cx| view.turn_mute(|_| muted, cx));
    }
}

/// Moves all blocks to the position of `to`, and plays or pauses them as `to`
/// does.
///
/// `to` also seeks to its own position, so that all blocks continue from the
/// same time.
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
