//! The blocks: adding and closing them, telling them where they are,
//! putting one in another's place, maximizing one, and moving one to
//! another window or one of its own.

use anyhow::Result;
use gpui::{
    App, AppContext, Context, Entity, EntityId, Pixels, Size, Window, WindowHandle, px, size,
};
use serde_json::Value;

use super::{Slot, TOOLBAR_SPACE, Workspace};
use crate::api::{self, Invocation};
use crate::app::{Awake, refresh_menus};
use crate::cast::Device;
use crate::player::{Block, BlockLayout, BlockView, BlockViewEvent};
use crate::progress::{self, Note};
use crate::ui::displays;
use crate::ui::theme::layout::{
    AUDIO_WINDOW_SIZE, VIDEO_WINDOW_SIZE, WINDOW_MIN_SIZE, WINDOW_SIZE,
};

/// A block one window let go of, and what drew it there, for another
/// to take in.
pub struct Released {
    block: Entity<Block>,
    view: Entity<BlockView>,
}

impl Workspace {
    /// Add `block`, drawn here, last among them.
    pub(super) fn add_block(&mut self, block: Entity<Block>, cx: &mut Context<Self>) {
        self.play_here(&block, cx);
        let graveyard = self.graveyard.clone();
        let window = self.window;
        let view = cx.new(|cx| BlockView::new(block.clone(), graveyard, window, cx));
        self.add_view(block, view, cx);
    }

    /// Add `block`, drawn by `view`, last among them.
    fn add_view(&mut self, block: Entity<Block>, view: Entity<BlockView>, cx: &mut Context<Self>) {
        let id = block.entity_id();
        let subscription = cx.subscribe(&view, move |this, _, event, cx| match event {
            BlockViewEvent::Activate => {
                this.active = Some(id);
                this.keyboard_focus = false;
                this.blocks_changed(cx);
                // Video → Aspect Ratio and Crop check this one's now.
                refresh_menus(cx);
            }
            BlockViewEvent::Pressed => this.note_front_block(id),
        });
        self.blocks.push(Slot {
            block,
            view,
            _subscription: subscription,
        });
    }

    /// Tell the blocks where they are and whether the mouse is in the window.
    /// The one in the top-left corner is under the traffic lights.
    pub(super) fn blocks_changed(&mut self, cx: &mut Context<Self>) {
        let alone = self.blocks.len() == 1;
        let top_left = self.maximized.or_else(|| self.blocks.first().map(Slot::id));
        let active = self.active_block().map(|block| block.entity_id());
        // A ring tells which block the keys went to, among others.
        let ring = self.keyboard_focus && self.maximized.is_none() && !alone;
        for slot in &self.blocks {
            let id = Some(slot.id());
            let layout = BlockLayout {
                active: active == id,
                focus_ring: ring && active == id,
                maximized: self.maximized == id,
                alone,
                top_left: top_left == id,
                mouse_in_window: self.mouse_inside,
                mouse_idle: self.mouse_idle,
                resizing: self.resizing,
            };
            slot.view.update(cx, |view, cx| view.set_layout(layout, cx));
        }
        cx.notify();
    }

    /// Close the block `id`; the window stays, empty after the last.
    pub fn close(&mut self, id: EntityId, cx: &mut Context<Self>) {
        if let Some(index) = self.blocks.iter().position(|slot| slot.id() == id) {
            let slot = self.blocks.remove(index);
            let note = slot.block.read(cx).progress();
            progress::note(note, true, cx);
            slot.view.update(cx, |view, cx| view.release_pictures(cx));
            Self::let_go_of_block_sound(&slot.block, cx);
        }
        if self.maximized == Some(id) {
            self.maximized = None;
        }
        if self.active == Some(id) {
            self.active = None;
        }
        self.blocks_changed(cx);
    }

    /// Run `command` on the block `id`, given `args` (null for none), once
    /// the event is handled: what the window does to its blocks, a drop say.
    pub(super) fn send_to_block(&self, id: EntityId, command: &str, args: Value, cx: &mut App) {
        let Some(slot) = self.blocks.iter().find(|slot| slot.id() == id) else {
            return;
        };
        let name = slot.block.read(cx).id().to_string();
        api::dispatch(Invocation::new(command).with_args(args).on_block(name), cx);
    }

    /// Run `command` in this window, given `args` (null for none), once the
    /// event is handled: what its controls do.
    pub(super) fn send(&self, command: &str, args: Value, cx: &mut App) {
        let invocation = Invocation::new(command)
            .with_args(args)
            .in_window(self.id().to_string());
        api::dispatch(invocation, cx);
    }

    /// Move the block `id` to a new window, sized for it, where it keeps
    /// playing through what this one plays through: beside this one, on
    /// its display. The window, or why none opened.
    pub fn move_to_new_window(
        &mut self,
        id: EntityId,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<Option<WindowHandle<Self>>> {
        let Some(slot) = self.blocks.iter().find(|slot| slot.id() == id) else {
            return Ok(None);
        };
        let window_size = window_size_for(slot.block.read(cx));
        let here = window.display(cx).map(|display| (display, window.bounds()));
        let opened = match here {
            Some((display, from)) => {
                let bounds = displays::beside(from, window_size, display.bounds());
                Self::open_window_at(Some(display.id()), bounds, cx)
            }
            None => Self::open_window(window_size, cx),
        };
        let opened = opened?;
        let Some(released) = self.release_block(id, cx) else {
            return Ok(None);
        };
        opened.update(cx, |workspace, _, cx| workspace.take_block(released, cx))?;
        Ok(Some(opened))
    }

    /// Let go of the block `id`, for another window to take in (`take_block`).
    pub fn release_block(&mut self, id: EntityId, cx: &mut Context<Self>) -> Option<Released> {
        let index = self.blocks.iter().position(|slot| slot.id() == id)?;
        let slot = self.blocks.remove(index);
        if self.maximized == Some(id) {
            self.maximized = None;
        }
        if self.active == Some(id) {
            self.active = None;
        }
        self.blocks_changed(cx);
        Some(Released {
            block: slot.block,
            view: slot.view,
        })
    }

    /// Take in a block another window let go of, last among them, playing
    /// on through its own output, or else through what this one plays
    /// through; keys go to it.
    pub fn take_block(&mut self, Released { block, view }: Released, cx: &mut Context<Self>) {
        let (graveyard, window) = (self.graveyard.clone(), self.window);
        view.update(cx, |view, cx| view.move_to_window(graveyard, window, cx));
        let id = block.entity_id();
        self.active = Some(id);
        self.note_front_block(id);
        self.play_here(&block, cx);
        self.add_view(block, view, cx);
        self.blocks_changed(cx);
        refresh_menus(cx);
    }

    /// Close every block but `id`.
    pub fn close_others(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let others: Vec<EntityId> = self
            .blocks
            .iter()
            .map(Slot::id)
            .filter(|&other| other != id)
            .collect();
        for other in others {
            self.close(other, cx);
        }
    }

    pub fn close_all(&mut self, cx: &mut Context<Self>) {
        let notes = self.progress(cx);
        progress::note(notes, true, cx);
        for slot in self.blocks.drain(..) {
            slot.view.update(cx, |view, cx| view.release_pictures(cx));
            Self::let_go_of_block_sound(&slot.block, cx);
        }
        self.maximized = None;
        self.active = None;
        self.blocks_changed(cx);
    }

    /// Put the block `id` at `place` among them, from 0, the blocks between
    /// moving over, as a block dragged onto another goes; past the last is
    /// last. Shortcuts go to it there.
    pub fn move_block_to(&mut self, id: EntityId, place: usize, cx: &mut Context<Self>) {
        let Some(from) = self.blocks.iter().position(|slot| slot.id() == id) else {
            return;
        };
        let to = place.min(self.blocks.len() - 1);
        if from != to {
            let block = self.blocks.remove(from);
            self.blocks.insert(to, block);
            self.active = Some(id);
            self.blocks_changed(cx);
            refresh_menus(cx);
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

    /// How many blocks it has.
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// The block shortcuts go to: the maximized one, else the one the mouse
    /// was last over (or clicked), else the first.
    fn active_slot(&self) -> Option<&Slot> {
        let find = |id: EntityId| self.blocks.iter().find(|slot| slot.id() == id);
        self.maximized
            .and_then(find)
            .or_else(|| self.active.and_then(find))
            .or_else(|| self.blocks.first())
    }

    /// The block shortcuts go to (`active_slot`).
    pub(super) fn active_block(&self) -> Option<Entity<Block>> {
        self.active_slot().map(|slot| slot.block.clone())
    }

    /// What draws the block `id`.
    #[cfg(test)]
    pub(crate) fn view_of(&self, id: EntityId) -> Option<&Entity<BlockView>> {
        self.blocks
            .iter()
            .find(|slot| slot.id() == id)
            .map(|slot| &slot.view)
    }

    /// What its players keep awake: the screen while a video plays, the
    /// computer while only sound does, or a block casts (the media is
    /// served from here).
    pub fn keeps_awake(&self, cx: &App) -> Awake {
        self.blocks
            .iter()
            .map(|slot| {
                let block = slot.block.read(cx);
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

    /// The names of the chapters of the block shortcuts go to, and the one
    /// it's in.
    pub fn active_chapters(&self, cx: &App) -> (Vec<String>, Option<usize>) {
        self.active_slot().map_or((Vec::new(), None), |slot| {
            let block = slot.block.read(cx);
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
            .filter_map(|slot| slot.block.read(cx).progress())
            .collect()
    }

    /// The device the block shortcuts go to casts to.
    pub fn active_casting(&self, cx: &App) -> Option<Device> {
        self.active_slot()?.block.read(cx).casting().cloned()
    }

    /// Whether the block shortcuts go to has sound, or isn't yet known to
    /// have none; with no block, whether one would.
    pub fn active_has_audio(&self, cx: &App) -> bool {
        self.active_slot().is_none_or(|slot| {
            slot.block
                .read(cx)
                .player()
                .info()
                .is_none_or(|info| info.has_audio)
        })
    }

    /// Play the block shortcuts go to here again, if it casts; whether it
    /// did.
    pub fn end_active_cast(&mut self, cx: &mut Context<Self>) -> bool {
        self.active_block()
            .is_some_and(|block| block.update(cx, |block, cx| block.end_cast(cx)))
    }

    /// Stop every device its blocks cast to, as the app quits or the window
    /// closes, handing back the threads stopping them.
    pub fn stop_casts(&mut self, cx: &mut App) -> Vec<std::thread::JoinHandle<()>> {
        self.blocks
            .iter()
            .filter_map(|slot| slot.block.update(cx, |block, _| block.stop_cast()))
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

/// A window for one file: the video at the size it shows (scaled down to
/// fit a typical screen), a square for audio, and 16:9 while the file is
/// still opening.
fn window_size_for(block: &Block) -> Size<Pixels> {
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
