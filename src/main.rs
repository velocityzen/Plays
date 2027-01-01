//! Plays, a small player for video and sound that plays many files at the same
//! time.

mod addresses;
mod api;
mod app;
mod assets;
mod audio;
mod block;
mod cast;
mod cli;
mod equalizer;
mod files;
mod folded;
mod frame_caches;
mod hooks;
mod hotkeys;
mod id;
mod palette;
mod pattern;
mod pip;
mod player_window;
mod progress;
mod receiving;
mod recents;
mod resources;
mod screens;
#[cfg(target_os = "macos")]
#[path = "scripting/mod+macos.rs"]
mod scripting;
mod settings;
mod settings_window;
#[cfg(debug_assertions)]
mod telemetry;
#[cfg(test)]
mod testing;
mod time;

#[cfg(test)]
#[path = "tests/desktop_file.rs"]
mod desktop_file;
#[cfg(test)]
#[path = "tests/gpui_shaders.rs"]
mod gpui_shaders;
#[cfg(test)]
#[path = "tests/modules.rs"]
mod modules;

use std::ffi::OsString;
use std::path::PathBuf;

use ffmpeg_next as ffmpeg;
use gpui::Application;

use media::Source;

/// What's logged where `RUST_LOG` doesn't say: Plays' info, the AirPlay
/// crate's, and the stream server's warnings.
#[cfg(not(feature = "smoke"))]
const LOG: &str = "plays=info,airplay=info,stream_server=warn";

fn main() {
    #[cfg(debug_assertions)]
    telemetry::started();
    #[cfg(feature = "smoke")]
    app::smoke::LAUNCHED.get_or_init(std::time::Instant::now);
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    #[cfg(feature = "smoke")]
    let (smoke, args) = app::smoke::from_args(args);
    // The command line asks the Plays running, without a UI of its own.
    if cli::wanted(&args) {
        std::process::exit(cli::main(args).into());
    }
    // Logs the same, keeping the errors for the smoke run to report.
    #[cfg(feature = "smoke")]
    app::smoke::init_logging();
    #[cfg(not(feature = "smoke"))]
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(LOG)).init();

    // Started by another Plays to change the screens back as it ends.
    #[cfg(target_os = "linux")]
    if screens::refresh_rate::guard::ran() {
        return;
    }

    // One Plays runs: another, started with files, hands them to it and
    // goes, before setting anything up.
    let listener = match api::socket::start(&args) {
        api::socket::Start::Runs(listener) => listener,
        api::socket::Start::HandedOver(status) => std::process::exit(status.into()),
    };

    // Sets up TLS libraries too, before any thread opens an https:// stream.
    ffmpeg_safe::init().expect("initializing FFmpeg");
    ffmpeg::util::log::set_level(ffmpeg::util::log::Level::Error);

    // Files, folders and stream URLs can be given on the command line.
    let sources: Vec<Source> = args
        .into_iter()
        .map(|arg| Source::from_arg(PathBuf::from(arg)))
        .collect();

    let settings = hotkeys::settled(settings::Settings::load(&files::Folder::app()));
    let app = Application::new().with_assets(assets::Assets);
    // Files opened from Finder or dropped on the Dock icon. The first ones
    // arrive before the app has finished launching, so they wait here.
    let (opened, opened_rx) = futures::channel::mpsc::unbounded();
    app.on_open_urls(move |urls| {
        opened.unbounded_send(urls).ok();
    })
    .on_reopen(app::reopened);
    #[cfg(target_os = "macos")]
    let actions = scripting::load_actions();
    app.run(move |cx| {
        app::run(cx, settings, sources, opened_rx, listener);
        #[cfg(target_os = "macos")]
        scripting::start(actions, cx);
        #[cfg(feature = "smoke")]
        if let Some(scenario) = smoke {
            app::smoke::start(scenario, cx);
        }
    });
}
