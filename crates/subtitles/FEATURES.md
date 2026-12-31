# Subtitles: features and open work

This file lists, for each format, what the crate reads and draws, and what is
still open with its Linear ticket.

FFmpeg 9.1 decodes the subtitles. Text arrives in the crate as ASS events or as
plain text, and bitmaps arrive as palette indices. The crate reads some formats
directly from the packets of FFmpeg, as their sections say.

These rules apply to all text:

- A line without a duration in a text file does not show, on screen and in a
  cast. In a Matroska file, it shows until the next line, and for a short time
  in a cast.
- Lines that show at the same time do not cover each other. At the bottom, the
  first line is the lowest. At the top and in the middle, the lines go down.
  This is the order of libass and of the WebVTT specification. It does not
  apply to ASS lines with file styles, which have their own rules below.
- The outline from the settings is one shape around all rows of a line. On
  Windows, the outline on screen consists of copies of the text (MM-664).

## ASS and SSA

Read, file:

- Sections by the start of their name, and byte order marks
- Whole numbers, colors and flags with the rules of libass
- PlayResX and PlayResY. If one is missing, the crate calculates it from the
  other in whole numbers. If both are missing, they are 384×288.
- WrapStyle, ScriptType, Kerning, YCbCr Matrix, LayoutResX and LayoutResY
- ScaledBorderAndShadow. If it is missing, the value is yes for scripts with
  their own Format lines, and for the conversions of FFmpeg.
- `[Fonts]`, with the uuencoding of libass

Read, styles:

- `[V4+ Styles]` and `[V4 Styles]` with the fields of their Format line. If
  there is none, they have the standard fields.
- Name, font, size, four colors, bold, italic, underline, strikeout, ScaleX,
  ScaleY, Spacing, Angle, BorderStyle 1, 3 and 4, outline, shadow, alignment
  (also the numbers of SSA), and margins
- For SSA: the back color for outlines, shadows that are half transparent, and
  AlphaLevel
- The style of a line and of `\r`, by name with the rules of libass. If several
  styles have the name, the last one applies. If none has it, the last Default
  applies.

Read, events:

- Events with the fields of their Format line, or with those of FFmpeg
- Margins of the event, Layer, and ReadOrder. A repeated event shows once.
- `\N`, `\n`, `\h`, `\{`, `\}` and override blocks. The crate ignores unknown
  tags, and keeps empty lines.
- Drawings with `\p` and a scale, and `\pbo`. A drawing ends at the next brace,
  or at the end of the text. If there is no script, the crate ignores drawings.
- Effects `Banner`, `Scroll up` and `Scroll down`, with the rules of libass. A
  banner wraps only at line breaks. The crate ignores its fade width.

Read, tags. Their arguments, numbers and colors follow the rules of libass:

- Font: `\fn` (also after an `@`), `\fs`, `\fs+`, `\fs-`, `\fscx`, `\fscy`,
  `\fsc`, `\fsp`, `\b` with weights, `\i`, `\u`, `\s`, `\r`, `\rStyle`
- Color: `\c`, `\1c` to `\4c`, `\alpha`, `\1a` to `\4a`
- Outline and shadow: `\bord`, `\xbord`, `\ybord`, `\shad`, `\xshad`, `\yshad`
- Position: `\an`, `\a`, `\pos`, `\move`, `\q`, and the first `\org`
- Rotation and slant: `\frx`, `\fry`, `\frz`, `\fr`, `\fax`, `\fay`
- Blur: `\blur` up to 100, and `\be` up to 127, with the rounding of VSFilter
- Clip: `\clip` and `\iclip` with a rectangle, or with a drawing that can have
  a scale. The first drawing applies.
- Fade: `\fad` and `\fade`
- Transition: `\t` for colors, transparency, sizes, scales, spacing, angles,
  slants, outlines, shadows, blurs and clips. Other tags in it apply
  immediately.
- Karaoke: `\k`, `\ko`, `\kf`, `\K` and `\kt`, with the timing of libass, also
  for negative lengths

Drawn, layout:

- The coordinates of the script apply to the picture. If you rotate or crop the
  picture, the subtitles change with it.
- The height of a line is the sum of the OS/2 win ascent and win descent of its
  font, and the baseline is at the win ascent. If the sum is zero, the ascent
  and the descent apply.
- A row without letters has half the height of the font of its line break. A
  row of spaces has the height of the spaces. A line break at the end of a line
  does not create a row.
- The position comes from the alignment and the margins, or from `\pos` and
  `\move`
- Lines wrap at spaces. WrapStyle 0 makes the rows even, with the wider row
  above, and WrapStyle 3 with the wider row below. WrapStyle 1 fills each row,
  and WrapStyle 2 does not wrap.
- The order is Layer, then ReadOrder
- Lines of the same layer that overlap horizontally, including their outlines,
  move apart. They move up from the bottom, or down from the top and the
  middle, and then keep their place. Lines with `\pos`, `\move`, `\t` or `\org`
  do not move.
- Runs go from left to right for all scripts, and each run is a paragraph from
  left to right. If letters from right to left have spacing, each letter is a
  run. If the Encoding of the style or `\fe` is -1, the whole line is one
  paragraph.
- `\fscx` multiplies the spacing between letters. The spacing also applies
  after the last letter, and turns ligatures off.
- If negative spacing makes a row narrower than zero, its position and rotation
  use the negative width. A drawing has no spacing.
- Letters have kerning only for scripts that turn Kerning on

Drawn, fonts:

- Fonts from `[Fonts]` and from the attachments of the file (`Fonts`), with
  each font of a collection, come before the installed fonts
- The name can be the family, the full name or the PostScript name, in upper or
  lower case
- Each font from a file has a name for its track only, which comes from its
  family (`sfnt.rs`). Other subtitles cannot find the font, and a `FontLoader`
  adds it only once.
- Each run has its own font and size, on the baseline of its row. The size is
  `\fs` multiplied by `\fscy`. If `\fscy` is zero, the size is `\fs`. The size
  sets the sum of win ascent and win descent, and is at most the height of the
  picture.
- The width of letters changes by `\fscx` divided by `\fscy`, at their origin.
  The largest factor is 1,000. If a scale is zero, the letters do not show. If
  `\fscx` is zero, they also have no width.

Drawn, shapes:

- Shadow, outline and fill
- The colors change from the encoding in YCbCr Matrix to the encoding of the
  picture (`Framing::ycbcr`), as in mpv. If the value is None, empty, unknown
  or missing, the colors stay the same. If the picture is not Y'CbCr, they also
  stay the same.
- Underline and strikeout. The font sets their position and their thickness.
  They are as wide as each letter without its spacing. They have the outline
  and the shadow of the text, and are not under drawings.
- The outline is one shape, which an ellipse makes larger. It has a hole under
  a fill that is transparent or fades. The shadow has the shape of the text
  with its outline.
- The outline of an emoji has the color of the outline in casts on Linux. In
  all other cases, it has the colors of the emoji.
- On screen on Windows, outlines and shadows are copies of the text
- Each run has its own outline and shadow, with separate horizontal and
  vertical widths. The unit is a pixel of the canvas, the LayoutRes or the
  video.
- BorderStyle 3 draws a box behind each run with an outline or a shadow. The
  box is as high as the letters, and has its own color. Each side of each row
  has its own width of at least one pixel. The scale applies twice, as in
  VSFilter.
- BorderStyle 4 draws one box behind the line with its outlines. The shadow
  sets the size of its border.
- Rotation and slant follow libass, around `\org` or the point of the
  alignment. Each run has its own projection, and a drawing slants from its
  top. The distance of a shadow starts at the final position of its line. Parts
  behind the eye do not show.
- Blur follows libass, separately for the outline and the shadow of each run.
  For a run without an outline, and for BorderStyle 3, the fill is blurred too.
  `\blur` is a Gaussian blur that ends at three deviations. The passes of `\be`
  with [1 2 1] follow. The unit is a pixel of the LayoutRes or the video, and
  the blur stays inside the clip.
- The gpui fork draws projections and blurs on screen, in screenshots, in
  Picture in Picture and in casts on macOS. Casts on Linux draw them
  separately, with the same blur.
- Clips to rectangles and drawings apply on screen, in screenshots and in
  Picture in Picture. The edge pixels of a drawing are partly transparent, and
  its fill follows libass.
- Drawings have the size that they have in libass, and are part of the text.
  Their width is the horizontal range of their points. Their height above the
  baseline is reduced by `\pbo`. They use the scale of the script, not the size
  from the settings. Fill, outline, shadow, box, karaoke and clip work as for
  letters.

Drawn, movement:

- `\kf` and `\K` fill the text as in libass 0.17. The fill starts at the
  leftmost ink. Its length is the distance from the start of the first letter
  to the end of the last one.
- If a row, a change of style or a drawing divides a syllable, only the first
  part is filled gradually. The other parts change at the end.
- The color of text that is not sung yet does not show behind text that is sung
- Banners move horizontally, and scrolls move up or down between their two
  heights. They move one unit for each delay, in whole pixels of the LayoutRes
  or the video. Other lines never move them.
- Karaoke, moves, fades and transitions are calculated for each moment, from
  lines that are read once

Different on purpose:

- The size from the settings also changes ASS text, but not lines with `\pos`
  or `\move`. In styles for karaoke and signs, most lines have one of these
  tags. The size does not change any line of such a style.
- A line is at most as high as the picture, and wraps at a quarter of its width
  or more
- Lines at the bottom move above the controls. If a line with a position is in
  the way of the controls or of the moved lines, it moves by the same distance.
- Lines without a position stay in the visible part of a cropped picture
- If a font is missing, the font from the settings replaces it
- If file styles are off, lines with a position, a clip or a scroll become
  normal lines. A line with `\pos` goes to the third of the picture that
  contains its position.
- Text with a position can be outside of the video
- The edge of a `\kf` fill rotates and slants with its letters. In libass, it
  is always vertical.
- Where transparent boxes of one color overlap in a line, they do not become
  darker. On screen on Windows, they do.
- If `\fsp` moves letters apart, vowel points and accents stay on their
  letters. In libass, they move apart too.

Open:

- MM-664: outlines and shadows as one shape, and blurs, on screen on Windows
- MM-603: `@` fonts, Language

## SubRip (SRT)

Read from the original text, not from the conversion of FFmpeg:

- Text, line breaks, `<br>`, `<b>`, `<i>`, `<u>` and `<s>`
- `<font color>`, `<font face>` and `<font size>`, with file styles on. The
  size 18 is the normal size, as in the ASS conversion.
- ASS override blocks: `{\anN}` for the top, the middle or the bottom, and for
  the left, the center or the right, `{\i1}` and `{\pos}`
- `{y:}` and `{c:}` from MicroDVD, entities, and braces that are not tags
- The coordinates `X1:` to `Y2:`, for the third of the picture that contains
  them
- Files and tracks in other encodings, on screen and in casts

Written for DLNA casts: words, italics and bold. Tags open and close on each
line, and there are no empty lines.

Different on purpose:

- A line has one size, which is the size of its first letter

## WebVTT

Read from the original text, not from the decoder of FFmpeg:

- Text, `<b>`, `<i>`, `<u>`, and character references
- The default color classes on all elements, with file styles on. Classes with
  `bg_` color the background.
- `<v>` and `<lang>`, of which only the words show
- Several spaces become one, as with `pre-line`

The crate reads a whole file as a browser does, not as the demuxer of FFmpeg
does:

- A block ends at an empty line, or at a line with an arrow
- A line STYLE or REGION before the first cue starts its block
- The first line of a block with a cue is the identifier of the cue
- Timestamps follow the specification
- If cues start at the same time, the cue that ends last comes first
- Lines end with CR, LF or both

FFmpeg ignores the STYLE blocks of a file, so the crate reads them from the
file. They come after the default classes, and need file styles:

- Selectors: `::cue`, and `::cue()` with the name of an element, classes,
  `[voice]`, `[lang]`, or the `#id` of a cue. Before it, there can be a
  selector for the video element (`*`, `*|*`, `|*`, `:not()`).
- Order: specificity, then position in the file
- Properties: `color`, `background` and `background-color` with transparency,
  `font-weight`, `font-style`, `text-decoration`, `font-size` (`%`, `em`,
  `rem`, `vh`, keywords), and the first font of `font-family`

Drawn and cast:

- The box of each cue, from `line`, `position`, `size` and `align`. `line` is a
  number of rows from the top or the bottom, or a percentage.
- Boxes move apart as the specification says

FFmpeg also ignores the REGION blocks of a file, so the crate reads `id`,
`width`, `lines`, `regionanchor` and `viewportanchor` from the file. The cues
of a region start at its bottom, with the newest cue last, and the top of the
region cuts them off. `position`, `size` and `align` apply inside the region.
If `vertical`, `line` or `size` follows `region` in a cue, the cue is not in
the region, as the specification says.

In MP4 (`wvtt`), FFmpeg reads the track as data. In Matroska (`S_TEXT/WEBVTT`),
it does not know the format. For both, the crate reads the identifier, the
settings and the text of each cue from the packets. It reads the header of a
Matroska track like the header of a file. FFmpeg ignores the header of an MP4
track (`vttC`). If the source is a file, the crate reads the header from its
`moov`.

Written for casts: words, italics and bold, with escaped characters. Each cue
is in its box, or else in its row and column.

Different on purpose:

- Rows are counted between the other text at the top and at the bottom, and
  above the controls while they show
- A box without `position` or `size` has the width at which other text wraps
- The rows of a region have the height of other text. The crate ignores the
  animation of `scroll:up`, so cues move up immediately.
- A cue in a region goes to a receiver with `line`, `position` and `size`, at
  the bottom of the region. The receiver puts the cues above each other.
- Ruby text is in parentheses after its base, because a row has one size
- A cue has one size, which is the size of its first letter. The crate ignores
  sizes in `px`.
- A generic font family, or a family that is not installed, becomes the font
  from the settings
- Timestamps inside a cue are ignored, and therefore also `:past` and `:future`
- Rules for an element inside or next to another one are ignored

Open:

- MM-631: `vertical`, which is horizontal for now

## MP4 timed text (mov_text, tx3g)

The crate reads the packets itself (`mov_text`), because the decoder of FFmpeg
reads only styles and highlights:

- Text in UTF-8 or UTF-16, line breaks, and braces and backslashes as normal
  text
- Style records with bold, italic, underline, color, font and size, with file
  styles on. Sizes are relative to the default style.
- The default style with bold, italic, underline, color and justification, and
  the font table
- Highlights in their color, or else with inverted colors
- Karaoke, continuous or not, with one cue for each change
- Links, which are blue with an underline
- Blinking text, which is invisible for half of each second, for at most two
  minutes
- The text box of a sample (`tbox`) or the default box, at the position of the
  track in the `moov` of the file. The box cuts off and justifies the text.
- Scrolling in and out, up, down, left or right, at a constant speed, with the
  delay from `dlay`

FFmpeg decodes the text format of QuickTime (`text`).

Different on purpose:

- Blinking text leaves no empty space while it is invisible
- A sample has one size, which is the size of its first letter
- Text that scrolls horizontally is on one row
- A cast does not scroll, and shows the text in its box

Ignored: wrapping (`twrp`), the background of the text box, and the flag for
the fill region.

Open:

- MM-631: vertical text, which is horizontal for now

## SubViewer, MicroDVD, MPSub and other plain-text formats

- Text, line breaks, and `{` as a normal character
- MicroDVD: italic, bold, underline, strikeout, colors, fonts and sizes, with
  file styles on. Sizes are relative to the default size. `{P:0}` is at the
  top, and `{o:}` selects a third of the picture.
- MicroDVD: the line with the frame rate, or else the frame rate of the video,
  and the line `{DEFAULT}` with italic, bold, underline, color and `{P:}`
- MPL2 (`.mpl`, `.mpl2`), RealText, JACOsub, Phoenix Japanimation, AQTitle and
  Spruce STL, as FFmpeg reads them

Different on purpose:

- A line has one size, which is the size of its first letter

## SAMI

Read from the original text, not from the decoder of FFmpeg, on screen and in
casts:

- Text, `<BR>`, `<b>`, `<i>`, `<u>` and `<s>`
- `<font color>`, `<font face>` and `<font size>`, with file styles on and the
  sizes of SubRip
- Entities and ASS blocks, as in SubRip
- Source, as a line in italics
- `&nbsp;`, which removes the text
- One track for each class to which STYLE gives a language. A cue shows until
  the next SYNC of its class.
- Encodings

## CEA-608

Read as separate tracks (MP4 `c608`, MXF) and from `.scc` files:

- Words, and rows and columns for a third of the picture
- Italics, underline, and colors with file styles on
- CC1, with pop-on, roll-up and paint-on captions
- Each caption shows until the next one, on screen and in casts

Read from the packets of a video, like the decoders of FFmpeg, in the order in
which the pictures show:

- A/53 in the SEI of H.264 and HEVC, and in the user data of MPEG-2
- SCTE-20, and the captions of a DVD
- The track appears after the first packet with captions, on screen and in
  casts

## CEA-708

FFmpeg has no decoder for this format. The crate reads it from the packets of a
video, like CEA-608, and decodes it, on screen and in casts:

- The windows of service 1, at their position on the grid for 16:9 or 4:3. The
  window with the highest priority comes last.
- Rows and columns, the position of the pen, carriage returns that scroll,
  backspace, clear, hide, toggle and delete
- Italics, underline, and colors with file styles on
- Characters from G0, G1, G2 and G3, and 16-bit characters
- The track appears after service 1 writes something

Ignored: delays (DLY, DLC), effects, fills, borders, fonts, sizes, and other
services.

## PGS

- Objects at their position on the canvas
- YCbCr palettes, with BT.709 above 576 lines and BT.601 for other sizes, and
  palettes that fade
- Only the visible part of a cropped object, from the composition, which FFmpeg
  does not apply
- A canvas with another aspect ratio, which has the height of the picture and
  is in the center. It can be over the black bars at the sides. For SD video,
  it uses the pixels of the video.
- On screen, in screenshots, in Picture in Picture and drawn into casts
- `.sup` files, with their segments in the correct order
- Only the forced events of a selected track, or of the language of the sound

## VobSub

- The palette, the size, the delay, the language and the title from the `.idx`
  file, with one track for each language
- HD palettes, 16 levels of transparency, `forced subs`, `custom colors` and
  `org` (`bitmap/vobsub.rs`)
- The VOB files of a DVD title set, with the palette from the IFO file
- On screen and in casts, also from an `.idx` file
- Only the forced events, also for an index that does not list them

## DVB

- Regions at the position from the display window
- Color tables and time limits
- 720×576 without a display definition
- On screen and in casts

## TTML

FFmpeg does not read `.ttml` and `.dfxp` files. The crate reads such files next
to the video:

- The namespaces of TTML 1, TTML 2 and DFXP. IMSC and EBU-TT-D count as TTML
- UTF-8, UTF-16, or else Latin-1
- The language from the `xml:lang` of the root

Time:

- `begin`, `end` and `dur` of `body`, `div`, `p` and `span`, inside the time of
  their parents, and one after another in a `seq`
- Clock times, also with frames and sub-frames, and offsets in `h`, `m`, `s`,
  `ms`, `f` and `t`, with `ttp:frameRate`, `frameRateMultiplier`,
  `subFrameRate` and `tickRate`
- The text changes when a paragraph or a span starts or ends

Style, from referenced styles, regions and the elements themselves:

- `tts:color`, `backgroundColor`, `fontSize` (cells, pixels, percentages, `em`)
  and the first font of `fontFamily`, with file styles on
- `fontWeight`, `fontStyle`, `textDecoration`, `textAlign`, `visibility` and
  `display`
- Spaces with the rules of `xml:space`, and `<br/>`

Position, on screen and in casts:

- `tts:origin` and `tts:extent` of a region, in percentages, in pixels of the
  `tts:extent` of the root, or in cells of `ttp:cellResolution`
- `tts:displayAlign`. The paragraphs of a region are one text in its box

In MP4, FFmpeg demuxes the tracks (`stpp`, and `dfxp` in ISMV), but cannot
decode them. Each sample is a document with the time of the track, or with the
start of the sample as zero in ISMV. The end of the sample cuts it off.

Different on purpose:

- A paragraph without a region, or with a region without a valid position, is
  at the bottom center, like other text
- The background of a paragraph is behind its text, not behind its block
- Hidden text leaves no empty space
- The text of a region has one size, which is the size of its first letter
- A generic font family, or a family that is not installed, becomes the font
  from the settings
- The background of a region, `set`, images and metadata are ignored

## Not read

- Teletext, ARIB: MM-632
- HDMV TextST: MM-633

## The crate

`BENCHMARKS.md` contains the measured allocations, bytes and times. The stream
server also uses this crate to read text and to write cues.
