<p align="center">
  <img src="docs/images/icon.png" width="128" height="128" alt="Plays">
</p>

# Plays

Plays is a video and audio player for macOS and Linux. It plays many files
at once, side by side, each in its own block. Plays uses
[gpui](https://github.com/zed-industries/zed/tree/main/crates/gpui), the
GPU-accelerated UI framework of Zed.

- [Features](#features)
- [Getting Plays](#getting-plays)
- [Good to know](#good-to-know)
- [Command line](#command-line)
- [Limitations](#limitations)
- [Working on Plays](#working-on-plays)
- [Sponsoring](#sponsoring)

## Features

<p align="center">
  <img src="docs/images/windows.webp" width="1000" height="286" alt="Two Plays windows: one playing The General (1926), the other playing six videos at once">
</p>

### Playback

- It plays files and folders side by side in a grid,
  or one after another as a playlist
- Playlist files (`.m3u`, `.m3u8`, `.pls`), on disk or over HTTP
- A playlist window (⇧P): you can play any file in it, pick several
  files to drag into order or remove, add files, add or paste streams'
  URLs, and save the playlist as an `.m3u8`
- Gapless: sound files in a playlist play with no gap between them
- Streams: HTTP(S), HLS, DASH, RTMP and RTSP. You can pause a live stream
  and seek back in it
- An HLS stream, live or not, plays in the versions its network keeps up
  with, picked as dash.js picks them, within the resolution limit
- HLS playlists with `EXT-X-DEFINE` variables, over the network or saved
  on disk
- Speed from 0.25× to 4×, with no change to the pitch of the sound
- The keys 1 to 9 seek to 10% to 90% of the file
- Frame-accurate scrubbing and frame stepping
- Hardware decoding: VideoToolbox on macOS, and VA-API, NVDEC or VDPAU on
  Linux
- Chapters, and Skip Intro, Skip Credits and Next Episode
- Binge Mode
- Files resume where you left them, with their tracks, picture adjustments
  and delays. Files in a playlist also resume, or start from their
  beginning
- Music Mode for audio files: cover art over a blur of its colors, title,
  artist, album and quality
- Controls for every block in a window, or in every window, at once
- [Lua scripts](docs/lua.md)

### Windows and blocks

- Pop a block out into its own window, or drag it out of its window to a
  new window where you drop it
- Drag a block to any side of another block, or onto it to swap the two, in
  the same window or in another window
- Move between blocks and windows with the keyboard: ⌘1 to ⌘9 go to
  the blocks of a window, and ⌥⌘1 to ⌥⌘9 to the windows
- Name blocks and windows
- Windows that take the size of their videos, and open again at the place
  where they closed
- Float on top, always or only during playback
- Controls that fade during playback. You can hide each panel
- Video only (`H`): no panel and no window buttons
- Frosted, glass, glow, tint or plain overlays
- Picture in Picture (macOS 26 and later)

### Picture

- HDR10, HDR10+, HLG and Dolby Vision: brighter than SDR white on macOS,
  and tone mapped on other systems
- Auto tone mapping: HDR10+ and Dolby Vision use their own curves for each
  scene, and Dolby Vision uses its trims too. Dolby Vision's colors are
  squeezed into the screen's gamut from its mastering display's. Other HDR
  video uses BT.2390. Or pick one of the curves of Plays for each block,
  with B and Shift+B: BT.2390, Dolby static or Reinhard
- Rotate, flip, aspect ratio and crop. Bars cut crops Dolby Vision to the
  picture of each shot, without the black bars that its level 5 gives
- Gamma for SDR and for HDR
- Fit or fill
- Upscaling: smooth, sharp, or nearest neighbor for pixel art, set for each
  block
- Deinterlacing (a frame for each field) and deblocking (light or strong) on
  the GPU, set for each block, also in re-encoded casts
- Video with alpha (for example, ProRes 4444) over a checkerboard, a color,
  or what is behind the window
- ProRes RAW developed with the settings of its camera, as HDR

### Tracks and subtitles

- Text subtitles (SRT, ASS, WebVTT, MP4 timed text, TTML, SAMI, MicroDVD,
  SubViewer, MPL2 and more), with the style and position that their files
  give
- Bitmap subtitles (PGS, VobSub, DVB), and a choice to show forced
  subtitles only
- Closed captions (CEA-608 and CEA-708)
- Subtitle files beside the video, also in legacy encodings
- Subtitle and sound files that you add from anywhere, kept with the video
- Preferred audio and subtitle languages
- Audio and subtitle delay, kept for the next file
- Subtitles synced to the speech in the sound, also subtitles timed for
  another frame rate

### Screens and sound

- Full screen on any screen. You can black out the other screens
- An output device for the app, and for each block
- The sound of a window follows it to a screen with speakers, as you set for
  each screen
- AirPlay speakers as outputs
- If you pick Bluetooth headphones, Plays connects them (macOS)

### Casting

- Chromecast, Google TV, Nest, DLNA, Apple TV and TVs with AirPlay
- Another Plays on the network, sent each file as it is. Plays shows what
  the other Plays decodes on its GPU, ProRes by each kind, the HDR it
  shows, its screen and its speakers, and says what it plays in software
- Other Plays cast to this one once you turn it on in Settings → Plays on
  Plays. What each Plays casts plays in a window of its own, named after
  it, a block for each of its blocks. The first cast from each Plays asks
  for the PIN that this one shows
- Plays sends files as they are, repackaged or re-encoded, as the device
  needs
- HDR10, HLG and Dolby Vision to devices that show them, fitted to SDR for
  other devices
- Over HLS, lighter versions of the video for the device to pick from.
  Plays makes a version only when the device plays it, and the one it
  moved from a little longer, should it come back
- Casts keep subtitles, delays and picture adjustments
- The sound of a video to a speaker, while its picture plays on this
  computer

### And

- Screenshots at full resolution, with HDR as 16-bit PNG and alpha kept in
  PNG
- A console with format, streams, decoder, dropped frames and A/V offset.
  It can also open in a window beside the video. There you can change
  tracks, fit, aspect ratio, crop and delays
- Command palette (`⇧⌘P`) and Go to (`⌘P`), and shortcuts
  that you can change: [docs/keyboard.md](docs/keyboard.md)
- The `plays` command line
- Settings in a JSON file that you can export, import and reset
- A Settings window that you can use with the keyboard only
- Plays as the default player
- The app icon in one of ten colors
- Updates itself

## Getting Plays

Each [release](https://github.com/velocityzen/Plays/releases/latest)
includes FFmpeg.

### macOS

Plays is for Apple silicon. Install it with [Homebrew](https://brew.sh):

```bash
brew install --cask velocityzen/tap/plays
```

Plays updates itself, so `brew upgrade` skips it unless you add `--greedy`.

Or download `Plays-VERSION-macos-aarch64.dmg` from
[Releases](https://github.com/velocityzen/Plays/releases/latest). It is
signed and notarized. Open it. Then drag Plays to Applications.

### Linux

Download `Plays-VERSION-linux-x86_64.tar.gz`, or `linux-aarch64`, from
[Releases](https://github.com/velocityzen/Plays/releases/latest). It is for
Ubuntu 24.04 and newer distributions:

```bash
tar -xzf Plays-*-linux-x86_64.tar.gz
Plays-*-linux-x86_64/install
```

`install` puts `plays` in `~/.local/bin`, with its desktop file and icons.
`--uninstall` removes them. Plays needs a Vulkan driver, OpenSSL, libva and
libvdpau. For hardware decoding, it also needs the VA-API driver for your
GPU, or the NVIDIA driver.

### Nix

On Linux, these commands give only `plays`, without the desktop file and
icons:

```bash
nix run github:velocityzen/Plays -- video.mp4
nix profile install github:velocityzen/Plays
```

### From source

See [CONTRIBUTING.md](CONTRIBUTING.md#building).

## Good to know

- Subtitle files beside `Movie.mkv` become its tracks: `Movie.srt`,
  `Movie.en.srt`, `Movie.English.forced.ass`. They can also be in a `Subs`
  or `Subtitles` folder.
- For cover art, Plays uses the art in the sound file. If there is none, it
  uses `cover.jpg` or `cover.png` beside the file, or `folder.jpg` or
  `folder.png`.
- Settings are in `~/Library/Application Support/plays/settings.json` on
  macOS and in `~/.config/plays/settings.json` on Linux.
- Only one Plays runs at a time. `plays FILE…` gives the files to the
  running Plays.
- To send a log of a cast that fails, quit Plays and start it from a
  terminal. On Linux, use `plays` instead of the path. The log goes to
  `plays.log`.

  ```bash
  RUST_LOG=plays=info,plays::cast=debug,airplay=debug,stream_server=debug /Applications/Plays.app/Contents/MacOS/plays 2> plays.log
  ```
- To use an AirPlay TV or projector as a screen, connect it from Control
  Center → Screen Mirroring. Then pick it in Output Device.
- Plays updates itself only where it owns its install. It does not update a
  build in `target/` or a copy that a Linux package manager installed.

## Command line

The command line is off until you turn it on in Settings → Command Line.
Then any program of yours can run the commands of Plays. On macOS, Plays →
Install Command Line Tool puts `plays` in `/usr/local/bin`.

```bash
plays ls                                        # windows, each with its blocks
plays open ~/Movies/film.mkv                    # in the window in front
plays info ~/Movies/film.mkv                    # its streams, colours, HDR, chapters
plays screenshot ~/Movies/film.mkv --at 1:30    # that frame saved here, without Plays
plays do block.playback.seek time=90            # any command, by its id
plays -b 2 do block.audio.set_volume volume=40  # on the second block
plays do seek.lua time=90                       # a Lua script
plays wait block.playback.ended -b 1            # until the first block ends
plays events --json                             # every change, a JSON line each
plays settings set autoplay false
plays actions flip                              # commands with flip in id or title
```

- `-w` names a window and `-b` names a block, by id, label or number.
  Without them, a command goes to the window in front and to the block that
  your key presses go to.
- Exit codes:
  - 0: done
  - 1: failed
  - 2: bad command line
  - 3: nothing has that name
  - 4: no running Plays to ask
  - 5: command line control is off
  - 6: no answer in time
- [docs/commands.md](docs/commands.md): every command and event
- [docs/keyboard.md](docs/keyboard.md): every key
- [docs/lua.md](docs/lua.md): Lua scripts
- [lua/](lua): examples

Completions:

```bash
plays completions bash > ~/.local/share/bash-completion/completions/plays
plays completions zsh > ~/.zfunc/_plays  # with fpath=(~/.zfunc $fpath) before compinit
plays completions fish > ~/.config/fish/completions/plays.fish
plays completions lua > plays.lua        # for Lua scripts, beside them
```

```nu
mkdir ($nu.user-autoload-dirs | first); plays completions nushell | save -f ($nu.user-autoload-dirs | first | path join plays.nu)
```

## Limitations

These are things that Plays does not do yet but that are possible. For what
platforms, devices and protocols do not allow, see
[docs/failures.md](docs/failures.md). For the parts of each casting
protocol that Plays supports, see [docs/airplay.md](docs/airplay.md),
[docs/googlecast.md](docs/googlecast.md) and [docs/dlna.md](docs/dlna.md).

- On Linux, Plays tone maps HDR to SDR. It does not send HDR to an HDR
  screen there yet.
- On Linux, Plays copies frames decoded on the GPU back from the GPU to draw
  them. If you play many large videos, lower Settings → Video → Resolution
  limit.
- On Linux, a window sent to a TV keeps its sound.
- Casting re-encodes video only with a hardware encoder.
- A cast that Plays re-encodes as HDR10 carries a mastering display and
  MaxCLL only from Dolby Vision, and only on Linux. On macOS, FFmpeg's
  VideoToolbox encoder writes none.
- When Plays casts SubRip, SAMI and CEA-608 subtitles as text, they lose
  their exact positions. They keep only the third of the picture and the
  side that they are on.
- When Plays repackages Dolby Vision, it keeps the Dolby Vision signaling
  only in HLS of fragmented MP4. Otherwise, Plays sends it as HDR10 or HLG.
- Plays cannot play through several AirPlay speakers as a group.
- Plays knows a Chromecast by the certificate that it shows the first time.
  It does not check that certificate against Google's.
- Another Plays gets a stream's URL as it is, with any user name and
  password in it, over the connection that pairing encrypts.

### Casting hardware checklist

Tests use pretend devices. Each mark shows a check with a real device (✅),
no check yet (⬜), or a case that does not apply on that system (—):

| Device                                                          | macOS | Linux |
| --------------------------------------------------------------- | ----- | ----- |
| Bluetooth headphones                                            | ✅    | ⬜    |
| AirPlay 2 speaker                                               | ✅    | ⬜    |
| AirPlay 1 speaker, such as an AirPort Express                   | ⬜    | ⬜    |
| Apple TV 4K                                                     | ✅    | ⬜    |
| Apple TV 3                                                      | ✅    | ⬜    |
| TV of another make with AirPlay                                 | ✅    | ⬜    |
| Streaming box of another make with AirPlay, such as a Roku      | ✅    | ⬜    |
| Chromecast                                                      | ⬜    | ⬜    |
| Google TV                                                       | ⬜    | ⬜    |
| Nest speaker or display                                         | ⬜    | ⬜    |
| DLNA speaker                                                    | ✅    | ⬜    |
| DLNA TV                                                         | ✅    | ⬜    |
| Another Plays, cast to and casting here                         | ⬜    | ⬜    |
| A TV's speakers, for a window sent to it                        | ⬜    | —     |
| A Studio Display's speakers, for a window sent or dragged to it | ✅    | —     |
| A monitor's HDMI output with no speakers, set to Never          | ✅    | —     |

## Working on Plays

- [ARCHITECTURE.md](ARCHITECTURE.md): diagrams of its parts and of
  playback, its folders, and how things are named.
- [CONTRIBUTING.md](CONTRIBUTING.md): building it on macOS and Linux,
  tests, smoke runs and conventions.

## Sponsoring

If Plays is useful to you, you can
[sponsor its development on GitHub](https://github.com/sponsors/velocityzen).
