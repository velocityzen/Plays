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

- Hardware decoding: VideoToolbox on macOS, and VA-API, NVDEC or VDPAU on Linux
- Streams: HTTP(S), HLS, RTMP and RTSP. You can pause a live stream and seek back in it. An HLS stream starts at the position that its playlist gives
- Frame-accurate scrubbing and frame stepping
- Speed from 0.25× to 4×, with no change to the pitch of the sound
- Plays saves your progress and adjustments for files and streams. You can clear them for all files in Settings
- Chapters, Skip Intro, Skip Credits, Next Episode and Binge Mode
- Media keys, headphone buttons, and the media controls of the system (Now Playing on macOS, MPRIS on Linux)
- Loop (`L`) repeats the file. A-B Loop (⇧L) repeats the part between two points: `;` sets A, `'` sets B, and ⌥⇧L clears both. Save selected part as a file with or without reencoding, also from a stream or a recorded live stream
- Skip silence plays the pauses in the sound at 4 times the speed, with the picture.
- Playlists: files and folders play one after another. Plays also opens playlist files (`.m3u`, `.m3u8`, `.pls`), on disk or over HTTP
- A playlist window (⇧P) with files and urls
- Open URL takes many URLs and paths at once
- Sexy Music Mode for audio files with gapless playback and vizualizations

### Picture

- HDR10, HDR10+, HLG and Dolby Vision. Plays tone maps HDR (fits its brightness to SDR)
- Automatic tone mapping. HDR10+ and Dolby Vision use their own curves for each scene, and Dolby Vision also uses its trims. Other HDR video uses BT.2390
- Plays converts the colors of Dolby Vision from the gamut (range of colors) of the mastering display to the gamut of the screen
- A color format for a file with a wrong label or none (SDR, HDR10, HDR P3, HLG)
- Gamma for SDR and for HDR
- Fit or fill, Rotate, flip, aspect ratio and crop
- Zoom up to 16 times with a pinch, the mouse or the keyboard, and drag the picture
- Look around in 360° and 180° video: drag the picture to turn the view
- Upscaling: smooth, sharp, or nearest neighbor for pixel art, set for each block
- Deinterlacing (a frame for each field), deblocking and debanding (light or strong) on the GPU, set for each block
- Video with alpha, or transparency (for example, ProRes 4444), over a checkerboard, a color, or what is behind the window

### Tracks and subtitles

- Text subtitles (SRT, ASS, WebVTT, MP4 timed text, TTML, SAMI, MicroDVD, SubViewer, MPL2 and more), with their style and position
- Bitmap subtitles (PGS, VobSub, DVB), and a choice to show forced subtitles only
- Closed captions (CEA-608 and CEA-708)
- External Subtitle and Sound tracks
- Preferred audio and subtitle languages
- Audio and subtitle delay
- Subtitles synced to the speech in the sound, even if their times are for another frame rate

### Windows and blocks

- Files and folders side by side in a grid, each in its own block. Drag a block to another window, or give it its own window
- Controls that change every block in a window, or in every window, at once
- Move between blocks and windows with the keyboard. ⌘1 to ⌘9 go to the blocks of a window, and ⌥⌘1 to ⌥⌘9 go to the windows
- Float a block over the others in its window (⌥⌘F). Drag the block to move it, or drag its edges to resize it. To put it back, drag it with ⌥
- Name blocks and windows for scripting
- Float a window on top of other windows, always or only during playback
- Picture in Picture (macOS 26 and later)
- Video only (`H`) hides _all_ of the UI: every panel and the window buttons
- Quick Look: the space key in Finder plays MKV, WebM, AVI, M4V and other formats. The preview has menus for the tracks and the speed, and a badge for HDR. macOS shows MP4 and MOV with its own viewer (macOS)
- If Plays is the default player for a sound format, Quick Look plays that format with Plays too. This includes FLAC, MP3, M4A and WAV. The preview shows the cover, title, artist and album (macOS)
- Get Info in Finder shows the codecs, size, HDR formats and tracks of files that macOS cannot read, such as MKV, WebM and AVI (macOS)
- Get Info can show the same details for MP4, MOV, M4V, 3GP and MPG files. For this, Plays writes the details into each of these files that it opens. The setting is in Settings → Playback, and it is off by default (macOS)

### Screens and sound

- Full screen on any screen. You can black out the other screens
- In full screen, the refresh rate of the screen can match the video
- Volume up to 200%, or up to a maximum that you set. A limiter prevents distortion in loud moments
- An output device for the app, and for each block
- AirPlay speakers as outputs
- If you pick Bluetooth headphones, Plays connects them (macOS)
- When you move a window to a screen with speakers, its sound can move there too. You set this for each screen
- An equalizer with 10 bands and presets. The equalizer in Settings is for all files, but a file can have its own. ⌘E opens the equalizer of a file, and ⌥⌘E turns it on or off.
- Equalizer presets: you can change or delete the built-in presets, and save your own. Plays also loads the preset files of Equalizer APO (for example, from AutoEq), Winamp, foobar2000 and EasyEffects
- The same loudness for every file. Plays reads the loudness from the ReplayGain or R128 tags, or measures it. A setting turns this on for new files
- Night mode makes loud parts quieter and quiet parts louder. Plays keeps this for each file
- Dialogue boost makes the center channel of 5.1 and 7.1 sound louder. Plays keeps this for each file

### Casting

- Chromecast, Google TV, Nest, DLNA, Apple TV and TVs with AirPlay
- Casts keep subtitles, delays, picture adjustments and sound effects
- HDR10, HLG and Dolby Vision for devices that show them. For other devices, Plays tone maps the video to SDR
- You can cast only the sound of a video to a speaker, while its picture plays on this computer
- Another Plays on the network, which gets each file without changes, over TLS
- The outputs of a Roon Server, for music
- Over HLS, Plays also offers versions of the video with a lower bandwidth, and the device picks one
- The seek bar shows how far a TV with AirPlay loaded the video

### Other

- You can make Plays the default player
- Plays updates itself
- Screenshots at full resolution, saved or copied. Plays saves HDR as 16-bit PNG, and PNG keeps alpha
- Command palette (`⇧⌘P`) and Go to (`⌘P`), and shortcuts that you can change: [docs/keyboard.md](docs/keyboard.md)
- A Settings window that you can use with the keyboard only
- Settings in a JSON file that you can export, import and reset
- The `plays` command line, and AppleScript and Shortcuts on macOS
- [Lua scripts](docs/lua.md)
- A console that shows the format, streams, decoder, dropped frames and A/V offset
- No animations while the system is set to reduce motion
- The app icon in one of ten colors

## Getting Plays

Each [release](https://github.com/velocityzen/Plays/releases/latest)
includes FFmpeg.

### macOS

Plays is for Apple silicon. Install it with [Homebrew](https://brew.sh):

```bash
brew install --cask velocityzen/tap/plays
```

Plays updates itself, so `brew upgrade` skips it unless you add `--greedy`.

Or download `Plays-VERSION-macos-aarch64.dmg` from [Releases](https://github.com/velocityzen/Plays/releases/latest). It is signed and notarized. Open the file, and then drag Plays to Applications.

### Linux

Plays is for Ubuntu 24.04 and newer distributions. Download `Plays-VERSION-linux-x86_64.tar.gz`, or `linux-aarch64` for ARM, from [Releases](https://github.com/velocityzen/Plays/releases/latest). Then run these commands in the folder of the download. For ARM, replace `x86_64` with `aarch64`:

```bash
tar -xzf Plays-*-linux-x86_64.tar.gz
Plays-*-linux-x86_64/install
```

`install` puts `plays` in `~/.local/bin`, and also installs its desktop file and icons. To remove them, run `Plays-*-linux-x86_64/install --uninstall`.

Plays needs a Vulkan driver, OpenSSL, libva and libvdpau. For hardware decoding, it also needs the VA-API driver for your GPU, or the NVIDIA driver.

### Nix

On Linux, these commands give only `plays`, without the desktop file and icons. The first command runs Plays, and the second installs it:

```bash
nix run github:velocityzen/Plays -- video.mp4
nix profile install github:velocityzen/Plays
```

### From source

See [CONTRIBUTING.md](CONTRIBUTING.md#building).

## Good to know

- Subtitle files beside `Movie.mkv` become its tracks: `Movie.srt`, `Movie.en.srt`, `Movie.English.forced.ass`. They can also be in a `Subs` or `Subtitles` folder.
- For cover art, Plays uses the art in the sound file. If there is none, it uses `cover.jpg` or `cover.png` beside the file, or `folder.jpg` or `folder.png`.
- Settings are in `~/Library/Application Support/plays/settings.json` on macOS and in `~/.config/plays/settings.json` on Linux.
- All equalizer presets are in the folder `equalizer-presets` beside `settings.json`, each in a `.txt` file. A file that you copy there is a preset too.
- Only one Plays runs at a time. `plays FILE…` gives the files to the running Plays.
- If a cast fails, you can send a log of it. Quit Plays, and then start it from a terminal with this command. On Linux, use `plays` instead of the path. The log goes to `plays.log`.

  ```bash
  RUST_LOG=plays=info,plays::cast=debug,airplay=debug,stream_server=debug /Applications/Plays.app/Contents/MacOS/plays 2> plays.log
  ```

- Plays updates itself only where it owns its install. It does not update a build in `target/` or a copy that a Linux package manager installed.

## Command line

The command line is off until you turn it on in Settings → Command Line. Then any program that you run can control Plays. On macOS, Plays → Install Command Line Tool puts `plays` in `/usr/local/bin`.

```bash
plays ls                                        # windows, each with its blocks
plays open ~/Movies/film.mkv                    # in the window in front
plays info ~/Movies/film.mkv                    # its streams, colors, HDR, chapters
plays screenshot ~/Movies/film.mkv --at 1:30    # that frame saved here, without Plays
plays preset --json ~/Music/Rock.eqf            # the bands of an equalizer preset file
plays do block.playback.seek time=90            # any command, by its id
plays -b 2 do block.audio.set_volume volume=40  # on the second block
plays do seek.lua time=90                       # a Lua script
plays wait block.playback.ended -b 1            # until the first block ends
plays events --json                             # every change, a JSON line each
plays settings set autoplay false
plays actions flip                              # commands with flip in id or title
```

- `-w` names a window and `-b` names a block, by id, label or number. Without them, a command goes to the window in front and to the block that your key presses go to.
- Exit codes:
  - 0: done
  - 1: failed
  - 2: bad command line
  - 3: nothing has that name
  - 4: Plays is not running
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

### AppleScript and Shortcuts

The setting in Settings → Command Line also turns on AppleScript and Shortcuts. Both can run any command by its id.

```applescript
tell application "Plays"
    set player position to 90
    set sound volume of block 2 of window 1 to 40
    get {name, duration, playing} of every block
    playpause
    run command "block.video.take_screenshot"
    run command "app.open" with arguments {urls:{"https://example.com/live.m3u8"}}
end tell
```

- To see every verb and property, open File → Open Dictionary → Plays in Script Editor
- On macOS 13 or later, Shortcuts, Spotlight and Siri have these actions: Open File or URL, Play, Pause, Go to Time, Set Volume, Take Screenshot, Get What Plays Now, Run Command

## Limitations

These are things that Plays does not do yet but that are possible.
For what platforms, devices and protocols do not allow, see [docs/failures.md](docs/failures.md).
For the parts of each casting protocol that Plays supports, see [docs/airplay.md](docs/airplay.md), [docs/googlecast.md](docs/googlecast.md), [docs/dlna.md](docs/dlna.md) and [docs/roon.md](docs/roon.md).

- On Linux, Plays tone maps HDR to SDR. It does not send HDR to an HDR screen there yet.
- On Linux, when the GPU decodes a frame, Plays copies the frame out of the GPU before it draws it. If you play many large videos, lower Settings → Video → Resolution limit.
- On Linux, when you send a window to a TV, its sound does not move to the TV.
- Plays re-encodes video for a cast only with a hardware encoder.
- On macOS, a cast that Plays re-encodes as HDR10 has no mastering display or MaxCLL metadata. The VideoToolbox encoder of FFmpeg does not write it.
- When Plays casts SubRip, SAMI and CEA-608 subtitles as text, they lose their exact positions. They keep only the third of the picture and the side that they are on.
- When Plays repackages Dolby Vision, it keeps the Dolby Vision signaling only in HLS of fragmented MP4. Otherwise, Plays sends it as HDR10 or HLG.
- Plays cannot play through several AirPlay speakers as a group.
- Plays identifies a Chromecast by the key that the device proves at the first connection. Plays does not make sure that the key is from Google.
- When you cast a stream to another Plays, it gets the full URL, with any user name and password in it. Pairing encrypts the connection. A stream that another Plays casts here goes on through this computer instead.

### Casting hardware checklist

The automated tests use simulated devices. This table shows the tests with real devices: tested (✅), not tested yet (⬜), or does not apply on that system (—).

| Device                                                          | macOS | Linux |
| --------------------------------------------------------------- | ----- | ----- |
| Bluetooth headphones                                            | ✅    | ⬜    |
| AirPlay 2 speaker                                               | ✅    | ⬜    |
| AirPlay 1 speaker, such as an AirPort Express                   | ⬜    | ⬜    |
| Apple TV 4K                                                     | ✅    | ⬜    |
| Apple TV 3                                                      | ✅    | ⬜    |
| TV of another make with AirPlay                                 | ✅    | ⬜    |
| Streaming box of another make with AirPlay, such as a Roku      | ✅    | ⬜    |
| Chromecast                                                      | ✅    | ⬜    |
| Google TV                                                       | ⬜    | ⬜    |
| Nest speaker or display                                         | ⬜    | ⬜    |
| DLNA speaker                                                    | ✅    | ⬜    |
| DLNA TV                                                         | ✅    | ⬜    |
| Another Plays, as the receiver and as the sender                | ✅    | ⬜    |
| Output of a Roon Server                                         | ✅    | ⬜    |
| A TV's speakers, for a window sent to it                        | ⬜    | —     |
| A Studio Display's speakers, for a window sent or dragged to it | ✅    | —     |
| A monitor's HDMI output with no speakers, set to Never          | ✅    | —     |

## Working on Plays

- [ARCHITECTURE.md](ARCHITECTURE.md): diagrams of the parts and of playback, the folders, and the naming rules.
- [CONTRIBUTING.md](CONTRIBUTING.md): how to build Plays on macOS and Linux, the tests, the smoke runs and the conventions.

## Sponsoring

If Plays is useful to you, you can
[sponsor its development on GitHub](https://github.com/sponsors/velocityzen).
