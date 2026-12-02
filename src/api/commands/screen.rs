//! `screen`: the screens connected, which windows show on.

use gpui::App;
use serde_json::{Value, json};

use crate::api::registry::{Scope, Spec};
use crate::screens;

pub const COMMANDS: &[Spec] = &[Spec::query(
    "screen.ls",
    "List Screens",
    "List the screens connected, in the system's order.",
    Scope::App,
    "[{id, name, bounds: {x, y, width, height}}]: each screen's id, as \
     window.show_on_screen and window.inspect have it, its name, and where it is, in \
     points.",
    |_, _, cx| Ok(listing(cx)),
)
.keywords(&["list", "ls", "screens", "monitors"])];

/// What `screen.ls` says of each screen.
fn listing(cx: &App) -> Value {
    screens::connected(cx)
        .iter()
        .map(|screen| {
            let bounds = screen.bounds;
            json!({
                "id": screen.id,
                "name": screen.name,
                "bounds": {
                    "x": f32::from(bounds.origin.x),
                    "y": f32::from(bounds.origin.y),
                    "width": f32::from(bounds.size.width),
                    "height": f32::from(bounds.size.height),
                },
            })
        })
        .collect()
}
