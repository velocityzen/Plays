<p align="center">
  <img src="docs/images/icon.png" width="128" height="128" alt="Plays">
</p>

# Plays

A video and audio player for macOS and Linux that plays many files at once,
side by side, each in a block of its own. Built with
[gpui](https://github.com/zed-industries/zed/tree/main/crates/gpui), Zed's
GPU-accelerated UI framework.

- [Features](#features)
- [Getting Plays](#getting-plays)
- [Good to know](#good-to-know)
- [Command line](#command-line)
- [Limitations](#limitations)
- [Working on Plays](#working-on-plays)
- [Sponsoring](#sponsoring)

## Features

<p align="center">
  <img src="docs/images/windows.webp" width="1000" height="286" alt="Two Plays windows: one playing The General (1926), the other six videos at once">
</p>

### Playback

- It plays files and folders, side by side in a grid, or one after
  another as a playlist
- Playlist files (`.m3u`, `.m3u8`, `.pls`), on disk or over HTTP
- A playlist window (⇧P) to play any file in it, drag them into
  order, add and take them out, and save it as an `.m3u8`
- Gapless: sound files in a playlist run straight into each other
- Streams: HTTP(S), HLS, DASH, RTMP, RTSP; live ones paused and sought
  back
- Speed from 0.25× to 4×, the sound at its own pitch
- Frame-accurate scrubbing and frame stepping
- Hardware decoding: VideoToolbox on macOS; VA-API, NVDEC or VDPAU on Linux
- Chapters, and Skip Intro, Skip Credits and Next Episode
- Binge Mode
- Files resume where they were left, with their tracks, picture
  adjustments and delays; in a playlist too, or from their beginning
- Music Mode for audio files: cover art, title, artist, album and quality
- Every block in a window, or in every window, controlled at once
- [Lua scripts](docs/lua.md)

### Windows and blocks

- Pop a block out to a window of its own, or drag it out of its window to one there
- Drag a block beside another, on any side, or onto it to swap them, in its window or another
- Go between blocks and windows from the keyboard
- Name blocks and windows
- Windows sized to their videos, reopening where they closed
- Float on top, always or while playing
- Controls that fade while playing; each panel can be hidden
- Video only (`H`): no panel, nor the window's own buttons
- Frosted, glass, glow, tint or plain overlays
- Picture in Picture (macOS 26 and later)

### Picture

- HDR10, HDR10+, HLG and Dolby Vision: brighter than SDR white on macOS,
  tone mapped elsewhere
- Auto tone mapping: HDR10+ and Dolby Vision by their own curves for each
  scene, Dolby Vision's trims too, else BT.2390; or Plays' BT.2390, Dolby
  static or Reinhard curves, each block its own, picked with B and Shift+B
- Rotate, flip, aspect ratio and crop
- Gamma for SDR and for HDR
- Fit or fill
- Upscaling smooth, sharp or nearest neighbor, for pixel art, each block
  its own
- Deinterlacing, a frame each field, and deblocking, light or strong, on
  the GPU, each block its own, in casts re-encoded too
- Video with alpha (ProRes 4444, say) over a checkerboard, a color, or
  what's behind the window
- ProRes RAW developed as its camera set it, as HDR

### Tracks and subtitles

- Text subtitles (SRT, ASS, WebVTT, MP4 timed text, TTML, SAMI, MicroDVD,
  SubViewer, MPL2 and more), styled and placed as their files say
- Bitmap subtitles (PGS, VobSub, DVB), and forced subtitles only
- Closed captions (CEA-608 and CEA-708)
- Subtitle files beside the video, in legacy encodings too
- Subtitle and sound files added from anywhere, kept with the video
- Preferred audio and subtitle languages
- Audio and subtitle delay, carried on to the next file
- Subtitles synced to the speech in the sound, also those timed for
  another frame rate

### Screens and sound

- Full screen on any screen, the others blacked out if you like
- An output device for the app, and for each block
- A window's sound follows it to a screen with speakers, as set for each
  screen
- AirPlay speakers as outputs
- Bluetooth headphones connected when picked (macOS)

### Casting

- Chromecast, Google TV and Nest; DLNA; Apple TV, and TVs with AirPlay
- Files go as they are, repackaged or re-encoded, as the device needs
- HDR10, HLG and Dolby Vision to devices that show them, fitted to SDR
  for those that don't
- Subtitles, delays and picture adjustments go along
- A video's sound to a speaker while its picture plays here

### And

- Screenshots at full resolution, HDR as 16-bit PNG, alpha kept in PNG
- A console: format, streams, decoder, dropped frames, A/V offset; in a
  window beside the video too, where tracks, fit, aspect ratio, crop and
  delays change
- Command palette (`⇧⌘P`) and Go to (`⌘P`), and shortcuts you can change:
  [docs/keyboard.md](docs/keyboard.md)
- The `plays` command line
- Settings in a JSON file you can export, import and reset, and the
  Settings window by keyboard alone
- Plays as the default player
- Its icon in one of ten colors
- Updates itself

## Getting Plays

Download the latest release from
[Releases](https://github.com/velocityzen/Plays/releases/latest), with
FFmpeg built in.

### macOS

`Plays-VERSION-macos-aarch64.dmg`, for Apple silicon, signed and
notarized: open it and drag Plays to Applications.

### Linux

`Plays-VERSION-linux-x86_64.tar.gz`, or `linux-aarch64`, for Ubuntu 24.04
and newer distributions:

```bash
tar -xzf Plays-*-linux-x86_64.tar.gz
Plays-*-linux-x86_64/install
```

`install` puts `plays` in `~/.local/bin`, with its desktop file and icons;
`--uninstall` takes them out. Plays needs a Vulkan driver, OpenSSL, libva
and libvdpau, and for hardware decoding your GPU's VA-API driver or
NVIDIA's.

### Nix

On Linux, `plays` alone, without the desktop file and icons:

```bash
nix run github:velocityzen/Plays -- video.mp4
nix profile install github:velocityzen/Plays
```

### From source

See [CONTRIBUTING.md](CONTRIBUTING.md#building).

## Good to know

- **Subtitle files** beside `Movie.mkv` are its tracks: `Movie.srt`,
  `Movie.en.srt`, `Movie.English.forced.ass`, also in a `Subs` or
  `Subtitles` folder.
- **Cover art**: a sound file's own, else `cover.jpg` or `cover.png`
  beside it, or `folder.jpg` or `folder.png`.
- **Settings** are in `~/Library/Application Support/plays/settings.json`
  on macOS and `~/.config/plays/settings.json` on Linux.
- **One Plays at a time**: `plays FILE…` hands files to the one running.
- **An AirPlay TV or projector as a screen**: connect it from Control
  Center → Screen Mirroring, then pick it in Output Device.
- **Updates**: only where Plays is its own, not a build in `target/` or
  one a package manager installed.

## Command line

Off until Settings → Command Line turns it on; then any program of yours
can run Plays' commands. On macOS, Plays → Install Command Line Tool puts
`plays` in `/usr/local/bin`.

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

- `-w` names a window and `-b` a block, by id, label or number; without
  them, the window in front and the block keys go to.
- Exit codes: 0 done, 1 failed, 2 bad command line, 3 nothing by that
  name, 4 no Plays to ask, 5 command line control off, 6 no answer in
  time.
- [docs/commands.md](docs/commands.md): every command and event;
  [docs/keyboard.md](docs/keyboard.md): every key; [docs/lua.md](docs/lua.md):
  Lua scripts; [lua/](lua): examples.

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

What Plays could do and doesn't yet. What platforms, devices and protocols
don't allow is in [docs/failures.md](docs/failures.md); what of AirPlay
Plays does, in [docs/airplay.md](docs/airplay.md).

- On Linux, HDR is tone mapped to SDR: Plays doesn't send HDR to an HDR
  screen there yet.
- Dolby Vision's tone mapping leaves out its tone detail, and level 8's
  mid-contrast, clip and color vector trims.
- On Linux, frames decoded on the GPU are copied back to be drawn: lower
  Settings → Video → Resolution limit for many large videos.
- On Linux, a window sent to a TV keeps its sound.
- Casting re-encodes video only with a hardware encoder.
- Cast as text, SubRip, SAMI and CEA-608 subtitles lose their exact
  places, keeping only the third of the picture and the side they're on.
- Repackaged, Dolby Vision keeps its own signalling only in HLS of
  fragmented MP4; else it goes as HDR10 or HLG.
- AirPlay speakers with a password, and several speakers as a group,
  can't be played through.
- A Chromecast's certificate isn't checked against Google's.

### Casting hardware checklist

Tested with pretend devices; checked with real ones (✅), not yet (⬜), or
not on that system (—):

| Device                                                          | macOS | Linux |
| --------------------------------------------------------------- | ----- | ----- |
| Bluetooth headphones                                            | ✅    | ⬜    |
| AirPlay 2 speaker                                               | ✅    | ⬜    |
| AirPlay 1 speaker, such as an AirPort Express                   | ⬜    | ⬜    |
| Apple TV                                                        | ✅    | ⬜    |
| TV of another make with AirPlay                                 | ✅    | ⬜    |
| Chromecast                                                      | ⬜    | ⬜    |
| Google TV                                                       | ⬜    | ⬜    |
| Nest speaker or display                                         | ⬜    | ⬜    |
| DLNA speaker                                                    | ✅    | ⬜    |
| DLNA TV                                                         | ✅    | ⬜    |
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
