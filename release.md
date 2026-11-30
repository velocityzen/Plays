# Plays — what's new since 0.2.0

## ✨ New features

### Playback
- **The next episode plays on its own**: when a file plays to its end, the next episode in its folder plays: 9 then 10, 09 then 10, S01E09 then S01E10, and on to the next season's first. Turn it off in Settings → Playback → Play the next episode.
- **A countdown to the next file**: over a video's last 15 seconds, a ring beside Next Episode counts down to the next file in the playlist or folder. Click Next Episode to play it now, or the ring's cross to stay on this file. Videos under a minute long don't count down.
- **Your picks carry on to the next file**: the next or previous file plays in the audio and subtitle languages you picked, or with subtitles hidden. It also keeps your audio and subtitle delays where it has none of its own.

### Live streams
- **Seeking back and pausing in any live stream**: RTMP, RTSP and HTTP live streams are recorded as they play, as HLS already could. Pause, seek back as far as is recorded, and press End to go live again.
- **Settings → Playback → Record live streams** sets how much is kept: Off, 512 MB, 1, 2, 4 or 8 GB. The default is 2 GB.

### Subtitles
- **ASS and SSA drawn as libass draws them**:
  - Lines move, fade and change as they show (`\move`, `\fad`, `\fade`, `\t`).
  - Text turns, slants, stretches and blurs (`\frx`, `\fry`, `\frz`, `\fax`, `\fay`, `\org`, `\blur`, `\be`).
  - Drawings (`\p`) show, and lines clip to drawings.
  - Banner and Scroll effects move their lines, and `\kf` and `\K` karaoke sweep across their syllables.
  - Layers keep lines out of each other's way, and lines break and wrap where libass breaks them.
  - Letter spacing, scaling and kerning follow the script.
  - Fonts and sizes can change part way through a line.
  - Fonts come from the script's `[Fonts]` and from a Matroska file's attachments.
  - Colors match the video as the script's YCbCr Matrix says.
- **New subtitle formats**:
  - Files beside a video: TTML and DFXP, MPL2, RealText, JACOsub, Phoenix Japanimation, AQTitle, Spruce STL, SCC, `.webvtt` and `.sup`. Each stream of a `.mks` is a track of its own.
  - Tracks in a video: WebVTT in MP4 and Matroska, TTML in MP4, and CEA-708 captions. CEA-608 captions carried in the video itself (A/53, SCTE-20, DVD) are a track of their own.
- **Each language is its own track** in a VobSub `.idx` and in a SAMI file.
- **Forced subtitles**: a PGS or VobSub track's forced events, such as a film's foreign lines, show on their own when no other subtitles are picked, in the audio's language. Forced only, in the subtitle menu under a bitmap track that's showing, shows just those. Scripts can also use `*.subtitles.forced.toggle`, `.on` and `.off`.
- **VobSub and DVD**: an index's `forced subs: ON`, `custom colors` and `org` are followed, and a DVD's VOB is drawn in the palette of the IFO beside it.
- **WebVTT as the spec lays it out**: cues go in the box their position, size and alignment give. STYLE and REGION blocks style and place cues, in files and in MP4. Color classes color words, and ruby shows after its base.
- **MP4 timed text**: karaoke, links, blinking text, highlights, and text boxes that clip and scroll.
- **The file's own looks in other formats**, with File's own styles on: SRT, SAMI, MicroDVD, WebVTT and MP4 timed text show their sizes, fonts, colors, underlines and strikeouts, and rows line up left or right as they say. SubRip's `{\i1}` and `{\pos}` tags show.
- **Bitmap subtitles from files beside a video** (`.sup`, `.idx`, `.mks`) are drawn into its casts, as its own are.

### HDR and Dolby Vision
- **HDR is tone mapped scene by scene** where HDR10+ or Dolby Vision gives each scene's peak. A dark scene is no longer dimmed for the video's brightest highlight.

### Interface
- **Searchable language lists**: Settings' Add Language menu has a search box. Return adds the first match and Escape closes it. Drag chosen languages by their grip to reorder them.
- **Narrow blocks keep the controls you need most**: when there isn't room, the controls go a group at a time, least needed first, and play always stays.
- **Controls show while you resize a window**, so you can see them fit.
- **Files dragged over a window** light it up with a glow from its edges.
- **Music Mode is now Music**, and Settings' panes are in a new order.

### Mac app
- **Move to Applications**: a Plays opened where it was downloaded offers to move itself to Applications, so it can update itself. Not Now asks again next time.

### Linux
- **Nix**: `nix run github:velocityzen/Plays` runs Plays and `nix profile install github:velocityzen/Plays` installs it, with FFmpeg 9.1 built in. `nix develop` gives a shell with what building it needs, all but Rust.

## 🔧 Improvements
- **ASS outlines and shadows are each drawn as one shape**, on screen, in screenshots and in Picture in Picture. See-through outlines no longer darken where they overlap, and wide ones are smooth.
- **The Outline edge of plain subtitles is smooth**, not eight copies of the text with jagged edges.
- **ASS and SSA scripts are read as libass reads them**: styles, headers, tags, outlines, shadows, boxes, BorderStyle 4, underlines and font metrics.
- **Subtitles cost less to draw**: moving and fading lines are read once, and a frame's subtitles are laid out again only when something changes.
- **Casts show text subtitles as Plays does**, read the same way.
- **PGS subtitles of another shape than the picture** fit it without stretching, and a PGS composition's crop is applied.
- **The console** stays inside its block and above the controls, draws each value beside its label, and scrolls inside its panel.
- **Skip Intro, Skip Credits and Next Episode** show on a note over the picture, as the update note's buttons do.

## 🐛 Fixes
- Next Episode went from `1.mkv` to `10.mkv` before `2.mkv`, and to `3.mkv` where there's no `2.mkv`.
- At a subtitle size other than 100%, a karaoke template's effects drifted off their syllables and signs shrank where they stood.
- While the controls showed, lines placed by `\pos` or `\move` stayed under them as the bottom lines moved up.
- With File's own styles off, positioned lines lost their place: CEA-608 rows all showed at the top.
- Lines showing together at the bottom were stacked with the first on top.
- CEA-608 captions showed late and briefly, and casts lost the last one.
- A video's own text subtitles in an encoding other than UTF-8 showed nothing.
- A `.sup` file showed nothing, and some VobSub pictures showed with their halves swapped.
- A subtitle line of no length showed until the next one.
- WebVTT files whose cues weren't separated by blank lines showed nothing, or ran one cue into the next, and STYLE rules such as `*::cue(b)` were ignored.
- A literal `{` showed as `\{` in casts.
- An M4A's cover art didn't show when its tag didn't say what kind of picture it was.
- A dragged language or file showed in other windows too.
- On Linux, ALSA's "Found no matching channel map" messages no longer fill the terminal. They go to the debug log.
