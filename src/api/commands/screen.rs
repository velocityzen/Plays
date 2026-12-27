//! The command that lists the connected screens (`screen.`).

use gpui::App;
use serde_json::{Value, json};

use crate::api::registry::{Scope, Spec};
use crate::screens;

/// The command that lists the connected screens.
pub const COMMANDS: &[Spec] = &[Spec::query(
    "screen.ls",
    "List Screens",
    "List the connected screens, in the order of the system.",
    Scope::App,
    "[{id, name, bounds: {x, y, width, height}}]: for each screen, its id as window.show_on_screen \
     and window.inspect use it, its name, and where it is, in points.",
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
