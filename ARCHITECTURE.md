# How Plays works

Plays is written in Rust. Its UI is
[gpui](https://github.com/zed-industries/zed/tree/main/crates/gpui), from a
patched copy in `vendor/gpui`; media is decoded with FFmpeg, built from
source and linked statically. [README.md](README.md) says what it does,
[CONTRIBUTING.md](CONTRIBUTING.md) how to build and test it.

- [Overview](#overview)
- [Playback](#playback)
- [Folders](#folders)
- [Naming](#naming)

## Overview

```mermaid
flowchart TB
    subgraph uithread ["UI thread, on gpui"]
        app["App<br/>src/app"]
        api["API<br/>src/api: every command, by name"]
        settings["Settings window<br/>src/settings_window"]
        subgraph windows ["Windows"]
            player_window["PlayerWindow<br/>src/player_window"]
            blocks["Blocks<br/>src/block"]
            palette["Command palette<br/>src/palette"]
        end
        pip["Picture in Picture<br/>src/pip, macOS"]
        screens["Screens<br/>src/screens"]
        ui["Generic components<br/>crates/ui"]
    end

    subgraph media ["Media engine (crates/media)"]
        player["Player<br/>one per block"]
        threads["Demux and decode threads<br/>two per file or stream"]
        clock["Clock<br/>one per player"]
    end

    subgraph audio ["Audio"]
        engine["AudioEngine<br/>src/audio"]
        mixers["Mixers<br/>one per output"]
        outputs["Outputs<br/>a cpal stream, AirPlay, or silent"]
    end

    subgraph cast ["Casting (src/cast)"]
        casting["Casting<br/>protocols and the devices found"]
        link["Link<br/>a thread per casting block"]
    end

    receiving["Receiving<br/>src/receiving: casts from other Plays"]
    crates["Protocol crates<br/>crates/chromecast, dlna, airplay, roon, peers"]
    server["Stream server<br/>crates/stream-server"]
    ffmpeg[("FFmpeg, static<br/>build/ffmpeg-9.1")]
    speakers(["Output devices"])
    devices(["TVs, speakers and other Plays"])

    app --> player_window
    app --> settings
    app -->|"actions"| api
    api --> player_window
    api --> blocks
    player_window --> blocks
    player_window --> palette
    palette -->|"runs"| api
    player_window --> screens
    windows --> ui
    settings --> ui
    blocks --> player
    blocks --> pip
    player --> threads
    threads --> ffmpeg
    threads -->|"sound"| mixers
    mixers -->|"time being heard"| clock
    clock --> player
    engine --> outputs
    mixers --> outputs
    outputs --> speakers
    blocks --> link
    casting --> link
    link --> crates
    link --> server
    crates -->|"play this URL"| devices
    devices -->|"HTTP"| server
    server --> ffmpeg
    devices -->|"cast here"| crates
    crates --> receiving
    receiving -->|"a window for each cast"| player_window
```

Every action, from a key, a menu, a button or the command line, runs an
API command by name. Each open file or stream is a `Player`, owned by its
block. A casting block's link thread drives the device through its
protocol's crate, and the stream server serves the device the file.
Another Plays casting here is heard by `peers` and played by receiving,
each cast in a window of its own.

Threads:

- UI: gpui's main thread, which runs the app, its windows and the API
- Per player: demux and decode, and a recorder for a live stream but HLS
  (`crates/media/src/decoder`)
- Per audio output: one opening its devices, and its callback mixing
- Per casting block: its link (`src/cast`); the protocol crates have their
  own
- Stream server, while it serves a device: one listening per address
  devices reach it at, one per HTTP connection, one per segment job
- The socket: one listening, two per client (`src/api/socket`)
- Receiving, while it is on: one listening, one per sender connected
  (`crates/peers`)
- Files: written in the background, on gpui's executor

## Playback

```mermaid
flowchart TB
    source["File or URL"] --> demux

    subgraph demuxthread ["Demux thread"]
        demux["Read packets ahead, and seek"]
    end

    subgraph decodethread ["Decode thread"]
        vdec["Decode video<br/>on the CPU or the GPU"]
        adec["Decode audio,<br/>resampled for the mixer"]
        sdec["Decode subtitles<br/>into cues"]
    end

    demux -->|"video packets"| vdec
    demux -->|"audio packets"| adec
    demux -->|"subtitle packets"| sdec

    vdec --> vqueue["Video frame queue"]
    adec --> asource["Audio source<br/>the player's queue in its mixer"]
    sdec --> cues["Cues"]

    asource --> mixer["Mixer<br/>in the output's callback"] --> speakers(["Output device"])
    mixer -.->|"time being heard"| clock["Player clock"]

    subgraph render ["gpui render"]
        pick["Each display frame:<br/>the newest frame with pts ≤ clock,<br/>on macOS in a layer of its own,<br/>off the main thread"]
    end

    vqueue --> pick
    clock -.-> pick
    cues --> pick
```

Audio is the master: the picture follows the clock, the clock follows the
sound heard. With no sound, it follows wall time.

## Folders

A Cargo workspace: Plays, and its crates in `crates/`.

| Path | What it is |
| --- | --- |
| `src/` | Plays itself |
| `crates/` | Its crates, each built and tested on its own |
| `vendor/` | Patched gpui, blade-graphics, xattr and block, each with a `PLAYS.md` of what changed |
| `script/` | Building FFmpeg and the app, installing, checks, smoke runs, fixtures, releases |
| `tests/fixtures/` | Small media files the tests play |
| `resources/` | Credits, the update feed, macOS and Linux app files, file icons |
| `assets/` | The app icon and UI icons |
| `docs/` | References: commands, Lua, streams, updates, failures, AirPlay, Google Cast, DLNA |
| `lua/` | Example Lua scripts, and their definitions for editors |
| `nix/` | A NixOS machine to build and test on |
| `.github/workflows/` | Tests, Release, Sign macOS, and each week the update feed, advisories, fuzz tests and the tests under load |
| `build/`, `ignore/` | Built FFmpeg, and other projects' test files; not committed |

`crates/`:

| Crate | What it is |
| --- | --- |
| `chromecast`, `dlna`, `airplay` | Finding and driving Google Cast, UPnP and AirPlay devices; a receiver of each to cast to, with their `receiver` features |
| `roon` | Finding Roon Servers, and playing on their outputs |
| `network` | What those share: connecting, listening and bounded connections, bounded HTTP and RTSP, bounded events, the room for devices found, claimed ids, mDNS found, announced and advertised |
| `pairing` | HomeKit's pairing with a PIN, both sides, and the encrypted channel it leads to |
| `peers` | Finding other Plays, pairing with one, and casting to it or being cast to |
| `playcast` | PlayCast, a streaming device emulator to cast to while developing; Plays doesn't depend on it |
| `abr` | Which version of a stream to fetch, and when to drop a slow fetch, as dash.js decides it; its rustdoc says how |
| `hls` | HLS playlists read, as Plays and PlayCast read every one, and where each reload of one lies |
| `stream-server` | Serves media to devices over HTTP, and to another Plays over HTTPS: as is, repackaged or re-encoded |
| `subtitles` | Subtitles read and timed; drawn, with its `gpui` feature |
| `hdr` | PQ, HLG, tone mapping, Dolby Vision's reshaping, on the CPU and as a prelude for Metal and WGSL shaders |
| `enhancement` | Dolby Vision profile 7's enhancement layer, decoded and composed with its base layer, for the app and the stream server |
| `filters` | Video deinterlaced and deblocked on the GPU |
| `decoders` | What the app and the stream server decode with: video, on the GPU where it can, its thread with a frame queue, a pool of its decoders; and subtitles, read into texts |
| `ffmpeg-safe` | Sound reads of what ffmpeg-next reads unsoundly, or not at all |
| `ffmpeg-link` | Links the static FFmpeg |
| `file-types` | The formats Plays opens |
| `updater` | Updating the app, and making a release's update files |
| `threads` | Threads that work on state they share, and say that they ended as the last thing they do |
| `keychain` | Secrets kept in macOS's keychain or the Secret Service |
| `completions` | Shell completion scripts |
| `test-skipped` | Tests skipped for what a machine lacks |
| `test-timers` | The timers left in test files, counted so that none is added |
| `test-flags` | The flags that threads keep beside a lock, and the booleans side by side under one, counted so that none is added |
| `test-hooks` | What code tells tests, and nothing outside them: changes they wait for, counts, gates that hold work, test folders |
| `media` | The playback engine: decoding, the audio mixer and its outputs, clocks, framing and speeds; `decoder/`: its threads; and media made for tests |
| `ui` | Generic components, the theme, the fonts installed, the text field, Markdown, the window's frame, the debug gallery, and helpers that drive windows in tests |
| `test-screen-bench` | A player timed by what its window shows, macOS |

`src/`:

| Path | What it is |
| --- | --- |
| `main.rs`, and the files beside it | Starting; settings, progress, recents, hotkeys, windows' and blocks' ids, times, the config folder, icons, the hooks for tests every module shares |
| `api/` | Every command (`commands/`) and event (`events/`) by name, and the socket (`socket/`) |
| `cli/` | The `plays` command line, a client of the socket, and its Lua (`lua/`) |
| `app/` | Startup, menus, keymap, About, the default player, updates, smoke runs |
| `audio/` | The audio engine and its outputs: devices, AirPlay speakers, Bluetooth |
| `player_window/` | A player window: its blocks, toolbar, grid, fitting, placing, sound |
| `block/` | A block: what it plays and how it's drawn |
| `cast/` | Casting blocks to TVs, speakers and other Plays |
| `receiving/` | Letting other Plays cast here: the advert, pairing with a PIN, a window for each cast |
| `palette/` | The command palette and Go to… |
| `settings/` | Settings, and the file they are saved in |
| `settings_window/` | The Settings window |
| `screens/` | Screens; `blackout/`: covering the others |
| `pip/` | Picture in Picture, macOS |
| `telemetry/` | The telemetry window of the whole app's state, in debug builds |
| `testing/` | Helpers for tests |

## Naming

- A feature is a folder. What it does is a type that draws nothing,
  `<thing>.rs` (`Block`, `PlayerWindow`, `Palette`); what draws it is
  `<thing>_view.rs` (`BlockView`, `PlayerWindowView`, `PaletteView`), and
  each part a view draws is a `<part>_view.rs` of its own.
- `src/audio` names no window. It asks the windows through
  `audio::Windows`, which the app sets. `src/audio/tests/windowless.rs`
  checks.
- `src/tests/modules.rs` lists the modules of `src` that still use each
  other in a circle. None joins them.
- Code one OS builds is in `<file>+macos.rs` or `<file>+linux.rs` beside
  the shared file (`mod+linux.rs` for a `mod.rs`), declared with `#[path]`
  under its `cfg`, as `mod os` where each OS has one, else `mod macos` or
  `mod linux`. One of an OS's backends is named for what it uses
  (`x11.rs`, `wayland.rs`, `vulkan.rs`).
- A file's tests are in `tests/<file>.rs` beside it
  ([CONTRIBUTING.md](CONTRIBUTING.md#where-they-live)).
- Benchmarks that need a crate's own code are in `bench/` beside it
  ([CONTRIBUTING.md](CONTRIBUTING.md#benchmarks)).
- Commands are in `src/api/commands/`, a file per namespace, a group's
  scopes sharing one (`playback.rs`: `block.playback`, `window.playback`,
  `app.playback`).
- A command id starts with what it acts on: `block.`, `window.` or `app.`.
  Those of the devices and screens Plays reaches, and of the command line,
  start `cast.`, `output.`, `screen.` or `cli.` whatever they act on
  (`cast.to` casts a block).
  One under more than one is titled X, X in Window and X in Every Window,
  with the same arguments; `src/api/tests/scopes.rs` checks. The registry
  makes a block's `window.` and `app.` twins from its `block.` one.
- A feature turned on and off has `<feature>.toggle`, `.on` and `.off`,
  and the events `.on` and `.off`. Events are named as commands are
  (`block.playback.ended`).
- Commands, events and their help name only windows and blocks.
- A crate made for testing starts with `test-` (`test-hooks`,
  `test-skipped`, `test-timers`, `test-flags`, `test-screen-bench`).
- No crate knows Plays. The protocol crates use neither gpui nor FFmpeg;
  `subtitles` uses gpui only with its `gpui` feature. `stream-server`
  draws text into video through `subtitles::typeset`, and the app gives
  it gpui's typesetter.
- What Plays changes in `vendor/` is marked "Plays" in the code and listed
  in that crate's `PLAYS.md`.
