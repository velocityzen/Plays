# What is new in Plays since 0.12.0

## ✨ New features

### Finder (macOS)

- Quick Look with Plays: press the space key on an MKV, WebM, AVI, WMV, M4V, 3GP, MPG or AVCHD file in Finder, and it plays with sound. HDR, Dolby Vision and rotation look as they do in Plays
- The preview has the same bar as the previews of macOS, with buttons that go back or forward 15 seconds. It also has a volume, and menus for the audio track, the subtitles and the speed
- A badge in the preview names the kind of HDR, such as HDR10+ or Dolby Vision 8.1
- The preview of a song, such as an APE or WMA file, shows its cover, title and artist. A damaged file shows why it cannot play
- Get Info shows the codecs, HDR, tracks and chapters of files that macOS cannot read, such as MKV, WebM, AVI, WMV and Ogg. Look under More Info
- Get Info can show the same for MP4, MOV, M4V, 3GP and MPG files. Turn on Show video details in Get Info, in Settings → Playback

### AppleScript and Shortcuts (macOS)

- AppleScript can open, play, pause and close files, and go to the next or previous one. It can also read and change the position, volume and speed. To see all of it, open the dictionary of Plays in Script Editor
- Shortcuts, Spotlight and Siri have eight actions: Open File or URL, Play, Pause, Go to Time, Set Volume, Take Screenshot, Get What Plays Now and Run Command. They need macOS 13 or later
- Both can run any command of Plays by its id

To use them, turn on Allow control from the command line in Settings → Command Line.

## 🔧 Improvements

- The picture over the seek bar follows the pointer while it moves. Before, it froze until the pointer stopped

## Changes to know about

- macOS always shows MP4 and MOV files with its own preview, so the space key does not use Plays for them
- Show video details in Get Info is off at first, because it changes your files. Plays writes the details beside the content of each such file that you open. The content and the modification date stay the same
- Allow control from the command line now also allows AppleScript and Shortcuts. If it is on already, they work at once

## For scripts

- `block.video.take_screenshot` returns the `path` of the file once it is saved, or says why there is none. Before, it returned nothing
- For Dolby Vision profile 7, `plays info` names the kind of the second layer: full (FEL) or minimal (MEL). With `--json`, it is the new field `enhancement` of a video
- The `source` of `app.command_run` can be `applescript` or `shortcuts`
- New setting: `get_info_details`
