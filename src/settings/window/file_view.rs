//! The settings file, at the foot of the sidebar, and its menu (`file`):
//! show it in its folder, save a copy of it somewhere else, take the
//! settings from such a copy, or put every setting back as Plays came.

use std::path::Path;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Corner, PathPromptOptions, PromptButton, PromptLevel, Window, div,
    point, px, rgb,
};

use super::SettingsView;
use super::file::{EXPORT_NAME, Item, export_folder, items, read_copy, write_copy};
use crate::settings::{Save, Settings};
use crate::ui::components::{Icon, MenuRow, Panel, Popover};
use crate::ui::focus;
use crate::ui::theme::controls;
use crate::ui::theme::menu;
use crate::ui::theme::settings::{FILE_COLOR, FILE_MENU_WIDTH, SIDEBAR_ROW_HEIGHT};
use crate::ui::theme::{Theme, radius};

/// The sidebar's row for the settings file, which opens its menu.
pub(super) fn file_menu(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let open = view.file_menu.is_open();
    let row = div()
        .id("settings-file")
        .debug_selector(|| "settings-file".into())
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .h(SIDEBAR_ROW_HEIGHT)
        .px_1p5()
        .superellipse(radius::ROW)
        .text_sm()
        .map(|this| {
            if open {
                this.bg(theme.surface_hover)
            } else {
                this.hover(|style| style.bg(theme.surface_hover))
            }
        })
        .on_click(cx.listener(|view, _, _, cx| {
            view.file_menu.set_open(true, cx);
            cx.notify();
        }))
        .child(Icon::new("file").color(rgb(FILE_COLOR).into()))
        .child(div().flex_1().min_w_0().truncate().child("Settings File"))
        .child(
            Icon::new("chevron-up-down")
                .size(controls::ICON[0])
                .color(theme.text_muted),
        );
    let row = focus::tab_stop("settings-file", Some(radius::ROW), row);
    Popover::new("settings-file-backdrop", row)
        .anchor(Corner::BottomLeft, point(px(0.), -menu::GAP))
        .when(view.file_menu.drawn(cx), |this| {
            this.menu(menu(theme, cx), view.file_menu)
        })
        .on_dismiss(cx.listener(|view, _, _, cx| {
            view.file_menu.set_open(false, cx);
            cx.notify();
        }))
        .into_any_element()
}

/// What can be done with the file.
fn menu(theme: &Theme, cx: &mut Context<SettingsView>) -> impl IntoElement {
    let path = Settings::path(cx);
    let rows = items(path.is_some()).into_iter().map(|item| {
        let path = path.clone();
        let row = MenuRow::new(item.id(), item.label())
            .mx_1()
            .on_click(cx.listener(move |view, _, window, cx| {
                view.file_menu.set_open(false, cx);
                match item {
                    Item::Show => {
                        if let Some(path) = &path {
                            show(path, cx);
                        }
                    }
                    Item::Export => export(window, cx),
                    Item::Import => import(window, cx),
                    Item::Reset => reset(window, cx),
                }
                cx.notify();
            }));
        div()
            .when(item.apart(), |this| {
                this.child(div().mx_2().my_1().border_t_1().border_color(theme.border))
            })
            .child(row)
    });
    Panel::new()
        .occlude()
        .w(FILE_MENU_WIDTH)
        .child(div().py(menu::PADDING).children(rows))
}

/// Show the file in its folder, writing it first if nothing has been
/// changed yet to write it.
fn show(path: &Path, cx: &mut App) {
    if !path.exists() {
        cx.global::<Settings>().save_now(cx);
    }
    cx.reveal_path(path);
}

/// Save a copy of the settings where the system's dialog says.
fn export(window: &mut Window, cx: &mut Context<SettingsView>) {
    let picked = cx.prompt_for_new_path(&export_folder(), Some(EXPORT_NAME));
    let json = cx.global::<Settings>().to_json();
    cx.spawn_in(window, async move |_, cx| {
        let path = match picked.await {
            Ok(Ok(Some(path))) => path,
            Ok(Err(err)) => {
                log::warn!("no dialog to export the settings with: {err:#}");
                return;
            }
            _ => return,
        };
        let written = cx
            .background_spawn(async move { write_copy(&path, &json) })
            .await;
        if let Err(err) = written {
            cx.update(|window, cx| {
                warn("Couldn't export the settings", &err.to_string(), window, cx)
            })
            .ok();
        }
    })
    .detach();
}

/// Take the settings from a file the system's dialog picks, and save them.
fn import(window: &mut Window, cx: &mut Context<SettingsView>) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Import".into()),
    });
    cx.spawn_in(window, async move |_, cx| {
        let path = match picked.await {
            Ok(Ok(Some(paths))) => paths.into_iter().next(),
            Ok(Err(err)) => {
                log::warn!("no dialog to import the settings with: {err:#}");
                None
            }
            _ => None,
        };
        let Some(path) = path else {
            return;
        };
        let read = cx.background_spawn(async move { read_copy(&path) }).await;
        cx.update(|window, cx| match read {
            Ok(settings) => Settings::update(cx, Save::Now, |s| *s = settings),
            Err(err) => warn(
                "Couldn't import the settings",
                &format!("{err:#}"),
                window,
                cx,
            ),
        })
        .ok();
    })
    .detach();
}

/// Put every setting back as Plays came, once the user says so.
fn reset(window: &mut Window, cx: &mut Context<SettingsView>) {
    let answer = window.prompt(
        PromptLevel::Warning,
        "Reset all settings to their defaults?",
        Some("Every setting, shortcuts and folders too, goes back to how Plays came."),
        &[PromptButton::ok("Reset"), PromptButton::cancel("Cancel")],
        cx,
    );
    cx.spawn(async move |_, cx| {
        if answer.await == Ok(0) {
            cx.update(|cx| Settings::update(cx, Save::Now, |s| *s = Settings::default()))
                .ok();
        }
    })
    .detach();
}

fn warn(message: &str, detail: &str, window: &mut Window, cx: &mut App) {
    // Nothing to do with the answer: the one button closes it.
    drop(window.prompt(PromptLevel::Warning, message, Some(detail), &["OK"], cx));
}

#[cfg(test)]
#[path = "tests/file_view.rs"]
mod tests;
