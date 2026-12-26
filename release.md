# What is new in Plays since 0.10.0

## ✨ New features

### Windows

- Floating blocks (⌥⌘F) lift any block over the others in its window. Drag it to move it, or drag an edge to change its size
- Lock window to media size, in Settings → Windows, keeps the shape of your videos as you resize. No black bars show
- A menu bar icon (macOS), in Settings → Windows, shows what plays, with Play, Pause, Previous, Next, Mute and Open. You can also hide Plays from the Dock
- A right click on the Dock icon (macOS) shows the same controls as the menu bar icon

### Music and playlists

- Wave, a third visualizer, is a glowing line that moves with the music, in the colors of the cover
- When the next track has another cover, the cover turns over to show it, and the colors around it fade to the new ones
- The playlist window can show each file by its title, artist and album, or by a pattern of your own

### And more

- A compact size for the player controls, in Settings → Appearance
- Open URL takes URLs and file paths, many at once. It tells you how many will open, and why a line will not do

## 🔧 Improvements

- Menus and dialogs use the panel style that you pick, and every panel follows light and dark mode
- The empty window shows the desktop through it, blurred (macOS, and Linux with KDE's blur)
- The speaker visualizer glows in the colors of the cover
- Settings are grouped by topic, a new Windows page holds the window settings, and names are the same everywhere
- Text fields have undo and redo, move and delete by word, and select with a double or triple click
- If your system reduces motion, Plays does not animate its interface and does not start the screensaver
- The seek bar of a cast to an AirPlay TV shows how far the TV loaded the video
- An HLS stream starts at the time that it asks for, unless you saved a place in it

## 🐛 Fixes

- MKV films that failed to cast, or showed nothing after a seek, now play from any point
- On Linux, files with a name that is not UTF-8 now open, and Plays finds their subtitles. Encrypted HLS in such folders plays too
- A file path that holds a null character no longer crashes Plays
- Rows in menus have readable text under the mouse in light mode

## 🔒 Security

- Video, sound, covers and subtitles that you cast to another Plays go over an encrypted connection

## Changes to know about

- The Hotkeys page in Settings is now Shortcuts
- On Linux, Ctrl with the left or right arrow in a text field moves by word, not to the end of the line
- The choices for several files opened at once are now "Playlist", "Blocks" and "Windows"

## For scripts

- New commands: `block.float.toggle`, `.on`, `.off`, `.set_size` and `.set_position`
- New events: `block.float.on` and `block.float.off`
- New settings: `controls_size`, `lock_to_media`, `menu_bar_icon`, `hide_from_dock`, `playlist_rows.format` and `playlist_rows.pattern`
- `block.ls` and `window.inspect` tell which blocks float, and where
- `window.open_url` and `block.playlist.add_urls` ask for URLs, files and folders
- `window.rename` and `block.rename` refuse a label with a null character
