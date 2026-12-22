# Subtitles: features and to do

Per format: what's read and drawn, and what's left, by Linear ticket.
FFmpeg 9.1 decodes; text reaches the crate as ASS events or plain text,
bitmaps as palette indices, but what the crate reads from its packets.
A text file's line of no length shows nothing, on screen and cast; a
Matroska block's shows till the next on screen, a while cast.
Lines showing at once, but ASS's under file styles, stack up from the
bottom, the first lowest, and down from the top and middle, as libass
and the WebVTT spec stack them. The settings' outline is one shape round
a line's rows, grown as wide as it is; on screen on Windows, copies of
them (MM-664).

## ASS and SSA

Read:

- sections by how they start, byte order marks; whole numbers, colours
  and flags as libass reads them
- PlayResX and PlayResY, one from the other in whole numbers, 384×288
  without either; WrapStyle; ScriptType; Kerning; YCbCr Matrix
- ScaledBorderAndShadow, without it yes for scripts with Format lines of
  their own and FFmpeg's conversions; LayoutResX and LayoutResY
- `[V4+ Styles]` and `[V4 Styles]` by their Format line, else their own
  fields: name, font, size, four colours, bold, italic, underline,
  strikeout, ScaleX, ScaleY, Spacing, Angle, BorderStyle 1, 3 and 4,
  outline, shadow, alignment (SSA's too), margins
- SSA's back colour for outlines, half see-through shadows, AlphaLevel
- a line's style and `\r`'s by name as libass finds them, the last of a
  name, else the last Default
- events in their Format line's fields, else FFmpeg's; event margins,
  Layer, ReadOrder (a repeated one once)
- `\N`, `\n`, `\h`, `\{`, `\}`, override blocks; unknown tags passed over;
  empty lines kept
- `\p` drawings, at a scale, each to the next brace, an unclosed one too;
  `\pbo`; skipped without a script
- tags' arguments, numbers and colours as libass reads them
- `\fn` (past an `@`) `\fs` `\fs+` `\fs-` `\fscx` `\fscy` `\fsc` `\fsp`
  `\b` and weights `\i` `\u` `\s` `\r` `\rStyle`
- `\c` `\1c`–`\4c` `\alpha` `\1a`–`\4a` `\bord` `\xbord` `\ybord` `\shad`
  `\xshad` `\yshad`
- `\an` `\a` `\pos` `\move` `\q`; `\org`, the first
- `\frx` `\fry` `\frz` `\fr` `\fax` `\fay`
- `\blur`, 100 at most; `\be`, rounded as VSFilter rounds it, 127 at most
- `\clip` `\iclip`: rectangles; drawings, at a scale, the first of them
- `\fad` `\fade`
- `\t` on colours, alphas, sizes, scales, spacing, angles, slants,
  outlines, shadows, blurs and clips; other tags in it at once
- `\k` `\ko` `\kf` `\K` `\kt`, timed as libass times them, lengths less
  than none too
- Effects: `Banner`, `Scroll up`, `Scroll down`, as libass reads them; a
  banner wraps only at line breaks, its fade width passed over
- `[Fonts]`, uuencoded as libass decodes it

Drawn:

- in script coordinates on the picture, turned and cropped with it
- a line as tall as its font's OS/2 win ascent and descent, its baseline
  the win ascent down, or its ascent and descent where those add up to
  none
- a row without letters half as tall as its line break's font, one of
  spaces as tall as theirs; no row after a line's last break
- placed by alignment and margins, or `\pos` and `\move`
- wrapped at spaces: rows evened, wider above (WrapStyle 0) or below (3),
  as full as they go (1), or not at all (2)
- by Layer, then ReadOrder
- on a layer, lines that overlap across, with their outlines, moved up
  from the bottom, down from the top and middle, and kept in place while
  they show; not those `\pos`, `\move`, `\t` or `\org` place or change
- runs from left to right, whatever letters they're of, in a left-to-right
  paragraph each; letters from right to left set apart a run each; the
  whole line one paragraph where its style's Encoding or `\fe` is -1
- shadow, outline, fill; underline and strikeout at their font's
  underline at their size, as wide as each letter without its spacing, not
  under drawings, outlined and shadowed with the text
- letters set apart by their spacing times `\fscx`, the last too, without
  ligatures
- a row set back further than its letters are wide lined up, placed and
  turned by its width below zero; a drawing's space not set apart
- kerned only as Kerning says, not without it
- colors carried from the encoding YCbCr Matrix names into the picture's
  (`Framing::ycbcr`), as mpv carries them; as written for None, an empty
  or unknown one, without one, or on a picture not in Y'CbCr
- in the fonts `[Fonts]` and the file's attachments bring (`Fonts`), each
  of a collection, before those installed; by family, full or PostScript
  name, in any case; each named for its track alone, as its family's
  faces among them make it (`sfnt.rs`), so it's found for no other's
  subtitles, and added once however often it's brought
- each run in its own font and size, `\fs` times `\fscy` unless that's
  none, each font as tall as its win ascent and descent, on its row's
  baseline, the picture's height at most; letters stretched by `\fscx`
  over `\fscy` about their origins, a thousand times at most either way;
  a scale of none not drawn, as wide as nothing where it's `\fscx`
- turned and slanted as libass turns them, about `\org` or the
  alignment's point, each run of a look through its own projection, a
  drawing slanted from its own top; shadows off where their line shows;
  nothing of what's behind the eye; on screen, in screenshots, in Picture
  in Picture and in casts on macOS through the gpui fork's projections,
  in casts on Linux drawn apart and warped
- BorderStyle 3: a box behind each run with an outline or shadow, as
  tall as its letters, in its own colours and widths on every side of each
  row, a pixel out at least, scaled twice as VSFilter scales it;
  BorderStyle 4: one box behind the line and its outlines, as far out as
  its shadow
- outlines and shadows across and down on their own, in the canvas, the
  LayoutRes or the video's pixels
- blurred as libass blurs them: each run's outline and shadow, its fill
  too without an outline or under BorderStyle 3, drawn apart, a Gaussian
  of `\blur` cut at three deviations, then `\be`'s passes of [1 2 1], in
  the LayoutRes or the video's pixels, within what clips them; on screen
  and in screenshots, Picture in Picture and casts on macOS through the
  gpui fork's blurs, in casts on Linux by the same kernels
- clips to rectangles and drawings on screen, in screenshots and Picture
  in Picture; a drawing's edge pixels as much as it covers them, filled as
  libass fills it
- drawings as glyphs, as libass sizes them: as wide as their points go
  across, as tall above the baseline less `\pbo`; rows as tall as their
  drawings and letters go; at the script's scale, not the size setting's;
  filled, outlined, shadowed, boxed, sung and clipped as their letters;
  within a vector clip, both
- `\kf` and `\K` swept as libass 0.17 sweeps them: from the leftmost ink,
  by how far the last letter's end is from the first's start; what of a
  syllable a row, a change of style or a drawing starts, or follows one,
  sung as it ends; what's still to sing only outside of what's sung
- banners across, scrolls up or down shown only between their heights, a
  unit each delay in whole pixels of the LayoutRes or the video's; never
  moved out of other lines' way
- karaoke, moves, fades and transitions at each moment, from lines read
  once
- an outline and a shadow each one shape: an outline grown by an
  ellipse, cut out under a see-through or fading fill; a shadow of the
  outlined text; an emoji's outline in the outline's colour in casts on
  Linux, in its own on screen, in screenshots, in Picture in Picture and
  in casts on macOS; on screen on
  Windows, copies of the text

Different on purpose:

- the size setting scales ASS sizes, but not lines placed by `\pos` or
  `\move`, or of a style most of whose lines so far are (a karaoke
  template's, a sign's)
- a line at most the picture's height; wrapped at least a quarter of its
  width
- bottom lines lifted above the controls, and placed lines reaching under
  them or where those lines were, as far as those went
- unpositioned lines in the visible part of a cropped picture
- a missing font is the settings' font
- with file styles off, positioned, clipped and scrolling lines are
  flattened too, those placed by `\pos` in the third of the picture it
  puts them in
- positioned text isn't clipped to the video
- a `\kf` sweep's edge turned and slanted with its letters; upright in
  libass, however they're turned
- see-through boxes of a colour no darker where a line's rows overlap,
  but on screen on Windows
- vowel points and accents on their letters where `\fsp` sets those apart;
  set apart too in libass

To do:

- MM-664 outlines and shadows as one shape, and blurs, on screen on
  Windows
- MM-603 `@` fonts, Language
- MM-1831 outline widths and shadow distances of each run, not the line's
  first

## SubRip (SRT)

Read as it's written, not as FFmpeg converts it: text, line breaks,
`<b>`, `<i>`, `<u>`, `<s>`, `<font color>`, `<font face>` and
`<font size>` (under file styles; a size as ASS's 18), `<br>`;
ASS override blocks (`{\anN}` as top, middle or bottom, left, centre or
right, `{\i1}`, `{\pos}`); MicroDVD's `{y:}` and `{c:}`; entities;
braces that aren't tags; `X1:`–`Y2:` coordinates as the third they're in;
files and a video's own tracks in other encodings; on screen and cast.

Written, for DLNA casts: words, italics and bold, their tags opened and
closed on each line; no blank lines.

Different on purpose:

- a line in one size, its first letter's

## WebVTT

Read as it's written, not as FFmpeg decodes it: text, `<b>`, `<i>`,
`<u>`, the default colour classes on any element (`bg_` ones behind the
text; under file styles), `<v>` and `<lang>` by their words, character
references; spaces run together as `pre-line` has them.

A file read whole, as browsers read it, not as FFmpeg demuxes it: a block
ends at an empty line or one with an arrow; a STYLE or REGION line
anywhere before the first cue starts its block; a cue's identifier its
block's first line; timestamps as the spec has them; cues starting
together in the order they end, the last first; lines ended by a CR, an
LF or both.

A file's STYLE blocks, which FFmpeg drops, read from the file: `::cue` and
`::cue()` of an element's name, classes and `[voice]` or `[lang]`, or a
cue's `#id`, after what matches its originating element (`*`, `*|*`, `|*`,
`:not()`), by specificity, then order, over the default classes; their
`color`, `background` and `background-color` (with alpha), `font-weight`,
`font-style`, `text-decoration`, `font-size` (`%`, `em`, `rem`, `vh`,
keywords) and `font-family`'s first (under file styles).

Drawn and cast: each cue's box as its settings place it, `line` (rows from
the top or bottom, or a percentage down, lined up on it), `position`,
`size` and `align`; boxes moved clear of each other as the spec moves
them.

A file's REGION blocks, which FFmpeg drops, read from the file: `id`,
`width`, `lines`, `regionanchor` and `viewportanchor`. A cue's `region`
stacks it up from its region's bottom, newest last, cut off at its top;
`position`, `size` and `align` across the region; left for `vertical`,
`line` or `size` after it, as the spec leaves it.

In MP4 (`wvtt`), which FFmpeg reads as data, and Matroska
(`S_TEXT/WEBVTT`), which it can't name: each cue's identifier, settings
and payload, as a sample's boxes or a block and its addition hold them; a
Matroska track's header as a file's; an MP4 track's (`vttC`), which
FFmpeg drops, read from its file's `moov`, where it's a file.

Written, for casts: words, italics and bold, escaped; each cue in its box,
else its row and column.

Different on purpose:

- rows counted between where other text stacks at the top and bottom,
  above the controls while they show
- a box without `position` or `size` as wide as other text wraps
- a region's rows as tall as other text's; `scroll:up`'s slide passed
  over, cues moving up at once
- a cue in a region cast at the region's bottom, by `line`, `position`
  and `size`, for a receiver to stack
- ruby text in parentheses after its base: a row is of one size
- a cue in one size, its first letter's; `px` sizes passed over
- a generic family, or one not installed, as the settings' font
- timestamps passed over, and with them `:past` and `:future`
- rules of elements in or beside others passed over

To do:

- MM-631 `vertical`, laid out across for now

## MP4 timed text (mov_text, tx3g)

Read by the crate from its packets (`mov_text`), as FFmpeg's decoder
reads styles and highlight alone: text in UTF-8 or UTF-16, line breaks,
braces and backslashes as words; a style record's bold, italic,
underline, colour, font and size (under file styles; sizes as the
default style's); its default style's bold, italic, underline, colour
and justification; the font table; highlight behind its
colour, else in inverse video; karaoke, continuous or not, a cue each
time it changes; links underlined and blue; blinking text, half a second
out of each second for two minutes at most; a sample's text box
(`tbox`, else the default one) on the picture, where the file's `moov`
places its track, its text clipped to it and justified in it; scrolling
in and out, up, down, left or right, at an even speed, still for its
delay (`dlay`). QuickTime's own text (`text`) is FFmpeg's.

Different on purpose:

- blinking text left out with its place while it's out
- a sample in one size, its first letter's
- text scrolling across on one row
- cast still, in its box

Passed over: wrapping (`twrp`), its text box's background, the fill
region flag.

To do:

- MM-631 vertical text, laid out across for now

## SubViewer, MicroDVD, MPSub and other plain-text formats

Read: text, line breaks, a literal `{`; MicroDVD's italic, bold,
underline, strikeout, colours, fonts and sizes (under file styles; sizes
as its default's), `{P:0}` at the top,
`{o:}` as the third it's in, its fps line, else the video's frame rate,
its `{DEFAULT}` line's italic, bold, underline, colour and `{P:}`; MPL2
(`.mpl`, `.mpl2`), RealText, JACOsub, Phoenix Japanimation, AQTitle and
Spruce STL files, as FFmpeg reads them.

Different on purpose:

- a line in one size, its first letter's

## SAMI

Read as it's written, not as FFmpeg decodes it: text, `<BR>`, `<b>`,
`<i>`, `<u>`, `<s>`, `<font color>`, `<font face>` and `<font size>`
(under file styles, as SubRip's), entities and ASS blocks as SubRip's; Source as an italic line; `&nbsp;` that clears;
each class STYLE gives a language a track of its own, in that language,
each cue showing till the next SYNC of its class; encodings; on screen
and cast.

## CEA-608

Read, as tracks of their own (MP4 `c608`, MXF): words, rows and columns
in the third they're in, italics, underline, colours (under file styles),
CC1, pop-on, roll-up, paint-on; each caption as it's shown, till the
next, on screen and cast; `.scc` files.

Read from a video's own packets, as FFmpeg's decoders read them, in the
order its pictures show: A/53's in H.264 and HEVC SEI and MPEG-2 user
data, SCTE-20's, a DVD's; a track once a packet carries any; on screen
and cast.

## CEA-708

Read from a video's own packets as 608's are, and decoded here (FFmpeg
has no decoder): service 1's windows, each where it's anchored on a 16:9
or 4:3 picture's grid, the highest in priority last; rows and columns,
the pen's place, carriage returns that scroll, backspaces, clears,
hiding, toggling and deleting; italics, underline, colours (under file
styles); G0, G1, G2, G3 and 16-bit characters; a track once service 1
writes; on screen and cast.

Passed over: delays (DLY, DLC), effects, fills, borders, fonts and sizes,
other services.

## PGS

Drawn: objects where the canvas puts them, YCbCr palettes (BT.709 above
576 lines, BT.601 below), palette fades; a cropped object's part alone,
at the object's place, read from the composition FFmpeg doesn't apply; a
canvas of another shape fitted to the picture's height, centred, into the
letterbox where it's wider, in the video's pixels on SD; on screen, in
screenshots, in Picture in Picture, burnt into casts, a `.sup` file's
too, its segments decoded in its order; forced events alone, of a picked
track or the audio's language.

## VobSub

Read: the `.idx` palette, size, delay, language and title, each language
a track; HD palettes; 16 alpha levels; `forced subs`, `custom colors`
and `org` (`bitmap/vobsub.rs`); a DVD title set's VOB in its IFO's
palette; on screen and cast, an `.idx` file's too; forced events alone
where the index doesn't say.

## DVB

Drawn: regions where the display window puts them, colour tables,
time-outs; on 720×576 without a display definition, on screen and cast.

## TTML

`.ttml` and `.dfxp` files beside the video, read whole (FFmpeg reads
neither): TTML 1's, 2's and DFXP's namespaces; IMSC and EBU-TT-D as TTML;
UTF-8, UTF-16, else Latin-1; the language its root's `xml:lang` says.

Timed: `begin`, `end` and `dur` of `body`, `div`, `p` and `span`, within
their parents, in turn in a `seq`; clock times, in frames and sub-frames
too, and offsets in `h`, `m`, `s`, `ms`, `f` and `t`, by `ttp:frameRate`,
`frameRateMultiplier`, `subFrameRate` and `tickRate`; what shows changes
as a paragraph or a span begins or ends.

Styled: styles referred to (chained), a region's, and inline, down from
the body: `tts:color`, `backgroundColor`, `fontSize` (cells, pixels,
percentages, `em`) and `fontFamily`'s first (under file styles),
`fontWeight`, `fontStyle`, `textDecoration`, `textAlign`, `visibility`,
`display`; spaces as `xml:space` says; `<br/>`.

Placed: a region's `tts:origin` and `tts:extent` (percentages, pixels of
the root's `tts:extent`, cells of `ttp:cellResolution`) and
`tts:displayAlign`, its paragraphs one text in its box; on screen and
cast.

In MP4 (`stpp`, and ISMV's `dfxp`), which FFmpeg demuxes but can't
decode: a document a sample, timed on the track's (ISMV's from the
sample's start), cut to the sample.

Different on purpose:

- a paragraph in no region, or one that can't be placed, at the bottom
  in the middle, as other text
- a paragraph's background behind its text, not its block
- hidden text left out with its place
- a region's text in one size, its first letter's
- a generic family, or one not installed, as the settings' font
- a region's background, `set`, images and metadata passed over

## Not read

- Teletext, ARIB: MM-632
- HDMV TextST: MM-633

## The crate

Allocations, bytes and time measured: `BENCHMARKS.md`. The stream server
reads text through it, as Plays does, and writes its cues out with it.
