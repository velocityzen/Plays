//! A window that belongs to a block and opens beside the video: the console,
//! the playlist or the equalizer.
//!
//! A block has at most one window of each kind. This module opens and closes
//! it (`turn`), makes its title from the name of the block (`title`), runs the
//! keys of the block that are pressed in it (`run`), and closes it with the
//! block (`follow`). When a window closes, the block
//! forgets it only if no newer window took its place.

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, Pixels, Render, SharedString, Size,
    Subscription, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions,
};

use super::Block;
use crate::api::{self, Invocation, Scope};
use crate::id::Id;
use crate::player_window::float_with_players;
use crate::screens;
use ui::APP_ID;
use ui::theme::layout::TRAFFIC_LIGHTS;

/// What fills such a window.
pub(in crate::block) trait SideView: Render + Sized {
    /// What its window is called, before what its block is.
    const NAME: &'static str;
    /// How big it opens, and the smallest it gets.
    const SIZE: Size<Pixels>;
    const MIN_SIZE: Size<Pixels>;

    /// The one of its kind that `block` has.
    fn side(block: &mut Block) -> &mut Side<Self>;

    /// One for `block`, in `window`, whose title is `title`.
    fn new(
        block: &Entity<Block>,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self;
}

/// Open the window of `block`'s that a `V` fills, beside `beside`, the
/// player window it's in, or close it, as `turn` has it, given whether it's
/// open; one open comes to the front as it's opened again.
pub(in crate::block) fn turn<V: SideView>(
    block: &Entity<Block>,
    beside: AnyWindowHandle,
    turn: impl FnOnce(bool) -> bool,
    cx: &mut App,
) {
    let open = block.update(cx, |block, _| V::side(block).open());
    match (open, turn(open.is_some())) {
        (Some(handle), true) => {
            handle
                .update(cx, |_, window, _| window.activate_window())
                .ok();
        }
        // Its view, let go as it goes, tells its block (`follow`).
        (Some(handle), false) => {
            handle
                .update(cx, |_, window, _| window.remove_window())
                .ok();
        }
        (None, true) => match open_beside::<V>(block, beside, cx) {
            Ok(handle) => block.update(cx, |block, cx| {
                V::side(block).opened(handle);
                cx.notify();
            }),
            Err(err) => log::error!("could not open the {} window: {err:#}", V::NAME),
        },
        (None, false) => {}
    }
}

/// Open a window that a `V` fills for `block`, beside `beside`, on its
/// screen.
fn open_beside<V: SideView>(
    block: &Entity<Block>,
    beside: AnyWindowHandle,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<V>> {
    let placed = beside
        .update(cx, |_, window, cx| (window.bounds(), window.display(cx)))
        .ok();
    let (screen, bounds) = match placed {
        Some((from, Some(screen))) => (
            Some(screen.id()),
            screens::next_to(from, V::SIZE, screen.bounds()),
        ),
        _ => {
            let screen = screens::in_use(cx);
            (screen, Bounds::centered(screen, V::SIZE, cx))
        }
    };
    let title = title::<V>(block.read(cx));
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: screen,
            titlebar: Some(titlebar(title.clone())),
            window_min_size: Some(V::MIN_SIZE),
            app_id: Some(APP_ID.into()),
            // Keys stay with the video, the one that opened it there
            // closing it again.
            focus: false,
            ..Default::default()
        },
        |window, cx| cx.new(|cx| V::new(block, title, window, cx)),
    )?;
    float_with_players(cx);
    Ok(handle)
}

/// Its window's title bar: none to see. On macOS the traffic lights sit
/// over the window's top, as in Settings. The title still names the window
/// in the Window menu.
fn titlebar(title: SharedString) -> TitlebarOptions {
    let mac = cfg!(target_os = "macos");
    TitlebarOptions {
        title: Some(title),
        appears_transparent: mac,
        traffic_light_position: mac.then_some(TRAFFIC_LIGHTS),
    }
}

/// The title of `block`'s window that a `V` fills: its name, and what the
/// block is called.
pub(in crate::block) fn title<V: SideView>(block: &Block) -> SharedString {
    format!("{} — {}", V::NAME, block.header_title()).into()
}

/// A key or a menu item for a block, pressed in a window of the block `id`,
/// is for that block, not for the one keys go to in the window in front.
/// Others go on.
pub(in crate::block) fn run(invocation: &Invocation, id: Id, cx: &mut App) {
    let for_block = api::find(&invocation.command).is_some_and(|spec| spec.scope == Scope::Block);
    if !for_block || !invocation.target.is_empty() {
        cx.propagate();
        return;
    }
    api::dispatch(invocation.clone().on_block(id.to_string()), cx);
}

/// Have `window`, a new one that the `V` being made fills, close as `block`
/// does; and `block` have none open once it goes, by its own button, ⌘W or
/// the block's command. For as long as what's given back is kept.
pub(in crate::block) fn follow<V: SideView>(
    block: &Entity<Block>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Subscription {
    let handle = window.window_handle().downcast::<V>();
    let weak = block.downgrade();
    cx.on_release(move |_, cx| {
        if let (Some(block), Some(handle)) = (weak.upgrade(), handle) {
            block.update(cx, |block, cx| {
                if V::side(block).closed(handle) {
                    cx.notify();
                }
            });
        }
    })
    .detach();
    cx.observe_release_in(block, window, |_, _, window, _| window.remove_window())
}

pub(in crate::block) struct Side<V: 'static> {
    /// The one open.
    open: Option<WindowHandle<V>>,
}

impl<V: 'static + Render> Side<V> {
    /// None open.
    pub(in crate::block) fn new() -> Self {
        Self { open: None }
    }

    /// The one open.
    pub(in crate::block) fn open(&self) -> Option<WindowHandle<V>> {
        self.open
    }

    pub(in crate::block) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// `handle` opened: it's the one open now.
    pub(in crate::block) fn opened(&mut self, handle: WindowHandle<V>) {
        self.open = Some(handle);
    }

    /// `handle` closed: unless another took its place, none is open.
    /// Whether it was the one open.
    pub(in crate::block) fn closed(&mut self, handle: WindowHandle<V>) -> bool {
        let was = self.open == Some(handle);
        if was {
            self.open = None;
        }
        was
    }
}

#[cfg(test)]
#[path = "tests/side.rs"]
mod tests;
