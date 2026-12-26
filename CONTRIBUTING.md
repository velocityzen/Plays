# Contributing to Plays

Building, running from source, and testing. [README.md](README.md) says
what Plays does, [ARCHITECTURE.md](ARCHITECTURE.md) how it's laid out.

- [Building](#building)
- [Tests](#tests)
  - [Running them](#running-them)
  - [Where they live](#where-they-live)
  - [Window tests](#window-tests)
  - [Fixtures](#fixtures)
  - [Smoke runs](#smoke-runs)
  - [Benchmarks](#benchmarks)
- [Conventions](#conventions)

## Building

- Rust, the version `rust-toolchain.toml` names, and `clang`
- `script/build-ffmpeg` builds FFmpeg 9.1 with dav1d once, as static LGPL
  libraries in `build/ffmpeg-9.1`, the folder `.cargo/config.toml` names,
  with the upstream fixes in `script/ffmpeg-patches`; again only when the
  script or a patch changes, or with `--force`. It needs `pkg-config`,
  `ninja`, `python3`, `patch`, and `nasm` on x86_64.
- Cargo at the top acts on Plays alone; `--workspace` takes in the crates.

### macOS

Xcode (for the Metal shader compiler), then:

```bash
brew install pkgconf ninja
script/build-ffmpeg
cargo run --release -- path/to/video.mp4 path/to/song.mp3 https://example.com/live.m3u8
```

Another FFmpeg, such as Homebrew's: `FFMPEG_DIR=$(realpath "$(brew --prefix ffmpeg)") cargo build --release`.

### Linux (Debian/Ubuntu)

```bash
sudo apt install build-essential pkg-config clang libclang-dev nasm ninja-build python3 \
  libssl-dev zlib1g-dev libva-dev libvdpau-dev libx11-dev libffmpeg-nvenc-dev \
  libasound2-dev libfontconfig-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libx11-xcb-dev libxcb1-dev libvulkan1 mesa-vulkan-drivers
script/build-ffmpeg
cargo run --release -- path/to/video.mp4 path/to/song.mp3 https://example.com/live.m3u8
```

- `script/build-ffmpeg` needs OpenSSL's development files; it builds in
  VA-API, VDPAU, NVDEC and NVENC where theirs are installed, and says which
  it leaves out.
- gpui renders with Vulkan: a working Vulkan driver is required.

### Nix

`nix develop` gives a shell with all of the above but Rust; `nix build`
builds the package, `nix build .#ffmpeg` its FFmpeg. `nix/dev-machine.nix`
(`nixosModules.dev-machine`) makes a NixOS machine or UTM VM to build and
test on over SSH; its header says how.

### Running beside another Plays

`cargo run -- FILE` hands `FILE` to a Plays already running and exits: quit
it first to run your build. Tests and smoke runs take no socket, unless
`PLAYS_SOCKET` names one.

### Casting to PlayCast

`cargo run -p playcast` opens PlayCast (`crates/playcast`), a device to
cast to: an Apple TV or a TV with AirPlay, a TV or a set-top box with DLNA,
a Chromecast or a Google TV Streamer, or another Plays, picked in its
window. Plays finds it as the real one, on this computer too. As a Plays,
it pairs by the PIN it shows, and its Plays group sets the codecs, HDR,
screen and sound it says it plays. As a Google Cast device, its Change
button makes a new certificate, which Plays then asks about. It plays
only HTTP and HTTPS URLs, and shows what a sender asks of volume, tracks,
subtitles and changes without doing it. It fetches what Plays sends at the
speed its slider sets, and its Cut button stops the network. It picks the
version of HLS to fetch as dash.js does, with the `abr` crate, and reads
its playlists with the `hls` crate, as Plays does. Its Answers slider makes
each answer to Plays wait a random time, up to 2 s. Its graphs show the
throughput, what is loaded ahead and the version fetched over the last 2
minutes. It shows the video, with its subtitles, and plays the sound on
this computer's speakers. It keeps who it is in `playcast` in the config
folder. Plays' build leaves it out. `script/bundle-macos --playcast` makes
it an app with its icon, `target/release/PlayCast.app`, and
`script/install-linux --playcast` installs it on Linux. On macOS, allow it
to accept incoming connections when the firewall asks: till then, Plays
can't reach it.

### Bundling, installing, releasing

- `script/bundle-macos` makes `target/release/Plays.app`, with its own
  FFmpeg; its icon is orange-yellow unless `--release`. Xcode 26 or later
  compiles the icon, and the icon in each color of
  `resources/macos/icon-colors.tsv`.
- `script/sign-macos APP|DMG` signs with the Developer ID and notarizes,
  through the notarytool profile `NOTARY_PROFILE` names.
- `script/install-linux [--uninstall]` installs into `~/.local`, or where
  `XDG_BIN_HOME` and `XDG_DATA_HOME` say.
- `script/release VERSION` sets the version, commits it with `release.md`,
  runs `script/check`, then tags and pushes once you say so; the tag starts
  the Release workflow. `script/feed add VERSION` signs the update feed.
  [docs/updates.md](docs/updates.md) has each step.
- Plays is MIT; FFmpeg is LGPL 2.1 or later, dav1d BSD 2-Clause, GPUI
  Apache 2.0, Lua MIT. About credits them from `resources/attributions.json`.

## Tests

### Running them

```bash
cargo test                          # Plays
cargo test --workspace              # Plays and the crates
cargo test --workspace -- --skip hardware:: --skip samples::  # as CI runs them
script/check                        # all a change passes before a commit
script/stress [runs]                # the tests again and again, under load
script/coverage [--html]            # how much of each file the tests run

# ignored: this machine's own outputs
cargo test plays_through_the_devices_here -- --ignored --nocapture

# real devices
cargo run -p chromecast --example chromecast -- list
cargo run -p dlna --example dlna -- list
cargo run -p airplay --example airplay -- list
cargo run -p roon --example roon -- list
```

- `script/check`: formatting, clippy in debug and release builds, the
  app with its default features, the workspace's tests, the updater's
  release tool's, the gpui fork's own (`script/gpui-fork test`, in a
  copy of the tree where the fork is a workspace member), what a future
  Rust rejects, gpui's Linux build, and RustSec's advisories against the
  locked crates and their licenses, which need cargo-deny (`brew install
  cargo-deny`); `deny.toml` lists the advisories that can't reach Plays,
  and why, and the licenses allowed. It counts the crates locked at more
  than one version, which `cargo deny check bans` lists.
- Each push to `main` and each pull request runs `script/check --ci` on
  Linux (`push.yml`); a release runs it on macOS and ARM too.
- `script/coverage` reports, gating nothing, a test failing in its slower
  build included; it needs cargo-llvm-cov
  (`cargo install --locked cargo-llvm-cov`) and
  `rustup component add llvm-tools-preview`.
- The engine tests need the `ffmpeg` tool, with libx264, libx265,
  libsvtav1, libvpx, libopus and libmp3lame. [docs/stream.md](docs/stream.md)
  lists what they play.
- A test that can't run for what the machine lacks says so and passes;
  `script/check` sums them up. `PLAYS_REQUIRE`, needs split by commas or
  `all`, fails them instead: `assets`, `encoder`, `fonts`, `gpu`,
  `fallback`, `wayland`, `x11`, `shell`, `unprivileged`, `network`,
  `multicast`, `keychain`, `energy`. Unset, `script/check` on macOS requires
  `encoder,gpu,fallback,fonts,unprivileged,energy`, and `assets` where
  `ignore/` exists; CI requires what each runner has.
- With `PLAYS_NO_GPU_DECODING` set, as `script/check --ci` sets it, tests
  decode nothing on the GPU.
- GPU tests run on lavapipe (`mesa-vulkan-drivers`); where a driver can't
  import DMA-BUFs (Venus), `VK_DRIVER_FILES` names lavapipe's. Wayland
  tests use the compositor `WAYLAND_DISPLAY` names, such as headless Sway
  with two outputs.
- A test waits for a state, not for time. `crates/test-timers` fails where
  a test file has more sleeps, `.elapsed()`, timeouts or deadlines than
  its `allowed` lists, or fewer.
- A fake device changes what it does and tells of it in one step
  (`change_and_tell`). A test that needs an order between two threads
  holds one of them till then; one that does not takes either order.
- What a thread does is kept under the lock of what it works on, with
  `crates/threads`. `crates/test-flags` fails where a file that starts
  threads has more atomics beside a lock than its `allowed` lists, or
  fewer; one named `stop` or `stopping` and a count only added to are fine.
- How far one thing is, is one enum of the states there are, not booleans
  side by side. `crates/test-flags` fails where a state under a lock has
  more of them than its `booleans` lists, or fewer.
- `script/stress` runs the tests 5 times, or as many as asked, under load
  from stress-ng, and names each test that failed and in how many runs,
  as the Stress workflow does each week on Linux. Cargo's options after
  the count pick the tests: `script/stress 20 -p airplay`.
- Property and fuzz tests try 100 cases; `HEGEL_TEST_CASES` sets more, and
  `HEGEL_DEFAULT_PROFILE=fuzz cargo test --workspace fuzz` a million, as
  the Fuzz workflow does each week, on new cases.

### Where they live

A code file's tests are in `tests/<file>.rs` beside it, declared at its
end:

```rust
#[cfg(test)]
#[path = "tests/tracks.rs"]
mod tests;
```

| File | Declared as | Holds |
| --- | --- | --- |
| `tests/<file>.rs` | `mod tests` | Unit tests; a `mod.rs`'s are `tests/mod.rs`, a crate root's `tests/<crate>.rs` |
| `tests/<file>+macos.rs`, `+linux.rs` | under its `cfg`, from `tests/<file>.rs` | One OS's |
| `tests/<file>_properties.rs` | `mod properties` | Hegel properties |
| `tests/<file>_fuzz.rs` | `mod fuzz` | Hegel fuzzing |
| `tests/<file>_hardware.rs` | `mod hardware` | Needing a GPU, a hardware encoder or Wayland |
| `tests/<file>_samples.rs` | `mod samples` | Needing files in `ignore/` |
| `tests/<file>_hooks.rs` | `mod hooks` | What tests slow, hold, fail or count in it, behind hooks that do nothing outside tests, and its helpers for tests |

- Window tests are in `src/player_window/tests/`, a file per feature.
- Hegel keeps failures in `.hegel/`, not committed: keep one with a unit
  test or `#[hegel::explicit_test_case]`.

### Window tests

- `#[gpui::test]`, on gpui's test platform: headless, simulated input, a
  clock that moves only when told. `app::set_up_for_tests` starts the app
  with default settings and silent audio.
- Files decode on real threads: advance the clock a step at a time
  (`play_until`), and wait for the state a test needs (`wait_until`),
  with no deadline and no sleep. A wait for what never comes holds the
  test: the test runner names it after 60 seconds, and CI stops the run
  after 60 minutes.
- `ui::testing`, which `crate::testing` names again, clicks, types and
  finds by debug selector. Its `set_up` sets up the UI alone, for
  `crates/ui`'s tests. `api::intercept` and `api::record` note the
  commands sent.
- Run a command with `TestAppContext::update(cx, |cx| api::run(..))`, not
  `VisualTestContext::update`, which holds its window.

### Fixtures

`tests/fixtures` is committed; `script/make-fixtures` makes it again
(`ffmpeg` with `libx264`), only to change it. `media::testing` makes the
other media tests play with `ffmpeg`, again only when how it's made
changes (`made`), and serves it over HTTP (`http`). Other projects' subtitle
files go in `ignore/subtitles`, not committed, skipped when missing:

- FFmpeg's samples (`fate-suite.ffmpeg.org/sub`)
- `libass/sub1.ass`: libass's `compare/test/sub1.ass`
- `libpgs-js/test.sup`: libpgs-js's `tests/files/test.sup`
- `wpt/line_0.vtt`, `wpt/embedded_style_selectors.vtt`: web-platform-tests'
  `webvtt/rendering/cues-with-video/processing-model/support/`

### Smoke runs

The real app, driven:

```bash
script/smoke                    # every scenario
script/smoke close subtitles    # just these
```

- Built with the `smoke` feature into `target/smoke`, its settings the
  defaults, never saved; `target/smoke/plays --smoke list` names the
  scenarios.
- Each run checks the window's layout, that video plays, that sound
  reaches a device, and that nothing logs an error. Keep the window
  uncovered.
- On Linux with no display it starts Xvfb, openbox and PulseAudio. The
  Tests workflow runs them so on Linux.

### Benchmarks

```bash
cargo bench -p subtitles --features gpui
cargo bench -p hdr --features testing
cargo bench -p stream-server --features testing
cargo bench -p gpui --bench menus          # macOS, vendor/gpui a workspace member
script/kernel-code                         # the pixel loops' code, aarch64 macOS
script/screen-bench                        # seeking and playing, timed by what the window shows, macOS
script/smoke --timed                       # the smoke runs, failing under 15 fps or on a held-up main thread
cargo test --bin plays bench_ -- --ignored --nocapture --test-threads=1      # the decoder pool, macOS
cargo test --bin plays scenario_ -- --ignored --nocapture --test-threads=1   # blocks sharing a file's decoders, macOS
cargo test -p stream-server bench_reencoding -- --ignored --nocapture        # re-encoding for a cast
```

divan's, in `crates/*/benches/`, and the gpui fork's own, in
`vendor/gpui/benches/`. `script/screen-bench` plays the clips in
`ignore/bench/` (`crates/test-screen-bench/BENCHMARKS.md` says which), and
needs Accessibility and Screen Recording for the app it runs from. Each one's `BENCHMARKS.md` keeps the numbers: run them before and after a change that moves them, and write the
new ones down.
The ignored tests are in a `bench/` folder beside the code they need,
which `crates/test-timers` does not read.

## Conventions

- A commit message: a subject of 72 characters at most, an empty line, then
  the text.
- Naming: [ARCHITECTURE.md](ARCHITECTURE.md#naming).
- `cargo clippy --workspace --all-targets --all-features` prints nothing.
  The lints are in the root `Cargo.toml`: a function over 100 lines is
  split, and every unsafe block has a `// SAFETY:` comment.
- Tests never touch the real settings or progress: the app's folder
  (`files::Folder`) is none in tests and smoke runs. A test needing a
  folder takes its own (`Folder::for_test`, `files::test_folder`), gone as
  the test ends.
- Each test is checked to fail when what it covers breaks. Expected values
  for color math are worked out apart from Plays' code.
- After changing a command or an event:
  `cargo run -- actions --markdown > docs/commands.md`,
  `cargo run -- actions --keyboard docs` and
  `cargo run -- completions lua > lua/plays.lua`.
- After changing the formats in `crates/file-types`: `script/file-types`
  (needs a Fira font).
- After FFmpeg, dav1d, gpui or Lua changes: `script/attributions`.
- `AppIcon.icon` glyphs are filled outlines, not strokes: some versions of
  macOS cut a stroke at its path's bounds.
- The Linux app icon, `resources/linux/icons/hicolor/scalable/apps/plays.svg`,
  is `assets/AppIcon.icon` drawn by hand: change them together. Each icon
  color's gradient (`IconColor::gradient`) is its fill in
  `resources/macos/icon-colors.tsv` as macOS draws it.
- PlayCast's Linux icon, in `crates/playcast/resources/linux/icons`, is
  `crates/playcast/assets/AppIcon.icon` drawn by hand in the same way, in
  Blue.
- Example Lua scripts in `lua/` start with a comment naming them and saying
  what they do.
- Debug builds have a Developer menu: look over its Component Gallery after
  changing a component or the theme.
