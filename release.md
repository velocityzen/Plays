# Plays — what's new since 0.4.1

## ✨ New features

### HDR
- **HDR fitted by the video's own curves**: HDR10+ is fitted to your screen by the curve made for each scene, and Dolby Vision by each shot's curve with its colorist's trims, so bright scenes keep the look they were graded for. A video with neither uses BT.2390. This works on macOS and Linux, in screenshots, and in casts to SDR TVs.
- **ProRes RAW plays developed, as HDR**: each frame is developed as the camera's settings in it say, its white balance, colors and exposure, and shows as HDR video, the scene's white at 203 nits and its highlights as bright as the camera kept them, tone mapped on an SDR screen as other HDR is. A highlight past white in a color or two keeps its hue, where clipping would have turned it white or yellow, and one the sensor clipped in every color is white, never pink. It shows cropped as its camera says, at 4096×2160 rather than the 4112×2176 it's stored at, and screenshots develop it too. `plays info` and the console say both how it's stored and what it develops into: 10-bit 4:2:0 BT.2020 PQ, HDR10, the camera's peak its MaxCLL. With hardware decoding on, it develops on the GPU, on macOS and Linux, once a frame however often it's drawn, leaving the CPU free: 1.7 ms of an M4 Max's GPU for a 4K frame, 8 ms for 8K. Otherwise, in Picture in Picture and for screenshots it develops on the CPU, the same. Before, it showed undeveloped, as the sensor recorded it.
- **Pick how each video fits HDR**: B and Shift+B go through Video (its own curves), BT.2390, Dolby, Dolby 203 and Reinhard for the block in front, each one kept from file to file. Video → Tone Mapping lists them, and Settings → Video → Tone mapping sets the one every block starts with.

### Video with alpha
- **See-through video shows as it's meant to**: ProRes 4444 and other video with alpha shows over a grey checkerboard, as image editors show it, where its alpha was dropped before. Settings → Video → Transparency picks the checkerboard, a color, or See-through, which shows what's behind the window there and all around the picture, with no black bars.
- **Panels over see-through video let what's behind the window through**: the controls, console, notes and menus darken and tint what shows through them, as they do the video, where they were solid black. Frosted and Tint panels frost it, on macOS and under KDE Plasma on Linux. Glass and Glow panels lay macOS's own glass over it, which bends it along their edges, on macOS 26 and later, and frost it on earlier macOS and under KDE Plasma.
- **Screenshots keep the alpha**: a screenshot of video with alpha is a PNG with its alpha, even with JPEG picked in Settings, from the app and `plays screenshot`. A `.jpg` named with `-o` gets the picture over black.

### Shortcuts
- **Every list is a letter forward and Shift and the letter back**: S for subtitles, W for the audio track, V for the video track, X for the aspect ratio, C for the crop and B for tone mapping. Each rolls the Switcher, a reel over the video that shows what you picked between the choices either side.
- **] and [ roll the speeds on the Switcher too**, stopping at 0.25× and 4×.
- **H shows the video and nothing else**: Video Only hides every panel and note over the video and the window's own buttons, the traffic lights on macOS and the toolbar and window buttons on Linux, whatever the mouse does, till H is pressed again, which brings back what showed before. On Linux, the window gets shorter by the toolbar's height meanwhile, so the video still fills it, and grows back after, unless it's maximized, tiled or full screen. Interface → Video Only and the command palette have it too. With a see-through video, only the video shows.
- **Paired keys sit side by side**: A and D move the subtitles earlier and later, Q and E the audio, R and F the subtitles up and down, and = and − make them bigger and smaller.
- **Tooltips on a block's buttons**: rest the mouse on a button for a second to see what it does and its key. A click takes it away, and it never shows over the button's open menu.
- **A keyboard map**: [the keyboard page](https://github.com/velocityzen/Plays/blob/main/docs/keyboard.md) draws every shortcut on a Mac keyboard, the keys alone and with each set of modifiers, and lists them.

### Command line
- **`plays screenshot FILE`** saves a frame of a video without opening Plays: `--at 1:30` for a time or `--at 2000f` for a frame, `-o` for a file or folder, and `--tone-mapping`, `--hdr` or `--sdr` to set the HDR handling for that screenshot instead of using Settings.

## 🔧 Improvements
- **Fit or fill each block on its own**: Video → Fit and Fill pick whether the block in front shows its whole picture or fills the block, cropping the picture's edges. Ctrl+\ switches between them for the block in front, and Ctrl+Shift+\ for every block in the window. Each block keeps its pick from file to file. Settings → Video → Scaling sets what every block starts with, and changing it, or Reset Picture, puts a block back to it.
- **Panels, menus and tooltips fade in and out**: a block's header and controls fade in as the mouse comes over it and out as it goes or rests, the traffic lights with them; all over the video fades out as H shows the video only, and back after; menus fade as they open and close, and tooltips as they show and go. Each comes in 100 ms and goes in 200 ms, from as far as it got.
- **Aspect ratio, crop and speed show on the Switcher** wherever they change, from a key, a menu or a script, rather than as a note.
- **The Switcher stays longer and fits its names**: it shows for 2.5 seconds rather than 1.2, as wide as its longest name, so names aren't cut short where there's room.
- **Go back through a list from the menus**: Previous Video Track, Previous Audio Track, Previous Subtitles, Previous Aspect Ratio and Previous Crop sit beside their Next items.
- **Go to… can clear its recent files** with the Clear button beside its Recent heading.
- **Settings → Appearance → Track switcher is now Switcher**, as it shows every list, not only tracks.
- **Close File is now Close Block**, like the block's other commands.

## 🐛 Fixes
- **ProRes in Matroska decodes on the GPU and shows as HDR**: VideoToolbox decodes ProRes in an MKV file as it does in MOV, and HDR10 the file says, rather than its frames, shows as HDR, not as washed-out SDR.
- **ProRes takes the colors its file says where its frames say none**: ARRI's 4444 XQ decoded in software showed in BT.601's colors rather than its BT.709.
- **Interlaced ProRes that VideoToolbox takes but can't decode shows** with hardware decoding on, decoded in software, where nothing showed.
- **10-bit video converted on the CPU is no longer a shade too dark**, as screenshots of it decoded in software were.
- **A seek in a file that can't be sought shows where it lands**: going back, it lands where the file had been read to and plays on from there. The time had said where it was asked to while the picture showed later, and playing stuck.
- **Show Controls, Top Bar, Switcher, Notes and All in a window or every window show them on every block**, a block that hid its own too, where they left it hidden while the window or Settings showed them already. Hiding them hides them on every block likewise.
- **A stream opens nothing on this computer**: a playlist streamed straight over TCP or UDP could name files on this computer as its segments, and they played, or went to the TV when casting. A stream now reaches only the network, as one over HTTP already did.
- **Shortcuts follow the keys, not the layout**: a shortcut without ⌘ or Ctrl is the key in its place on the keyboard, as [the keyboard page](https://github.com/velocityzen/Plays/blob/main/docs/keyboard.md) draws it, whatever layout is on. With the Russian layout, `~` sped the video up instead of showing the console, and on Linux the key in `/`'s place stepped a frame. ⌘ and Ctrl shortcuts work as before, as in other apps.

## ⚠️ Shortcuts that moved
Shortcuts you changed go back to their defaults, as Settings now keeps them by each command's id: set them again in Settings → Hotkeys.

| Command | Was | Now |
|---|---|---|
| Next subtitles | ⌃⌘S | S |
| Next audio track | ⌃⌘A | W |
| Next video track | ⌃⌘V | V |
| Next aspect ratio | A | X |
| Show/Hide Subtitles | V | ⌘S |
| Subtitles earlier / later | Z / X | A / D |
| Audio earlier / later | ⌃− / ⌃= | Q / E |
| Subtitles bigger / smaller | ⇧G / ⇧F | = / − |
| Move Subtitles Down | ⇧R, T | F |
| Take Screenshot | S | Z |
| Sync All to This Block | ⇧S | J |
| Loop | ⇧⌘L | L |
| Full Screen | F | \ (⌃⌘F still works) |

On Linux, Ctrl+Alt+S, Ctrl+Alt+A and Ctrl+Alt+V became S, W and V, Show/Hide Subtitles is Ctrl+S, and F11 still turns on full screen.

## ⚠️ Worth knowing
- From Plays 0.3 or earlier, the screen settings (sound following the screen, each screen's speakers, black out, full screen over the screen) and saved window positions are no longer read; the rest of its settings are.
- Settings → Video → Scaling is saved as Fit or Fill now. If an earlier Plays had it set to Fill, it's back to Fit once; set it again.

## For scripts
- New commands: `previous_track` for video, audio and subtitles; `previous_aspect_ratio` and `previous_crop`; and `set_tone_mapping`, `next_tone_mapping` and `previous_tone_mapping`, for a block, a window or every one; and `block.fit`, `window.fit` and `app.fit`, given `fit` or `fill`, and `.fit.toggle` for each.
- `block.inspect` gives the block's `fit` and `tone_mapping` with its picture, the tone mapping as `set_tone_mapping` takes its `curve`.
- `app.settings.set` takes `fit` or `fill` for `video_fit`, where it took `contain` or `cover`.
