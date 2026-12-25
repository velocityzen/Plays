//! The blocks: adding and closing them, telling them where they are,
//! putting one at another place in their order, maximizing one, and
//! moving one to another window or one of its own.

use anyhow::Result;
use gpui::{App, Context, Entity, EntityId, Pixels, Point, Size, Window, px, size};
use serde_json::Value;

use crate::api::{self, Invocation};
use crate::app::Awake;
use crate::block::Block;
use crate::cast::Device;
use crate::player_window::{PlayerWindow, PlayerWindowEvent, PlayerWindowHandle, TOOLBAR_SPACE};
use crate::progress::{self, Note};
use crate::screens;
use crate::settings::Settings;
use media::tracks::TrackKind;
use ui::theme::layout::{AUDIO_WINDOW_SIZE, VIDEO_WINDOW_SIZE, WINDOW_MIN_SIZE, WINDOW_SIZE};

impl PlayerWindow {
    /// Add `block`, playing here, last among them: arranged by hand,
    /// beside the last of them.
    pub(in crate::player_window) fn add_block(
        &mut self,
        block: Entity<Block>,
        cx: &mut Context<Self>,
    ) {
        self.play_here(&block, cx);
        let id = block.entity_id();
        self.arrange_added(id);
        self.blocks.push(block);
        self.note_added_block(id);
    }

    /// The blocks changed, or where they are: they're in the order they're
    /// arranged in, those that float last, and what draws the window
    /// follows.
    pub(in crate::player_window) fn blocks_changed(&mut self, cx: &mut Context<Self>) {
        self.follow_arrangement();
        cx.notify();
    }

    /// Where the block `id` is among them.
    pub(in crate::player_window) fn place_of(&self, id: EntityId) -> Option<usize> {
        self.blocks.iter().position(|block| block.entity_id() == id)
    }

    /// The block `id`.
    pub(in crate::player_window) fn block(&self, id: EntityId) -> Option<&Entity<Block>> {
        self.blocks.iter().find(|block| block.entity_id() == id)
    }

    /// Close the block `id`; the window stays, empty after the last. If it
    /// was in front, the one in front before it, or opened last, comes in
    /// front (`front_after_close`): ⌘W again and again closes the blocks
    /// newest first.
    pub fn close(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let in_front = self.shortcut_block().map(Entity::entity_id) == Some(id);
        if let Some(index) = self.place_of(id) {
            let block = self.blocks.remove(index);
            self.arrange_without(id);
            self.land(id);
            let note = block.read(cx).progress();
            progress::note(note, true, cx);
            Self::let_go_of_block_sound(&block, cx);
            cx.emit(PlayerWindowEvent::LetGo {
                block,
                closed: true,
            });
        }
        if self.maximized == Some(id) {
            self.maximized = None;
        }
        if self.active == Some(id) {
            self.active = None;
        }
        if in_front {
            self.active = self.front_after_close();
        }
        self.blocks_changed(cx);
    }

    /// Run `command` on the block `id`, given `args` (null for none), once
    /// the event is handled: what the window does to its blocks, a drop say.
    pub(in crate::player_window) fn send_to_block(
        &self,
        id: EntityId,
        command: &str,
        args: Value,
        cx: &mut App,
    ) {
        let Some(block) = self.block(id) else {
            return;
        };
        let name = block.read(cx).id().to_string();
        api::dispatch(Invocation::new(command).with_args(args).on_block(name), cx);
    }

    /// Move the block `id` to a new window, sized for it, where it keeps
    /// playing through what this one plays through: beside this one, on
    /// its screen. The window, or why none opened.
    pub fn move_to_new_window(
        &mut self,
        id: EntityId,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<Option<PlayerWindowHandle>> {
        self.move_to_window_opened(id, cx, |size, cx| {
            Self::open_window_beside(window, size, cx)
        })
    }

    /// Move the block `id` to a new window, as `move_to_new_window` does,
    /// but centered on `at`, a point on the screen `window` is on, relative
    /// to it, where the block was let go (`open_window_on`).
    pub(in crate::player_window) fn move_to_new_window_at(
        &mut self,
        id: EntityId,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<Option<PlayerWindowHandle>> {
        self.move_to_window_opened(id, cx, |size, cx| {
            Self::open_window_on(at, window, size, cx)
        })
    }

    /// Move the block `id` to the empty window `open` opens, given the
    /// size for it.
    fn move_to_window_opened(
        &mut self,
        id: EntityId,
        cx: &mut Context<Self>,
        open: impl FnOnce(Size<Pixels>, &mut App) -> Result<PlayerWindowHandle>,
    ) -> Result<Option<PlayerWindowHandle>> {
        let Some(block) = self.block(id) else {
            return Ok(None);
        };
        let opened = open(window_size_for(block.read(cx)), cx)?;
        let Some(block) = self.release_block(id, cx) else {
            return Ok(None);
        };
        opened.update(cx, |player_window, _, cx| {
            player_window.take_block(block, cx)
        })?;
        Ok(Some(opened))
    }

    /// Open an empty window `size` big beside `window`, on its screen, as
    /// far as that has room (`screens::next_to`); as a new window opens
    /// where it's on none.
    pub(in crate::player_window) fn open_window_beside(
        window: &Window,
        size: Size<Pixels>,
        cx: &mut App,
    ) -> Result<PlayerWindowHandle> {
        match window.display(cx) {
            Some(screen) => {
                let bounds = screens::next_to(window.bounds(), size, screen.bounds());
                Self::open_window_at(Some(screen.id()), bounds, cx)
            }
            None => Self::open_window(size, cx),
        }
    }

    /// Open an empty window `size` big centered on `at`, a point on the
    /// screen `window` is on, relative to it, as far as that has room; or,
    /// with `at` off that screen, on the mouse, on whichever screen the
    /// system says it's on (`screens::with_mouse_at`); as a new window
    /// opens where `window` is on none.
    fn open_window_on(
        at: Point<Pixels>,
        window: &Window,
        size: Size<Pixels>,
        cx: &mut App,
    ) -> Result<PlayerWindowHandle> {
        let Some(screen) = window.display(cx) else {
            return Self::open_window(size, cx);
        };
        let (screen, at) = match screens::with_mouse_at(cx) {
            Some(mouse) if !screen.bounds().contains(&at) => mouse,
            _ => (screen, at),
        };
        let bounds = screens::centered_on(at, size, screen.bounds());
        Self::open_window_at(Some(screen.id()), bounds, cx)
    }

    /// Let go of the block `id`, for another window to take in (`take_block`).
    pub fn release_block(&mut self, id: EntityId, cx: &mut Context<Self>) -> Option<Entity<Block>> {
        let index = self.place_of(id)?;
        let block = self.blocks.remove(index);
        self.arrange_without(id);
        self.land(id);
        if self.maximized == Some(id) {
            self.maximized = None;
        }
        if self.active == Some(id) {
            self.active = None;
        }
        cx.emit(PlayerWindowEvent::LetGo {
            block: block.clone(),
            closed: false,
        });
        self.blocks_changed(cx);
        Some(block)
    }

    /// Take in a block another window let go of, last among them (beside
    /// the last, arranged by hand), playing on through its own output, or
    /// else through what this one plays through; keys go to it.
    pub fn take_block(&mut self, block: Entity<Block>, cx: &mut Context<Self>) {
        let id = block.entity_id();
        self.active = Some(id);
        self.note_front_block(id);
        self.add_block(block, cx);
        self.blocks_changed(cx);
    }

    /// Close every block but `id`.
    pub fn close_others(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let others: Vec<EntityId> = self
            .blocks
            .iter()
            .map(Entity::entity_id)
            .filter(|&other| other != id)
            .collect();
        for other in others {
            self.close(other, cx);
        }
    }

    pub fn close_all(&mut self, cx: &mut Context<Self>) {
        let notes = self.progress(cx);
        progress::note(notes, true, cx);
        for block in std::mem::take(&mut self.blocks) {
            Self::let_go_of_block_sound(&block, cx);
            cx.emit(PlayerWindowEvent::LetGo {
                block,
                closed: true,
            });
        }
        self.floating.clear();
        self.maximized = None;
        self.active = None;
        self.blocks_changed(cx);
    }

    /// Put the block `id` at `place` in the grid, from 0, the blocks between
    /// moving over; past the last is last. Arranged by hand, they fill its
    /// cells in that order. One that floats does no longer. Shortcuts go to
    /// it there.
    pub fn move_block_to(&mut self, id: EntityId, place: usize, cx: &mut Context<Self>) {
        let Some(from) = self.place_of(id) else {
            return;
        };
        let to = place.min(self.places_for(id) - 1);
        let floated = self.land(id).is_some();
        if floated {
            self.arrange_added(id);
        }
        if from != to || floated {
            let block = self.blocks.remove(from);
            self.blocks.insert(to, block);
            let order: Vec<EntityId> = self.blocks.iter().map(Entity::entity_id).collect();
            self.arranged = self
                .arranged
                .take()
                .map(|arranged| arranged.refilled(&order));
            self.active = Some(id);
            self.blocks_changed(cx);
        }
    }

    /// Show the block `id` alone, or every block again if it is; a window's
    /// only block fills the screen instead, or no longer does.
    pub fn zoom(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocks.len() == 1 {
            window.toggle_fullscreen();
        } else {
            self.maximized = (self.maximized != Some(id)).then_some(id);
            self.blocks_changed(cx);
        }
    }

    /// How many places its grid has for its block `id`: one for each block
    /// in it, and one more if it floats.
    pub fn places_for(&self, id: EntityId) -> usize {
        self.blocks.len() - self.floating.len() + usize::from(self.floats(id))
    }

    /// How many blocks it has.
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// The block shortcuts go to: the maximized one, else the one the mouse
    /// was last over (or clicked), else the first.
    fn shortcut_block(&self) -> Option<&Entity<Block>> {
        self.maximized
            .and_then(|id| self.block(id))
            .or_else(|| self.active.and_then(|id| self.block(id)))
            .or_else(|| self.blocks.first())
    }

    /// The block shortcuts go to (`shortcut_block`).
    pub(in crate::player_window) fn active_block(&self) -> Option<Entity<Block>> {
        self.shortcut_block().cloned()
    }

    /// What its players keep awake: the screen while a video plays, the
    /// computer while only sound does, or a block casts (the media is
    /// served from here).
    pub fn keeps_awake(&self, cx: &App) -> Awake {
        self.blocks
            .iter()
            .map(|block| {
                let block = block.read(cx);
                let player = block.player();
                if block.casting().is_some() {
                    Awake::Computer
                } else if !player.is_playing() {
                    Awake::Nothing
                } else if player.has_video() {
                    Awake::Screen
                } else {
                    Awake::Computer
                }
            })
            .max()
            .unwrap_or_default()
    }

    /// What the tracks menu calls each of the tracks of `kind` of the block
    /// shortcuts go to.
    pub fn active_tracks(&self, kind: TrackKind, cx: &App) -> Vec<String> {
        self.shortcut_block()
            .map_or_else(Vec::new, |block| block.read(cx).track_labels(kind))
    }

    /// The names of the chapters of the block shortcuts go to, and the one
    /// it's in.
    pub fn active_chapters(&self, cx: &App) -> (Vec<String>, Option<usize>) {
        self.shortcut_block().map_or((Vec::new(), None), |block| {
            let block = block.read(cx);
            let names = block
                .chapters()
                .iter()
                .enumerate()
                .map(|(index, chapter)| chapter.name(index))
                .collect();
            (names, block.chapter())
        })
    }

    /// Where its blocks' files are, for resuming them.
    pub fn progress(&self, cx: &App) -> Vec<Note> {
        self.blocks
            .iter()
            .filter_map(|block| block.read(cx).progress())
            .collect()
    }

    /// The device the block shortcuts go to casts to.
    pub fn active_casting(&self, cx: &App) -> Option<Device> {
        self.shortcut_block()?.read(cx).casting().cloned()
    }

    /// Whether the block shortcuts go to has sound, or isn't yet known to
    /// have none; with no block, whether one would.
    pub fn active_has_audio(&self, cx: &App) -> bool {
        self.shortcut_block().is_none_or(|block| {
            block
                .read(cx)
                .player()
                .info()
                .is_none_or(|info| info.has_audio)
        })
    }

    /// Whether the block shortcuts go to is known to have a picture.
    pub fn active_has_video(&self, cx: &App) -> bool {
        self.shortcut_block()
            .is_some_and(|block| block.read(cx).player().has_video())
    }

    /// Play the block shortcuts go to here again, if it casts; whether it
    /// did.
    pub fn end_active_cast(&mut self, cx: &mut Context<Self>) -> bool {
        self.active_block()
            .is_some_and(|block| block.update(cx, |block, cx| block.end_cast(cx)))
    }

    /// Stop every device its blocks cast to, as the app quits or the window
    /// closes, handing back the tasks stopping them.
    pub fn stop_casts(&mut self, cx: &mut App) -> Vec<gpui::Task<()>> {
        self.blocks
            .iter()
            .filter_map(|block| block.update(cx, |block, _| block.stop_cast()))
            .collect()
    }

    /// Run `f` on the block shortcuts go to.
    #[cfg(test)]
    pub fn with_active(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Block, &mut Context<Block>),
    ) {
        if let Some(block) = self.active_block() {
            block.update(cx, f);
        }
    }
}

/// How many columns `count` blocks are laid out in, as Settings say.
pub(in crate::player_window) fn columns(count: usize, cx: &App) -> usize {
    cx.global::<Settings>()
        .columns_for(count)
        .clamp(1, count.max(1))
}

/// A window for one file: the video at the size it shows (scaled down to
/// fit a typical screen), a square for audio, and 16:9 while the file is
/// still opening.
pub(in crate::player_window) fn window_size_for(block: &Block) -> Size<Pixels> {
    let info = block.player().info();
    let content = match block.framing() {
        Some(framing) => {
            let (width, height) = framing.size;
            let scale = (WINDOW_SIZE.width / px(width))
                .min(WINDOW_SIZE.height / px(height))
                .min(1.);
            size(px(width * scale), px(height * scale))
        }
        _ if info.as_ref().is_some_and(|i| !i.has_video) => AUDIO_WINDOW_SIZE,
        _ => VIDEO_WINDOW_SIZE,
    };
    size(
        content.width.max(WINDOW_MIN_SIZE.width),
        (content.height + TOOLBAR_SPACE).max(WINDOW_MIN_SIZE.height),
    )
}
