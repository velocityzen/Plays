# What is new in Plays since 0.7.0

## ✨ New features

- Frame preview on hover over the seek bar
- Upscaling: Smooth, Sharp or Nearest, for each block
- Deinterlacing on the GPU, for each block
- Deblocking on the GPU, Light or Strong, for each block
- Subtitles synced to the speech in the sound, also subtitles timed for another frame rate
- Gapless playback of sound files in a playlist
- A new rudimentary playlist window for each block (⇧P)
- Add URL… in the playlist window adds several streams at once, and ⌘V there adds the URLs copied
- Several files picked in the playlist window move and go together, and a right click has a menu for them
- A console window for each block (⌥~)
- Add File… in the Audio Track and Subtitle Track menus
- Files in a playlist can start from their beginning
- The app icon in one of ten colors
- In Music Mode, a blur of the cover fills the block behind it
- The keys 1 to 9 seek to 10% to 90% of the file
- ⌘1 to ⌘9 go to the blocks of the window in front, as they are read
- Casting to another Plays, which plays the file as it is and says what its GPU decodes, its HDR, screen and speakers
- Other Plays cast here once turned on in Settings → Plays on Plays, each cast in a window of its own, after a PIN the first time

## 🔧 Improvements

- 4K video plays smoothly at 2× and 4×
- Faster seeks, steps and drags while paused
- Faster frame stepping forward
- When you drag the seek bar, the picture follows the pointer
- While you hold → or ←, the picture shows each skip
- The first picture shows sooner after a file opens (macOS)
- Faster seeks on the GPU (macOS)
- Frames show in step with the screen (macOS)
- Video keeps playing while a menu or an Open dialog opens (macOS)
- Files play before Plays finds their subtitle files
- A paused local video releases its decoder after 3 s
- Blocks that you move keep an even size
- The block that a file opens in comes in front
- MP4 timed text, WebVTT regions and bitmap subtitles follow the subtitle height and stay above the controls
- The time under the seek bar no longer moves sideways
- If Quit when the last window closes is off, a window closes with its last file

## 🐛 Fixes

- Seeking in MPEG-TS lands on the right frame, also in casts
- A seek to the end shows the last frame
- A speed change no longer goes quiet for a moment
- HDR credits on black show with Auto tone mapping
- A paused picture stays where you sought after a filter change
- Subtitles turned off while a file opens stay off
- ⌘A, ⌘C, ⌘V and ⌘X work in the search of the Help menu (macOS)
- Links to commands in docs/commands.md and docs/keyboard.md go to the command

## Changes to know about

- The Video tone mapping is now Auto
- Resolution limit starts at Full on a new install
- Show chapters and the time under the seek bar moved to Settings → Playback → Seek bar
- ⌥⌘1 to ⌥⌘9 bring the windows to the front, where ⌘1 to ⌘9 did

## For scripts

- New commands:
  - `block.video.set_upscaling`, `next_upscaling` and `previous_upscaling`
  - `block.video.deinterlace.toggle`, `.on` and `.off`
  - `block.video.set_deblocking`, `next_deblocking` and `previous_deblocking`
  - `block.subtitles.sync`
  - `block.console.window.toggle`, `.on` and `.off`
  - `block.playlist.ls`, `.window.toggle`, `.window.on`, `.window.off`, `.play`, `.move`, `.add`, `.add_urls`, `.remove`, `.reveal`, `.copy` and `.save`
  - `block.playback.seek_to_percent`, `window.playback.seek_to_percent` and `app.playback.seek_to_percent`
  - `block.focus.number`
  - `cast.receiving.toggle`, `.on` and `.off`
- New events: `block.video.deinterlace.on` and `.off`, `block.console.window.on` and `.off`, `block.playlist.changed`, `block.playlist.window.on` and `.off`, `cast.receiving.on` and `.off`
- New settings: `upscaling`, `deinterlace`, `deblocking`, `icon_color`, `gapless`, `resume_in_playlists`, `seek_preview`, `casting.receive`, `casting.receive_name` and `casting.look_with.Plays`
- `cast.ls` lists other Plays, with what each can do
- `tone_mapping` takes `auto` in place of `video`
- `block.inspect` reports `upscaling`, `deinterlace`, `deblocking`, `subtitle_speed` and the console window
- `block.ls` and `block.inspect` report `read`, a block's place as the blocks are read
