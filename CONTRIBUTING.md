# Contributing to Plays

This file tells you how to build, run and test Plays. [README.md](README.md)
lists its features, and [ARCHITECTURE.md](ARCHITECTURE.md) shows its structure.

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

- You need `clang` and the Rust version from `rust-toolchain.toml`.
- `script/build-ffmpeg` builds FFmpeg 9.1 with dav1d as static LGPL libraries,
  with the upstream fixes from `script/ffmpeg-patches`. The result is in
  `build/ffmpeg-9.1`, where `.cargo/config.toml` expects it. After a change of
  the script or of a patch, it builds again. Use `--force` to build again
  without a change. It needs `pkg-config`, `ninja`, `python3`, `patch`, and
  `nasm` on x86_64.
- In the top folder, Cargo builds only the app. Add `--workspace` for the
  crates.

### macOS

Install Xcode, which has the Metal shader compiler. Then run:

```bash
brew install pkgconf ninja
script/build-ffmpeg
cargo run --release -- path/to/video.mp4 path/to/song.mp3 https://example.com/live.m3u8
```

To use another FFmpeg, such as the one from Homebrew:
`FFMPEG_DIR=$(realpath "$(brew --prefix ffmpeg)") cargo build --release`.

### Linux (Debian/Ubuntu)

```bash
sudo apt install build-essential pkg-config clang libclang-dev nasm ninja-build python3 \
  libssl-dev zlib1g-dev libva-dev libvdpau-dev libx11-dev libffmpeg-nvenc-dev \
  libasound2-dev libfontconfig-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libx11-xcb-dev libxcb1-dev libvulkan1 mesa-vulkan-drivers
script/build-ffmpeg
cargo run --release -- path/to/video.mp4 path/to/song.mp3 https://example.com/live.m3u8
```

- `script/build-ffmpeg` needs the development files of OpenSSL. It includes
  VA-API, VDPAU, NVDEC and NVENC if their development files are installed, and
  lists those that it leaves out.
- gpui draws with Vulkan, so you need a working Vulkan driver.

### Nix

- `nix develop` opens a shell with all of the above except Rust.
- `nix build` builds the package, and `nix build .#ffmpeg` builds its FFmpeg.
- `nix/dev-machine.nix` (`nixosModules.dev-machine`) configures a NixOS machine
  or a UTM VM for builds and tests over SSH. The start of the file has the
  instructions.

### Running beside another Plays

If Plays runs already, `cargo run -- FILE` gives `FILE` to it and exits. To run
your build, quit the other Plays first. Tests and smoke runs use no socket,
unless you set `PLAYS_SOCKET`.

### Casting to PlayCast

`cargo run -p playcast` opens PlayCast (`crates/playcast`), which emulates a
device that you can cast to. Plays finds it like a real device, also on the
same computer. In its window, you select the device:

- An Apple TV, or a TV with AirPlay
- A TV or a set-top box with DLNA
- A Chromecast or a Google TV Streamer. The button Change creates a new
  certificate, which Plays then asks you to trust.
- Another Plays, which pairs with the PIN that it shows. The group Plays sets
  the codecs, HDR, the screen and the sound that it supports.

PlayCast shows the video with its subtitles, and plays the sound on the
speakers of this computer. It plays only HTTP and HTTPS URLs. It shows requests
for the volume, the tracks and the subtitles, but does not follow them. For
HLS, it uses the crates `abr` and `hls`.

You can also make the network worse:

- A slider sets the speed of the downloads.
- The button Cut stops the network.
- The slider Answers delays each answer to Plays by a random time of up to 2 s.

Graphs show the throughput, the loaded time and the selected version for the
last 2 minutes. PlayCast stores its identity in `playcast` in the configuration
folder.

The build of Plays does not include PlayCast. `script/bundle-macos --playcast`
creates the app `target/release/PlayCast.app`, and
`script/install-linux --playcast` installs it on Linux. If the macOS firewall
asks, allow incoming connections. Without them, Plays cannot reach PlayCast.

### Bundling, installing, releasing

- `script/bundle-macos` creates `target/release/Plays.app`, which includes
  FFmpeg. Its icon is orange-yellow, unless you add `--release`. Xcode 26 or
  later compiles the icon in each color of `resources/macos/icon-colors.tsv`.
  To try the Quick Look extensions, open the app once, and then run
  `qlmanage -r cache`. `pluginkit -m -p com.apple.quicklook.preview` lists the
  extensions, with `-` before those that are off.
  To try the Spotlight importer, open the app once, wait until
  `mdimport -L` lists it, which can take 10 minutes, and then run
  `mdimport FILE`.
  To try the actions in Shortcuts, build with `SIGN_IDENTITY` set to the name
  of a certificate, such as `Apple Development`, and open the app from
  `/Applications` or `~/Applications` once.
- `script/sign-macos APP|DMG` signs with the Developer ID and notarizes. The
  variable `NOTARY_PROFILE` contains the name of the `notarytool` profile.
- `script/install-linux [--uninstall]` installs into `~/.local`, or into
  `XDG_BIN_HOME` and `XDG_DATA_HOME`.
- `script/release VERSION` sets the version, commits it with `release.md`, and
  runs `script/check`. After you confirm, it creates the tag and pushes. The
  tag starts the Release workflow.
- `script/feed add VERSION` signs the update feed.
  [docs/updates.md](docs/updates.md) describes each step.
- The license of Plays is MIT. FFmpeg uses LGPL 2.1 or later, dav1d uses BSD
  2-Clause, GPUI uses Apache 2.0, and Lua uses MIT. The About pane shows them
  from `resources/attributions.json`.

## Tests

### Running them

```bash
cargo test                          # Plays
cargo test --workspace              # Plays and the crates
cargo test --workspace -- --skip hardware:: --skip samples::  # as CI runs them
script/check                        # all checks for a commit
script/stress [runs]                # the tests again and again, under load
script/coverage [--html]            # the test coverage of each file

# ignored by default: the audio outputs of this computer
cargo test plays_through_the_devices_here -- --ignored --nocapture

# real devices
cargo run -p chromecast --example chromecast -- list
cargo run -p dlna --example dlna -- list
cargo run -p airplay --example airplay -- list
cargo run -p roon --example roon -- list
```

`script/check` covers:

- Format, and clippy in debug and release builds
- The app with its default features, and the Linux build of gpui
- The tests of the workspace, of the release tool of the updater, and of the
  gpui fork (`script/gpui-fork test`, in a copy of the repository)
- Code that a future Rust version will reject
- Security advisories and licenses of all crates, with cargo-deny
  (`brew install cargo-deny`). `deny.toml` lists the allowed licenses. It also
  lists the advisories that do not affect Plays, with the reasons.
- The number of crates with more than one version, which
  `cargo deny check bans` lists

`script/check --ci` runs on Linux for each push to `main` and each pull request
(`push.yml`). For a release, it also runs on macOS and ARM.

Requirements:

- The engine tests need the tool `ffmpeg` with libx264, libx265, libsvtav1,
  libvpx, libopus and libmp3lame. [docs/stream.md](docs/stream.md) lists the
  formats that they play.
- `script/coverage` needs cargo-llvm-cov
  (`cargo install --locked cargo-llvm-cov`) and
  `rustup component add llvm-tools-preview`. A failed test does not stop the
  report.
- GPU tests can use lavapipe (`mesa-vulkan-drivers`). If your driver cannot
  import DMA-BUFs (Venus), set `VK_DRIVER_FILES` to the file of lavapipe.
- Wayland tests use the compositor from `WAYLAND_DISPLAY`, for example headless
  Sway with two outputs.

If the computer does not have what a test needs, the test says so and passes.
`script/check` lists these tests. To make them fail, set `PLAYS_REQUIRE` to
`all`, or to some of these values, with commas between them: `assets`,
`encoder`, `fonts`, `gpu`, `fallback`, `wayland`, `x11`, `bus`, `shell`,
`unprivileged`, `network`, `multicast`, `keychain`, `energy`. The default of
`script/check` on macOS is `encoder,gpu,fallback,fonts,unprivileged,energy`.
With a folder `ignore/`, `assets` is also in the default. CI requires what each
runner has.

If `PLAYS_NO_GPU_DECODING` is set, tests do not decode on the GPU.
`script/check --ci` sets it.

Rules for tests:

- Wait for a state, not for a time. `crates/test-timers` counts the sleeps,
  `.elapsed()` calls, timeouts and deadlines in each test file. It fails if a
  number is different from its list `allowed`.
- A fake device changes its behavior and reports the change in one step
  (`change_and_tell`). If a test needs an order between two threads, it holds
  one of them. If not, it accepts both orders.
- Keep the state of a thread under the lock of its data, with `crates/threads`.
  `crates/test-flags` counts the atomics next to a lock in files that start
  threads. It fails if a number is different from its list `allowed`. An atomic
  with the name `stop` or `stopping` is fine, and also a counter that only goes
  up.
- Describe one state with one enum, not with several booleans.
  `crates/test-flags` counts the booleans under each lock, and fails if a
  number is different from its list `booleans`.
- Give the state of a library crate to its caller. `crates/test-flags` counts
  the locks and the statics with changing state in each file of the library
  crates. It fails if a number is different from its lists `locks` and
  `statics`.

Repeated and random tests:

- `script/stress` runs the tests 5 times, or as often as you ask, while
  stress-ng loads the computer. It lists each test that failed, with the number
  of runs. Options after the number go to Cargo: `script/stress 20 -p airplay`.
  The Stress workflow does this each week on Linux.
- Property tests and fuzz tests use 100 cases. Set `HEGEL_TEST_CASES` for
  another number. `HEGEL_DEFAULT_PROFILE=fuzz cargo test --workspace fuzz` uses
  a million new cases, as the Fuzz workflow does each week.

### Where they live

The tests of a code file are in `tests/<file>.rs` next to it. Declare them at
the end of the file:

```rust
#[cfg(test)]
#[path = "tests/tracks.rs"]
mod tests;
```

| File | Declared as | Contents |
| --- | --- | --- |
| `tests/<file>.rs` | `mod tests` | Unit tests. For a `mod.rs`, use `tests/mod.rs`, and for the root of a crate, `tests/<crate>.rs` |
| `tests/<file>+macos.rs`, `+linux.rs` | in `tests/<file>.rs`, with a `cfg` | Tests for one OS |
| `tests/<file>_properties.rs` | `mod properties` | Property tests with Hegel |
| `tests/<file>_fuzz.rs` | `mod fuzz` | Fuzz tests with Hegel |
| `tests/<file>_hardware.rs` | `mod hardware` | Tests that need a GPU, a hardware encoder or Wayland |
| `tests/<file>_samples.rs` | `mod samples` | Tests that need files in `ignore/` |
| `tests/<file>_hooks.rs` | `mod hooks` | Hooks with which tests delay, stop, count or break something, and helpers for tests. Hooks do nothing outside of tests |

- Window tests are in `src/player_window/tests/`, with one file per feature.
- Hegel stores failures in `.hegel/`, which is not in the repository. To keep a
  failure, add a unit test or `#[hegel::explicit_test_case]`.

### Window tests

- Window tests use `#[gpui::test]`, which runs on the test platform of gpui. It
  has no screen, simulates input, and has a clock that only the test moves.
- `app::set_up_for_tests` starts the app with default settings and without
  sound.
- Files decode on real threads. Move the clock in steps (`play_until`), and
  wait for the state that the test needs (`wait_until`), without a deadline and
  without a sleep. If the state never comes, the test does not end. The test
  runner shows its name after 60 seconds, and CI stops the run after 60
  minutes.
- `ui::testing` clicks, types, and finds elements by debug selector.
  `crate::testing` exports it again. Its function `set_up` starts only the UI,
  for the tests of `crates/ui`.
- `api::intercept` and `api::record` record the commands.
- Run a command with `TestAppContext::update(cx, |cx| api::run(..))`. Do not
  use `VisualTestContext::update`, because it borrows the window.

### Fixtures

- `tests/fixtures` is in the repository. To change it, use
  `script/make-fixtures`, which needs `ffmpeg` with `libx264`.
- `media::testing` creates the other media with `ffmpeg` (`made`), and serves
  it over HTTP (`http`). After a change of its recipe, it creates a file again.

Subtitle files of other projects go into `ignore/subtitles`, which is not in
the repository. Tests skip the files that are missing:

- FFmpeg's samples (`fate-suite.ffmpeg.org/sub`)
- `libass/sub1.ass`: `compare/test/sub1.ass` from libass
- `libpgs-js/test.sup`: `tests/files/test.sup` from libpgs-js
- `wpt/line_0.vtt`, `wpt/embedded_style_selectors.vtt`:
  `webvtt/rendering/cues-with-video/processing-model/support/` from
  web-platform-tests

Files of 360° video go into `ignore/360`:

- `ffmpeg/spherical.mov`, `ffmpeg/spherical.mkv`: `mov/spherical.mov` and
  `mkv/spherical.mkv` from `fate-suite.ffmpeg.org`
- `videojs-vr/eagle-360.mp4`, `videojs-vr/video_180.mp4`: `samples/` from
  videojs-vr

### Smoke runs

A smoke run starts the real app and controls it:

```bash
script/smoke                    # every scenario
script/smoke close subtitles    # only these
```

- The script builds the app with the feature `smoke` in `target/smoke`. This
  app uses the default settings, and never saves them.
- `target/smoke/plays --smoke list` lists the scenarios.
- Each run checks the layout of the window, the video, the sound at the device,
  and the log for errors. Do not cover the window during a run.
- On Linux without a display, the script starts Xvfb, openbox and PulseAudio.
  The Tests workflow does this.

### Benchmarks

```bash
cargo bench -p subtitles --features gpui
cargo bench -p hdr --features testing
cargo bench -p stream-server --features testing
cargo bench -p gpui --bench menus          # macOS, vendor/gpui a workspace member
script/kernel-code                         # the machine code of the pixel loops, aarch64 macOS
script/screen-bench                        # seeking and playing, measured in the window, macOS
script/smoke --timed                       # smoke runs that fail under 15 fps or if the main thread is blocked
cargo test --bin plays bench_ -- --ignored --nocapture --test-threads=1      # the decoder pool, macOS
cargo test --bin plays scenario_ -- --ignored --nocapture --test-threads=1   # blocks that share the decoders of a file, macOS
cargo test -p stream-server bench_reencoding -- --ignored --nocapture        # re-encoding for a cast
```

- The benchmarks use divan. They are in `crates/*/benches/`, and those of the
  gpui fork are in `vendor/gpui/benches/`.
- The file `BENCHMARKS.md` of each crate contains the results. If your change
  affects them, run the benchmarks before and after it, and write down the new
  numbers.
- `script/screen-bench` plays the clips in `ignore/bench/`, which
  `crates/test-screen-bench/BENCHMARKS.md` lists. The app that runs the script
  needs the permissions Accessibility and Screen Recording.
- The ignored tests are in a folder `bench/` next to the code that they need.
  `crates/test-timers` does not read these folders.

## Conventions

- A commit message has a subject of at most 72 characters, an empty line, and
  the text.
- For names, see [ARCHITECTURE.md](ARCHITECTURE.md#naming).
- `cargo clippy --workspace --all-targets --all-features` must print nothing.
  The lints are in the root `Cargo.toml`. For example, a function has at most
  100 lines, and every unsafe block has a `// SAFETY:` comment.
- Tests and smoke runs never use the real settings or positions, because they
  have no folder of the app (`files::Folder`). If a test needs a folder, it
  creates its own (`Folder::for_test`, `files::test_folder`), which is removed
  at the end of the test.
- Break the code that a new test covers, and make sure that the test fails.
- Calculate the expected values of color math without the code of Plays.
- After you change a command or an event, run
  `cargo run -- actions --markdown > docs/commands.md`,
  `cargo run -- actions --keyboard docs` and
  `cargo run -- completions lua > lua/plays.lua`.
- After you change the formats in `crates/file-types`, run `script/file-types`,
  which needs a Fira font.
- After you update FFmpeg, dav1d, gpui or Lua, run `script/attributions`.
- The symbols in `AppIcon.icon` are filled shapes, not strokes, because some
  versions of macOS cut off strokes.
- The Linux icon `resources/linux/icons/hicolor/scalable/apps/plays.svg` is a
  copy of `assets/AppIcon.icon`, drawn by hand. Change both together. The
  gradient of each color (`IconColor::gradient`) is the fill from
  `resources/macos/icon-colors.tsv`, as macOS draws it.
- The Linux icon of PlayCast in `crates/playcast/resources/linux/icons` is a
  copy of `crates/playcast/assets/AppIcon.icon` in blue, also drawn by hand.
- Each example script in `lua/` starts with a comment that contains its name
  and its purpose.
- After you change a component or the theme, look at the Component Gallery in
  the Developer menu of a debug build.
