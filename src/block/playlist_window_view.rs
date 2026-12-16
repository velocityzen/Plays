//! A block's playlist in a window of its own (`playlist_window`): a row a
//! file, by its place and name, the one playing marked; one taken out of
//! it as it played shows where it was, unnumbered. A click plays a row's
//! file, a row dragged moves it, its cross takes it out, and files dropped
//! on it from elsewhere are added there; below, Add Files…, Add URL… and
//! Save…. Add URL… asks for streams' URLs in a sheet over it
//! (`AddUrlsSheet`), and ⌘V adds the URLs on the clipboard, or shows them
//! there where one won't do. What's done here is done by the
//! `block.playlist` commands.

use std::ops::Range;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, Background, Bounds, Context, Div, Entity, ExternalPaths, FocusHandle,
    FontFeatures, Hsla, KeyBinding, Pixels, SharedString, Subscription, TextRun, TitlebarOptions,
    UniformListScrollHandle, WeakEntity, Window, WindowBounds, WindowHandle, WindowOptions,
    actions, div, font, linear_color_stop, linear_gradient, px, uniform_list,
};
use serde_json::{Value, json};

use super::add_urls_view::{AddUrlsEvent, AddUrlsSheet, urls};
use super::block::{self, Block};
use super::playlist::Place;
use super::playlist_editing::PlaylistRow;
use super::playlist_window;
use crate::id::Id;
use crate::media::Source;
use crate::player_window::float_with_players;
use crate::screens;
use crate::ui::APP_ID;
use crate::ui::components::{Button, ComponentSize, Icon, Sizable};
use crate::ui::frame::{framed, title_bar};
use crate::ui::theme::Theme;
use crate::ui::theme::controls::ICON;
use crate::ui::theme::layout::{TOOLBAR_HEIGHT, TRAFFIC_LIGHTS};
use crate::ui::theme::playlist::{
    FADE_FROM, LIST_PADDING, NUMBER_SIZE, ROW_HEIGHT, TOP, WINDOW_MIN_SIZE, WINDOW_SIZE,
};
use crate::ui::theme::text::TextStyle;

actions!(playlist_window, [Paste]);

const CONTEXT: &str = "PlaylistWindow";

/// Its keys: ⌘V adds the URLs on the clipboard.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("secondary-v", Paste, Some(CONTEXT))]);
}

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
    /// How wide its rows' numbers are, as wide as the longest of them.
    number_width: Pixels,
    /// What its rows were drawn from (`Block::playlist_state`).
    drawn_from: Option<(u64, Option<Place>, Source)>,
    scroll: UniformListScrollHandle,
    /// Its list's, which takes the keys once it's in front.
    focus_handle: FocusHandle,
    /// The sheet asking for URLs to add, while it's up.
    add_urls: Option<(Entity<AddUrlsSheet>, Subscription)>,
    /// Draws it again as its block's playlist changes.
    _changes: Subscription,
    /// Gives its list the keys as it comes to the front.
    _activation: Subscription,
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
            .text_sm()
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
                titlebar: Some(titlebar(title.clone())),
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
        // Opened, it leaves the keys with the video; brought to the front,
        // its list takes them, unless something in it has them.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && window.focused(cx).is_none() {
                window.focus(&this.focus_handle);
            }
        });
        Self {
            block: block.downgrade(),
            id: block.read(cx).id(),
            title,
            rows: Vec::new(),
            listed: false,
            number_width: px(0.),
            drawn_from: None,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            add_urls: None,
            _changes: changes,
            _activation: activation,
            _closes: closes,
        }
    }

    /// Run `command` on its block, given `args` (null for none).
    fn send(&self, command: &str, args: Value, cx: &mut App) {
        block::send(self.id, command, args, cx);
    }

    /// Ask for URLs to add to its block's playlist, in a sheet over it, its
    /// field holding `text`, if any. One up already takes the keys.
    pub(super) fn ask_for_urls(
        &mut self,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((sheet, _)) = &self.add_urls {
            sheet.update(cx, |sheet, cx| sheet.focus(window, cx));
            return;
        }
        let sheet = cx.new(|cx| AddUrlsSheet::new(text.as_deref(), window, cx));
        let subscription = cx.subscribe_in(&sheet, window, |this, _, event, window, cx| {
            if let AddUrlsEvent::Add(sources) = event {
                this.add_streams(sources, cx);
            }
            this.add_urls = None;
            window.focus(&this.focus_handle);
            cx.notify();
        });
        self.add_urls = Some((sheet, subscription));
        cx.notify();
    }

    /// Whether it asks for URLs to add.
    #[cfg(test)]
    pub(super) fn asks_for_urls(&self) -> bool {
        self.add_urls.is_some()
    }

    /// Add `streams` to its block's playlist, after the rest.
    fn add_streams(&self, streams: &[Source], cx: &mut App) {
        let paths: Vec<String> = streams.iter().map(Source::address).collect();
        self.send("block.playlist.add", json!({"paths": paths}), cx);
    }

    /// Add the URLs on the clipboard after the rest; where one won't do,
    /// show them all in the sheet asking for URLs, to put right there.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        match urls(&text) {
            Ok(streams) => self.add_streams(&streams, cx),
            Err(_) => self.ask_for_urls(Some(text), window, cx),
        }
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
        self.number_width = number_width(count, &theme, window);
        let top = top(window);
        let under_top = top.as_ref().map_or(px(0.), |(_, height)| *height);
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
        .min_h_0()
        .pt(under_top + LIST_PADDING)
        .pb(LIST_PADDING);
        let footer = self.render_footer(count, &theme, cx);
        let sheet = self.add_urls.as_ref().map(|(sheet, _)| sheet.clone());
        let content = div()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::paste))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .text_sm()
            .child(
                div()
                    .id("playlist-window")
                    .debug_selector(|| "playlist-window".into())
                    .relative()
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
                    .child(list)
                    // Over the rows, which scroll under it fading out. It
                    // takes no clicks from them, but the wheel scrolls them.
                    .children(top.map(|(top, _)| {
                        top.debug_selector(|| "playlist-top".into())
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bg(fade(theme.background))
                            .block_mouse_except_scroll()
                    })),
            )
            .child(footer)
            .children(sheet);
        framed(content, true, window, &theme)
    }
}

impl PlaylistWindowView {
    /// Below its rows: how many files it lists, `count`, and its buttons.
    fn render_footer(&self, count: usize, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, label: &'static str, command: &'static str| {
            Button::new(id, label)
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(command, Value::Null, cx);
                }))
        };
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
            // Short of room, the count is cut short, not the buttons.
            .child(
                div()
                    .debug_selector(|| "playlist-count".into())
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(files(count)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_2()
                    .child(button("playlist-add", "Add Files…", "block.playlist.add"))
                    .child(button(
                        "playlist-add-urls",
                        "Add URL…",
                        "block.playlist.add_urls",
                    ))
                    .child(button("playlist-save", "Save…", "block.playlist.save")),
            )
    }

    /// What the row at `at` shows, left to right: the play mark where it's
    /// the one playing, its place and its name.
    fn cells(&self, at: usize, theme: &Theme) -> [Div; 3] {
        let row = &self.rows[at];
        // As wide as the play mark, with no room around it: the row's gap
        // alone keeps it from the number.
        let marker = div()
            .debug_selector(move || format!("playlist-marker-{at}"))
            .w(ComponentSize::Small.pick(ICON))
            .flex_none()
            .when(row.current, |this| {
                this.child(Icon::new("play").small().color(theme.accent))
            });
        let label = div()
            .debug_selector(move || format!("playlist-number-{at}"))
            .w(self.number_width)
            .flex_none()
            .text_right()
            .text_size(NUMBER_SIZE)
            .text_figures_even()
            .text_color(theme.text_muted)
            .child(
                row.number
                    .map_or_else(String::new, |number| number.to_string()),
            );
        let title = div()
            .debug_selector(move || format!("playlist-name-{at}"))
            .flex_1()
            .min_w_0()
            .truncate()
            .when(row.current, |this| this.text_color(theme.accent))
            .child(SharedString::from(row.source.name()))
            .when(row.number.is_none(), |this| {
                this.child(
                    div()
                        .text_color(theme.text_muted)
                        .child(" — playing, not in the playlist"),
                )
            });
        [marker, label, title]
    }

    /// The row at `at`, from edge to edge of the window: its place, its
    /// name, the one playing marked; its cross at its end, where there's
    /// more than the one playing alone.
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
        let element = div()
            .id(("playlist-row", at))
            .debug_selector(move || format!("playlist-row-{at}"))
            .w_full()
            .h(ROW_HEIGHT)
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .hover(|style| style.bg(theme.surface_hover))
            .children(self.cells(at, theme))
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

/// How wide the longest of the numbers 1 to `count` is, in figures all as
/// wide as each other, as a row shows it: one figure for nine rows or fewer,
/// two for up to 99, and so on.
fn number_width(count: usize, theme: &Theme, window: &Window) -> Pixels {
    let figures: SharedString = "0".repeat(count.to_string().len()).into();
    let mut font = font(theme.font.clone());
    font.features = FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
    let run = TextRun {
        len: figures.len(),
        font,
        color: theme.text_muted,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let size = NUMBER_SIZE.to_pixels(window.rem_size());
    window
        .text_system()
        .shape_line(figures, size, &[run], None)
        .width
}

/// "3 files", or "1 file".
fn files(count: usize) -> String {
    match count {
        1 => "1 file".into(),
        count => format!("{count} files"),
    }
}

/// What runs along its window's top, over the rows, with how high it is:
/// where the app draws the window's decorations, the strip that moves the
/// window, with room for its buttons; else, on macOS, room for the traffic
/// lights; elsewhere nothing, the system's title bar above.
fn top(window: &Window) -> Option<(Div, Pixels)> {
    match title_bar(None, true, window) {
        Some(bar) => Some((bar, TOOLBAR_HEIGHT)),
        None => cfg!(target_os = "macos").then(|| (div().h(TOP), TOP)),
    }
}

/// The window's `background` down its top, fading out from `FADE_FROM` of
/// the way to nothing at its foot.
fn fade(background: Hsla) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(background, FADE_FROM),
        linear_color_stop(background.opacity(0.), 1.),
    )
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

/// Its window's title: the playlist of what the block is called.
fn title_of(block: &Block) -> SharedString {
    format!("Playlist — {}", block.header_title()).into()
}

#[cfg(test)]
#[path = "tests/playlist_window_view.rs"]
mod tests;
