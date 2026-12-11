//! A block's playlist in a window of its own (`playlist_window`): a row a
//! file, by its place and name, the one playing marked; one taken out of
//! it as it played shows where it was, unnumbered. A click plays a row's
//! file, a row dragged moves it, its cross takes it out, and files dropped
//! on it from elsewhere are added there; below, Add Files… and Save….
//! What's done here is done by the `block.playlist` commands.

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, ExternalPaths, SharedString, Subscription,
    TitlebarOptions, UniformListScrollHandle, WeakEntity, Window, WindowBounds, WindowHandle,
    WindowOptions, div, uniform_list,
};
use serde_json::{Value, json};

use super::block::{self, Block};
use super::playlist::Place;
use super::playlist_editing::PlaylistRow;
use super::playlist_window;
use crate::id::Id;
use crate::media::Source;
use crate::player_window::float_with_players;
use crate::screens;
use crate::ui::APP_ID;
use crate::ui::components::{Button, Icon, Sizable};
use crate::ui::frame::{framed, title_bar};
use crate::ui::theme::Theme;
use crate::ui::theme::playlist::{ROW_HEIGHT, WINDOW_MIN_SIZE, WINDOW_SIZE};

pub struct PlaylistWindowView {
    pub(super) block: WeakEntity<Block>,
    /// The block's, which what's done here is sent to.
    id: Id,
    /// Its window's title, as last set.
    title: SharedString,
    /// What it lists, as last drawn.
    rows: Vec<PlaylistRow>,
    /// Whether its block has a playlist, not just the one it plays.
    listed: bool,
    /// What its rows were drawn from (`Block::playlist_state`).
    drawn_from: Option<(u64, Option<Place>, Source)>,
    scroll: UniformListScrollHandle,
    /// Draws it again as its block's playlist changes.
    _changes: Subscription,
    /// Closes it as its block closes.
    _closes: Subscription,
}

/// A row being dragged to another place: the block's, and the place from
/// 1 it's dragged from.
#[derive(Clone, Copy)]
struct DraggedPlaylistRow {
    block: Id,
    from: usize,
}

/// What follows the mouse while a row is dragged: its name.
struct DraggedName(SharedString);

impl Render for DraggedName {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        div()
            .debug_selector(|| "dragged-playlist-row".into())
            .px_3()
            .py_1()
            .rounded_md()
            .bg(theme.surface)
            .shadow_lg()
            .font_family(theme.font.clone())
            .text_color(theme.text)
            .child(self.0.clone())
    }
}

impl PlaylistWindowView {
    /// Open the playlist window of `block`, beside `beside`, the player
    /// window it's in, on its screen.
    pub(super) fn open_window(
        block: &Entity<Block>,
        beside: AnyWindowHandle,
        cx: &mut App,
    ) -> anyhow::Result<WindowHandle<Self>> {
        let placed = beside
            .update(cx, |_, window, cx| (window.bounds(), window.display(cx)))
            .ok();
        let (screen, bounds) = match placed {
            Some((from, Some(screen))) => (
                Some(screen.id()),
                screens::next_to(from, WINDOW_SIZE, screen.bounds()),
            ),
            _ => {
                let screen = screens::in_use(cx);
                (screen, Bounds::centered(screen, WINDOW_SIZE, cx))
            }
        };
        let title = title_of(block.read(cx));
        let handle = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: screen,
                titlebar: Some(TitlebarOptions {
                    title: Some(title.clone()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                window_min_size: Some(WINDOW_MIN_SIZE),
                app_id: Some(APP_ID.into()),
                // Keys stay with the video, ⇧P there closing it again.
                focus: false,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Self::new(block, title, window, cx)),
        )?;
        float_with_players(cx);
        Ok(handle)
    }

    fn new(
        block: &Entity<Block>,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let closes = cx.observe_release_in(block, window, |_, _, window, _| {
            window.remove_window();
        });
        // As it goes, by its own button, ⌘W or its block's command, its
        // block has none open.
        let handle = window.window_handle().downcast::<Self>();
        let weak = block.downgrade();
        cx.on_release(move |_, cx| {
            if let (Some(block), Some(handle)) = (weak.upgrade(), handle) {
                playlist_window::closed(&block, handle, cx);
            }
        })
        .detach();
        // Its block draws as it plays: only a change to what's listed
        // draws it again.
        let changes = cx.observe(block, |this, block, cx| {
            if this.drawn_from.as_ref() != Some(&block.read(cx).playlist_state()) {
                cx.notify();
            }
        });
        Self {
            block: block.downgrade(),
            id: block.read(cx).id(),
            title,
            rows: Vec::new(),
            listed: false,
            drawn_from: None,
            scroll: UniformListScrollHandle::new(),
            _changes: changes,
            _closes: closes,
        }
    }

    /// Run `command` on its block, given `args` (null for none).
    fn send(&self, command: &str, args: Value, cx: &mut App) {
        block::send(self.id, command, args, cx);
    }

    /// Take what it lists, and its title, from `block`.
    fn take_rows(&mut self, block: &Block, window: &mut Window) {
        self.drawn_from = Some(block.playlist_state());
        self.rows = block.playlist_rows();
        self.listed = block.has_playlist();
        let title = title_of(block);
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }
}

impl Render for PlaylistWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        if let Some(block) = self.block.upgrade() {
            self.take_rows(block.read(cx), window);
        }
        let count = self.rows.iter().filter(|row| row.number.is_some()).count();
        let rows = self.rows.len();
        let row_theme = theme.clone();
        let list = uniform_list(
            "playlist-rows",
            rows,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .map(|at| this.render_row(at, &row_theme, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.scroll.clone())
        .flex_1()
        .min_h_0();
        let footer =
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    div()
                        .debug_selector(|| "playlist-count".into())
                        .text_sm()
                        .text_color(theme.text_muted)
                        .child(files(count)),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(Button::new("playlist-add", "Add Files…").small().on_click(
                            cx.listener(|this, _, _, cx| {
                                this.send("block.playlist.add", Value::Null, cx);
                            }),
                        ))
                        .child(Button::new("playlist-save", "Save…").small().on_click(
                            cx.listener(|this, _, _, cx| {
                                this.send("block.playlist.save", Value::Null, cx);
                            }),
                        )),
                );
        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .children(title_bar(Some(self.title.clone()), true, window))
            .child(
                div()
                    .id("playlist-window")
                    .debug_selector(|| "playlist-window".into())
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .drag_over::<ExternalPaths>(move |style, _, _, _| {
                        style.bg(theme.drop_highlight)
                    })
                    // Dropped past the rows, after them.
                    .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                        this.add(paths, None, cx);
                    }))
                    .child(list),
            )
            .child(footer);
        framed(content, true, window, &theme)
    }
}

impl PlaylistWindowView {
    /// The row at `at`: its place, its name, the one playing marked; its
    /// cross, where there's more than the one playing alone.
    fn render_row(&self, at: usize, theme: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let row = &self.rows[at];
        let name: SharedString = row.source.name().into();
        let block = self.id;
        let number = row.number;
        // Where what's dropped here goes: in its place, or after the one
        // playing taken out of it, next.
        let next = self.rows[at..]
            .iter()
            .find_map(|row| row.number)
            .unwrap_or(self.rows.iter().filter(|row| row.number.is_some()).count() + 1);
        let place = number.unwrap_or(next);
        let elsewhere = move |dragged: &DraggedPlaylistRow| {
            dragged.block == block && Some(dragged.from) != number
        };
        let highlight = theme.drop_highlight;
        let marker = div().w_4().flex_none().when(row.current, |this| {
            this.child(Icon::new("play").small().color(theme.accent))
        });
        let label = div()
            .w_8()
            .flex_none()
            .text_right()
            .text_color(theme.text_muted)
            .child(number.map_or_else(String::new, |number| number.to_string()));
        let title = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .when(row.current, |this| this.text_color(theme.accent))
            .child(name.clone())
            .when(number.is_none(), |this| {
                this.child(
                    div()
                        .text_color(theme.text_muted)
                        .child(" — playing, not in the playlist"),
                )
            });
        let element = div()
            .id(("playlist-row", at))
            .debug_selector(move || format!("playlist-row-{at}"))
            .h(ROW_HEIGHT)
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .hover(|style| style.bg(theme.surface_hover))
            .child(marker)
            .child(label)
            .child(title)
            .drag_over::<DraggedPlaylistRow>(move |style, dragged, _, _| {
                if elsewhere(dragged) {
                    style.bg(highlight)
                } else {
                    style
                }
            })
            .on_drop(
                cx.listener(move |this, dragged: &DraggedPlaylistRow, _, cx| {
                    if elsewhere(dragged) {
                        let to = moved_to(dragged.from, number, next);
                        this.send(
                            "block.playlist.move",
                            json!({"from": dragged.from, "to": to}),
                            cx,
                        );
                    }
                }),
            )
            // Taken here, the list's own drop doesn't see it.
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                this.add(paths, Some(place), cx);
            }));
        let Some(number) = number else {
            return element.into_any_element();
        };
        element
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.send("block.playlist.play", json!({"number": number}), cx);
            }))
            .on_drag(
                DraggedPlaylistRow {
                    block,
                    from: number,
                },
                move |_, _, _, cx| cx.new(|_| DraggedName(name.clone())),
            )
            .when(self.listed, |this| {
                this.child(
                    Button::icon(("playlist-remove", at), "close")
                        .small()
                        .ghost()
                        .tooltip("Take Out of the Playlist")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.send("block.playlist.remove", json!({"number": number}), cx);
                        })),
                )
            })
            .into_any_element()
    }

    /// Add the files in `paths` to its block's playlist at `at`, from 1,
    /// or after the rest.
    fn add(&self, paths: &ExternalPaths, at: Option<usize>, cx: &mut App) {
        let paths: Vec<String> = (paths.paths().iter())
            .map(|path| path.display().to_string())
            .collect();
        let mut args = json!({"paths": paths});
        if let Some(at) = at {
            args["at"] = at.into();
        }
        self.send("block.playlist.add", args, cx);
    }
}

/// Where the row at `from`, from 1, goes, dropped on the row of the one at
/// `onto`, or on the one playing taken out of the playlist (none), before
/// the one at `next`: in its place, or, on the one taken out, next after
/// it.
fn moved_to(from: usize, onto: Option<usize>, next: usize) -> usize {
    match onto {
        Some(onto) => onto,
        // Those before it one fewer once it's out from among them.
        None if from < next => next - 1,
        None => next,
    }
}

/// "3 files", or "1 file".
fn files(count: usize) -> String {
    match count {
        1 => "1 file".into(),
        count => format!("{count} files"),
    }
}

/// Its window's title: the playlist of what the block is called.
fn title_of(block: &Block) -> SharedString {
    format!("Playlist — {}", block.header_title()).into()
}

#[cfg(test)]
#[path = "tests/playlist_window_view.rs"]
mod tests;
