# What is new in Plays since 0.8.0

## ✨ New features

- HLS streams, live or not, play the version that the network keeps up with, within the resolution limit
- HLS playlists that use `EXT-X-DEFINE` variables, over the network or saved on disk
- Casting to AirPlay TVs and speakers that ask for a password, such as an Apple TV 3 or an Apple TV 4K
- Lighter versions of the video in each HLS cast, for a TV that cannot play the full one, such as a Roku Express
- Add URL… in the playlist window adds several streams at once, and ⌘V there adds the URLs copied
- Several files picked in the playlist window move and go together, and a right click has a menu for them
- The keys 1 to 9 seek to 10% to 90% of the file
- ⌘1 to ⌘9 go to the blocks of the window in front, as they are read
- The groups of the console window fold to their headings, and stay folded
- Install with Homebrew on Apple silicon: `brew install --cask velocityzen/tap/plays`
- Casting to another Plays, which plays the file as it is and says what its GPU decodes, its HDR, screen and speakers
- Other Plays cast here once turned on in Settings → Plays on Plays, each cast in a window of its own, after a PIN the first time

## 🔧 Improvements

- Blocks that show the same file share its decoded frames, and seek bar previews come from those frames first
- All blocks keep their decoded frames within one budget, a quarter of the computer's memory, and less under memory pressure
- An idle Plays uses less CPU: windows, paused videos and menus no longer wake up on a timer while nothing changes
- Video decoders start again sooner, as Plays keeps them for reuse and closes them in the background
- A file whose sound ends before its picture no longer reads up to 64 MB ahead, so blocks of such files use less memory
- Opening a file on a network share that dropped, or on a disk that spun down, no longer freezes every window
- A very large subtitle file beside a video no longer slows its opening
- Casts that are re-encoded decode on the GPU, and on macOS each frame stays on the GPU from the decoder to the encoder
- If a cast device moves to another version of the video, Plays makes the old one for 5 more segments. A device that comes back does not wait
- A cast of Dolby Vision profile 7 FEL shows the picture that the player shows
- A Dolby Vision cast with only an HDR gamma keeps its Dolby Vision on a device that shows it. The gamma stays on this computer
- AirPlay receivers that run on this computer show in the list of devices, but for the Mac's own AirPlay Receiver
- The log tells why an AirPlay cast does not start, and the README says how to record it

## 🐛 Fixes

- If the server of an HLS stream goes away, Plays no longer crashes
- Two sound files in a gapless playlist no longer click between them where Plays resamples their sound
- A paused seek to the end, or a step onto the last frame, always shows the last frame
- A window that opens on a screen with speakers plays through them, as a window dragged there does
- A change of gamma or tone mapping while video plays no longer risks a crash (macOS)
- Plays waits for your answer to the Bluetooth permission question before it uses Bluetooth again (macOS)
- A double click on the picture goes to full screen and back with the pointer showing
- Dragging a button in a block header moves the window, and the button does not light up or run its action
- The window buttons stay in place as the controls fade, and sit level with the buttons of the block header (macOS)
- If an Apple TV 3 is open to everyone or shows a code on screen, casting to it works
- A cast to an Apple TV 3 starts where the player is, not at the beginning
- An Apple TV 3 or older gets AAC sound, as it refuses AC-3 and E-AC-3
- A cast from a paused player to an Apple TV 4K starts, paused
- Casts re-encoded to 10-bit HLG no longer fail at their first frame (macOS)
- While casting, the seek bar no longer jumps back and forth on a device that is slow to answer
- A paused block whose cast never starts no longer comes back playing
- Text subtitles drawn into a cast's video show from the first frame of each cue
- TTML subtitles that follow one another no longer overlap for a moment
- Blinking MP4 timed text no longer flashes at its end
- ASS subtitles draw correctly with negative letter spacing, very large scales, spacing or positions, and nearly upright drawing edges
- In Music Mode, a cover of one color blurs to a background of one color
- Files that give their colors or field order as numbers with no name are read safely
- A screen turned to portrait has the right size on Wayland (Linux)
- On X11, a window off every monitor goes to the first monitor, not the farthest one (Linux)

## 🔒 Security

- Plays knows each Chromecast by the certificate that it shows the first time, and asks you before it casts to one that shows another
- A saved AirPlay password goes only to the receiver that it was saved for
- The password in a stream URL never goes to a cast device, as Plays casts such a stream through its own server
- A playlist from the internet cannot open streams on this computer or the local network, or raw TCP, UDP or RTP streams
- An HLS playlist on disk reaches only files, and one over the network never reaches files
- Plays answers AirPlay clock requests only from the receiver that it casts to

## Changes to know about

- ⌥⌘1 to ⌥⌘9 bring the windows to the front, where ⌘1 to ⌘9 did
- In the playlist window, a double click plays a row, where a single click did
- Plays reads every HLS playlist itself. A playlist that it cannot read fails with an error that says why, where FFmpeg tried it before

## For scripts

- New commands:
  - `block.playback.seek_to_percent`, `window.playback.seek_to_percent` and `app.playback.seek_to_percent`
  - `block.focus.number`
  - `block.playlist.add_urls`, `.reveal` and `.copy`
  - `cast.trust`
  - `cast.receiving.toggle`, `.on` and `.off`
- New events: `cast.receiving.on` and `.off`
- New settings: `casting.receive`, `casting.receive_name` and `casting.look_with.Plays`
- `cast.ls` lists other Plays, with what each can do
- `block.playlist.move` takes `from` as a list of places, and `block.playlist.remove` takes `numbers`, a list, in place of `number`
- `cast.pair` also asks for the password of an AirPlay receiver
- `block.ls` and `block.inspect` report `read`, a block's place as the blocks are read
- docs/commands.md and `lua/plays.lua` now list `speed` and `behind_live` in `block.inspect`, and `choices`, `min` and `max` in `app.settings.ls`. A field that can be missing ends in `?`
- Watching for events cost less CPU
