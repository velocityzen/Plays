# What is new in Plays since 0.7.0

In this release, the picture responds faster, and these features are new:

- Seeking, dragging, stepping and fast playback show the frame that you asked for sooner. 4K video plays smoothly at 2× and 4×.
- When you hover over the seek bar, it shows the frame under the pointer.
- Scale video up sharply, and deinterlace and deblock it on the GPU.
- Sync subtitles to the speech in the sound, and play sound files without gaps.
- The playlist and the console of a block each open in a window of their own.

## New features

### Picture

- When you hover over the seek bar, it shows the frame under the pointer above its time. The preview has the shape, rotation and crop of the block's picture. A frame that you saw once shows again at once. This works for local files with video. To turn it off, use Settings → Playback → Preview frames on hover.
- Settings → Video → Upscaling sets the look of a picture that Plays draws bigger than the video. Smooth mixes the pixels softly, as before. Sharp shows each pixel as a crisp block, and all blocks have the same width at any size. Nearest shows hard-edged blocks. Small pixel-art videos no longer look soft. Each block can have its own upscaling.
- Settings → Video → Deinterlace makes each field of interlaced video a frame of its own, on the GPU. So 29.97 interlaced frames a second play as 59.94 frames. Settings → Video → Deblocking, Light or Strong, smooths the 8 × 8 blocks that older codecs leave at low bit rates. Each block can have its own deinterlacing and deblocking.
- Settings → Appearance → Icon color gives the icon one of ten colors: Pink, as before, Red, Orange, Yellow, Green, Blue, Purple, Grey, Black or White. On macOS, the Dock, ⌘Tab and Finder show it, also while Plays is closed. On Linux, Plays writes the icon into your icon theme.

### Sound, subtitles and playlists

- Subtitles → Sync Subtitles to Sound listens to all of the block's sound, which takes a few seconds for an episode. Then it sets the subtitle delay so that the lines match the speech, up to a minute either way. Subtitles timed for another frame rate (23.976, 24, 25, 29.97 or 30 frames a second) also change speed to fit.
- Sound files in a playlist now play straight into each other, as the tracks of an album do. A mix whose tracks run into each other no longer breaks between them. To turn it off, use Settings → Playback → Play sound files without gaps.
- In the menu bar, Audio Track and Subtitle Track now end with Add File…, as the tracks menu of a block does.
- If you turn off Settings → Playback → Resume files in a playlist, files played as a playlist open at their beginning. An album or a series then plays in order. The same file opened alone still resumes.

### Windows

- ⇧P or Playback → Show/Hide Playlist Window opens the playlist of a block beside its window. Click a row to play it, drag a row to move it, and click its cross to remove it. Drop files and folders on a row to add them there. Add Files… and Save… are at the bottom.
- ⌥~ or Video → Show/Hide Console Window opens the console of a block in a window of its own, which stays up to date. In it, you can also pick tracks, add the sound or subtitles of another file, move the delays, and change Fit, Aspect ratio and Crop. ~ still shows the console over the video.

## Improvements

- If frames decode slower than the speed asks, the video now keeps up with the clock. Before, a 4K clip at 2× played at 1.7× to 1.9×. On macOS, a 4K 60 fps video at 2× and 4× now shows 120 new pictures a second on a 120 Hz display. That is a new frame at every refresh.
- While paused, Plays keeps the frames that it decoded. It also decodes the frames around the playhead in the background. A seek, step or drag that lands on a kept frame shows it without decoding.
- A step forward no longer seeks. Holding . now shows about 27 frames a second on a 4K clip, where it showed about 12. It stops the moment you let go.
- When you drag the seek bar, the picture follows the pointer. Before, a fast drag showed nothing until the pointer stopped.
- When you hold → or ←, the picture shows each place that a skip lands. Before, nothing showed until you let go of the key.
- On macOS, the picture keeps playing while a menu or an Open dialog opens. Before, the video stopped and then jumped on while macOS put the menu on screen.
- On macOS, frames show on time. As each screen refresh reaches the screen, it shows the frame due at that moment, in step with the sound. Before, frames on a 120 Hz display went on screen 11.5 ms late.
- On macOS, the first picture shows about 0.1 s after opening, while the window grows. Before, it waited for the window to stop growing.
- On macOS, seeks on the GPU are quicker. A seek that lands on a keyframe that starts afresh keeps the hardware decoder, where it opened a new one each time.
- A file now plays before Plays finds the subtitle files beside it. Before, the search on a slow share sometimes held the picture and sound up for seconds.
- After 3 s paused, a local video releases its decoder, and its window stops redrawing at every refresh. Play, a step or the pointer on the controls continues at once.
- However often you move blocks, each block keeps a cell at least as big as the cells of the other blocks. Before, some blocks shrank to slivers.
- The block that a file opens in comes in front. So Space plays or pauses that file, not the block that was in front before.
- MP4 timed text, WebVTT regions and bitmap subtitles (PGS, DVD and DVB) now rise to Settings → Subtitles → Height. They also stay above the controls while the controls show, as other subtitles do.
- The time under the seek bar and its tooltip no longer move sideways as their digits change.
- If you turn off Settings → Appearance → Quit when the last window closes, a window now closes with the last file in it.

## Fixes

- Seeking in MPEG-TS lands on the frame that you asked for, in the player and in casts. Before, it showed the next keyframe, up to a GOP late, and near the end nothing.
- A seek to the end shows the last frame. Before, the frame before it stayed on screen while paused.
- A speed change no longer goes quiet for a moment. Before, the first change away from 1× after an open, a seek or a pause faded in from silence for a few milliseconds.
- HDR credits on black now show with Auto tone mapping. Before, a Dolby Vision shot with broken brightness data sometimes made its credits black.
- A paused picture stays where you sought after you change its filters. Before, a change of deinterlacing, deblocking or gamma right after a seek sometimes took it back.
- Subtitles that you turn off while a file opens stay off. Before, the file's own pick of subtitles sometimes turned them on again.
- On macOS, ⌘A, ⌘C, ⌘V and ⌘X work in the search of the Help menu.

## Changes to know about

- The tone mapping called Video is now called Auto. Settings, the Tone Mapping menu, the reel and `--tone-mapping` use the new name, and its key is `auto`. A settings file that says `video` reads as Auto.
- Settings → Video → Resolution limit now starts at Full. So a new install decodes video at its own size, where 4K showed at 1080p. A limit that you picked stays. A settings file saved with the old 1080p default also stays at 1080p until you pick Full.
- Show chapters and the settings for the time under the seek bar moved to Settings → Playback → Seek bar. Their keys did not change.

## For scripts

- New commands:
  - `block.video.set_upscaling` (`smooth`, `sharp` or `nearest`), `next_upscaling` and `previous_upscaling`, also for a window.
  - `block.video.deinterlace.toggle`, `.on` and `.off`, also for a window and for every window.
  - `block.video.set_deblocking` (`off`, `light` or `strong`), `next_deblocking` and `previous_deblocking`, also for a window and for every window.
  - `block.subtitles.sync`. When it is done, it answers with the speed, the frame rates as `{from, to}` or null, and the delay.
  - `block.console.window.toggle`, `.on` and `.off`.
  - `block.playlist.ls`, `.window.toggle`, `.window.on`, `.window.off`, `.play`, `.move`, `.add`, `.remove` and `.save`. If you give `add` or `save` no paths, it asks in a dialog.
- New events: `block.video.deinterlace.on` and `.off`, `block.console.window.on` and `.off`, `block.playlist.changed`, and `block.playlist.window.on` and `.off`.
- `block.inspect` reports the upscaling in `picture`, `deinterlace`, `deblocking`, `subtitle_speed`, and whether the console window is open.
- New settings: `upscaling`, `deinterlace`, `deblocking`, `icon_color`, `gapless`, `resume_in_playlists` and `seek_preview`. `tone_mapping` takes `auto` where it took `video`.
- If `quit_with_last_window` is off, `block.close` and `block.close_all` also close the window with its last file.
- Links to a command in docs/commands.md and docs/keyboard.md now go to the command. Before, some went to an event with the same id.
