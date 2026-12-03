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

## Features

<p align="center">
  <img src="docs/images/windows.webp" width="1000" height="286" alt="Two Plays windows: one playing The General (1926), the other six videos at once">
</p>

### Playback

- It plays files and folders, side by side in a grid, or one after
  another as a playlist
- Playlist files (`.m3u`, `.m3u8`, `.pls`), on disk or over HTTP
- Streams: HTTP(S), HLS, DASH, RTMP, RTSP. A live one paused at its live
  edge plays on from where it is now; a live HLS one seeks back as far as
  its server keeps, any other as far as it was recorded (2 GB by default,
  set in Settings → Playback, in the cache folder, gone as it closes), and
  End goes live again
- Play/pause, seek, loop, volume and mute in each block
- Speed from 0.25× to 4×, the sound at its own pitch
- Frame-accurate scrubbing and frame stepping
- Hardware decoding: VideoToolbox on macOS, Dolby Vision profile 20's
  MV-HEVC too; VA-API, NVDEC or VDPAU on Linux
- Chapters, and Skip Intro, Skip Credits and Next Episode where they
  mark them
- Binge Mode
- Files resume where they were left, with their tracks, picture
  adjustments and delays
- Music Mode for audio files: cover art, title, artist, album and quality
- Play, pause, seek, step, mute, and change the volume, speed, tracks,
  subtitles and picture of every block in a window, or in every window, at once
- [Lua scripts](docs/lua.md)

### Windows and blocks

- Pop a block out to a window of its own
- Drag blocks to reorder them
- Go between blocks and windows from the keyboard
- Name blocks and windows
- Windows sized to their videos, reopening where they closed
- Float on top, always or while playing
- Controls that fade while playing, and show while the window is resized;
  each panel over the video can be hidden, or all at once, in a block, a
  window or every window
- A narrow block's controls keep those wanted most, the skips together
- Frosted, glass, glow, tint or plain overlays
- Picture in Picture (macOS 12 and later)

### Picture

- HDR10, HDR10+, HLG and Dolby Vision (profiles 5 and 20, and profile 7's
  enhancement layer, too): brighter than SDR white on macOS (EDR), tone
  mapped elsewhere, by each scene's peak where HDR10+ or Dolby Vision
  gives it
- Rotate, flip, aspect ratio and crop
- Gamma for SDR and for HDR
- Fit or fill

### Tracks and subtitles

- Text subtitles (SRT, ASS, WebVTT, MP4 timed text, TTML, SAMI, MicroDVD,
  SubViewer, MPL2 and more)
- ASS and SSA in their own fonts and sizes run by run, the fonts they or
  the file bring too, colors, outlines, places and karaoke, moving,
  fading, changing, turned, slanted, stretched, blurred, drawn and clipped
  as they say
- WebVTT cues where their settings and regions put them, styled by their
  STYLE blocks; MP4 timed text in its box, scrolling through it, with its
  karaoke, highlights and blinking
- Bitmap subtitles (PGS, VobSub, DVB)
- Forced subtitles only, from PGS and VobSub: where nothing else shows, in
  the audio's language
- Subtitle files beside the video, and a video's own text tracks, in
  legacy encodings too
- Closed captions (CEA-608 and CEA-708): a track of their own, an `.scc`
  file, or carried in the video
- Preferred audio and subtitle languages
- Audio and subtitle delay
- The languages and delays picked in a file go on to the next

### Screens and sound

- Full screen on any screen, the others blacked out if you like
- macOS full screen in a Space of its own, or just over the screen
- An output device for the app, and for each block
- A window sent to a TV plays through the TV's speakers, and one dragged
  from a screen with speakers to another through the other's; or never,
  or always, as picked for each screen
- AirPlay speakers as outputs, on macOS and Linux
- Bluetooth headphones connected when picked (macOS)

### Casting

- Chromecast, Google TV and Nest; DLNA; Apple TV, and TVs with AirPlay
  built in, paired with the PIN they show
- Files go as they are, repackaged or re-encoded, as the device needs
- HDR10, HLG and Dolby Vision to devices that show them; Dolby Vision as
  it is, of a profile the device shows, in a file sent as it is or in HLS
  of fragmented MP4 (an Apple TV 4K's profiles 5 and 8), else as HDR10 or
  HLG
- HDR fitted to SDR, with Plays' own tone curve, for devices without it
- DLNA TVs that name no codecs, as a Google TV's player, get the HDR their
  screen shows, up to its largest picture, as AirPlay at their address
  lists
- Subtitles go along; text ones drawn into the video as here where it's
  re-encoded, re-encoding it for styled ones (ASS, SSA), for any to a DLNA
  TV, or always
- Delays, gamma and picture adjustments go along
- Phone video upright and anamorphic video at its shape; fitted with black
  bars to the screen of an AirPlay TV of another make than Apple's, which
  stretches whatever it's given
- A video's sound to a speaker while its picture plays here

### And

- Screenshots at full resolution, PNG or JPEG, HDR as 16-bit PNG
- A console: format, streams, decoder, dropped frames, A/V offset, buffers
- Command palette (`⇧⌘P`) and Go to (`⌘P`)
- Every shortcut is shown in the command palette, and can be changed there
  or in Settings → Hotkeys
- The `plays` command line
- [Lua scripts](docs/lua.md) that run commands and react to events, with
  `plays do`
- Settings in a JSON file you can export, import and reset
- Plays as the default player, for the formats you pick in Settings
- Updates itself from a signed feed, downloading only what changed where it can

## Getting Plays

Download the latest release from
[Releases](https://github.com/velocityzen/Plays/releases/latest), with
FFmpeg built in. Plays updates itself from then on.

### macOS

`Plays-VERSION-macos-aarch64.dmg`, for Apple silicon: open it and drag
Plays to Applications. It's signed with a Developer ID and notarized by
Apple.

Finder then offers it under **Open With**, and its Dock icon takes
dropped files. Settings → Default Player makes it the default for the
formats picked; macOS asks you to confirm each.

### Linux

`Plays-VERSION-linux-x86_64.tar.gz`, or `linux-aarch64`, built on Ubuntu
24.04 for it and newer distributions:

```bash
tar -xzf Plays-*-linux-x86_64.tar.gz
Plays-*-linux-x86_64/install
```

`install` puts `plays` in `~/.local/bin`, with its desktop file and
icons, for launchers and **Open With**, and for Settings → Default Player
to make it the default (`xdg-mime`). `--uninstall` takes them out again.

- A working Vulkan driver, OpenSSL, libva and libvdpau
- For hardware decoding, your GPU's VA-API driver (`intel-media-va-driver`
  or `mesa-va-drivers`), or NVIDIA's for NVDEC
- Sound goes through ALSA (PipeWire and PulseAudio provide it)

```bash
plays video.mp4 song.mp3 https://example.com/live.m3u8
```

One Plays runs at a time: `plays FILE…` hands files to the one running.

### From source

See [CONTRIBUTING.md](CONTRIBUTING.md#building). `script/bundle-macos`
makes `target/release/Plays.app`; on Linux, `script/install-linux` builds
Plays and installs it as a release's `install` does.

### Nix

On Linux, the flake builds Plays, with FFmpeg built in as
`script/build-ffmpeg` builds it, to run or install: `plays` alone, without
the desktop file and icons `script/install-linux` adds.

```bash
nix run github:velocityzen/Plays -- video.mp4
nix profile install github:velocityzen/Plays
```

## Good to know

- **Subtitle files** beside `Movie.mkv` are its tracks: `Movie.srt`,
  `Movie.en.srt`, `Movie.English.forced.ass` and so on, also in a `Subs`
  or `Subtitles` folder, and everything in `Subs/Movie/`. Each language
  of a SAMI file or a VobSub index, and each track of a `.mks`, is a
  track of its own. TTML (`.ttml`, `.dfxp`) too.
- **Cover art**: a sound file's own, else `cover.jpg` (or `.jpeg`, `.png`,
  `.tif`, `.tiff`) beside it.
- **Settings** are in `~/Library/Application Support/plays/settings.json`
  on macOS and `~/.config/plays/settings.json` on Linux.
- **An AirPlay TV or projector**: connect it from Control Center → Screen
  Mirroring as a separate screen, then pick it in Video → Output Device.
  To have it play the file itself, cast to it.
- **Live streams**: a screenshot is the picture as it plays, at the size
  it plays at.
- **An HLS playlist on disk** plays only segments on disk: a file FFmpeg
  opens never reaches the network.
- **Updates**: Plays updates itself only where it's its own, not run from
  where it was built (`target/`) or installed by a package manager,
  Nix, Flatpak or Snap, which update it themselves. A Mac app opened where it
  was downloaded offers to move itself to Applications, where it does.
- **Devices sharing a name** show their addresses, so a look-alike stands
  out.
- **Auracast**: macOS can't broadcast it. Use a USB Auracast transmitter,
  which is a sound output like any other. On Linux, an LE Audio adapter
  can broadcast with a recent BlueZ, PipeWire and WirePlumber set up for it
  (the `bap_bcast_source` role).

## Command line

Off until Settings → Command Line turns it on; off, Plays' socket takes
only files another Plays hands over. On, any program of yours can run its
commands, opening what Plays may. On macOS, Plays → Install Command Line
Tool puts `plays` in `/usr/local/bin`.

```bash
plays ls                                        # windows, each with its blocks
plays open ~/Movies/film.mkv                    # in the window in front
plays info ~/Movies/film.mkv                    # its streams, colours, HDR, chapters
plays -w Kitchen block ls                       # the window labeled Kitchen
plays do block.playback.seek time=90            # any command, by its id
plays do seek.lua time=90                       # a Lua script; -e CODE, - for stdin
plays do --check seek.lua                       # its mistakes, running nothing
plays -b 2 do block.audio.set_volume volume=40  # on the second block
plays do window.full_screen.on                  # each feature: .on, .off, .toggle
plays wait block.playback.ended -b 1            # until the first block ends
plays wait block.1.position@90s                 # until it plays to 1:30
plays wait block.1.position@+10s                # until it plays 10s more
plays wait block.1.position@end                 # until its last frame, each time round
plays events --json                             # every change, a JSON line each
plays settings set autoplay false
plays actions                                   # every command
plays actions flip                              # those with flip in id or title
```

- `-w` names a window and `-b` a block, by id, label or number. Without
  them, it's the window in front and the block keys go to.
- `--json` prints JSON.
- `plays info` reads files and streams itself, without Plays or its socket.
- [docs/commands.md](docs/commands.md) has every command and event;
  [docs/lua.md](docs/lua.md) and [docs/lua-events.md](docs/lua-events.md),
  Lua scripts and their handlers; [lua/](lua), example scripts, as
  [slideshow.lua](lua/slideshow.lua), and the definitions editors complete
  them with, `plays completions lua`.
- Exit codes: 0 done, 1 failed, 2 bad command line, 3 nothing by that
  name, 4 no Plays to ask, 5 command line control off, 6 no answer in
  time.

Completions for bash, zsh, fish and Nushell, and for Lua scripts in an
editor ([docs/lua.md](docs/lua.md#in-an-editor)):

```bash
plays completions bash > ~/.local/share/bash-completion/completions/plays
plays completions zsh > ~/.zfunc/_plays  # with fpath=(~/.zfunc $fpath) before compinit
plays completions fish > ~/.config/fish/completions/plays.fish
plays completions lua > plays.lua        # beside the scripts
```

```nu
mkdir ($nu.user-autoload-dirs | first); plays completions nushell | save -f ($nu.user-autoload-dirs | first | path join plays.nu)
```

## Limitations

What Plays could do and doesn't yet. What platforms, devices and protocols
don't allow is in [docs/failures.md](docs/failures.md).

- HDR goes brighter than SDR white only on macOS, and is tone mapped by
  its scenes' peaks, not by HDR10+'s own curves or Dolby Vision's trims.
- On Linux, frames decoded on the GPU are copied back to memory to be
  drawn. Lower Settings → Video → Resolution limit for many large videos.
- On Linux, a window sent to a TV keeps its sound: ALSA names a TV's HDMI
  output after the sound card, which Plays doesn't match to the screen.
- Casting re-encodes video only with a hardware encoder.
- Cast text subtitles not drawn in go only to the third of the picture
  they're placed in, but WebVTT, TTML, MP4 timed text and CEA-708 cues,
  which go in their boxes; on DLNA TVs, they show as the TV shows them,
  where no hardware encoder draws them in.
- Repackaged, Dolby Vision keeps its own signalling only in HLS of
  fragmented MP4, as HEVC profiles 5, 8.1 and 8.4; else it goes as HDR10
  or HLG.
- AirPlay speakers with a password can't be played through, and several
  speakers aren't played through as a group.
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

Checked with: an Apple TV 4K, HDR10 playing, not yet seen to be in HDR;
a VisionMaster projector, a Google TV, over AirPlay, and over DLNA in
HDR10 and Dolby Vision profile 5.

## Working on Plays

- [ARCHITECTURE.md](ARCHITECTURE.md): how Plays works, with diagrams of
  its parts, the media pipeline and casting.
- [CONTRIBUTING.md](CONTRIBUTING.md): building it on macOS and Linux, the
  macOS app bundle, licenses, tests and smoke runs.
