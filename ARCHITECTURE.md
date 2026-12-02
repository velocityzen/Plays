# How Plays works

Plays is written in Rust. Its UI is
[gpui](https://github.com/zed-industries/zed/tree/main/crates/gpui), from a
patched copy in `vendor/gpui`; media is decoded with FFmpeg, built from
source and linked statically. [README.md](README.md) says what it does,
[CONTRIBUTING.md](CONTRIBUTING.md) how to build and test it.

- [Overview](#overview)
- [The repository](#the-repository)
- [The media pipeline](#the-media-pipeline)
- [Pictures](#pictures)
- [Sound](#sound)
- [Subtitles](#subtitles)
- [The rest of the media engine](#the-rest-of-the-media-engine)
- [The app and its windows](#the-app-and-its-windows)
- [Threads and saved state](#threads-and-saved-state)
- [Casting](#casting)
- [The stream server](#the-stream-server)
- [The network crate](#the-network-crate)
- [The Chromecast crate](#the-chromecast-crate)
- [The DLNA crate](#the-dlna-crate)
- [The AirPlay crate](#the-airplay-crate)
- [Linking FFmpeg](#linking-ffmpeg)
- [Vendored gpui, Blade, xattr and block](#vendored-gpui-blade-xattr-and-block)

## Overview

```mermaid
flowchart TB
    subgraph uithread ["UI thread, on gpui"]
        app["App<br/>src/app: menus, keymap"]
        api["API<br/>src/api: every command, by name"]
        settings["Settings window<br/>src/settings/window"]
        subgraph windows ["Windows"]
            player_window["PlayerWindow<br/>src/player_window: toolbar,<br/>grid, fitting, placing, sound"]
            blocks["Blocks (src/block)<br/>picture, subtitles, controls, console"]
            palette["Command palette<br/>src/palette"]
        end
        pip["Picture in Picture<br/>src/pip, macOS"]
        screens["Screens<br/>src/screens, blackout"]
        ui["Components, theme, frame<br/>src/ui, naming no feature"]
    end

    subgraph media ["Media engine (src/media)"]
        player["Player<br/>one per block"]
        threads["Demux and decode threads<br/>two per file or stream"]
        clock["Clock<br/>one per player"]
    end

    subgraph audio ["Audio"]
        engine["AudioEngine<br/>src/app/audio.rs"]
        mixers["Mixers<br/>one per output"]
        outputs["Outputs<br/>a cpal stream, or silent"]
    end

    subgraph cast ["Casting (src/cast)"]
        casting["Casting<br/>protocols and the devices found"]
        link["Link<br/>a thread per casting block"]
        targets["Targets and sessions<br/>one adapter per protocol"]
    end

    crates["Protocol crates<br/>crates/chromecast, crates/dlna"]
    server["Stream server<br/>crates/stream-server"]
    ffmpeg[("FFmpeg, static<br/>build/ffmpeg-9.1")]
    speakers(["Output devices"])
    devices(["TVs and speakers"])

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
    casting --> targets
    link --> targets
    link --> server
    targets --> crates
    crates -->|"play this URL"| devices
    devices -->|"HTTP"| server
    server --> ffmpeg
```

Every action, from a key, a menu or a button, runs an API command by name.
Each feature has a folder of its own, with a type for what it does and one
for how it's drawn (`Block` and `BlockView`); `src/ui` holds only generic
components, which name no feature.
Each open file or stream is a `Player`, owned by its block: the audio
output tells its clock what is heard, and the block draws the frame the
clock has reached. A casting block's link thread drives the device through
its protocol's crate, and the stream server serves the device the file.

Threads:

- UI: gpui: the app, its windows and what they draw, `src/ui`
- Per player: `demux` and `decode` (`src/media/decoder/`), and `record` for
  a live stream but HLS
- Per audio output: one opening its devices (`src/app/audio.rs`), and one
  mixing: cpal's callback, AirPlay's, or a silent one (`src/media/output.rs`)
- Subtitle file readers, while a video opens (`src/media/external.rs`)
- A cover finder for sound files: in an MP4's tags where FFmpeg passes it
  over (`cover_tag.rs`), else beside it (`src/media/decoder/cover_file.rs`)
- Per casting block: its link (`src/cast/link.rs`); each crate has its own
- Stream server: one per HTTP connection, one per segment job

## The repository

A Cargo workspace: Plays, and its crates in `crates/`, each built and tested
on its own. Clippy lints in the root `Cargo.toml` apply to all.

| Path | What it is |
| --- | --- |
| `src/` | Plays itself |
| `crates/stream-server` | Serves media to devices over HTTP, as is, repackaged or re-encoded |
| `crates/chromecast` | Finds and drives Google Cast devices |
| `crates/dlna` | Finds and drives UPnP media renderers |
| `crates/airplay` | Finds, pairs with and sends to AirPlay receivers |
| `crates/network` | What the casting crates share: connecting, connections taken, bounded HTTP and RTSP, mDNS |
| `crates/ffmpeg-link` | Links the static FFmpeg into Plays and the stream server's tests |
| `crates/hdr` | HDR's light for Plays and the stream server: PQ, HLG, the tone curve, Dolby Vision's reshaping |
| `crates/subtitles` | Subtitles read and timed, for Plays and the stream server: cues, ASS and SSA scripts, WebVTT settings, bitmaps' images and where their canvas goes, the style; with its `gpui` feature, laid out, painted and drawn into pixels |
| `crates/ffmpeg-safe` | Sound reads of what ffmpeg-next reads unsoundly, or not at all: colors, channel layouts, tags, frame planes, subtitle text, attached fonts, side data; files opened reaching only files, streams as Plays waits on them; bitstream filters; FFmpeg's set-up |
| `crates/completions` | Shell completion scripts for a clap command line |
| `crates/skipped` | Tests that can't run for what a machine lacks: said, listed for a summary, or failed where required |
| `crates/file-types` | The formats Plays opens, and what macOS and Linux are told of them, with an icon each |
| `crates/updater` | An app updating itself: a signed feed, whole and delta update files, swapping one in; and `updater`, which makes a release |
| `vendor/blade-graphics` | blade-graphics 0.7.1, patched to import DMA-BUFs |
| `vendor/block` | block 0.1.6, patched for what a future Rust rejects |
| `vendor/gpui` | gpui 0.2.2, patched |
| `vendor/xattr` | xattr 0.2.3, patched to build on Linux |
| `script/` | FFmpeg build, macOS bundle, Linux install, credits, file types, fixtures, smoke runs, checks, gpui upgrades, release files, the update feed, trying updates, the pixel loops' code |
| `.github/workflows` | Releases, from a tag or run by hand for one OS; a weekly check that the update feed holds |
| `resources/` | Credits (`attributions.json`), the update feed (`updates.json`), macOS `Info.plist` and document types, Linux `.desktop` and app icon, file icons |
| `assets/` | App icon and UI icons |
| `tests/fixtures` | Small media files for tests |
| `lua/` | Example Lua scripts, and the definitions editors complete them with |

Inside `src/`:

| Path | What it is |
| --- | --- |
| `main.rs` | Starts the app, runs the command line, or hands files to the running Plays |
| `api/` | Every command by name, its events, and the command line's socket |
| `cli.rs`, `cli/` | The `plays` command line |
| `app/` | Startup, menus, keymap, audio outputs (AirPlay, Bluetooth), the default player, updates, staying awake, smoke runs |
| `media/` | Playback engine: decoding, mixers, clocks, subtitles, HDR |
| `player_window/` | A player window: its blocks, toolbar, grid, placing, sound |
| `block/` | A block: what it plays and how, and how it's drawn |
| `palette/` | The command palette and Go to… |
| `pip/` | Picture in Picture (macOS) |
| `screens/` | Screens, and blacking out the others |
| `ui/` | Generic: components, the theme, the text field, Markdown, the window's frame |
| `cast/` | Casting blocks to TVs and speakers |
| `settings.rs`, `settings/` | Settings, in `plays/settings.json`, and the Settings window |
| `progress.rs` | Where each file stopped, its tracks, picture and delays, 30 days, in `plays/progress.json` |
| `recents.rs` | Recent files and palette commands |
| `files.rs` | The config folder, and whole-file writes |
| `hotkeys.rs` | Command shortcuts, changeable in Settings |
| `assets.rs` | Icons compiled into the binary |

## The media pipeline

```mermaid
flowchart TB
    source["File or URL"] --> demux

    subgraph demuxthread ["Demux thread"]
        demux["Read packets ahead, and seek<br/>about 1 s for files, up to 15 s for streams"]
    end

    subgraph decodethread ["Decode thread"]
        vdec["Decode video<br/>on the CPU or the GPU"]
        conv["Convert: swscale to a BGRA image,<br/>or a VideoToolbox surface,<br/>or Y'CbCr planes"]
        adec["Decode audio"]
        resample["swresample to stereo f32<br/>at the mixer's rate"]
        sdec["Decode subtitles<br/>into cues"]
    end

    demux -->|"video packets"| vdec --> conv
    demux -->|"audio packets"| adec --> resample
    demux -->|"subtitle packets"| sdec

    conv --> vqueue["Video frame queue"]
    resample --> asource["Audio source<br/>the player's queue in its mixer"]
    sdec --> cues["Cues"]

    subgraph callback ["Output callback"]
        mixer["Mixer<br/>sums every playing source,<br/>player and master volume"]
    end

    asource --> mixer --> speakers(["Output device"])
    mixer -.->|"time being heard,<br/>moved by the audio delay"| clock["Player clock<br/>wall time, eased toward the audio"]

    subgraph render ["gpui render"]
        pick["Every display frame while playing:<br/>show the newest frame<br/>with pts ≤ clock"]
    end

    vqueue --> pick
    clock -.-> pick
    cues --> pick
```

Audio is the master: the picture follows the clock, the clock follows the
sound heard. No sound, wall time. A gap in the sound plays as silence.

- `src/media/decoder/demux.rs`: reads ahead (1 s, 15 s for streams), seeks;
  a live stream going live is opened again where it is now. A seek waiting
  interrupts a read waiting on the network
- `src/media/decoder/timeshift.rs`: a live stream but HLS, recorded by a
  thread of its own into a file as big as Settings says (2 GB by default),
  unlinked once open, the newest in place of the oldest; the demux thread
  reads it as the stream, seeking by the keyframes kept, and going live at
  the newest
- `src/media/decoder/mod.rs`: decodes only while its queues have room
- `src/media/decoder/video.rs`, `audio.rs`, `convert.rs`: decoders, pictures
- `src/media/decoder/layers.rs`: Dolby Vision profile 7's enhancement layer,
  split out of the video's track (`dovi_split`) or a track of its own, its
  packets queued with the video's; frames wait for theirs, paired by time
- `src/media/decoder/base_layer.rs`: HEVC of more than one layer goes to the
  GPU as its base layer alone, as VideoToolbox won't take MV-HEVC's second view
- `src/media/decoder/captions.rs`: CEA-608 captions in the video's packets,
  a track once one carries any, decoded from them while it's picked
- `src/media/decoder/shared.rs`: what a player and its threads share; each
  seek starts a generation, and nothing from an earlier one is handed out
- `src/media/player.rs`: the UI-side handle, ticked as its block draws; a
  live stream's time starts where it opened, and it keeps where its live
  edge is
- `src/media/clock.rs`: a per-player wall clock at the player's speed,
  eased toward the audio

## Pictures

A decoded picture reaches gpui in one of three forms
(`src/media/picture.rs`): an image, or a frame in the form the system's
GPU takes, a surface (`picture+macos.rs`) or planes (`picture+linux.rs`):

| Form | Where | How it is drawn |
| --- | --- | --- |
| BGRA image | macOS software decoding of SDR; on Linux, Dolby Vision and formats other than 8- and 10-bit 4:2:0 | gpui's texture atlas |
| Surface | macOS hardware decoding, zero-copy; HDR decoded in software, copied in | From the `CVPixelBuffer`, with gpui's surface shaders |
| Y'CbCr planes | Most Linux frames, hardware ones copied back first | Converted and tone mapped by gpui's Vulkan shader |

- On Linux, gpui can't draw DMA-BUFs, so hardware frames are copied back
- Zero-copy: four 4K H.264 files take about 20% of a core, 100% copied back
- `src/media/hwaccel.rs`: one hardware device per API; software fallback;
  FFmpeg's own AV1 decoder over libdav1d where the GPU decodes AV1
- `src/media/videotoolbox.rs` (macOS): `VTPixelTransferSession` converts
  and scales each frame on the GPU; HDR to 10-bit BT.2020, software HDR
  copied into a 10-bit buffer first; HDR already so, at its size, not copied
- `src/media/yuv.rs` (Linux): planes and their matrix;
  `PLAYS_GPU_CONVERSION=0` converts on the CPU instead
- `crates/hdr`: PQ, HLG and the tone curve; reference white as SDR white,
  the video's peak (MaxCLL, mastering display), or its scene's (HDR10+,
  Dolby Vision's level 1), at the headroom; PQ and HLG
  by table; Dolby Vision's IPT reshaped by each frame's RPU; the constants
  checked against the shaders; a row fitted to an SDR screen on the CPU
  (`ToneMapper`), or to an SDR TV, or reshaped into HDR10 (`TvMapper`),
  eight pixels at a time; its times: `crates/hdr/BENCHMARKS.md`
- `src/media/hdr.rs`: HDR fitted to an SDR screen on the CPU, its rows
  shared out among the cores
- `src/media/dovi.rs`: Dolby Vision profiles 5 and 20, IPT however tagged,
  reshaped on the CPU
- `src/media/enhancement.rs`: profile 7's two layers composed into HDR10 on
  the CPU (ETSI GS CCM 001), at the master's peak
- `src/media/picture.rs`: the forms, and the gamma every player shares
- `src/media/orientation.rs`: the eight turns and mirrors
- `src/block/graveyard.rs`: replaced frames, kept a few display frames
  in case the GPU still reads them, then released (`Window::drop_image`)
- HDR tone mapping: on macOS, gpui's shader under the EDR headroom; on
  Linux, the GPU, or the CPU for Dolby Vision

## Sound

```mermaid
flowchart LR
    subgraph appblocks ["Blocks without a device of their own"]
        p1["Players"]
    end
    subgraph ownblocks ["Blocks that picked a device"]
        p2["Players"]
    end
    p1 --> m1["The app's mixer"] --> o1["The app's output<br/>the device picked in Settings → Audio,<br/>or the system's default"]
    p2 --> m2["That device's mixer,<br/>shared by every block that picks it"] --> o2["That device's output"]
```

- `src/media/audio.rs`: a mixer per output; sums players and tells each
  clock what is heard, moved by the audio delay. It runs on the real-time
  thread, so it neither allocates nor waits.
- `src/media/tempo.rs`: a player faster or slower at the same pitch
  (WSOLA), in the mixer, made with all the memory it needs
- `src/media/output.rs`: where a mixer's sound goes: a cpal stream, an
  AirPlay speaker, or nowhere; not `Send`, so each stays on its thread
- `src/app/audio.rs`: the `AudioEngine`: the app's output, and one per
  device a block picks, each with a thread opening devices through
  `Devices` (`Local` via cpal, Bluetooth, AirPlay), so the UI never waits.
  A device gone means silence or the system default until it's back.
- `src/app/speakers.rs`: AirPlay speakers as outputs (`airplay:` ids),
  sharing `Pairings` with casting; `OpenError::NeedsPin`; one a block is
  cast to is held (`Held`), not played through until the cast ends
- `src/app/bluetooth.rs` (macOS): paired devices, connected when picked
- `src/player_window/sound.rs`: a block's own output device, if it picks
  one; a window sent to a TV plays its other blocks through its speakers,
  and one dragged from a screen's speakers to another screen through
  that one's, or never or always, as Settings say for each screen
  (`screen_speakers`)
- `src/block/cast.rs`, `cast_view.rs`: casting a block, and its menu:
  where its picture and its sound play

## Subtitles

- `src/media/subtitles.rs`: FFmpeg's decoding into the crate's cues: text
  as ASS lines or plain, SubRip's and SAMI's as their packets have them,
  WebVTT's settings beside it, bitmaps as palette indices placed in
  fractions of the picture; packets FFmpeg can't decode, and MP4 timed
  text's, read by the crate
- `crates/subtitles`: cues, karaoke sung and lines that move, fade or
  change worked out as they play (`cue.rs`); a folder for each format:
  `ass/` (a script's header, its events' fields, their override tags, a
  line read once into what its tags do and worked out at a moment from
  it), `webvtt/` (a file read whole, a cue's settings, cues written, in
  MP4 and Matroska), `srt/` (SubRip's and SAMI's markup as ASS, cues
  written), `sami/` (a SYNC's paragraphs of a
  class, a header's classes), `text/`, `bitmap/` (a VobSub index's header,
  a VOB's IFO), `captions/` (CEA-608 in a video's packets, put in the
  order its pictures show), `ttml/` (a TTML file read whole: its XML,
  times, styles and regions; in MP4), `mov_text/` (MP4 timed text's
  sample entry, and its samples a moment at a time), `demuxed.rs` (what
  FFmpeg demuxes but can't decode, or not all of, by its codec, tag and
  header), `moov.rs` (an MP4 file's text tracks, as its `moov` describes
  them), `sfnt.rs` (a font file's faces, named for the track that brings
  them), `css.rs`, `mp4.rs`, `utf16.rs` (CSS's colours and families, MP4
  boxes, UTF-16, shared by formats); what each format does and what's
  left:
  `crates/subtitles/FEATURES.md`; its allocations and times:
  `crates/subtitles/BENCHMARKS.md`
- `src/media/external.rs`: subtitle files beside a video, each stream a
  track, its packets decoded in its order, a SAMI file's classes each
  one, a TTML or WebVTT file's cues read whole;
  encoding by `chardetng`, converted by FFmpeg's iconv
- `crates/subtitles/src/render/` (`gpui`): text laid out in the settings'
  style (`layout.rs`) or as its script has it (`styled.rs`), painted over
  a block's picture and the Settings preview, or with no window into a
  picture's size for gpui's renderer to draw off screen into screenshots,
  Picture in Picture and casts on macOS (`paint.rs`), and drawn into
  pixels for casts on Linux,
  clipped through a target that takes only what's in, an ASS line's
  outline and shadow each drawn apart as one shape, blurred by gpui's
  kernels (`raster.rs`); the picture's framing is Plays'
  (`src/block/framing.rs`)

## The rest of the media engine

- `src/media/source.rs`: files, URLs, and folders listed in the background
  (`media_in`); entries picked by name, then told apart by the listing,
  only links looked at again (`is_file`, `is_folder`)
- `src/media/playlist_file.rs`: what `.m3u` and `.pls` files list, on disk
  or over HTTP; an HLS playlist is a stream
- `src/media/details.rs`: the console's format and stream details
- `src/media/probe.rs`: all a file or stream holds, unplayed, for `plays info`
- `crates/ffmpeg-safe`: colors read as numbers, as ffmpeg-next's enums
  have gaps a file can hit, a frame's channel layout copied out of it, as
  one in an uncommon order points into the frame, tags read as text in
  whatever encoding they're in, a frame's planes sliced to its
  pictures, none stored bottom up, a subtitle's text checked for UTF-8,
  a track's that isn't read in the encoding it looks to be in
  (`SubtitleText`), or that its file was found in, a whole file's by its
  byte order mark, a WebVTT cue's
  settings, a SubRip cue's coordinates,
  side data read as FFmpeg's structs (`sys`) once checked as big as one
  (`coded`, `frame`, `rpu`): HDR10's, the display matrix, Dolby Vision's
  configuration and RPU, a file opened reaching only files
  (`input_file`), never what a playlist in it names on the network, a
  stream opened as Plays waits on one (`input_stream`), FFmpeg set up
  once, its network too (`init`), and what both read alike: a codec as
  FFmpeg's table describes it (`Described`), a frame rate, a language,
  pixels' shape, NAL units, extradata, a codec's tag, subtitles (WebVTT
  in MP4 too, which FFmpeg reads as data), a Matroska block's addition,
  a subtitle decoder falling back
  from its encoding, giving text as it is where it's told none; a
  bitstream filter rewriting packets, one it can't left as it was
  (`BitstreamFilter`); `clippy.toml` bans the calls that don't
- `src/media/tracks.rs`: tracks, their menu names, and languages
- `src/media/picking.rs`: which tracks play (`Wanted`): those picked
  before (`Picked`), else preferred languages, else FFmpeg's best
- `src/media/chapters.rs`: chapters, and which are an intro or credits
- `src/media/still.rs`: a frame decoded again at full size for a screenshot,
  or a live stream's picture as it shows

## The app and its windows

```mermaid
flowchart TB
    subgraph globals ["App globals: src/app/mod.rs"]
        direction TB
        settings["Settings, Progress,<br/>Recents"]
        engine["AudioEngine<br/>the app's output,<br/>one more per device picked"]
        casting["Casting<br/>protocols, devices found,<br/>the stream server"]
        order["Opened, History<br/>⌘1–9, ⌘'"]
    end

    subgraph windows ["Windows"]
        direction TB
        subgraph player_window ["PlayerWindow × N, a window, a PlayerWindowView drawing it: src/player_window"]
            direction TB
            wstate["blocks, active, maximized,<br/>sheets, place, screen_sound"]
            subgraph block ["Block × N, one per file, a BlockView drawing it: src/block"]
                direction TB
                bstate["layout, sound, picked tracks,<br/>playlist, label"]
                playback["Playback"] --> player["Player<br/>src/media/player.rs"]
                playback --> cast["Cast<br/>while casting"]
                pip["PipSession<br/>a window of its own, macOS"]
            end
        end
        settingswin["Settings window<br/>one, while open"]
        about["About window<br/>one, while open"]
    end

    globals ~~~ windows
```

```mermaid
flowchart TB
    subgraph ui ["UI thread"]
        block["Block"] --> playback["Playback<br/>here, or on a device"]
        playback --> player["Player<br/>playing, buffering, ended, volume"]
        playback --> cast["Cast<br/>while casting"]
    end

    subgraph shared ["Shared, an Arc per player: src/media/decoder/shared.rs"]
        clock["Clock"]
        frames["Video frames"]
        cues["Cues"]
        source["AudioSource"]
    end

    subgraph decoding ["Two threads per player"]
        demux["Demux<br/>reads ahead, seeks"] --> decode["Decode<br/>pictures, sound, cues"]
    end

    file["File or URL"] --> demux
    player -->|"commands"| decode
    decode --> frames
    decode --> cues
    decode --> source
    frames --> player
    cues --> player
    clock --> player
    source -->|"sound"| mixer["Mixer<br/>in an output's callback"]
    mixer -.->|"time being heard"| clock
    mixer --> speakers(["Output device"])
    cast --> link["Link thread<br/>drives the device"]
```

- `src/api/`: every command, by name, which every action runs
- `src/api/commands/`: a file per namespace, or per group at each scope
  (`playback.rs`: `block.playback`, `window.playback`, `app.playback`),
  each a list of `Spec`s: id (`block.playback.loop.toggle`), arguments,
  keys, state, the events it `tells`; a window's and every window's
  commands for blocks get their `Players` (`src/player_window/all.rs`)
- `src/api/registry.rs`, `args.rs`, `target.rs`: find the command, check
  its arguments, find the window and block named, else the one in front
- `api::run` runs an `Invocation`, answering JSON or an `Error`; keys and
  menu items send one gpui action, `api::Run`; `api::can_run` enables them;
  over the socket, `api::run_answered`, later if the command set an
  `api::answer_later`, as `app.open` does till its blocks are made
- `src/api/events.rs`, `events/`: change events, found by `events::look`
  diffing a `Seen` after each command; `kinds.rs` registers each kind;
  `cues.rs`: a block reaching a time or a frame, watched as it ticks
- `src/api/socket.rs`, `socket/`: the socket, only this user's (bound in
  a folder of its own, then linked into place; another user's clients shut
  out), taken as Plays starts; JSON a line; requests run on the UI thread;
  a second Plays hands files over, all else refused while Settings has the
  command line off
- `src/cli.rs`, `src/cli/`: the command line, a client of that socket;
  `reference.rs` writes `docs/commands.md`, by function; `info.rs` prints
  `src/media/probe.rs`'s probe of a file, without Plays; `lua.rs` runs
  `plays do`'s Lua scripts ([docs/lua.md](docs/lua.md),
  [docs/lua-events.md](docs/lua-events.md)); `lua/definitions.rs` writes
  their LuaLS definitions, `lua/plays.lua`; `lua/check.rs`, `plays do
  --check`, reads them with full_moon and checks what they ask of Plays
- `src/app/mod.rs`, `keymap.rs`, `menus.rs`: startup, keys and menu bar
- `src/app/windows.rs`, `history.rs`: window numbers and `FocusHistory`
- `src/app/awake.rs`: keeps the screen awake while video plays
- `src/app/default_player/`: the app each format opens in, and Plays made
  it: LaunchServices and NSWorkspace on macOS (`mac.rs`), `xdg-mime` on
  Linux (`xdg.rs`); `System` stands in for them in tests
- `src/app/updates/`: checking daily, downloading in the background and
  swapping in on restart or quit, from the feed `resources/updates.json`
  names (`feed.rs`); moving Plays to Applications from where it was
  downloaded (`moving.rs`); `Source` stands in for it in tests
- `src/app/about/`: what About says of the app, its version, build day
  and copyright (`about.rs`), and the About window (`about_view.rs`)
- `src/app/smoke.rs`: scripted runs of the real app (see
  [CONTRIBUTING.md](CONTRIBUTING.md#smoke-runs))
- `src/hotkeys.rs`: every command's keys, bound in the context their
  `Reach` gives; none in `Recording`
- `src/settings.rs`, `src/settings/fields.rs`: settings as JSON, each value
  read on its own; `settings::fields` lists every setting by key
- `src/settings/window/`: the Settings window, `SettingsView`, and a
  `_view.rs` per pane, controls set through `app.settings.set`; what a
  pane decides apart (`languages`, `default_player`, `file`)
- `src/files.rs`: the config folder; files written beside, then renamed over;
  `write_soon` writes each file's latest off the UI thread, and what's
  still waiting as the app quits
- `src/recents.rs`, `src/progress.rs`: recent files; each file's place,
  tracks, picture adjustments and delays; both saved with `write_soon`
- `src/player_window/`: a window, a file per part: opening, blocks, focus,
  fitting, placing, full screen, sound
- `src/player_window/player_window.rs`: `PlayerWindow`, what a window holds, drawing
  nothing: the API, the menus and the palette reach a window through it,
  by its `PlayerWindowHandle`
- `src/player_window/player_window_view.rs`: `PlayerWindowView`, the window's root,
  which draws its `PlayerWindow`; each part it draws is in a `_view.rs` of
  its own: toolbar, grid (a `BlockView` per block), the empty window, the
  mouse, and the Open URL form and sheet (`open_url_view.rs`)
- `src/block/`: a block, a file per part; `playback.rs` holds its
  `Player` and the device it casts to, and every command goes through it
- `src/block/block.rs`: `Block`, what a block plays and how, drawing
  nothing: the API, the menus and the palette reach a block through it
- `src/block/block_view.rs`: `BlockView`, which draws a `Block` in its
  window, and `BlockLayout`, where the window says it is; each part it
  draws is in a `_view.rs` of its own: header, controls, tracks menu,
  notes, console, cast menu, Skip's button, content, dragging
- `src/block/failed.rs`: a block whose drawing panics says why and stops
- `src/block/framing.rs`, `screenshot.rs`: how a block shows its picture,
  turned, reshaped and cropped, and saving it
- `src/block/sound.rs`: a sound file's title, artist, album and quality
- `src/block/skip.rs`: Skip, decided from plain values: Skip Intro,
  Skip Credits or Next Episode, counting down to the next file over a
  video's last seconds, and whether a file plays on once it ends
- `src/block/skip_view.rs`: Skip's button, its countdown ring, and
  what pressing them does
- `src/block/visualizer.rs`: what's drawn behind a sound file, a gpui
  shader
- `src/pip/` (macOS): frames to an `AVSampleBufferDisplayLayer` that
  `AVPictureInPictureController` shows, framed as the block frames them,
  then Dolby Vision reshaped to HDR10, gamma bent and subtitles laid over
  in one Metal pass (`compose.rs`); `src/block/pip.rs` pumps a block's
  frames to it on a timer of its own
- `src/screens/`: the screens a window can go to, heard as the system
  says they change, and where new ones open; `blackout/` covers the
  others while one is full screen
- `src/palette/`: command palette and Go to…; what it lists, finds and
  asks for is plain (`Palette`, `commands`, `places`, `asking`), reading
  the app through `Lookup`; `PaletteView` draws it and sends what's picked
- `src/ui/frame.rs`: a window's frame where the app draws its decorations
  (GNOME): the margin that resizes it, its rounded corners and shadow, its
  buttons, the same in every window, and the title bar that moves it
- `src/ui/components/`, `theme.rs`: `RenderOnce` components, a form's
  cards and rows among them, the name sheet, and the theme, which is told
  how the app looks (`Look`) rather than reading Settings
- `src/ui/`: names no feature; `tests/generic.rs` checks
- `src/ui/gallery.rs`: debug-only Component Gallery
- `src/ui/markdown.rs`: Markdown drawn, for release notes

## Threads and saved state

```mermaid
flowchart LR
    subgraph ui ["UI thread: the gpui main loop"]
        direction LR
        windows["Player windows"]
        blocks["Blocks, Playback"]
        players["Players"]
        globals["Settings, Progress, Recents,<br/>AudioEngine, Casting"]
    end

    subgraph between ["Shared: Arc, locks, atomics"]
        direction LR
        shared["Shared<br/>UI, demux, decode"]
        source["AudioSource<br/>decode, output callback, UI"]
        mixer["Mixer<br/>UI, device thread,<br/>output callback"]
        linkstate["Link state<br/>UI, link thread"]
        queue["Write queue<br/>UI, background writer"]
    end

    subgraph own ["Threads of their own"]
        direction LR
        decoding["Demux, decode<br/>two per player"]
        output["Device thread, output callback<br/>two per output"]
        link["Link<br/>one per cast"]
        server["Stream server<br/>one per connection, per job"]
        writer["Background writer<br/>gpui's executor"]
        pairing["Pairing<br/>while pairing with AirPlay"]
    end

    subgraph disk ["Saved in the config folder"]
        direction LR
        progress["progress.json<br/>each file's place, tracks,<br/>picture and delays<br/>by the background writer"]
        recents["recent-files.json,<br/>recent-commands.json<br/>by the background writer"]
        settings["settings.json<br/>on the UI thread"]
        places["window.json,<br/>settings-window.json<br/>on the UI thread"]
        airplay["airplay.json<br/>pairings, owner-only<br/>by the pairing thread"]
    end

    ui ~~~ between ~~~ own ~~~ disk
```

```mermaid
flowchart LR
    subgraph saving ["Saving, while files play"]
        direction TB
        block["Block<br/>path, position, picked tracks,<br/>picture, delays"]
        progress["Progress, a global<br/>a spot per path, kept 30 days"]
        queue["Write queue<br/>each file's latest bytes"]
        writer["Background writer<br/>beside, then renamed over;<br/>at quit, on the UI thread"]
        block -->|"every 10 s, on close,<br/>on another file, at quit"| progress
        progress -->|"all spots,<br/>once one changed"| queue
        queue --> writer
    end

    subgraph restoring ["The next launch"]
        direction TB
        load["Progress::load<br/>drops spots over 30 days old"]
        opens["A block opens the file<br/>progress::kept, progress::recall"]
        player["Player<br/>opens with those tracks, seeks there,<br/>turned, cropped, delayed as it was"]
        load --> opens --> player
    end

    saving --> file[("progress.json")] --> restoring
```

- Only `Shared`, `AudioSource`, the mixers, a link's state and the write
  queue cross threads; the rest is the UI thread's, in gpui entities and
  globals
- `src/progress.rs`: files opened from disk only, while Settings → Playback
  → Resume files is on; one barely begun or nearly over starts again, as
  it was set to play. Which windows and blocks were open isn't kept

## Casting

```mermaid
flowchart LR
    block["Block<br/>src/block/playback.rs"] -->|"play, pause, seek,<br/>volume, tracks"| link["Link<br/>a thread of its own"]
    link -->|"what the device does"| block
    casting["Casting<br/>asks the targets every second"] --> target["Target<br/>each protocol Settings have on"]
    target -->|"finds"| device(["TV or speaker"])
    link -->|"connect"| target
    target -->|"Session"| session["Session<br/>src/cast/chromecast.rs, dlna.rs, airplay.rs"]
    link -->|"load, play, pause, seek,<br/>volume, subtitles, status"| session
    session --> crate["Protocol crate<br/>crates/chromecast, crates/dlna, crates/airplay"]
    crate -->|"play this URL"| device
    link -->|"serve this file, these tracks,<br/>for this device's profile"| server["Stream server<br/>crates/stream-server"]
    server -->|"URL"| link
    device -->|"HTTP: the file, segments,<br/>subtitles"| server
```

```mermaid
sequenceDiagram
    participant T as Block
    participant L as Link thread
    participant S as Stream server
    participant D as TV or speaker
    T->>L: cast, from here, with these tracks
    L->>D: connect (Target → Session)
    L->>S: serve the file for the device's profile
    S-->>L: URL
    L->>D: load the URL at the block's position
    D->>S: GET (byte ranges, segments, subtitles)
    loop twice a second, ten times while the picture follows the sound
        L->>D: status?
        D-->>L: position, playing, paused, ended
        L-->>T: what the device is doing
    end
    T->>L: play, pause, seek, volume, tracks
    L->>D: the same, the last of seeks in a row and of each setting only
    T->>L: play here (link dropped)
    L->>D: stop
    L->>S: let the file go
```

- `src/cast/target.rs`: a protocol is a `Target`, which finds devices and
  connects to one for a `Session`; `NeedsPin` and `pair` for pairing
- `src/cast/mod.rs`: `Casting`, a global: a target per protocol Settings
  have on; starts the stream server, on every interface, for the first cast
- `src/cast/link.rs`: a block's `Link`, a thread running its session, as
  every call may wait on the network; dropped, it stops the device
- `src/cast/chromecast.rs`: subtitles as WebVTT beside the HLS
- `src/cast/dlna.rs`: the files the renderer lists, else MPEG-TS, as fewer
  TVs take HLS; HDR to one naming no codecs whose screen, as AirPlay there
  says, shows it; subtitles as SRT
- `src/cast/airplay.rs`: always HLS, subtitles in the playlist; Apple TVs
  by model, other TVs H.264, video of another shape fitted to the screen
  `/info` lists, as they stretch it; speakers are outputs, not cast to
- `src/cast/pairings.rs`: AirPlay credentials, owner-only (`AppPairings`)
- `src/cast/pairing.rs`: pairing with the PIN a device shows, on a thread
  of its own; `pairing_view.rs`, `src/player_window/pairing.rs`: the PIN
  sheet
- `src/cast/fake.rs`: a protocol for tests

## The stream server

`crates/stream-server` makes the URL a protocol's crate tells a device to
play. It knows nothing of Plays; of gpui, only the text system the app
hands it for text drawn in, and on macOS its renderer, off screen.

```mermaid
flowchart LR
    input["File or URL<br/>+ what the device plays"] --> plan{"plan:<br/>the least work that plays"}
    plan -->|"plays as is"| asis["The file by byte ranges,<br/>or the stream's own URL"]
    plan -->|"else: each track<br/>copied or re-encoded"| made["HLS segments (MPEG-TS or fragmented MP4),<br/>an MPEG-TS stream, or a stream of the<br/>sound alone (AAC or FLAC),<br/>made as they are asked for"]
    asis --> http["HTTP server<br/>a random token per cast"]
    made --> http
    http --> device(["TV or speaker"])
```

- `profile.rs`: what a device plays: containers, codecs, size, HDR
- `media.rs`: opening and reading media
- `plan.rs`: the least work that plays, each track copied or re-encoded;
  video turned and shaped as its file says, and fitted to a screen that
  stretches it
- `encode.rs`: hardware video encoders only (VideoToolbox, NVENC, VA-API);
  on macOS frames go to VideoToolbox in IOSurface pixel buffers; H.264's
  headers rewritten by `h264_metadata` to say its pixels are square
- `segments.rs`: copied video cut at its keyframes, else every six seconds;
  where the index lists too few, they're found by reading the file as it's
  served, its playlist an event playlist that grows
- `mux.rs`: fragmented MP4, MPEG-TS, ADTS or FLAC, written into memory
- `hvcc.rs`: HEVC's record given the parameter sets its samples alone carry
- `job.rs`: segments made three ahead of the device; a seek starts another
- `overlay.rs`: bitmap subtitles drawn into the video, re-encoded for them;
  a file's read as it plays
- `layer.rs`: what shows drawn into a layer of the frames, or of the
  picture fitted in them, and blended into each: on macOS on the GPU with Metal, text drawn by gpui's renderer,
  blended in place in the pixel buffer, only where something's drawn
  (`layer.metal`); on Linux on the CPU (`blend.rs`); their times:
  `crates/stream-server/BENCHMARKS.md`
- `vulkan.rs`: the layer on Linux's GPU, with Vulkan, as on macOS, blended
  into a frame's planes imported as DMA-BUFs (`layer.wgsl`); the cast
  doesn't use it yet
- `adjust.rs`: the block's crop, aspect, turns, flips and gamma, re-encoded;
  black around a fitted picture
- `hdr.rs`: HDR fitted to SDR for a device not given it, as Plays shows it,
  coded for BT.1886; Dolby Vision's IPT reshaped into HDR10 or SDR; its
  rows by `crates/hdr`'s `TvMapper`, shared out among the cores
- `subtitles.rs`: text subtitles, and the captions a video's packets carry,
  read through `crates/subtitles` as the player reads them, and written by
  it as WebVTT or SRT; or read whole, styled, for drawing in
- `text.rs`: text subtitles drawn into video re-encoded anyway, or for them
  where the device can't show them as the app does, laid out by the app's
  text system without a window
- `playlist.rs`: the master, media and subtitle playlists
- `http.rs`, `server.rs`: HTTP/1.1, a thread per connection, a token per cast

## The network crate

`crates/network`: what the Chromecast, DLNA and AirPlay crates and the
stream server share.

- `connect_first`: tries each of a device's addresses in turn
- `Accepted`: a connection a server took, shut down both ways as it's dropped
- `http`: HTTP and RTSP read in bounds; a `Deadline` times a whole message
- `mdns` (feature `mdns`): browsing; each crate's `Protocol` says what for
- `Found` (a device added, changed or gone), and `lock` for poisoned mutexes

## The Chromecast crate

`crates/chromecast` finds Google Cast devices and drives them. No Plays,
gpui or FFmpeg; it blocks, and says what happens over a channel.

- `browser.rs`, `device.rs`: mDNS for `_googlecast._tcp`
- `channel.rs`, `proto.rs`: TLS (rustls) carrying `CastMessage` protobufs
- `session.rs`: launches or joins the Default Media Receiver; status as events
- `media.rs`: LOAD and the media status
- `fake.rs` (feature `fake`): a pretend device
- `cargo run -p chromecast --example chromecast -- list` lists devices

## The DLNA crate

`crates/dlna` finds UPnP media renderers and drives them, like the
Chromecast crate.

- `ssdp.rs`, `browser.rs`: SSDP on `239.255.255.250:1900` and `[ff02::c]:1900`;
  a link-local renderer is reached in the zone it was heard in; an address
  described at most 8 times a minute, and let be 10 minutes after 3 failures
- `device.rs`, `xml.rs`: device descriptions, read into capabilities
- `http.rs`, `soap.rs`: just enough HTTP/1.1, and SOAP actions
- `media.rs`: DIDL-Lite, subtitles as Samsung's `sec:CaptionInfoEx` too
- `session.rs`: AVTransport, RenderingControl; GENA events from the renderer
  alone, else polling
- `fake.rs` (feature `fake`): a pretend renderer
- `cargo run -p dlna --example dlna -- list` lists renderers

## The AirPlay crate

`crates/airplay` finds AirPlay receivers and pairs with them: a TV is told
to play a URL, a speaker is sent live sound. Built like the other two.
Apple's protocol is unpublished, so an update can break it.

- `browser.rs`, `device.rs`: mDNS for `_airplay._tcp` and `_raop._tcp`
- `screen.rs`: a TV's largest picture and HDR, from `GET /info`
- `tlv8.rs`, `srp.rs`, `pairing.rs`: HomeKit pairing (SRP-6a, Ed25519,
  ChaCha20-Poly1305); a `403` is `Error::Refused`, a pairing the receiver
  no longer takes `Error::Forgotten`
- `channel.rs`, `message.rs`, `connection.rs`: RTSP and HTTP on one TCP
  connection, encrypted once paired
- `session.rs`: AirPlay 2's session; OPTIONS for AirPlay 1
- `video.rs`: `/play`, `/rate`, `/scrub`, `/stop`, `/playback-info`
- `audio.rs`, `rtp.rs`, `rsa.rs`: 16-bit stereo PCM at 44.1 kHz in RTP,
  sealed for AirPlay 2, plain or AES-128 for AirPlay 1
- `fake.rs` (feature `fake`): a pretend receiver
- `cargo run -p airplay --example airplay -- list` lists receivers

## Linking FFmpeg

- `script/build-ffmpeg` builds FFmpeg into `build/ffmpeg-9.1`, where
  `.cargo/config.toml` points `FFMPEG_DIR` (see
  [CONTRIBUTING.md](CONTRIBUTING.md#building)), with only the protocols
  Plays opens
- ffmpeg-sys-next makes bindings again only when `FFMPEG_DIR` changes, so
  each version gets a folder of its own
- `build.rs` and `crates/ffmpeg-link` link it statically, with what its
  pkg-config files name
- Linking is a crate of its own: a build script's link arguments reach only
  its own package, and the stream server links FFmpeg too

## Vendored gpui, Blade, xattr and block

- `vendor/gpui`: gpui 0.2.2, through `[patch.crates-io]` in `Cargo.toml`,
  for HDR, GPU video conversion on Linux, pictures turned and cropped,
  backdrops, visualizers, floating windows, screens and full screen, and
  tests
- Every change is marked "Plays" and listed in `vendor/gpui/PLAYS.md`
- `script/gpui-fork diff` shows every change from crates.io's 0.2.2;
  `script/gpui-fork upgrade <version>` merges a release in
- `vendor/blade-graphics`: blade-graphics 0.7.1, importing video's
  DMA-BUFs as images on Linux; `vendor/blade-graphics/PLAYS.md` lists what
  changed
- `vendor/xattr`: xattr 0.2.3, building on Linux; `vendor/xattr/PLAYS.md`
  says when to drop it
- `vendor/block`: block 0.1.6, without what a future Rust rejects;
  `vendor/block/PLAYS.md` says when to drop it
