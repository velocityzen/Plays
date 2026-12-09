//! The languages Audio and Subtitles prefer, first first, drawn: a file
//! opens with its sound, or its subtitles, in the first of them it has.
//! Each is dragged to another's place, or moves up or down, or goes, and
//! Add Language puts another last, from a menu what's typed narrows
//! (`languages`).

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Corner, Div, Entity, Focusable as _, KeyBinding, Pixels,
    ScrollHandle, SharedString, Stateful, Subscription, Window, actions, canvas, div, point,
};

use super::SettingsView;
use super::form::{Group, Row, group, row, set};
use super::languages::{List, added, down, moved, offered, removed, up};
use crate::media::tracks::language_name;
use crate::settings::Settings;
use crate::ui::components::{
    Button, ComponentSize, Icon, MenuFade, MenuRow, Panel, Popover, Sizable as _,
};
use crate::ui::focus;
use crate::ui::text_input::{Edited, TextInput};
use crate::ui::theme::menu;
use crate::ui::theme::settings::{LANGUAGE_BUTTON_WIDTH, LANGUAGE_MENU_WIDTH, MENU_TOP};
use crate::ui::theme::{Theme, controls, radius};

actions!(language_menu, [AddFirst, Shut]);

const CONTEXT: &str = "LanguageMenu";

/// Return adds the first language the menu shows, and Escape shuts it.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", AddFirst, Some(CONTEXT)),
        KeyBinding::new("escape", Shut, Some(CONTEXT)),
    ]);
}

/// The menu of languages to add to a list, while it's open: what's typed
/// in its search narrows it.
pub(super) struct Menu {
    list: List,
    /// Open, or fading out as it closes.
    shown: MenuFade,
    search: Entity<TextInput>,
    /// Where the languages are scrolled to.
    scroll: ScrollHandle,
    /// Shows what the search finds as it changes.
    _edited: Subscription,
}

impl Menu {
    /// The menu for `list`, its search empty and taking the keys.
    fn open(list: List, window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search", cx));
        window.focus(&search.focus_handle(cx));
        let edited = cx.subscribe(&search, |_, _, _: &Edited, cx| cx.notify());
        let mut shown = MenuFade::default();
        shown.set_open(true, cx);
        Self {
            list,
            shown,
            search,
            scroll: ScrollHandle::new(),
            _edited: edited,
        }
    }
}

/// Shut the menu, the keys going back to its button, as it fades out.
fn shut(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    if let Some(menu) = &mut view.language_menu {
        menu.shown.set_open(false, cx);
    }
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
) -> Group {
    let chosen = list.of(s);
    let (label, hint) = list.says();
    let mut rows = vec![row(
        label,
        Some(hint.into()),
        add_language(view, list, chosen, theme, cx),
    )];
    rows.extend((0..chosen.len()).map(|at| language_row(list, chosen, at, theme, cx)));
    group(Some("Languages"), rows)
}

/// A language being dragged to another's place in its list: which list,
/// and where it was in it.
struct DraggedLanguage {
    list: List,
    from: usize,
}

/// What follows the mouse while a language is dragged: its row, as wide as
/// it is in the list, lifted off it. gpui draws it as far from the mouse as
/// the row was where it was pressed, so it moves from where the row is.
struct DraggedRow {
    list: List,
    chosen: Vec<String>,
    at: usize,
    width: Pixels,
}

impl Render for DraggedRow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        // Drawn over the window, apart from the pane: with its card's look,
        // no border to move what's on it, and the pane's font.
        row_look(self.list, &self.chosen, self.at, &theme)
            .debug_selector(|| "dragged-language".into())
            .w(self.width)
            .superellipse(ComponentSize::default().pick(radius::CARD))
            .bg(theme.surface)
            .shadow_lg()
            .font_family(theme.font.clone())
            .text_color(theme.text)
    }
}

/// A language's row as it looks: its name after a grip, and its buttons.
fn row_look(list: List, chosen: &[String], at: usize, theme: &Theme) -> Stateful<Div> {
    div()
        .id((SharedString::from(format!("{}-row", list.id())), at))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .px_3()
        .py_2p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    Icon::new("grip")
                        .size(controls::BUTTON_ICON[1])
                        .color(theme.text_muted),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .child(language_name(&chosen[at])),
                ),
        )
        .child(moves(list, chosen, at))
}

/// Fills the row it's in, noting how wide that is as it's drawn.
fn measure(width: Rc<Cell<Pixels>>) -> impl IntoElement {
    canvas(
        move |bounds, _, _| width.set(bounds.size.width),
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The language at `at` in `list`, dragged by its row onto another's to
/// take its place, found by its name. While it's dragged its place is left
/// empty.
fn language_row(list: List, chosen: &[String], at: usize, theme: &Theme, cx: &App) -> Row {
    let (id, field, highlight) = (list.id(), list.field(), theme.drop_highlight);
    let chosen_then = chosen.to_vec();
    let elsewhere = move |dragged: &DraggedLanguage| dragged.list == list && dragged.from != at;
    let lifted = cx
        .active_drag_value::<DraggedLanguage>()
        .is_some_and(|dragged| dragged.list == list && dragged.from == at);
    let width = Rc::new(Cell::new(Pixels::ZERO));
    let measured = width.clone();
    let dragged = chosen.to_vec();
    let name = language_name(&chosen[at]);
    let element = div()
        .debug_selector(move || format!("{id}-row-{at}"))
        .relative()
        .child(
            row_look(list, chosen, at, theme)
                .cursor_grab()
                .when(lifted, |this| this.invisible())
                .on_drag(DraggedLanguage { list, from: at }, move |_, _, _, cx| {
                    cx.new(|_| DraggedRow {
                        list,
                        chosen: dragged.clone(),
                        at,
                        width: width.get(),
                    })
                })
                .drag_over::<DraggedLanguage>(move |style, dragged, _, _| {
                    if elsewhere(dragged) {
                        style.bg(highlight)
                    } else {
                        style
                    }
                })
                .on_drop(move |dragged: &DraggedLanguage, _, cx| {
                    if elsewhere(dragged) {
                        set(field, moved(&chosen_then, dragged.from, at), cx);
                    }
                }),
        )
        .child(measure(measured));
    Row::custom(element, [name])
}

/// The buttons that move the language at `at` up or down, or take it off.
fn moves(list: List, chosen: &[String], at: usize) -> impl IntoElement {
    let field = list.field();
    let id = |what: &str| (SharedString::from(format!("{}-{what}", list.id())), at);
    let last = chosen.len() - 1;
    let (up, down, off) = (up(chosen, at), down(chosen, at), removed(chosen, at));
    div()
        .flex()
        .flex_none()
        .gap_1()
        .child(
            Button::icon(id("up"), "chevron-up")
                .small()
                .disabled(at == 0)
                .on_click(move |_, _, cx| set(field, &up, cx)),
        )
        .child(
            Button::icon(id("down"), "chevron-down")
                .small()
                .disabled(at == last)
                .on_click(move |_, _, cx| set(field, &down, cx)),
        )
        .child(
            Button::icon(id("remove"), "close")
                .small()
                .on_click(move |_, _, cx| set(field, &off, cx)),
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
    let menu =
        (view.language_menu.as_ref()).filter(|menu| menu.list == list && menu.shown.drawn(cx));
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
    .anchor(Corner::TopRight, point(LANGUAGE_BUTTON_WIDTH, MENU_TOP))
    .when_some(menu, |this, menu| {
        this.menu(language_menu(menu, chosen, theme, cx), menu.shown)
    })
    .on_dismiss(cx.listener(|view, _, _, cx| shut(view, cx)))
    .into_any_element()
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
    let first = offered.first().map(|&(code, _)| added(chosen, code));
    // Names in line with what's typed in the search, inside its frame.
    let inset = ComponentSize::default().pick(controls::PADDING) + controls::BORDER;
    let rows = offered
        .iter()
        .map(|&(code, name)| {
            let added = added(chosen, code);
            MenuRow::new(SharedString::from(format!("{}-{code}", list.id())), name)
                .uncheckable()
                .detail(div().text_color(theme.text_muted).child(code))
                .mx_1()
                .px(inset)
                .on_click(cx.listener(move |view, _, _, cx| {
                    shut(view, cx);
                    set(list.field(), &added, cx);
                }))
        })
        .collect::<Vec<_>>();
    let none = rows.is_empty();
    div()
        .on_action(cx.listener(move |view, _: &AddFirst, _, cx| {
            if let Some(added) = &first {
                shut(view, cx);
                set(list.field(), added, cx);
            }
        }))
        .on_action(cx.listener(|view, _: &Shut, _, cx| shut(view, cx)))
        .child(
            Panel::new()
                .occlude()
                .w(LANGUAGE_MENU_WIDTH)
                // Return adds the first only from the search: on a row, it
                // adds that row's.
                .child(
                    div()
                        .key_context(CONTEXT)
                        .px_1()
                        .pt_1()
                        .child(menu.search.clone()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("{}-menu", list.id())))
                        .max_h(menu::MAX_HEIGHT)
                        .overflow_y_scroll()
                        .track_scroll(&menu.scroll)
                        .py(menu::PADDING)
                        .child(focus::reveal_from())
                        .children(rows)
                        .child(focus::reveal_in(&menu.scroll))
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
#[path = "tests/languages_view.rs"]
mod tests;
