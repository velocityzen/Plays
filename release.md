# What is new in Plays since 0.13.0

## New features

### Picture

- Debanding smooths the bands and patches in flat areas of a video, such as a sky. It is off at first
- Light smooths the smallest steps between shades. Strong also smooths larger steps, but it can smooth faint texture too
- For all files, set Debanding in Settings → Video. For one file, use the menu Video → Debanding
- Screenshots have debanding too. If Plays converts the video of a cast, or casts to another Plays, the cast also has it

### Finder (macOS)

- If Plays is the default player for a sound format, Quick Look plays the files of that format with Plays. This works for AAC, AIFF, FLAC, M4A, M4B, MP2, MP3, OGG, Opus and WAV
- To pick the formats, open Settings → Default Player
- The preview of a song also shows its album

## Improvements

- SDR video (video without HDR) keeps its full color depth until the screen shows it. Before, Plays rounded the colors to 8 bits, and this made some bands stronger (macOS)
- SDR video has smoother gradients in windows with 8 bits for each color (Linux)
- If Finder loads a preview again while it shows, the preview continues at the same position. It keeps the tracks and the speed (macOS)

## Fixes

- If subtitles are off and you go back to hear a line again, Plays shows the subtitles that you had last. Before, it often showed the first track of the file
- Screenshots have the same deinterlacing and deblocking as the video. Deinterlacing removes the combed lines from TV video. Deblocking smooths the blocks in old video
- If you change the deblocking, the deinterlacing or the gamma while a video is paused, the same frame stays. Before, the video sometimes went back one frame
- If you double-click the video to go to full screen or back, a hidden pointer no longer flickers (macOS)
- If a window shrinks and a hidden pointer is then outside it, the pointer shows again (macOS)
- If Plays synced the subtitles to the speech and made them faster, a cast no longer misses lines. An example is a change from 24 to 25 fps
- If Plays is slow to answer another Plays that casts to it, the app no longer freezes. Before, it froze for up to 5 seconds

## Changes to know about

- This update clears two saved choices of a file: subtitles off, and only forced subtitles. Forced subtitles are the lines for foreign speech. The positions and the audio tracks stay, and Plays keeps your new choices
- If you change the default player outside Plays, start Plays again, or open Settings → Default Player. The sound previews then follow the change (macOS)
- After this update, the volume of the Quick Look previews starts at 100%. Plays then keeps the volume that you set (macOS)

## For scripts

- New commands: `block.video.set_debanding`, `.next_debanding` and `.previous_debanding`. They also work for `window` and `app`
- `block.inspect` has the new field `debanding` in `picture`
- `plays screenshot` uses the settings `deinterlace`, `deblocking` and `debanding`
- New setting: `debanding`
