//! The blocks of a window: adding and closing them, changing their order,
//! maximizing one, and moving one to another window.
//!
//! The active block is the one that gets the shortcuts.

use anyhow::Result;
use gpui::{App, Context, Entity, EntityId, Pixels, Point, Size, Window, px, size};
use serde_json::Value;

use crate::api::{self, Invocation};
use crate::app::Awake;
use crate::block::Block;
use crate::cast::{Device, Holds};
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

    /// Closes the block `id`. The window stays open, even if it is empty
    /// afterward.
    ///
    /// If the block was in front, another one comes to the front: the one that
    /// was last in front, or that opened last. If the user presses ⌘W
    /// repeatedly, the newest blocks close first.
    pub fn close(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let in_front = self.shortcut_block().map(Entity::entity_id) == Some(id);
        if let Some(index) = self.place_of(id) {
            let block = self.blocks.remove(index);
            self.arrange_without(id);
            self.land(id);
            let note = block.read(cx).progress(cx);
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

    /// Moves the block `id` to a new window beside this one, on the same
    /// screen.
    ///
    /// The size of the new window fits the block, which continues to play. The
    /// block keeps its own audio output, or else uses the output of the new
    /// window. Returns the new window, or `None` if this window does not have
    /// the block. Returns an error if no window can open.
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

    /// Removes the block `id` without closing it, and returns it. Another
    /// window must take it with [`take_block`](Self::take_block).
    ///
    /// Returns `None` if this window does not have the block.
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

    /// Takes a block that another window released, and adds it at the end.
    ///
    /// If the blocks are arranged by hand, it goes beside the last one. The
    /// block keeps its own audio output, or else uses the output of this
    /// window. The keys go to it.
    pub fn take_block(&mut self, block: Entity<Block>, cx: &mut Context<Self>) {
        let id = block.entity_id();
        self.active = Some(id);
        self.note_front_block(id);
        self.add_block(block, cx);
        self.blocks_changed(cx);
    }

    /// Closes all blocks except `id`.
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

    /// Closes all blocks. The window stays open.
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

    /// Moves the block `id` to a place in the grid, which counts from 0.
    ///
    /// The blocks between the old and the new place move over. A place after
    /// the end is the last place. If the blocks are arranged by hand, they
    /// fill the cells in the new order. A floating block goes into the grid.
    /// Shortcuts go to the block.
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

    /// Maximizes the block `id`, or shows all blocks again if it is maximized.
    ///
    /// If it is the only block of the window, this turns full screen on or off
    /// instead.
    pub fn zoom(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocks.len() == 1 {
            window.toggle_fullscreen();
        } else {
            self.maximized = (self.maximized != Some(id)).then_some(id);
            self.blocks_changed(cx);
        }
    }

    /// Returns the number of places in the grid for the block `id`.
    ///
    /// This is the number of blocks in the grid, and one more if the block
    /// floats.
    pub fn places_for(&self, id: EntityId) -> usize {
        self.blocks.len() - self.floating.len() + usize::from(self.floats(id))
    }

    /// Returns the number of blocks.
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

    /// Returns what must stay awake while the blocks of this window play.
    ///
    /// A video keeps the screen awake. Sound alone keeps only the computer
    /// awake. A cast does the same, because this computer serves the media.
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

    /// Returns the names of the tracks of this `kind` in the active block, as
    /// the track menu shows them.
    pub fn active_tracks(&self, kind: TrackKind, cx: &App) -> Vec<String> {
        self.shortcut_block()
            .map_or_else(Vec::new, |block| block.read(cx).track_labels(kind))
    }

    /// Returns the chapter names of the active block, and the index of the
    /// current chapter.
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

    /// Returns the playback positions of the files, which are stored to resume
    /// the files later.
    pub fn progress(&self, cx: &App) -> Vec<Note> {
        self.blocks
            .iter()
            .filter_map(|block| block.read(cx).progress(cx))
            .collect()
    }

    /// Returns the device to which the active block casts, if any.
    pub fn active_casting(&self, cx: &App) -> Option<Device> {
        self.shortcut_block()?.read(cx).casting().cloned()
    }

    /// Returns what the file of the active block holds, as far as it is known.
    /// Without a block, this is [`Holds::Any`].
    pub fn active_holds(&self, cx: &App) -> Holds {
        let info = self
            .shortcut_block()
            .and_then(|block| block.read(cx).player().info());
        Holds::of(info.as_deref())
    }

    /// Returns `true` if the active block is known to have a picture.
    pub fn active_has_video(&self, cx: &App) -> bool {
        self.shortcut_block()
            .is_some_and(|block| block.read(cx).player().has_video())
    }

    /// Ends the cast of the active block, which then plays here again. Returns
    /// `true` if it was casting.
    pub fn end_active_cast(&mut self, cx: &mut Context<Self>) -> bool {
        self.active_block()
            .is_some_and(|block| block.update(cx, |block, cx| block.end_cast(cx)))
    }

    /// Stops all devices to which the blocks cast, and returns the tasks that
    /// stop them.
    ///
    /// Call this when the app quits or the window closes, and wait for the
    /// tasks.
    pub fn stop_casts(&mut self, cx: &mut App) -> Vec<gpui::Task<()>> {
        self.blocks
            .iter()
            .filter_map(|block| block.update(cx, |block, _| block.stop_cast()))
            .collect()
    }

    /// Calls `f` with the active block, if there is one.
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
