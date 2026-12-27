//! PlayCast is an emulator of streaming devices, for the development of Plays.
//!
//! It can act as an Apple TV, a TV, a set-top box, a Chromecast or another
//! Plays. Plays finds the emulated device, pairs with it and casts to it as
//! with the real device. The PlayCast window shows what the senders do and
//! what the device plays.

mod airplay;
mod assets;
mod buffer;
mod chromecast;
mod decode;
mod decoder;
mod device;
mod dlna;
mod fetch;
mod graphs;
mod kept;
mod loader;
mod logged;
mod picture;
mod player;
mod plays;
mod screen;
mod session;
mod speaker;
mod speed;
#[cfg(test)]
mod testing;
mod video;
mod window;

use gpui::{Application, KeyBinding, Menu, MenuItem, actions};

actions!(playcast, [Quit]);

/// What it's called: its binary is named so, as macOS's menu bar names a
/// program run outside an app bundle by its file's name.
const NAME: &str = "PlayCast";

/// What's logged where `RUST_LOG` doesn't say: the info of PlayCast, and of
/// the crates it takes senders with.
const LOG: &str = concat!(
    env!("CARGO_CRATE_NAME"),
    "=info,airplay=info,chromecast=info,dlna=info,peers=info"
);

fn main() {
    let logged = logged::init(LOG);
    Application::new().with_assets(assets::Assets).run(|cx| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        let quit = if cfg!(target_os = "macos") {
            "cmd-q"
        } else {
            "ctrl-q"
        };
        cx.bind_keys([KeyBinding::new(quit, Quit, None)]);
        cx.set_menus(vec![Menu {
            name: NAME.into(),
            items: vec![MenuItem::action(format!("Quit {NAME}"), Quit)],
        }]);
        // It's the window: closed, it's gone.
        cx.on_window_closed(|cx| cx.quit()).detach();
        window::set_up(cx);
        ui::motion::follow_system(cx);
        window::open(window::Setup::app(logged), cx);
        cx.activate(true);
    });
}

#[cfg(test)]
#[path = "tests/main.rs"]
mod tests;
