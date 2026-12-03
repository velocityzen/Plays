# Contributing to Plays

Building, running from source, and testing. [README.md](README.md) says
what Plays does, [ARCHITECTURE.md](ARCHITECTURE.md) how it works.

- [Building](#building)
  - [macOS](#macos)
  - [Linux (Debian/Ubuntu)](#linux-debianubuntu)
  - [One Plays at a time](#one-plays-at-a-time)
  - [The macOS app](#the-macos-app)
  - [Licenses](#licenses)
- [Tests](#tests)
  - [Running them](#running-them)
  - [Where they live](#where-they-live)
  - [What's tested where](#whats-tested-where)
  - [Window and command tests](#window-and-command-tests)
  - [Fixtures](#fixtures)
  - [Smoke runs](#smoke-runs)
- [Conventions](#conventions)

## Building

- Rust, the version `rust-toolchain.toml` names, which rustup installs,
  and `clang` (bindgen makes FFmpeg's bindings)
- `script/build-ffmpeg` builds FFmpeg 9.1 with dav1d once, from source,
  as static LGPL libraries in `build/ffmpeg-9.1`, the folder
  `.cargo/config.toml` names. A new version is named in both; the script
  stops if they don't match. It builds again only when the script changes,
  or with `--force`, and needs `pkg-config`, `ninja`, `python3`, and
  `nasm` on x86_64.
- A Cargo workspace: Plays, and its crates in `crates/`. Cargo commands at
  the top act on Plays alone; `--workspace` takes in the crates too.

### macOS

Xcode (for the Metal shader compiler), then:

```bash
brew install pkgconf ninja
script/build-ffmpeg
cargo run --release -- path/to/video.mp4 path/to/song.mp3 https://example.com/live.m3u8
```

FFmpeg uses VideoToolbox, AudioToolbox and macOS's TLS: the app needs
nothing beyond macOS. For another FFmpeg, such as Homebrew's (GPL, and
then needed to run), name the folder Homebrew keeps its version in:

```bash
FFMPEG_DIR=$(realpath "$(brew --prefix ffmpeg)") cargo build --release
```

### Linux (Debian/Ubuntu)

```bash
sudo apt install build-essential pkg-config clang libclang-dev nasm ninja-build python3 \
  libssl-dev zlib1g-dev libva-dev libvdpau-dev libx11-dev libffmpeg-nvenc-dev \
  libasound2-dev libfontconfig-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libx11-xcb-dev libxcb1-dev libvulkan1 mesa-vulkan-drivers
```

```bash
script/build-ffmpeg
cargo run --release -- path/to/video.mp4 path/to/song.mp3 https://example.com/live.m3u8
```

- FFmpeg uses the system's OpenSSL for https, and libva (VA-API) and
  libvdpau for hardware decoding: the script builds them in when their
  development packages are installed, and says which it leaves out.
- NVDEC needs only NVIDIA's driver, at run time. The stream server encodes
  with VA-API, or NVENC, which needs `libffmpeg-nvenc-dev` to build and
  NVIDIA's driver to run.
- gpui renders with Vulkan: a working Vulkan driver is required. Drivers
  for hardware decoding: [README.md](README.md#linux).

### Nix (Linux)

`nix develop` gives a shell with the packages above but Rust; then
`script/build-ffmpeg` and `cargo run --release` as there. `nix build`
builds the flake's package, its tests off, and `nix build .#ffmpeg` its
FFmpeg alone, with `script/build-ffmpeg` from the sources it pins.

`nix/dev-machine.nix` (the flake's `nixosModules.dev-machine`) makes a
NixOS machine, or a UTM VM on a Mac, one to build and test Plays on over
SSH: key logins, sudo without a password, Mesa's Vulkan and VA-API,
rustup, what the tests run, and a UTM VM's clipboard shared with the Mac,
at `HOSTNAME.local`. Its header says how a
machine's configuration takes it in. A repo there with
`receive.denyCurrentBranch updateInstead` checks out what's pushed to it.

### One Plays at a time

- With a Plays running, installed or another build, `cargo run -- FILE`
  hands `FILE` to it and exits: quit it first to run your build.
- Tests and `smoke` builds take no socket and run beside it, unless
  `PLAYS_SOCKET` names one.
- The command line (`cargo run -- ls`) asks whichever Plays runs, and
  starts your build if none does.

### The macOS app

```bash
script/bundle-macos
```

- Makes `target/release/Plays.app`, which runs on any Mac, for **Open
  With** and files dropped on the Dock icon
- Builds FFmpeg if it isn't built, writes the credits again, and always
  uses the app's own FFmpeg, whatever `FFMPEG_DIR` says
- Compiles the icon, `assets/AppIcon.icon`, which takes Xcode 26 or later,
  orange-yellow unless `--release` says it's a release, makes each
  format's document icon from `resources/file-types`, and signs the bundle
  ad hoc
- `script/sign-macos APP|DMG` signs it, or a DMG of it, with the
  Developer ID, the app with the hardened runtime, notarizes it and
  staples the ticket, as a release's are (`sign-macos.yml`): the
  keychain's Developer ID Application identity, and `NOTARY_PROFILE`, a
  profile `xcrun notarytool store-credentials` saved
- A release's DMG is made with [dmgs](https://github.com/velocityzen/dmgs):
  `dmgs create Plays.app resources/macos/dmg-background.tiff --icon-size
  128`, the background a 640×400 TIFF at 1x and 2x, whose size is the
  window's
- Finder offers it under Open With once it's in `/Applications` or has
  been opened once

### Installing on Linux

```bash
script/install-linux
```

- Builds Plays, and FFmpeg if it isn't built, and installs it in
  `~/.local` by `resources/linux/install`, as a release's download does:
  `plays` in `bin`, the desktop file in `share/applications`, its `Exec=`
  naming `plays` by its path, and the icons in `share/icons`
- `XDG_BIN_HOME` and `XDG_DATA_HOME` name other folders; `--uninstall`
  takes it all out
- A release's Linux `.tar.gz` (`script/release-files`) is a folder of
  `plays` with the installer, the desktop file and the icons beside it
- The app icon, `resources/linux/icons/hicolor/scalable/apps/plays.svg`,
  is `assets/AppIcon.icon` drawn flat by hand: change them together
- The windows' app_id, `plays`, names the desktop file, as Wayland
  requires for their icon

### Releasing an update

- `resources/updates.json` names the feed and the public keys it's signed
  with; with no feed, Plays doesn't update itself
- `cargo run -p updater --features release -- --help`: `keygen` once; for
  each release, `pack` each platform's install, `delta` from earlier
  releases' whole updates, then `feed`, which puts it first and signs it;
  upload the update files beside the feed
- A feed is taken for 30 days (`--days`), 90 from `script/feed`: `sign` it
  again before then; the Feed workflow fails once 14 are left
- On GitHub: a tag (the version) pushed releases its commit for every OS,
  or Actions → Release, run by hand with the tag and the OS, or all; it
  builds only once clippy and the tests pass on macOS and Linux (Actions →
  Tests runs them alone), the macOS app and its DMG signed and notarized
  in the `macos-signing` environment, which only main and version tags
  can use (Actions → Sign macOS signs main's without releasing); its
  notes are `release.md`; `script/release VERSION` sets the version, commits it with the notes, runs
  `script/check` on that commit, tags it and pushes once you say so;
  `script/feed add VERSION` signs the feed here and pushes it to `gh-pages`
- `script/try-updates [FILE…]`: the debug build updates a stand-in from a
  feed served here, to try About, the notes and the note that says an
  update is ready
- [docs/updates.md](docs/updates.md): each step, with its commands

### Licenses

- Plays is MIT (`LICENSE`), built with FFmpeg (LGPL 2.1 or later) and
  dav1d (BSD 2-Clause), from unchanged source, GPUI (Apache 2.0), Lua
  (MIT), and the crates in `Cargo.lock`.
- Settings → About credits FFmpeg, dav1d, GPUI and Lua, with their license
  texts, from `resources/attributions.json`, which `script/attributions`
  writes (`script/bundle-macos` runs it).
- Both About views show the copyright, from `LICENSE`, and link to
  `repository` in `Cargo.toml`.

## Tests

### Running them

```bash
cargo test                          # Plays
cargo test --workspace              # Plays and the crates in crates/
cargo test -- --skip media::tests   # without the engine tests
cargo test --workspace -- --skip hardware:: --skip samples::  # as CI runs them
script/check                        # all a change passes before a commit
```

- `script/check` runs the formatting, clippy, the workspace's tests, a check
  that no crate is one a future Rust rejects, gpui's Linux build and
  cargo-deny's advisories; it skips the last two, saying what they need,
  when that isn't installed.
- A test that can't run for what a machine lacks says so and passes;
  `script/check` sums those up by what they need. `PLAYS_REQUIRE` fails
  them instead, naming needs split by commas, or `all`: `assets`,
  `encoder`, `fonts`, `gpu`, `wayland`, `shell`, `unprivileged`
  (`crates/skipped`).
- CI leaves out the tests needing a GPU, a hardware encoder, Wayland or
  files in `ignore/` (`hardware` and `samples` modules), saying how many,
  and sums up the rest that skip (`script/skipped`).

- The engine tests make clips with the `ffmpeg` command line tool, with
  libx264, libx265, libsvtav1, libvpx, libopus and libmp3lame
  (`brew install ffmpeg`, `sudo apt install ffmpeg`). Without it they
  fail, saying so. [docs/stream.md](docs/stream.md) lists what they play.
  Tests start it with `testing::ffmpeg()` (`-nostdin`), as several given
  the terminal at once leave it raw.
- Hardware decoding tests need VideoToolbox on macOS. Tests that re-encode
  video, casting's included, are skipped where no hardware encoder opens
  (VideoToolbox, NVENC, VA-API), saying so.
- The stream server's Vulkan tests import DMA-BUF images, which some GPUs
  can't (Venus): run them on lavapipe there, `VK_DRIVER_FILES` naming its
  `lvp_icd.*.json` (`cargo test -p stream-server vulkan`). lavapipe imports
  them only where there's a `/dev/udmabuf`, which Apple's `container`
  hasn't; where nothing does, they're skipped, saying so.
- Tests drawing subtitles off screen need a GPU, lavapipe's will do
  (`mesa-vulkan-drivers`); where there's none, they're skipped, saying so.
- Wayland's blackout covers are checked on the compositor
  `WAYLAND_DISPLAY` names, where it has layer-shell and two outputs or
  more: headless Sway, `WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=2`;
  an output unplugged, where `swaymsg` reaches it (`SWAYSOCK`), and what
  shows, where `grim` screenshots it too.
- What zsh, fish and Nushell complete is checked only where they're
  installed.
- Tests drawing subtitles in macOS's fonts, and in color emoji, are
  skipped where those aren't, saying so; so are tests of what a file's
  permissions keep out, as root, whom they don't.
- Property and fuzz tests try 100 cases each; `HEGEL_TEST_CASES` sets more.
  `HEGEL_DEFAULT_PROFILE=fuzz cargo test --workspace fuzz` tries a million
  (`hegel.toml`).

Ignored tests, and the protocol crates' examples for real devices:

```bash
# Dolby Vision profiles 5, 7, 8, 10 and 20, the files in a folder of your own; saves frames as PNGs
PLAYS_DOLBY_VISION_SAMPLES=path/to/folder cargo test dolby_vision -- --ignored --nocapture
# plays through this machine's own outputs, each by its id
cargo test plays_through_the_devices_here -- --ignored --nocapture

cargo run -p chromecast --example chromecast -- list
cargo run -p dlna --example dlna -- list
cargo run -p airplay --example airplay -- list
```

`hand_over_as_another_process` and `command_line_as_another_process` are
ignored too: other tests run them in the test binary started again.

### Benchmarks

```bash
cargo bench -p subtitles --features gpui   # subtitles' allocations, bytes and time
cargo bench -p hdr --features testing      # color conversion's, per value and pixel
cargo bench -p stream-server --features testing  # subtitles blended into a cast's frames, HDR converted
script/kernel-code                         # the code the compiler makes of the pixel loops
```

- divan's, in `crates/*/benches/`, a file for each part of the crate;
  each run's allocations, grows and bytes beside its time.
- Each crate's `BENCHMARKS.md` keeps the numbers; run them before and
  after a change that moves them, and write the new ones down.
- `script/kernel-code` (aarch64 macOS) counts each hot loop's vector and
  scalar ops, divides, bounds checks and calls, as the benchmarks build
  it; `cargo asm` (cargo-show-asm) shows one function's code.
- x86-64 runs pixel loops built for SSE2, and a few built for AVX2 as
  well, picked at run time (`is_x86_feature_detected!`). Both, built for
  Linux's CPU, after `rustup target add x86_64-apple-darwin`:
  `cargo rustc -p hdr --lib --release --target x86_64-apple-darwin -- -C target-cpu=x86-64 --emit asm`,
  into `target/x86_64-apple-darwin/release/build/hdr/*/out/`.

### Where they live

- In a `tests` folder beside the code, a file named after each code file:
  `src/media/tracks.rs`'s in `src/media/tests/tracks.rs`. The code file
  declares them at its end, so they reach its private items via `super`:

```rust
#[cfg(test)]
#[path = "tests/tracks.rs"]
mod tests;
```

- A folder module's own tests (its `mod.rs`'s) are in `tests/mod.rs`.
- One OS's tests are in `tests/<file>+macos.rs` or `tests/<file>+linux.rs`,
  declared from `tests/<file>.rs` under its `cfg`.
- A crate root's are named after the crate
  (`crates/dlna/src/tests/dlna.rs`).
- Property tests are in `tests/<file>_properties.rs`, declared as
  `mod properties`; a helper both use is `pub(super)` in the unit tests.
- Fuzz tests are in `tests/<file>_fuzz.rs`, declared as `mod fuzz`.
- Tests needing a GPU, a hardware encoder or Wayland are in
  `tests/<file>_hardware.rs`, declared as `mod hardware`; those needing
  files in `ignore/` in `tests/<file>_samples.rs`, as `mod samples`. A
  window test's are a feature file of their own
  (`casting_to_chromecast_hardware.rs`).
- Both are Hegel's (`hegeltest`). It keeps a failure in the crate's
  `.hegel/`, which isn't committed: a unit test of the fix, or a
  `#[hegel::explicit_test_case]`, keeps it.
- Window tests are `player_window`'s, in `src/player_window/tests/`, a
  file per feature; one named for a code file there, such as
  `screensaver`, is that file's tests (`player_window::screensaver::tests`).

### What's tested where

- `src/media/tests/`: the engine, tracks, subtitles, delays, colors, HDR, streams,
  playlist files, speed, probes; `player.rs`, each kind of stream
- `src/media/decoder/tests/`: cover files and tags, timestamps, seeks, frame conversion
- `src/ui/tests/`: the text field and IME, Markdown, the window's frame, the
  theme, that `src/ui` names no feature
- `src/ui/components/tests/`: panels' looks in pixels, `gpui::render_offscreen` (macOS)
- `src/block/tests/`: a block's controls, console, notes, playlist, delays, speed,
  skipping, framing, screenshots and their PQ and HLG math
- `src/screens/tests/`: where new windows open; `blackout/tests/`:
  blacking out the other screens
- `src/pip/tests/`: Picture in Picture's frames, made on the GPU
- `src/player_window/tests/`: whole windows, a file per feature
- `src/settings/window/tests/`: Settings' panes, settings as commands, About;
  what the panes decide, without a window
- `src/palette/tests/`: the command palette, Go to…, Change Shortcut;
  what it lists and asks, without a window
- `src/app/tests/`: menus, the keymap, windows, audio devices, speakers, Bluetooth, updates;
  `src/app/about/tests/`: what About says, its window
- `src/settings/tests/`: each setting's key and the values it takes
- `src/tests/`: the settings, progress, recents and hotkeys files; the command line
- `src/cli/tests/`: shell completions, `events` and `wait`, `info`, tables, Lua scripts
- `src/cli/lua/tests/`: a script's sleeps, waits, handlers, timers,
  programs and JSON; the guides' examples and those in `lua/`
- `src/api/tests/`, `src/api/*/tests/`: commands, events, the socket
- `src/cast/tests/`: each protocol's profiles, AirPlay pairings, pairing with a PIN, the cast link
- `crates/*/src/tests/`: each crate on its own, protocols against fake devices
- `crates/subtitles/src/*/tests/`: each subtitle format's reading, and their layout and drawing
- `*_properties.rs`: parsers fed what a hostile device or client might send
- `*_fuzz.rs`: the protocol crates' parsers on what a device might send, run long

### Window and command tests

- Headless, with `#[gpui::test]` on gpui's test platform (its
  `test-support` feature, in test builds only): simulated input, a clock
  that moves only when told, nothing drawn.
- `app::set_up_for_tests` starts the app with default settings never
  saved, silent audio, and without keeping the computer awake.
- Files open on real decoding threads, so tests wait for them in real
  time. A file plays on only as its block ticks: advance the clock a step
  at a time (`play_until`). The test platform's timers don't play a file
  to its end.
- What happens on real threads is waited for toward a deadline, not
  slept for and then checked: a busy machine is slower. Timing is
  compared with the player's clock, or the times a fake device notes.
- `crate::testing` clicks and types, finding things by debug selector
  (`block-0`, a row's or button's id; a selected button also has
  `<id>-selected`); `testing::painted` lists the text a window drew, every
  character the same width; `testing::errors_logged`, the errors logged
  on the test's thread since `keep_errors`.
- `api::intercept` notes what's sent without running it, `api::record` as
  it runs.
- Run a command outside its window's update, with
  `TestAppContext::update(cx, |cx| api::run(..))`, not
  `VisualTestContext::update`, which holds its window.
- Ids are hex: a window number meant not to be found mustn't be one an id
  could end with (`past_the_last`); a name with letters past `f`, such as
  `Attic`, never is.

### Fixtures

Small files in `tests/fixtures`, committed so tests run without the
`ffmpeg` tool. `script/make-fixtures` makes them again and lists what each
is; it needs `ffmpeg` with `libx264`. Run it only to change them.

Other projects' subtitle test files go in `ignore/subtitles`, not
committed; a test or smoke run skips each one not there:

- FFmpeg's samples (`fate-suite.ffmpeg.org/sub`), as they are
- `libass/sub1.ass`: libass's `compare/test/sub1.ass`
- `libpgs-js/test.sup`: libpgs-js's `tests/files/test.sup`
- `wpt/line_0.vtt`, `wpt/embedded_style_selectors.vtt`: web-platform-tests'
  `webvtt/rendering/cues-with-video/processing-model/support/`'s

### Smoke runs

Headless windows have no native window behind them; smoke runs drive the
real app:

```bash
script/smoke                    # every scenario
script/smoke close subtitles    # just these
```

- Builds Plays with the `smoke` feature into `target/smoke`, with its own
  cargo profile, leaving the release build alone. Its settings are the
  defaults, never read or saved.
- Each scenario runs in its own process (`target/smoke/plays --smoke
  <name>`, `--smoke list` for the names); the script exits non-zero if any
  failed.

Scenarios:

- `first-open`: a video into the empty window, which must fit it
- `several`: two videos and a sound in one window
- `close`: ⌘W closes the blocks, then the window, and the app quits
- `subtitles`: the subtitles beside a video off and on again
- `subtitles-ass`, `subtitles-webvtt-line`, `subtitles-webvtt-style`,
  `subtitles-pgs`: the same of `ignore/subtitles`' libass, WebVTT and PGS
  test files beside a copy of the video
- `step-back`: a frame forward and two back through B-frames
- `float-on-top`: floats while playing, Settings with it, as the system
  has it (the level on macOS, `_NET_WM_STATE_ABOVE` on X11)
- `windows`: a second window comes to the front, then ⌘1, Ctrl+Tab and
  Ctrl+Shift+Tab each bring theirs there
- `cli`: `plays`, a process of its own, over a socket `PLAYS_SOCKET`
  names: refused with 5 until control is on, then opening a clip, listing
  it, turning looping off, and waiting for it to end
- `next-episode`: copies of `clip-chapters.mkv` and `clip.mp4` as
  episodes 01 and 02, the first's Opening skipped, then the second playing
  once the first ends

Every run checks that:

- A window that fitted its files is laid out at its real size
- Each playing video shows at least 15 of its 25 frames a second
- The sound goes to a device
- Nothing logs an error, whatever `RUST_LOG` lets through

The clips loop at no volume. Keep the window uncovered while it runs: one
not drawing fails.

On Linux with no display, the script starts Xvfb with openbox (gpui draws
only under a window manager) and PulseAudio (its null sink plays in real
time); Vulkan can be software (lavapipe). It uses `Xvfb`, `openbox`,
`pulseaudio`, `pactl`, `xdpyinfo` and `xprop`.

## Conventions

- `cargo clippy --workspace --all-targets --all-features` prints nothing.
  The lints are in the root `Cargo.toml`, taken with
  `[lints] workspace = true`.
- `too_many_lines`: a function over 100 lines is split into helpers named
  for what each part does.
- `undocumented_unsafe_blocks`: every unsafe block and impl has a
  `// SAFETY:` comment just above it.
- Code only one OS builds is in a file of its own beside the shared one:
  `<file>+macos.rs`, `<file>+linux.rs` (`mod+macos.rs` for a `mod.rs`),
  declared with `#[path]` under its `cfg`, as `mod os` where each OS has
  one. The shared file keeps `cfg` on those declarations and `use` lines
  only; `cfg!` picks values in it.
- Each feature has a folder of its own, with a type for what it does and
  one for how it's drawn (`Block` and `BlockView`). `src/ui` holds only
  generic components and names no feature; `src/ui/tests/generic.rs`
  checks.
- The crates in `crates/` know nothing of Plays or gpui (the protocol
  crates nothing of FFmpeg either), and build and test on their own;
  `crates/subtitles` draws with gpui only with its `gpui` feature
  (`cargo test -p subtitles --features gpui`).
- Everything Plays changes in `vendor/gpui` is marked "Plays" in the code
  and described in `vendor/gpui/PLAYS.md`, which says how to update gpui
  too; `vendor/blade-graphics/PLAYS.md` and `vendor/xattr/PLAYS.md` do the
  same for Blade and xattr.
- gpui isn't in the workspace, so its own tests don't run; check its code
  builds for Linux with
  `cargo check -p gpui --target aarch64-unknown-linux-gnu --tests` (needs
  a C compiler for that target). Its shaders for Linux are validated as
  Blade takes them by `src/ui/tests/linux_shaders.rs`.
- When FFmpeg, dav1d, gpui or Lua (crate `lua-src`) changes, run
  `script/attributions`.
- The test fixtures are committed; change them with `script/make-fixtures`.
- The formats Plays opens are listed in `crates/file-types`. After changing
  them, run `script/file-types` (needs a Fira font): it writes macOS's
  document types, the desktop file's MIME types and each format's icon.
- Example Lua scripts are kept in `lua/`, each starting with a comment
  naming it and saying what it does.
- After changing a command or an event, write the reference again with
  `cargo run -- actions --markdown > docs/commands.md`, and the Lua
  definitions with `cargo run -- completions lua > lua/plays.lua`.
  Developer commands, in debug builds only, aren't in them.
- Each command namespace is a file of its own in `src/api/commands/`; a
  group's at each scope share one, as `playback.rs` has `block.playback`,
  `window.playback` and `app.playback`.
- An id starts with what the command acts on: `block.`, `window.` or
  `app.`, every block in every window, without `_all`.
- A feature with commands under more than one of `block.`, `window.` and
  `app.` has the same under each, titled X, X in Window and X in Every
  Window, taking the same arguments; `src/api/tests/scopes.rs` checks,
  and lists what's left out and why.
- Every command has its own lower-case id in a namespace, its own title, a
  description that is a sentence, and its arguments named once. Every
  event is registered once, named in its namespace as commands are
  (`block.playback.ended`), with a sentence for it and each field.
- Each feature turned on and off has the commands `<feature>.toggle`,
  `.on` and `.off`, `.on` and `.off` doing nothing if it already is, and
  the events `<feature>.on` and `.off`, told however it turns.
- Commands, events, arguments, namespaces and help name only windows and
  blocks, a block being what shows a player.
- Debug builds have a Developer menu: look over its Component Gallery
  after changing a component or `theme`.
- Tests never read or write the real settings or progress files: the
  app's folder (`files::Folder`) is none in tests and smoke runs. Debug
  selectors exist only in test builds.
- A test that needs a folder takes its own: `Folder::for_test` for the
  app's, `files::test_folder` for any other. It's in `plays-tests` in the
  temporary folder and goes as the test's thread ends, pass or fail
  (`files::gone_as_test_ends`). Only media made for the tests stays there
  (`src/media/tests/made.rs`): made whole, once, and again when made
  another way.
- Each test is checked to fail when what it covers breaks. Expected values
  for color math are worked out apart from Plays' code.
