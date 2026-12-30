# How Plays works

Plays is written in Rust. Its UI is
[gpui](https://github.com/zed-industries/zed/tree/main/crates/gpui), from a
patched copy in `vendor/gpui`. FFmpeg decodes the media. It is built from
source and linked statically. [README.md](README.md) lists the features, and
[CONTRIBUTING.md](CONTRIBUTING.md) tells you how to build and test Plays.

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

Every action runs an API command by name, from a key, a menu, a button or the
command line. A block owns a `Player` for its open file or stream. When a block
casts, its link thread controls the device through the crate of the protocol.
The stream server sends the file to the device. When another Plays casts to
this one, `peers` accepts the connection, and `src/receiving` plays each cast
in its own window.

Threads:

- UI: gpui's main thread, which runs the app, its windows and the API
- Per player: demux and decode, and a recorder for a live stream that is not
  HLS (`crates/media/src/decoder`)
- Per audio output: one that opens its devices, and the callback that mixes
- Per casting block: its link (`src/cast`). The protocol crates have their own
  threads
- Stream server, while it serves a device: one listener for each local address,
  one per HTTP connection, one per segment job
- Socket: one listener, two per client (`src/api/socket`)
- Receiving, while it is on: one listener, one per connected sender
  (`crates/peers`)
- Private files: written in the background, on gpui's executor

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

Audio is the master. The picture follows the clock, and the clock follows the
sound that you hear. Without sound, the clock follows the real time.

## Folders

Plays is a Cargo workspace, with its crates in `crates/`.

| Path | Contents |
| --- | --- |
| `src/` | The app |
| `crates/` | The crates of the app, which you can build and test separately |
| `vendor/` | Patched gpui, blade-graphics, xattr and block, each with a `PLAYS.md` that lists the changes |
| `script/` | Scripts for FFmpeg, the app, installation, checks, smoke runs, fixtures and releases |
| `tests/fixtures/` | Small media files for the tests |
| `resources/` | Credits, the update feed, macOS and Linux app files, file icons |
| `assets/` | The app icon and UI icons |
| `docs/` | References: commands, Lua, streams, updates, failures, AirPlay, Google Cast, DLNA |
| `lua/` | Example Lua scripts, and their definitions for editors |
| `nix/` | A NixOS machine for builds and tests |
| `.github/workflows/` | Tests, Release and Sign macOS. Weekly: the update feed, advisories, fuzz tests and tests under load |
| `build/`, `ignore/` | The built FFmpeg, and test files of other projects. Not in the repository |

`crates/`:

| Crate | Purpose |
| --- | --- |
| `chromecast`, `dlna`, `airplay` | Find and control Google Cast, UPnP and AirPlay devices. With the feature `receiver`, each one is also a receiver |
| `roon` | Finds Roon Servers, and plays on their outputs |
| `network` | Shared by the protocol crates: connections, HTTP and RTSP, events, lists of devices, ids and mDNS, all with limits |
| `pairing` | HomeKit pairing with a PIN, for both sides, and the encrypted channel |
| `peers` | Finds other copies of Plays, pairs with them, and casts in both directions |
| `playcast` | PlayCast, a streaming device emulator for development. Plays does not depend on it |
| `abr` | Selects the version of an adaptive stream, and stops slow downloads, with the rules of dash.js |
| `hls` | Reads HLS playlists for Plays and PlayCast, and aligns each reload with the previous one |
| `stream-server` | Serves media to devices over HTTP, and to another Plays over HTTPS: unchanged, repackaged or re-encoded |
| `subtitles` | Reads and times subtitles. With the feature `gpui`, it also draws them |
| `hdr` | PQ, HLG, tone mapping and Dolby Vision reshaping, on the CPU and as shader code for Metal and WGSL |
| `enhancement` | Decodes the enhancement layer of Dolby Vision profile 7, and combines it with the base layer |
| `filters` | Deinterlaces, deblocks and debands video on the GPU |
| `effects` | Sound effects in real time: night mode, dialogue boost, the same loudness for every file, the equalizer, the pauses to skip, and the volume above 100% with a limiter |
| `decoders` | Decoders for the app and the stream server: video, on the GPU if possible, with a thread, a frame queue and a pool, and subtitles |
| `ffmpeg-safe` | Memory-safe access to FFmpeg data that `ffmpeg-next` does not read safely, or does not read |
| `ffmpeg-link` | Links the static FFmpeg |
| `file-types` | The formats that Plays opens |
| `quick-look` | The Quick Look extensions in `Plays.app`: Finder previews with them. The app switches those for sounds on and off, to follow the default player. It uses `media` and the video layers of `gpui`, with AppKit controls |
| `spotlight` | The Spotlight importer in `Plays.app`: Finder's Get Info shows the details of a file with it. It uses `finder-details` |
| `finder-details` | What Get Info shows about a file, for the importer, and for the app, which writes it into the files that macOS reads itself. It uses `media` |
| `updater` | Updates the app, and creates the update files of a release |
| `threads` | Threads with shared state, which report their end as their last action |
| `keychain` | Stores secrets in the macOS keychain or the Secret Service |
| `completions` | Shell completion scripts |
| `test-skipped` | Skips tests that need something this computer does not have |
| `test-timers` | Counts the timers in test files, so that nobody adds one |
| `test-flags` | Counts the atomics next to a lock, the booleans under one lock, and the locks and changing statics of the library crates, so that nobody adds one |
| `test-hooks` | Hooks that work only in tests: events, counts, gates that stop work, and test folders |
| `media` | The playback engine: decoder threads (`decoder/`), the audio mixer and its outputs, clocks, framing, speeds, and media for tests |
| `ui` | Generic components, the theme, fonts, the text field, Markdown, the window frame, the component gallery, and helpers for window tests |
| `test-screen-bench` | Measures a player by the content of its window, on macOS |

`src/`:

| Path | Contents |
| --- | --- |
| `main.rs`, and the files beside it | Start of the app, settings, progress, recent items, shortcuts, ids, times, private files, icons, and shared test hooks |
| `api/` | All commands (`commands/`) and events (`events/`) by name, and the socket (`socket/`) |
| `cli/` | The command line `plays`, which is a client of the socket, and Lua (`lua/`) |
| `scripting/` | AppleScript and Shortcuts, on macOS. The actions of Shortcuts are in Swift (`intents/`) |
| `app/` | Startup, menus, keymap, About, the default player, updates, smoke runs |
| `audio/` | The audio engine and its outputs: devices, AirPlay speakers, Bluetooth |
| `equalizer/` | The equalizer of a block, and the presets with their files |
| `player_window/` | A player window: its blocks, toolbar, grid, size, position and sound |
| `block/` | A block: what it plays and how it looks |
| `cast/` | Casts blocks to TVs, speakers and other copies of Plays |
| `receiving/` | Receives casts from other copies of Plays: the mDNS advertisement, pairing with a PIN, and a window for each cast |
| `palette/` | The command palette and Go to… |
| `settings/` | The settings and their file |
| `settings_window/` | The Settings window |
| `screens/` | Screens. `blackout/` covers the other screens in black |
| `pip/` | Picture in Picture, on macOS |
| `telemetry/` | The telemetry window, which shows the state of the app in debug builds |
| `testing/` | Helpers for tests |

## Naming

- Each feature has a folder. The type with the logic is in `<thing>.rs`
  (`Block`, `PlayerWindow`, `Palette`) and draws nothing. The view is in
  `<thing>_view.rs` (`BlockView`, `PlayerWindowView`, `PaletteView`). Each part
  of a view has its own `<part>_view.rs`.
- `src/audio` does not use the type of a window. It uses the trait
  `audio::Windows`, which the app sets. The test
  `src/audio/tests/windowless.rs` enforces this.
- `src/tests/modules.rs` lists the modules of `src` that use each other in a
  circle. Do not add a module to this list.
- Code for one OS is in `<file>+macos.rs` or `<file>+linux.rs` next to the
  shared file (`mod+linux.rs` for a `mod.rs`). Declare it with `#[path]` and a
  `cfg`. If each OS has one, the name is `mod os`. If not, it is `mod macos` or
  `mod linux`. If an OS has several backends, each file has the name of its
  backend (`x11.rs`, `wayland.rs`, `vulkan.rs`).
- The tests of a file are in `tests/<file>.rs` next to it
  ([CONTRIBUTING.md](CONTRIBUTING.md#where-they-live)).
- Benchmarks that need private code of a crate are in `bench/` next to it
  ([CONTRIBUTING.md](CONTRIBUTING.md#benchmarks)).
- Commands are in `src/api/commands/`, with one file per namespace. The scopes
  of a group share a file (`playback.rs`: `block.playback`, `window.playback`,
  `app.playback`).
- The id of a command starts with its target: `block.`, `window.` or `app.`.
  Commands for devices, screens and the command line start with `cast.`,
  `output.`, `screen.` or `cli.` for every target (`cast.to` casts a block).
- If a command has more than one target, the titles are X, X in Window and X in
  Every Window, and the arguments are the same. The test
  `src/api/tests/scopes.rs` enforces this. The registry creates the `window.`
  and `app.` commands from the `block.` command.
- A feature that you can turn on and off has `<feature>.toggle`, `.on` and
  `.off`, and the events `.on` and `.off`. Events have the same name format as
  commands (`block.playback.ended`).
- Commands, events and their help contain only the terms window and block.
- The name of a crate for tests starts with `test-` (`test-hooks`,
  `test-skipped`, `test-timers`, `test-flags`, `test-screen-bench`).
- No crate depends on the app. The protocol crates use neither gpui nor FFmpeg.
  `subtitles` uses gpui only with its feature `gpui`. `stream-server` draws
  text into video through `subtitles::typeset`, and the app gives it the
  typesetter of gpui.
- Changes of Plays in `vendor/` have the mark "Plays" in the code. The
  `PLAYS.md` of the crate lists them.
