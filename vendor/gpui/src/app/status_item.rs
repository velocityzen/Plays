//! Plays: the app's icon in the system's menu bar, and whether the app is in
//! the Dock (see PLAYS.md).

use util::ResultExt;

use crate::svg_renderer::RenderSvgParams;
use crate::{App, DevicePixels, StatusItem, size};

/// How wide and high a status item's icon is drawn, in pixels: twice the
/// points it takes in the menu bar.
pub(crate) const STATUS_ICON_SIZE: usize = 36;

/// The app's icon in the system's menu bar.
#[derive(Default)]
pub(crate) struct Shown {
    /// As last set, shown so unless it waits.
    item: Option<StatusItem>,
    /// Whether its menu is open.
    open: bool,
    /// It was set while its menu was open, and shows so once that closes.
    waits: bool,
}

impl App {
    /// Shows `item` in the system's menu bar, or none. Set while its menu is
    /// open, it changes once the menu closes. On macOS.
    pub fn set_status_item(&mut self, item: Option<StatusItem>) {
        if self.status_item.item == item {
            return;
        }
        self.status_item.item = item;
        if self.status_item.open {
            self.status_item.waits = true;
        } else {
            self.show_status_item();
        }
    }

    fn show_status_item(&mut self) {
        self.status_item.waits = false;
        let item = self.status_item.item.clone().map(|item| {
            let side = DevicePixels(STATUS_ICON_SIZE as i32);
            let drawn = self.svg_renderer.render(&RenderSvgParams {
                path: item.icon.clone(),
                size: size(side, side),
            });
            let mask = drawn.log_err().flatten().map(|(_, mask)| mask);
            (item, mask.unwrap_or_default())
        });
        self.platform.set_status_item(item);
    }

    /// The status item's menu opened, or closed. What was set meanwhile
    /// shows a turn later: the item picked runs after the menu closes, by
    /// the actions the menu was made with.
    pub(crate) fn status_menu_tracking(&mut self, open: bool) {
        self.status_item.open = open;
        if open || !self.status_item.waits {
            return;
        }
        self.spawn(async move |cx| {
            cx.update(|cx| {
                if cx.status_item.waits && !cx.status_item.open {
                    cx.show_status_item();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Shows the app in the Dock, as it is to start with, or not: then it
    /// has no menu bar either, and isn't among the apps ⌘⇥ goes through. On
    /// macOS.
    pub fn set_in_dock(&self, in_dock: bool) {
        self.platform.set_in_dock(in_dock);
    }
}

#[cfg(test)]
#[path = "tests/status_item.rs"]
mod tests;
