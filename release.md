# What is new in Plays since 0.11.0

## ✨ New features

### Sound

- The volume goes up to 200%, and a limiter keeps loud moments from distorting. To go above 100%, raise Maximum volume in Settings → Audio
- An equalizer with 10 bands and 12 presets. Set it for all files in Settings → Audio, or for one file in its own window (⌘E). ⌥⌘E turns it on or off
- Equalizer presets load from files of Equalizer APO, AutoEq, Winamp, foobar2000 and EasyEffects. You can also save your own, and change or delete the default ones
- Night mode makes loud parts quieter and quiet parts louder
- Dialogue boost makes the center channel of 5.1 and 7.1 sound louder, where films have most of their dialogue
- Same loudness plays loud and quiet files equally loud, by their ReplayGain or R128 tags. Plays measures a file that has no tags
- Skip silence plays the pauses in the sound at 4 times the speed, with the picture
- Casts have the sound effects too. Only another Plays also skips silence

Night mode, Dialogue boost, Same loudness and Skip silence are in the Audio menu. Plays keeps them with each file.

### A-B loop and clips

- A-B Loop repeats a part of a file. The `;` key sets its start (A) and the `'` key sets its end (B). ⇧L turns the loop on or off, and ⌥⇧L clears both points
- You can drag A and B on the seek bar, and the seek handle snaps to them
- Playback → Save Clip… saves the part between A and B as a file of its own, with the sound and subtitle tracks that its format can hold
- A clip is a copy in the quality of the file, or it is exact, from A to B. An exact clip needs a hardware encoder

### Roon

- Cast music to the outputs of a Roon Server. Enable Plays in Roon first, in Settings → Extensions there
- Roon gets each song as its own file, bit for bit. If it refuses a file, Plays sends that song as a WAV
- Roon shows the title, artist, album and cover, and goes on to the next song of your playlist

### Windows and screens

- Your open windows come back at launch, paused, with their blocks and playlists. This also works after an update or a crash
- In full screen, the screen can refresh in step with the video, such as at 48 Hz for a film. Turn on Match refresh rate in Settings → Video. It works on macOS, and on Linux with X11, Sway or Hyprland
- A right click on the Dock icon shows what plays, with the same controls as the menu bar icon (macOS)

### And more

- Media keys, the buttons of headphones and the media controls of the system control Plays. It shows in Now Playing on macOS, and through MPRIS on Linux
- If you go back to hear a line again, subtitles that are off show for a while
- Copy Screenshot (⌃Z) copies the frame to the clipboard, with no file
- Saved file settings, in Settings → Playback, clears the positions, tracks, delays and adjustments that Plays saved for all files

## 🔧 Improvements

- Install Command Line Tool can ask for an administrator's password and make the link itself, where it only showed a command to copy (macOS)

## 🐛 Fixes

- A video with Loop on no longer counts down to the next episode
- After you change the speed, the picture stays with the sound on an output that plays later, such as an AirPlay speaker
- If Move to Applications fails, the Plays that was there stays in its place (macOS)
- With several monitors, a window draws at the refresh rate of its own monitor, not of the first one (Linux with X11)
- What you copy with a click reaches the clipboard, also after another app copied something (Linux with Wayland)

## 🔒 Security

- Another program can no longer cut Plays off from D-Bus, the message bus of the desktop, with one message (Linux, RUSTSEC-2026-0724)

## Changes to know about

- Master volume in Settings is now Maximum volume, the highest point of each volume slider. Plays does not read the old value, so the maximum starts at 100%
- If you do not want your windows back at launch, turn off Bring back windows at launch in Settings → Windows
- If you do not want subtitles after you go back, turn off Show after going back in Settings → Subtitles

## For scripts

- New commands for the A-B loop: `block.playback.ab_loop.toggle`, `.on`, `.off`, `.set_a`, `.set_b` and `.clear`
- New commands for clips and screenshots: `block.playback.save_clip`, `block.playback.stop_clip` and `block.video.copy_screenshot`
- New commands for sound: `.toggle`, `.on` and `.off` of `block.audio.night_mode`, `.dialogue_boost`, `.same_loudness`, `.skip_silence`, `.equalizer` and `.equalizer.window`
- More commands of `block.audio.equalizer`: `.set_band`, `.set_preset`, `.save_preset`, `.load_preset` and `.use_settings`
- The commands for the A-B loop and for sound also work for `window` and `app`, except `.equalizer.window`, `.save_preset` and `.load_preset`
- New commands for presets: `app.equalizer.ls`, `.save_preset`, `.load_preset`, `.delete_preset`, `.reveal_presets` and `.add_default_presets`
- New command: `app.clear_saved_file_settings`
- New events: `.on` and `.off` of the A-B loop, of each sound effect and of the equalizer window, `block.playback.ab_loop_changed`, `block.audio.equalizer_changed` and `app.equalizer.presets_changed`
- New settings: `max_volume`, `same_loudness`, `equalizer.on`, `equalizer.bands`, `match_refresh_rate`, `bring_back_windows`, `recap_subtitles` and `casting.look_with.Roon`
- The setting `master_volume` is gone
- `plays preset FILE…` prints the bands of equalizer preset files, with `--json` as JSON
- `set_volume` takes 0 to 200, and stops at the maximum volume. Volumes in `block.inspect` and in events go up to 200 too
- `block.inspect` has the new fields `ab_loop`, `effects` and `saving_clip`
- `cast.ls` lists the outputs of a Roon Server, with `music` in `shows`
- The `source` of `app.command_run` can be `system`, for a command from the media keys, headphones or the media controls of the system
