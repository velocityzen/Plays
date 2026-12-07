# Plays — what's new since 0.5.0

This release develops ProRes RAW properly, in HDR, shows video with transparency, and adds a Video Only mode for when you want nothing on screen but the picture. Playback also uses noticeably less CPU, and a long list of fixes is below.

## ✨ New features

### ProRes RAW

- **ProRes RAW now plays developed, in HDR.** Plays develops each frame using the camera's own settings for white balance, color and exposure, and shows it as HDR video: the scene's white at 203 nits and highlights as bright as the camera captured them. On an SDR screen it's tone mapped like any other HDR video. Before, ProRes RAW showed undeveloped, straight off the sensor.
- **Highlights keep their color.** A highlight that clips in only one or two color channels keeps its hue, where it would otherwise turn white or yellow. A highlight clipped in every channel shows as white, never pink.
- **Developed on the GPU.** With hardware decoding on, frames are developed on the GPU on macOS and Linux, once per frame however often it's redrawn, so the CPU stays free. A 4K frame takes 1.7 ms of an M4 Max's GPU, and 8K takes 8 ms. Without hardware decoding, and in Picture in Picture and screenshots, it's developed on the CPU, with the same result.
- **Shown at the size the camera intended.** ProRes RAW is cropped the way its camera specifies, so it shows at 4096×2160 rather than the 4112×2176 it's stored at. Screenshots are developed too. `plays info` and the console show both how it's stored and what it develops into: 10-bit 4:2:0 BT.2020 PQ (HDR10), with the camera's peak brightness as its MaxCLL.

### Video with transparency

- **Transparent video looks the way it should.** ProRes 4444 and other video with an alpha channel now shows over a grey checkerboard, the way image editors show it. Before, the alpha was simply dropped. In Settings → Video → Transparency you can pick the checkerboard, a solid color, or See-through, which shows whatever is behind the Plays window, in the picture and all around it, with no black bars.
- **Panels let see-through video show through.** Controls, the console, notes and menus darken and tint what's behind them, just as they do over the video, where they used to be solid black. Frosted and Tint panels frost it on macOS and under KDE Plasma on Linux. Glass and Glow panels use macOS's own glass, which bends the background along their edges, on macOS 26 and later. On earlier macOS and under KDE Plasma they frost it instead.
- **Screenshots keep transparency.** A screenshot of video with alpha is a PNG with the alpha intact, even if JPEG is picked in Settings. This works from the app and from `plays screenshot`. If you name a `.jpg` file with `-o`, you get the picture over black.

### Just the video

- **Press H to see only the video.** Video Only hides every panel and note, plus the window's own controls: the traffic lights on macOS, and the toolbar and window buttons on Linux. They stay hidden wherever the mouse goes. Press H again and whatever was showing comes back. On Linux the window gets shorter by the toolbar's height so the video still fills it, then grows back afterward, unless it's maximized, tiled or full screen. You'll also find it under Interface → Video Only and in the command palette. With see-through video, only the video itself shows.
- **Fit or fill, block by block.** Video → Fit shows the whole picture, and Video → Fill fills the block by cropping the edges. Ctrl+\ switches the block in front, and Ctrl+Shift+\ switches every block in the window. Each block remembers its choice from file to file. Settings → Video → Scaling sets what new blocks start with. Changing that setting, or choosing Reset Picture, puts a block back to it.

### Also new

- **Search in Settings → Hotkeys.** Find a command by name, group or keyword, the same way the command palette does, or by its keys, typed as `cmd-o` or `⌘O`. The search box is ready to type into as soon as the pane opens, and Escape clears it.
- **A Help menu.** Sponsor Plays opens Plays' GitHub Sponsors page, and Plays on GitHub opens the repository, both in your browser.

## 🔧 Improvements

- **Playback uses less CPU.** A block's header and controls aren't drawn while they're hidden, and a window redraws only the blocks and sheets that changed. Before, it redrew every block, paused ones included, on every frame. With the mouse away from the video, Plays uses 40% less CPU with one block playing and 26% less with four.
- **Panels, menus and tooltips fade.** A block's header and controls, and the traffic lights with them, fade in when the mouse moves over the block and fade out when it leaves or rests. Everything over the video fades out when you press H and back in afterward. Menus fade as they open and close, and tooltips as they appear and disappear. Fading in takes 100 ms and fading out 200 ms, starting from wherever the fade had got to.
- **Scrubbing does less work.** When you hold a scrub still, Plays reads ahead only for the picture. Before, it read up to 64 MB of audio and then threw it away. At 4K and 8K, frames you scrub past are released without holding up the decoder.
- **Heavily typeset subtitles are lighter on the window.** Each new subtitle line is checked only against lines that start at the same time. Before, it was checked against every line from the last minute, which can be thousands for heavy typesetting, while the window waited to draw.
- **Closing a window doesn't wait on the disk.** Saving the window's position, forgetting a TV's pairing, and removing a file Plays no longer needs all happen off the window's thread. A slow disk or a network home folder used to hold the window up for a frame or more.
- **The casting server runs only when it's needed.** The server Plays uses to send video to TVs now listens only while a cast needs it and stops when none is left. Before, it kept listening from a block's first cast until its last one ended. When nothing is being cast, its connections close too, where a file being sent used to keep going.

## 🐛 Fixes

- **ProRes in MKV files is decoded on the GPU and shows as HDR.** VideoToolbox now decodes ProRes in Matroska files just as it does in MOV. HDR10 that the file declares, rather than its frames, now shows as HDR instead of washed-out SDR.
- **ProRes uses the file's colors when its frames don't name any.** ARRI 4444 XQ decoded in software showed in BT.601 colors instead of its BT.709.
- **Some interlaced ProRes no longer shows a blank picture.** With hardware decoding on, interlaced ProRes that VideoToolbox accepts but can't actually decode is now decoded in software. Before, nothing showed.
- **10-bit video converted on the CPU is no longer slightly too dark.** This affected screenshots of software-decoded video.
- **Seeking in files that can't be sought shows where you really are.** Seeking back lands where the file had been read up to and plays on from there. Before, the time showed the position you asked for while the picture was later, and playback got stuck.
- **Streams can no longer open files on your computer.** A playlist streamed directly over TCP or UDP could list files on your computer as its segments, and Plays would play them, or send them to the TV when casting. Streams now reach only the network, as HTTP streams already did.
- **Show and hide commands apply to every block.** Show Controls, Top Bar, Switcher, Notes and All, for one window or every window, now show them on every block, including blocks that had hidden their own. Before, those blocks stayed hidden if the window or Settings already showed them. Hiding works the same way.
- **Narrow block headers make room in order.** Just like the controls under the seek bar, the header drops the file's details first, then the file extension, then shortens the name. The playlist position always stays. Before, the details never shrank and ran under the buttons.
- **Tooltips no longer cover menus.** A quick click on Tracks or Cast opened the menu, and then the tooltip appeared over it a second later. Clicking now keeps tooltips away until the mouse rests again.
- **A cast stopped as it starts doesn't reach the TV.** Closing its block or quitting Plays right then used to make the TV load it and play a moment before stopping.
- **The list of audio outputs stays current.** Two lookups finishing out of order could bring back an older list, showing an output you'd just unplugged or missing one you'd just plugged in, until the next update.
- **Go to… accepts the same times as `plays screenshot --at`:** seconds, m:ss or h:mm:ss. Before, it read `1e3` as 1000 seconds and accepted `+1:+30`.

## ⚠️ Worth knowing

- Settings → Video → Scaling is now saved as Fit or Fill. If you had it set to Fill in an earlier version, it resets to Fit once, so set it again.

## For scripts

- New commands:
  - `window.video_only.toggle`, `.on` and `.off`, with the events `window.video_only.on` and `.off`. `window.inspect` reports whether Video Only is on.
  - `block.fit`, `window.fit` and `app.fit`, which take `fit` or `fill`, each with a `.fit.toggle`.
  - `app.sponsor` and `app.open_repository`.
- `block.inspect` now includes the block's `fit` and `tone_mapping` alongside its picture. `tone_mapping` uses the same values as `set_tone_mapping`'s `curve`.
- `app.settings.set` takes `fit` or `fill` for `video_fit`, where it used to take `contain` or `cover`.
- `plays info --json` reports what ProRes RAW develops into as `video.developed`, which is null for other video.
- A program that sends lines over the socket faster than Plays handles them now waits once 64 are queued. Before, they piled up without limit and could flood the window.
