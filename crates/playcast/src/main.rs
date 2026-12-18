//! PlayCast: a streaming device emulator to cast to while developing. It
//! acts as an Apple TV, a TV or a set-top box, which Plays finds, pairs
//! with and casts to as it does to the real one, and shows what senders
//! do and what it plays.

mod airplay;
mod buffer;
mod decode;
mod decoder;
mod device;
mod fetch;
mod graphs;
mod hls;
mod kept;
mod loader;
mod picture;
mod player;
mod screen;
mod session;
mod speaker;
mod speed;
#[cfg(test)]
mod testing;
mod video;
mod widgets;
mod window;

use gpui::{Application, KeyBinding, Menu, MenuItem, actions};

actions!(playcast, [Quit]);

/// What's logged where `RUST_LOG` doesn't say: PlayCast's and the AirPlay
/// crate's info.
const LOG: &str = "playcast=info,airplay=info";

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(LOG)).init();
    Application::new().run(|cx| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        let quit = if cfg!(target_os = "macos") {
            "cmd-q"
        } else {
            "ctrl-q"
        };
        cx.bind_keys([KeyBinding::new(quit, Quit, None)]);
        cx.set_menus(vec![Menu {
            name: "PlayCast".into(),
            items: vec![MenuItem::action("Quit PlayCast", Quit)],
        }]);
        // It's the window: closed, it's gone.
        cx.on_window_closed(|cx| cx.quit()).detach();
        window::open(window::Setup::app(), cx);
        cx.activate(true);
    });
}
