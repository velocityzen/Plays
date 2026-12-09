# Plays — what's new since 0.6.0

This release is about arranging and choosing what plays:

- Drag blocks into splits or out into windows of their own
- Add another file's sound or subtitles to a video, pick tracks from the menu bar, and open several files in a window each.
- The time under the seek bar can show milliseconds or timecode.
- Settings gains a search and can be used from the keyboard alone, and frame stepping and seeking land where you'd expect.
- Plays also holds up much better against broken or hostile files, streams and devices, and a long list of fixes is below.

## ✨ New features

### Arranging blocks

- **Drag a block beside another.** Drag a block by its picture near an edge of another block and it goes on that side, splitting the cell in two; drop it on the middle and the two swap places. The half it will take is lit while you hold it there. This works across player windows on the same screen too.
- **Drag a block out into a window of its own.** Let go of a block over empty space and it moves into a new window there, sized for it and still playing.
- **Several files, a window each.** Settings → Playback → Play several files has a new choice, A window each, beside Together and One after another. Each file opens in its own window, placed beside the one before rather than piled up in the middle of the screen.
- **⌘-click to add to the window in front.** In File → Open Recent, or in Go to…, a ⌘-click (or ⌘Return) adds the file to the window in front, whatever Play several files says.
- **Choose which block gets your shortcuts.** Settings → Appearance → Block focus picks Follow cursor, as before, or Select, where the block you clicked or moved to from the keyboard stays in front until you click another. With Select, the mouse passing over another block on its way to the menu bar no longer takes your shortcuts with it.
- **Mark block in front.** Turn on Settings → Appearance → Mark block in front, and in a window of several blocks the name of the one in front glows in your accent color while its top bar shows.

### Tracks

- **Add another file's sound or subtitles.** Tracks → Add File…, plays the sound or shows the subtitles of any other file, whatever it's called and wherever it is, a stream's too. Its tracks come after the video's own, and Plays remembers them next time the video opens.
- **Tracks in the menu bar.** The Video, Audio and Subtitles menus list the tracks of the block in front, the one playing checked. Subtitle Track has Off first.

### Time and the seek bar

- **Choose how the time shows.** Settings → Appearance → Time under the seek bar sets its Precision: whole seconds, milliseconds, or frames, which shows a video's time as timecode. Duration shows the total length or the time left (−0:45). Turn on When it ends to see the time of day the file will finish, at the speed it's playing. Right-click the time for the same choices.
- **The seek bar's tooltip tells the time under the mouse,** as precisely as the time under the bar shows, followed by the chapter's name while chapters are marked.

### Settings

- **Search all of Settings.** A search at the top of the sidebar finds rows by their titles, hints, choices and headings, Hotkeys' commands by name or keys, and devices and languages by name. The sidebar narrows to the panes with a match.
- **Settings by keyboard alone.** Tab and ⇧Tab go from control to control, ringed in the accent color. Space or Return presses, flips or opens, and the arrow keys move sliders and pick choices. ⌘+[ and ⌘+] go from pane to pane.
- **File names and file details.** Settings → Appearance → File names shows the Full File Name, the File Name Only, or nothing in a block's top bar, and File details turns the picture's size, frame rate and codecs beside it on or off.
- **Next episode without a countdown.** Turn off Settings → Playback → Count down to the next episode and the next episode just plays, with nothing over the end of the one before.
- **Plays without a window.** Settings → Appearance → Windows has Open an empty window at launch and Quit when the last window closes, both on as before. Turn them off and Plays can run with no windows open. File → Open… and Open URL… then open a window to ask in.

### Also new

- **Windows are titled after what they play.** A window without a label of its own is titled after its block in front, so the Window menu tells windows apart.
- **Covers named folder.jpg.** A sound file's cover is also found as folder.jpg, .jpeg, .png, .tif or .tiff, in any case, when there's no cover.jpg.
- **Search the menus from Help.** On macOS, the Help menu has macOS's own search of the menus' items.

## 🔧 Improvements

- **Frame stepping takes every press.** Next Frame and Previous Frame go one frame per press, however fast you press or hold them, and show each frame as it lands. Before, quick presses could go just one frame, and on H.264 decoded on the GPU the picture stood still until you stopped.
- **Seeking shows only the frame you asked for.** A click on the seek bar shows just the frame it lands on, and dragging shows the frame under the mouse. Before, both flashed the keyframe before it, which could be seconds back and from another shot.
- **Controls follow the mouse while paused too.** With Player controls set to On hover, a paused block's controls now come and go with the mouse, as a playing one's do. A click that brings a window or block in front keeps them showing until the mouse rests.
- **Less CPU and memory for SDR video decoded on the CPU, on macOS.** Its frames are copied into reused buffers the GPU draws from, rather than converted on the CPU into a new 33 MB buffer for every 4K frame.
- **Settings changes are cheaper.** A slider drag that doesn't change anything redraws nothing, Settings read their file in one go, and the menu bar isn't rebuilt when nothing in it changed.
- **Casting uses less memory.** A cast keeps at most 256 MB of segments behind where it's playing, and its text subtitles reach the TV as they're read rather than after the whole file.
- **Sound moved far from its picture keeps playing.** With sound offset from the video, Plays reads far enough ahead in the other stream to keep the sound going, even at ProRes bitrates.
- **Dialogs float with floating windows.** While player windows float on top, Open and Save dialogs float with them, instead of opening out of sight underneath.
- **The traffic lights line up with the block's buttons,** on macOS, as far in from the corner as the close button is from its own.
- **A long Settings sidebar scrolls,** in a window too short for all its panes.

## 🐛 Fixes

- **Seeking H.264 with open GOPs on the GPU no longer leaves the picture corrupted** until the next keyframe.
- **Speeds other than 1× play to the end.** The sound's last moment held the clock, so the picture and the file stopped just short of the end.
- **Files named like Café 01.mp4 or Ñoño 1.mkv play.** A name as long as a DVD's VOB file name, with a letter beyond ASCII at the wrong place, stopped its decoding.
- **Files whose names aren't UTF-8 open everywhere,** handed to a running Plays, from recent files, and from Copy Path.
- **A block that crashes stops on its own.** A panic in one block's playback stops that block and says why, and the rest play on, where Plays crashed.
- **Subtitles in the System font show their letters whole.** Round letters like G, O and e were cut off on their left side at subtitle sizes.
- **MP4 timed text shows where it should.** It sits at the bottom, as other players show it, rather than at the top, rises above the controls, and shows all its rows.
- **The subtitle font menu fits.** Long font names are cut short with "…", the "Aa" sample always shows, and every font listed is one the setting takes.
- **Live streams seek back promptly after Go Live.**
- **Menus stay open while Plays updates them.** A menu bar menu used to close under the pointer when what the menus show changed, as in the first seconds after launch, losing your click.
- **Keys pressed in Settings, About or the Open dialog stay there.** → used to seek the player behind them too.
- **The Services menu shows its last items whole,** where Search on IMDB and Services Settings… were squashed together.
- **Buffering… is readable in light mode.**
- **Reels of tracks, speeds and tone mappings fade out** rather than vanishing at full brightness.
- **Keys from the settings file no longer clash** with a command that has since started out with the same keys.
- **Going from one sound file to the next** keeps the first's cover and tags until the next's are known, instead of flashing "Opening…".
- **Casting holds up better.** A device claiming an impossibly long duration no longer stops Plays, a Chromecast flooding status messages can't run it out of memory, devices switched on later are found however many others announce themselves, and a slow device can't hold a connection forever.
- **Sound re-encoded for a device after a long gap** is encoded from where it resumes, rather than filling the whole gap with silence.

## 🔒 Security and robustness

- **Hostile subtitle files can't hang or exhaust Plays.** TTML, MP4 timed text, ASS drawings, SubRip and WebVTT files built to take hours or gigabytes are now held to sensible limits, as are fonts attached to a file.
- **Plays' own files are private.** Settings, recent files, window places and what's kept of a file that couldn't be read are readable by you alone, where they were readable by every user.
- **AirPlay credentials live in the system's keychain:** the login keychain on macOS, GNOME Keyring or KWallet on Linux. Existing pairings keep working.
- **The casting server is reachable only from the cast's network.** It listens only at the address the TV reaches this computer at, and one device can hold no more than 8 of its 64 connections.
- **The control socket takes at most 64 clients at once,** so a script that leaks connections can't use up Plays' threads.
- **A second Plays never takes over a busy one.** Whether Plays is running is told by a lock, so one too busy to answer is no longer taken for gone.
- **Updates are harder to tamper with.** A staged update's signature is checked again just before it's installed, and each user's update is assembled in a folder of their own. Release notes open only https links. Update files are signed into the feed only once GitHub attests they were built by the Release workflow, and the feed is signed for 30 days, not 90.

## ⚠️ Worth knowing

- **Picture in Picture needs macOS 26 or later.** On earlier macOS it never worked: on macOS 15 it froze the picture, then failed. Its button, menu item and commands are now gone there.
- **Show file names is now File names.** If you had turned it off, names show again: set Settings → Appearance → File names to Off.
- **Next Episode is for videos only.** A sound file no longer goes on to the file numbered after it in its folder. A playlist of sound files still plays through.
- **Mute's key is M by default.** If you had changed it, your keys stay.
- **Updates are made from the last two releases.** If you're further behind, the update downloads in full.

## For scripts

- New commands:
  - `app.next_episode_countdown.toggle`, `.on` and `.off`.
  - `block.audio.add_file` and `block.subtitles.add_file`, which take a path or ask with an open dialog.
- New settings: `file_names` (`full`, `no_extension` or `off`), `file_details`, `block_focus` (`under_mouse` or `clicked`), `mark_block_in_front`, `time.precision` (`seconds`, `milliseconds` or `frames`), `time.duration` (`total` or `left`), `time.ends`, `next_episode_countdown`, `empty_window_at_launch` and `quit_with_last_window`. `show_titles` is gone.
- `app.open` and the `several_files` setting take `windows`.
- `window.inspect` and `window.layout_changed` report how blocks are arranged, as `arranged`: a block's id, or `{row: [...]}` or `{column: [...]}`, and null while they're in rows.
- A window's title follows its block in front, in `window.ls`, `block.inspect` and events.
- Skip's button, its countdown's cross, and Picture in Picture's buttons now run `block.playback.skip`, `.stay`, `.play`, `.pause` and `.seek`, so socket and Lua listeners hear them.
- Picture in Picture's commands and events aren't registered at all before macOS 26.
- File → Open… and Open URL…, and their commands, open a window when none is open.
- A file whose name isn't UTF-8 is named by its `file://` URL, which `app.open` takes.
- The control socket seats 64 clients; one more gets an error saying why and is shut out.
