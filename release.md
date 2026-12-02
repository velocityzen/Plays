# Plays — what's new since 0.3.0

## ✨ New features

### Casting
- **Dolby Vision reaches an Apple TV 4K as Dolby Vision**: profiles 5 and 8 play there with their own metadata, not as plain HDR10 or HLG. Videos that could not be decoded there before now play.
- **Subtitles in a cast look as they do in Plays**: when the video is re-encoded, text subtitles are drawn into it with their styles, positions and fonts. ASS and SSA subtitles are always drawn in, with their moves, colors and karaoke. A DLNA TV gets any text subtitles drawn in, since most ignore subtitle files sent beside the video. Turn on Settings → Casting → Always draw text subtitles into the video to draw plain subtitles in for AirPlay and Chromecast too.
- **Films keep their shape on projectors and non-Apple AirPlay receivers**: many of these stretch every picture to fill a 16:9 screen. Plays now fits the film inside the screen's shape, with black bars on the sides or top and bottom.
- **Casts start sooner for big files without an index**: a Matroska file with no cues starts playing on the TV once its first segments are found, instead of after the whole file is read.

### Screens and sound
- **Sound follows a window to another screen**: drag a window from a laptop's screen to a monitor or TV and it plays through that screen's speakers, and back again. Headphones, Bluetooth and AirPlay outputs stay as they are. Turn it off in Settings → Audio → Play on the screen's speakers.
- **Choose what each screen's speakers do**: Settings → Audio lists every connected screen, plus any unplugged one you set. Pick Default, Never or Always for each. Use Never for a monitor that has an HDMI audio output but no speakers.
- **Audio → Block Output Device** shows the speakers a window follows, marked "Follows the Screen".
- **Screens are noticed the moment they change**: the screen menus and Black out update as soon as a screen is plugged in, unplugged or moved.

### Linux
- **Windows look and resize properly on GNOME**: Plays draws its own window frames, with rounded corners, a shadow, and edges and corners to resize from. Settings, About and the gallery have title bars. Every window's minimize, maximize and close buttons are in the same place.
- **Full screen uses the whole screen**: the toolbar hides and comes back when the pointer reaches the top edge.
- **Black out other screens on Wayland**: works where the compositor supports layer-shell (Sway, KDE, Hyprland; not GNOME). Moving the mouse onto a covered screen shows it until the mouse rests.
- **The Linux download installs itself**: unpack it and run `install` to add Plays to your launcher, Open With and the default player choices.

### Lua scripts and the command line
- **Hold on to a block or a window**: `plays.block(name)` and `plays.window(name)` return handles, such as `b.playback.play()` and `b.wait("position@end")`, that keep pointing at the same block as others open and close.
- **New cues**: `position@+10s` or `@+300f` is reached once the block has played that much longer. `position@end` is its file's end, and `@-5s` or `@-120f` comes that long before it, on every loop.
- **Check a script without running it**: `plays do --check script.lua` lists each mistake as file:line:column, including misspelled commands, wrong arguments and unknown events, without needing Plays to be open.
- **Editor completion**: `plays completions lua > plays.lua` gives lua-language-server, and the editors that use it, every command, argument, handle and event to complete and check.
- **`app.open` tells you what it opened**: over the command line it answers with the new window and its blocks, once they exist.
- **Paths work as you'd type them**: `.`, relative paths and `~` are resolved from where the script or `plays do` runs.

## ⚠️ Changes that may affect your scripts
- `display.ls` is now `screen.ls`, and `window.show_on_display` is now `window.show_on_screen`, taking `screen`. Settings files and saved window positions from before are read as they were.
- A Lua command with nothing to return now returns `true` instead of `nil`, so `assert(...)` works on every call.
- `--for` limits a script from its start, not from when its first run ends.
- `-w 5` and `-b 5` always mean the fifth window or block. They never match an id that ends in 5.
- `os.exit` in a script now stops it the way `plays.stop` does: `plays.on_stop` runs and programs it started are stopped. `io.write` output appears in order with `print`.

## 🔧 Improvements
- **Faster HDR and Dolby Vision on the CPU**: software-decoded HDR frames are tone mapped about three to four times faster.
- **Faster subtitles**: blurred lines draw about four times faster, and styled and rotated lines about twice as fast. Shapes with thousands of curves no longer slow the picture down.
- **Lighter casting**: HDR converted for a TV is about seven times faster. On macOS, subtitles in a cast are drawn and blended on the GPU.
- **Picture in Picture on the GPU**: each frame is prepared in one GPU pass, about three times faster, or seven with Dolby Vision.
- **Screenshots show subtitles as the player draws them**, in the same place, both upright and turned.
- **Smoother Settings**: dragging a slider or flipping a switch no longer writes the settings file on the interface thread.
- **Less copying while decoding on Linux**, and Dolby Vision frames reuse their work from one frame to the next.
- **The toolbar is empty when nothing is open**, since the empty window already says so.
- **Off macOS, Settings' title lines up** with the sidebar's first row.

## 🐛 Fixes
- A window sent to another screen with Output Device came back invisible when it left full screen, while its sound played on.
- A file that fails to play no longer counts as playing: it doesn't keep the computer awake, and a playlist moves on to the next file.
- A damaged spot in the middle of a file no longer ends playback as if the file had finished.
- A broadcast that switches between 4:3 and 16:9, or changes its colors, is shown correctly after the switch.
- A file's embedded fonts no longer replace fonts for other files and plain subtitles, and opening a file again no longer adds its fonts twice.
- Closing a block no longer waits on a network share that has stopped answering.
- If the system refuses to keep the screen awake, Plays tries again.
- A settings or recents file that can't be read is set aside as `NAME.bad` instead of being overwritten.
- Re-encoded video now marks its pixels as square, so 4:3 films aren't stretched on some receivers.
- A TV sent to a point between two seconds now shows the right position.
- Casting recovers better:
  - A cast ends when the TV goes away after a film finishes.
  - A TV without event updates no longer waits ten seconds on each status check.
  - A stopped cast frees its decoder and encoder at once.
  - Seeking no longer starts two encoders.
  - Subtitles you switch away from stop being read.
  - Text subtitles no longer hold up the start of a cast or go missing after a minute.
- On Linux, Open URL no longer freezes Plays when the app owning the clipboard doesn't answer.
- On Linux, an update no longer replaces another app's AppImage that Plays was started from.

## 🔒 Security
- Crafted files can no longer hang or crash Plays with huge subtitle borders, blurs, shadows or font sizes, deeply nested MP4 boxes, drawings with thousands of curves, lines full of unclosed braces, audio frames claiming millions of samples, or keyframes with a million parameter sets.
- Another device on the network can no longer take a known TV's place in the cast list.
- Device names can no longer reverse text around them or crash Plays.
- Replies from cast devices are read within strict size and depth limits.
- A playlist opened from the internet can no longer open files on your computer.
- The updater refuses an older update feed, and an update interrupted mid-install is rolled back the next time Plays starts.
- The command line no longer talks to another user's Plays or through a socket folder that is a link.
