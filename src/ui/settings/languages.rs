//! The languages Audio and Subtitles prefer, first first: a file opens
//! with its sound, or its subtitles, in the first of them it has. Each is
//! dragged to another's place, or moves up or down, or goes, and Add
//! Language puts another last, from a menu what's typed narrows.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Corner, Entity, Focusable as _, KeyBinding, Pixels, Point,
    SharedString, Subscription, Window, actions, div, point,
};

use super::SettingsView;
use super::form::{group, row, set};
use crate::media::tracks::{language_name, languages, same_language};
use crate::settings::Settings;
use crate::ui::components::{Button, Icon, MenuRow, Panel, Popover, Sizable as _};
use crate::ui::text_input::{Edited, TextInput};
use crate::ui::theme::Theme;
use crate::ui::theme::settings::{
    LANGUAGE_BUTTON_WIDTH, LANGUAGE_DRAG_OFFSET, LANGUAGE_GRIP, LANGUAGE_MENU_MAX_HEIGHT,
    LANGUAGE_MENU_TOP, LANGUAGE_MENU_WIDTH,
};

actions!(language_menu, [AddFirst, Shut]);

const CONTEXT: &str = "LanguageMenu";

/// Return adds the first language the menu shows, and Escape shuts it.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", AddFirst, Some(CONTEXT)),
        KeyBinding::new("escape", Shut, Some(CONTEXT)),
    ]);
}

/// Which list of languages: one pane's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum List {
    Audio,
    Subtitles,
}

impl List {
    /// The setting it is.
    fn key(self) -> &'static str {
        match self {
            Self::Audio => "languages.audio",
            Self::Subtitles => "languages.subtitles",
        }
    }

    /// What its buttons and menu are tagged with.
    fn id(self) -> &'static str {
        match self {
            Self::Audio => "audio-languages",
            Self::Subtitles => "subtitle-languages",
        }
    }

    /// The languages it has, first first.
    fn of(self, settings: &Settings) -> &[String] {
        match self {
            Self::Audio => &settings.languages.audio,
            Self::Subtitles => &settings.languages.subtitles,
        }
    }

    /// What the first row says, and its hint.
    fn says(self) -> (&'static str, &'static str) {
        match self {
            Self::Audio => (
                "Play audio in",
                "The first of these a file has, else its own. Audio picked in a file plays \
                 again as it opens again, while files resume where they were left, and its \
                 language in the files played after it.",
            ),
            Self::Subtitles => (
                "Show subtitles in",
                "The first of these a file has, else those beside it or its own. \
                 Subtitles picked or hidden in a file are again as it opens again, while \
                 files resume where they were left, and their language or hiding in the \
                 files played after it.",
            ),
        }
    }
}

/// The menu of languages to add to a list, while it's open: what's typed
/// in its search narrows it.
pub(super) struct Menu {
    list: List,
    search: Entity<TextInput>,
    /// Shows what the search finds as it changes.
    _edited: Subscription,
}

impl Menu {
    /// The menu for `list`, its search empty and taking the keys.
    fn open(list: List, window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search", cx));
        window.focus(&search.focus_handle(cx));
        let edited = cx.subscribe(&search, |_, _, _: &Edited, cx| cx.notify());
        Self {
            list,
            search,
            _edited: edited,
        }
    }
}

/// Shut the menu, the keys going back to the window.
fn shut(view: &mut SettingsView, window: &mut Window, cx: &mut Context<SettingsView>) {
    view.language_menu = None;
    window.focus(&view.focus_handle);
    cx.notify();
}

/// The group of `list`'s languages: what it does, with Add Language, then
/// each language, first first.
pub(super) fn languages_group(
    view: &SettingsView,
    list: List,
    s: &Settings,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let chosen = list.of(s);
    let (label, hint) = list.says();
    let mut rows = vec![row(
        label,
        Some(hint.into()),
        theme,
        add_language(view, list, chosen, theme, cx),
    )];
    rows.extend((0..chosen.len()).map(|at| language_row(list, chosen, at, theme)));
    group(Some("Languages"), theme, rows)
}

/// `chosen` with the language at `at` moved to `to`.
fn moved(chosen: &[String], at: usize, to: usize) -> Vec<String> {
    let mut languages = chosen.to_vec();
    let language = languages.remove(at);
    languages.insert(to, language);
    languages
}

/// A language being dragged to another's place in its list: which list,
/// and where it was in it.
struct DraggedLanguage {
    list: List,
    from: usize,
}

/// What follows the mouse while a language is dragged: its name, beside
/// the pointer.
struct DraggedName {
    name: SharedString,
    /// Where its row was pressed: gpui draws a drag from there, as far
    /// from the mouse as the row's corner was.
    pressed: Point<Pixels>,
}

impl Render for DraggedName {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        div().child(
            div()
                .absolute()
                .left(self.pressed.x + LANGUAGE_DRAG_OFFSET.x)
                .top(self.pressed.y + LANGUAGE_DRAG_OFFSET.y)
                .child(
                    Panel::new()
                        .px_2()
                        .py_1()
                        .text_sm()
                        .text_color(theme.text)
                        .child(self.name.clone()),
                ),
        )
    }
}

/// The language at `at` in `list`: its name after a grip, dragged by its
/// row onto another's to take its place, and its buttons.
fn language_row(list: List, chosen: &[String], at: usize, theme: &Theme) -> AnyElement {
    let name = SharedString::from(language_name(&chosen[at]));
    let dragged_name = name.clone();
    let (id, key, highlight) = (list.id(), list.key(), theme.drop_highlight);
    let chosen_then = chosen.to_vec();
    let elsewhere = move |dragged: &DraggedLanguage| dragged.list == list && dragged.from != at;
    div()
        .id((SharedString::from(format!("{id}-row")), at))
        .debug_selector(move || format!("{id}-row-{at}"))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .px_3()
        .py_2p5()
        .cursor_grab()
        .on_drag(
            DraggedLanguage { list, from: at },
            move |_, pressed, _, cx| {
                cx.new(|_| DraggedName {
                    name: dragged_name.clone(),
                    pressed,
                })
            },
        )
        .drag_over::<DraggedLanguage>(move |style, dragged, _, _| {
            if elsewhere(dragged) {
                style.bg(highlight)
            } else {
                style
            }
        })
        .on_drop(move |dragged: &DraggedLanguage, _, cx| {
            if elsewhere(dragged) {
                set(key, moved(&chosen_then, dragged.from, at), cx);
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    Icon::new("grip")
                        .size(LANGUAGE_GRIP)
                        .color(theme.text_muted),
                )
                .child(div().min_w_0().truncate().text_sm().child(name)),
        )
        .child(moves(list, chosen, at))
        .into_any_element()
}

/// The buttons that move the language at `at` up or down, or take it off.
fn moves(list: List, chosen: &[String], at: usize) -> impl IntoElement {
    let key = list.key();
    let id = |what: &str| (SharedString::from(format!("{}-{what}", list.id())), at);
    let last = chosen.len() - 1;
    let (up, down, off) = (
        moved(chosen, at, at.saturating_sub(1)),
        moved(chosen, at, (at + 1).min(last)),
        chosen
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != at)
            .map(|(_, code)| code.clone())
            .collect::<Vec<_>>(),
    );
    div()
        .flex()
        .flex_none()
        .gap_1()
        .child(
            Button::icon(id("up"), "chevron-up")
                .small()
                .disabled(at == 0)
                .on_click(move |_, _, cx| set(key, &up, cx)),
        )
        .child(
            Button::icon(id("down"), "chevron-down")
                .small()
                .disabled(at == last)
                .on_click(move |_, _, cx| set(key, &down, cx)),
        )
        .child(
            Button::icon(id("remove"), "close")
                .small()
                .on_click(move |_, _, cx| set(key, &off, cx)),
        )
}

/// The button that opens the menu of the languages not in `list`.
fn add_language(
    view: &SettingsView,
    list: List,
    chosen: &[String],
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let id = list.id();
    let menu = view.language_menu.as_ref().filter(|menu| menu.list == list);
    Popover::new(
        SharedString::from(format!("{id}-backdrop")),
        Button::new(SharedString::from(format!("{id}-add")), "Add Language")
            .icon_left("plus")
            .w(LANGUAGE_BUTTON_WIDTH)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.language_menu = Some(Menu::open(list, window, cx));
                cx.notify();
            })),
    )
    .anchor(
        Corner::TopRight,
        point(LANGUAGE_BUTTON_WIDTH, LANGUAGE_MENU_TOP),
    )
    .when_some(menu, |this, menu| {
        this.menu(language_menu(menu, chosen, theme, cx))
    })
    .on_dismiss(cx.listener(|view, _, window, cx| shut(view, window, cx)))
    .into_any_element()
}

/// The languages not in `chosen` that `query` finds, A to Z, as their
/// codes and names: first those whose name starts with it or that it's a
/// code of, then those with it elsewhere in their name or starting their
/// code. Every one, for nothing typed.
fn offered(chosen: &[String], query: &str) -> Vec<(&'static str, &'static str)> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<_> = languages()
        .into_iter()
        .filter(|(code, _)| !chosen.iter().any(|c| c == code))
        .filter_map(|(code, name)| {
            if query.is_empty() {
                return Some((true, (code, name)));
            }
            let lower = name.to_lowercase();
            let first = lower.starts_with(&query) || same_language(code, &query);
            (first || lower.contains(&query) || code.starts_with(&query))
                .then_some((first, (code, name)))
        })
        .collect();
    // Stable, so each part stays A to Z.
    found.sort_by_key(|&(first, _)| !first);
    found.into_iter().map(|(_, language)| language).collect()
}

/// The search, then the languages not in `chosen` it finds, each adding
/// itself last; Return adds the first.
fn language_menu(
    menu: &Menu,
    chosen: &[String],
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> impl IntoElement {
    let list = menu.list;
    let offered = offered(chosen, menu.search.read(cx).text());
    let adding = |code: &str| {
        let mut added = chosen.to_vec();
        added.push(code.to_owned());
        added
    };
    let first = offered.first().map(|&(code, _)| adding(code));
    let rows = offered
        .iter()
        .map(|&(code, name)| {
            let added = adding(code);
            MenuRow::new(SharedString::from(format!("{}-{code}", list.id())), name)
                .detail(div().text_color(theme.text_muted).child(code))
                .mx_1()
                .on_click(cx.listener(move |view, _, window, cx| {
                    shut(view, window, cx);
                    set(list.key(), &added, cx);
                }))
        })
        .collect::<Vec<_>>();
    let none = rows.is_empty();
    div()
        .key_context(CONTEXT)
        .on_action(cx.listener(move |view, _: &AddFirst, window, cx| {
            if let Some(added) = &first {
                shut(view, window, cx);
                set(list.key(), added, cx);
            }
        }))
        .on_action(cx.listener(|view, _: &Shut, window, cx| shut(view, window, cx)))
        .child(
            Panel::new()
                .occlude()
                .w(LANGUAGE_MENU_WIDTH)
                .child(div().px_1().pt_1().child(menu.search.clone()))
                .child(
                    div()
                        .id(SharedString::from(format!("{}-menu", list.id())))
                        .max_h(LANGUAGE_MENU_MAX_HEIGHT)
                        .overflow_y_scroll()
                        .py_1()
                        .children(rows)
                        .when(none, |this| {
                            this.child(
                                div()
                                    .debug_selector(move || format!("{}-none", list.id()))
                                    .px_3()
                                    .py_1()
                                    .text_sm()
                                    .text_color(theme.text_muted)
                                    .child("No language matches"),
                            )
                        }),
                ),
        )
}

#[cfg(test)]
#[path = "tests/languages.rs"]
mod tests;
