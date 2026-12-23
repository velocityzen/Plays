# What is new in Plays since 0.9.0

## ✨ New features

- Casting to another Plays, which plays the file as it is and says what its GPU decodes, its HDR, screen and speakers
- Other Plays cast here once you turn it on in Settings → Plays on Plays, after a PIN the first time. What each one casts plays in one window, named after it
- A cast to another Plays follows the speed, frame steps, tracks, subtitles and picture changes of the block
- Two fingers on a trackpad change the volume, up and down, and seek, left and right. A mouse wheel does the same
- AirPlay speakers that can show it get the title, artist, album, cover and progress of what plays
- The buttons of an AirPlay speaker, touch and Siri on a HomePod, and the remote of an Apple TV control what plays through them
- DLNA and Google Cast devices and other Plays show the cover of what you cast, and the artist and album of a song
- A playlist cast to a DLNA or Google Cast device goes to its next file by itself, without the TV's own screen in between
- Bars cut, a crop (C) that removes the black bars that a Dolby Vision video names for each shot
- Open URL takes several URLs at once, a space or a line break apart
- Open in a new window, in Settings → Playback, gives what you open a window of its own

## 🔧 Improvements

- A cast of a network stream starts after two of its segments, where it waited for 60 seconds of video. It downloads each part of the stream once
- An AirPlay TV that plays files gets an MP4 or MOV that it can play as it is, while no subtitles show
- AirPlay speakers get the best sound format that they list, up to lossless 48 kHz and 24-bit. If a speaker refuses a format, Plays tries the next one
- AirPlay 2 speakers that can hold sound ahead of time get it 1.5 seconds ahead, over a connection that loses none of it
- Sound that goes to an AirPlay speaker in real time goes more than once if the speaker accepts that, so fewer lost packets are heard as gaps
- Dolby Vision follows more of each shot's metadata: the CM v4.0 tone curve, mid-contrast, color trims, tone detail, and the display that each trim is for
- If a Dolby Vision video names the display that it was mastered on, its colors are fitted to the screen, where the strongest were clipped
- A cast that Plays re-encodes as HDR10 keeps the brightness and color limits of its source (Linux)
- File → Open Recent and Go to… list the streams that you open, not only files
- The console window has the playback buttons in its title bar, and its rows no longer break when the window is small
- When ⌘W closes one of several files that you opened together, the next one that opened comes in front

## 🐛 Fixes

- Some HLS streams, such as those from the servers of YouTube, no longer buffer without end
- Films with WebVTT subtitles that name a font in Japanese, Chinese or another script now open
- Sound no longer stops after less than a second while the seek bar moves on, as the next track did with gapless playback on
- A sound file with a big cover no longer starts with a gap
- A file on a slow disk shows "Buffering…" and waits for its sound, and the seek bar waits with it
- A cast of a network stream no longer stalls about 11 seconds in, as on a Roku
- Some older MPEG-TS streams that played nothing on a TV can be cast
- A film cast to a DLNA TV is no longer taken as over while the TV plays it, as when you pick other subtitles
- When a DLNA TV starts to play from another place, the block no longer shows the old place for a moment
- If a DLNA TV goes on to the next file just as you pick another one, it no longer pauses the one that you picked
- A block cast to a DLNA TV shows at once that you paused it or played it on
- If an AirPlay speaker leaves its volume to Plays, the volume that you set on the speaker works
- Sound to an AirPlay speaker no longer jumps after about a day without a pause
- If an AirPlay speaker loses its power or its network, Plays no longer waits for it for minutes
- A drag on the seek bar that holds still no longer jumps between frames
- ASS subtitles are laid out more as libass does it: empty rows, lines one above another, boxes, underlines and negative letter spacing
- Each part of an ASS line has its own outline width and shadow distance
- ASS lines in Hebrew and Arabic wrap, and have their punctuation on the correct side
- Karaoke in ASS subtitles fills each syllable as libass does it
- If the keychain is locked, Plays no longer forgets the other Plays that cast to it. Settings say why it does not receive
- If a Plays that casts here stops listening, the windows here no longer stand still for up to 5 seconds
- If a file of where you left off, of paired devices or of their certificates is damaged, Plays keeps it as NAME.bad and does not write over it. One damaged place no longer loses the others
- If a playlist or a copy of the settings cannot be saved whole, as with a full disk, the file that was there stays as it was
- On Linux, files and folders with a name that is not UTF-8 work as others do: as the folder for screenshots, as a file added to a video, and dropped on the playlist window
- A folder of more than 32 files opens in one block, which plays them one after another, and says so. Before, each file opened a block of its own, and the Mac ran out of open files
- A cast of a film whose picture stands still for long, or ends before its sound, plays the sound at its own time
- A small MP4 subtitle with thousands of karaoke steps no longer takes gigabytes of memory
- Some large broken TTML and WebVTT files no longer take very long, or gigabytes of memory, to open
- A Chromecast that you already cast to no longer asks you to trust it again every few days
- A file whose extension holds a space, a question mark or other such characters can be cast
- The app icon is no longer cut off at its sides on some versions of macOS
- The interface uses a font that is installed (Linux)

## 🔒 Security

- Other Plays cannot find this one or cast to it until you turn that on. The commands between two paired Plays are encrypted
- After 10 wrong PINs in a row, Plays pairs with no other Plays until you turn casting here off and on
- After you cancel a pairing, or a device asks for PINs and leaves, no PIN window opens for a while, longer each time. The PIN window leaves the keyboard to what plays
- A stream cast to another Plays goes as its own URL, with any user name and password in it, over that encrypted connection. Other cast devices never get the password
- Open Recent and Go to… show a stream without the user name, password and query of its URL
- A WebVTT subtitle style with thousands of selectors inside each other no longer ends Plays
- A short HLS playlist can no longer fill the memory through its variables or a long key
- An HLS playlist or its server can no longer end Plays with a segment said to be of a huge size
- An HLS stream whose segment is a whole film no longer puts all of the film in memory
- If Plays cannot read which developer signed it, it installs no update (macOS)
- A cast no longer leaves out a subtitle whose end comes before its start
- Subtitles that another Plays casts here are kept in a folder that only you can open, also on Linux
- If another Plays forgets this one while you cast to it, the block says so, and no longer that the device is gone
- Until an AirPlay speaker plays, Plays opens no port for its buttons. From then on, no device can hold that port with many or slow connections

## Changes to know about

- A paused block starts to play on the device that you cast it to, where it stayed paused
- A window closes when its last block moves to another window, where it stayed open and empty
- If you take the file that plays out of the playlist, it leaves the playlist window at once. After it ends, the playlist goes on from its first file

## For scripts

- New commands: `cast.receiving.toggle`, `.on` and `.off`
- New events: `cast.receiving.on` and `.off`
- New settings: `casting.receive`, `casting.receive_name`, `casting.look_with.Plays` and `open_in_new_window`
- `cast.ls` lists other Plays, with what each can do
- `app.open` takes `new_window`, which overrides the setting
- `block.video.set_crop`, `window.video.set_crop` and `app.video.set_crop` take `Bars cut`
- `cast.to` tells `block.playback.playing`, and `cast.stop` tells `block.playback.paused`
- `block.place`, `block.move_to_window` and `block.move_to_new_window` tell `window.closed` and `window.active_changed`
- The `source` of `app.command_run` can be `speaker`, for a command from an AirPlay speaker
- `app.settings.ls` has a new kind, `name`
- `app.clear_recent_files` forgets streams too
