# Streams

What the tests play, made with the `ffmpeg` tool unless they're fixtures
(`tests/fixtures`), samples in `ignore/` (skipped where it's missing), or
built in code.

## Containers

- MP4, M4A, MOV, 3GP
- Matroska, MKA, WebM
- MPEG-TS, M2TS, MPEG-PS (VOB, MPG)
- AVI, FLV, ASF (WMV, WMA), MXF
- Ogg, WAV, AIFF, FLAC, WavPack, MP3, MP2, ADTS AAC
- A file written through a pipe, without a duration

## Video

| Codec | Kinds | In |
| --- | --- | --- |
| H.264 | Constrained Baseline, High, High 10, High 4:2:2, High 4:4:4 | MP4, MOV, Matroska, MPEG-TS, HLS |
| HEVC | Main, Main 10, Main 12, 4:2:2 10-bit; with alpha, a second layer | MP4, Matroska, MPEG-TS |
| AV1 | Main, 8- and 10-bit | MP4, Matroska, WebM |
| VP9 | Profiles 0, 1 (4:4:4) and 2 (10-bit) | WebM |
| VP8 | | WebM |
| MPEG-4 Part 2 | Simple, as Xvid | AVI |
| MPEG-2 | Main | VOB, M2TS |
| MPEG-1 | | MPG |
| MJPEG | Full range 4:2:2 | MOV |
| ProRes | Proxy, LT, 422, HQ, 4444 with alpha, 4444 XQ, HDR10, RAW (samples) | MOV, Matroska |
| DNxHR | LB, BT.709 | MXF |
| H.263 | | 3GP |
| Sorenson Spark | | FLV |
| WMV 8 | | WMV |
| FFV1 | 10-bit, colours without names (fixture) | Matroska |

- Pixel formats: yuv420p, yuvj420p, yuv422p, yuvj422p, yuv444p,
  yuv420p10le, yuv422p10le, yuv420p12le, yuv444p12le, yuva444p12le,
  bayer_rggb16le; NV12, P010 and BGRA in code
- Colours: untagged (SD as BT.601, HD as BT.709), BT.709, BT.601, full
  range; a ProRes header's, its file's filling what it leaves unsaid
- Sizes: 160×120 to 1280×720, 3840×2160, odd (159×119), ProRes RAW's
  4096×2160 cropped from 4112×2176, odd crops in code
- Pixel shapes: 4:3 in the stream, 2:1 in a Matroska file over it,
  H.263's 12:11 in a square container
- Rotation and flip, as phones' display matrix
- Frame rates: 10, 24000/1001, 25, 30, 50, 60, 120, variable
- Interlaced H.264, top field first; ProRes, bottom field first
- Cover art: attached PNG, PNG, JPG and TIFF beside the file

## HDR

- HDR10: PQ, limited and full range, mastering display, MaxCLL
- HLG
- Dolby Vision profile 7: base and enhancement layers in one track or two,
  or the layer missing, composed in software and on the GPU
- Dolby Vision profile 5's reshaping, in code
- Dolby Vision profile 20: IPT tagged IPT-C2 and PQ, reshaped, decoded on
  the GPU and in software
- Tone mapping and PQ/HLG palettes, in code
- HDR10+'s scene peaks and curves, in code
- ProRes RAW developed into PQ by its frames' white balance, matrix and
  gain, as `plays info` and the console say (sample); greys, highlights
  past white in one colour or two keeping their hue, those the sensor
  clipped white, never past the camera's peak, colours, crops and odd
  sizes, in code; on the GPU as in code, at its size and twice it, Metal's
  (sample) and Blade's
- Dolby Vision's curves and trims for each shot (levels 1, 2, 3, 8 and 10),
  in code and in the samples

## Audio

| Codec | Kinds | In |
| --- | --- | --- |
| AAC LC | Mono, stereo, 5.1, 7.1; channels changing mid-stream | MP4, M4A, Matroska, MPEG-TS, ADTS, HLS |
| AC-3, E-AC-3 | 5.1 (fixtures) | Matroska |
| DTS | 5.1 | MKA |
| TrueHD | 5.1 | MKA |
| Opus | Mono, stereo, 5.1; a gap (fixture) | Ogg, Matroska, MKA, WebM |
| Vorbis | Stereo | Ogg |
| MP3 | 22.05 and 44.1 kHz | MP3, AVI, FLV |
| MP2 | 32 and 48 kHz | MP2, MPG, M2TS |
| FLAC | 44.1, 88.2 and 96 kHz, 24-bit; the rate changing mid-stream | FLAC |
| ALAC | Stereo | M4A |
| WMA 2 | Stereo | WMA, WMV |
| WavPack | | WV |
| PCM | s16 LE and BE, s24, s32, f32, u8; 8 to 192 kHz; channels out of order | WAV, AIFF, MOV, Matroska |

- Surround mixed down to stereo
- Tags in UTF-8 and Windows-1252

## Subtitles

- SubRip: in Matroska and beside the video, UTF-8 and Windows-1251, its
  markup; a line of no length, beside the video and in Matroska
- WebVTT: beside the video, placed by its line; in Matroska and WebM; in
  MP4 and Matroska's `S_TEXT/WEBVTT`, which FFmpeg can't decode
- MP4 timed text: its default style, karaoke, links and blinking text
- ASS and SSA: beside the video and in Matroska, styles, placement,
  karaoke, moves, drawings skipped
- VobSub, in Matroska and VOB, beside the video: forced alone, custom
  colours, origin; a title set's VOB with its IFO's palette
- MPL2, RealText, JACOsub, PJS, AQTitle, Spruce STL, SCC and `.webvtt`
  beside the video; a `.mks` beside it, each stream a track, cast as
  itself
- TTML (`.ttml`, `.dfxp`) beside the video, read whole, and in MP4: its
  styles, and its regions placed as WebVTT boxes
- DVB, in MPEG-TS
- PGS: `.sup` beside the video, its segments timed as a Blu-ray's
- FFmpeg's samples, where they're in `ignore/subtitles`: PGS (`.sup`,
  Matroska), VobSub, DVB, MP4 timed text, WebVTT, ASS, SSA, SAMI,
  SubRip, MicroDVD, SCTE-20 captions

## Network

- HTTP, with and without ranges, stalling, failing
- HLS: VOD of MPEG-TS and of fragmented MP4 segments, live with a sliding
  window, master playlists with variants, redirects and missing variants

## Casting

- Files as they are: MP4, M4A, Matroska
- HLS of MPEG-TS and fragmented MP4: H.264 copied or re-encoded, FFV1 to
  HEVC 10-bit, AC-3 and E-AC-3 copied, sound to AAC or AC-3, delayed,
  live; WebVTT renditions, closed captions the video carries too; picture
  subtitles drawn in, the media's or a `.sup` or `.mks` file's; text ones
  drawn in as the player draws them, an ASS line where it's placed in its
  own font, where the video's re-encoded, for ASS and SSA, for a DLNA TV,
  or always; turned, cropped and gamma; fitted, black around it, to the
  screen of a device that stretches it (AirPlay TVs of other makes)
- MPEG-TS from a time (DLNA), with SubRip
- HDR10 and HLG for a device not given them, 8-bit or 10-bit: fitted to
  SDR in BT.709, PQ by Auto, the file's dynamic curves, where asked,
  Dolby Vision's with their trims, else HDR10+'s; Dolby Vision as its
  base layer, HDR10 or HLG
- Dolby Vision in IPT (profiles 5, 10.0 and 20), never sent repackaged
  without its signalling: reshaped by its RPU into HDR10, or fitted to SDR
- Dolby Vision 5, 8.1 and 8.4 repackaged as they are in fragmented MP4:
  `dvh1`, or `hvc1` and `SUPPLEMENTAL-CODECS`; parameter sets the samples
  alone carry put in the record
- HDR's `VIDEO-RANGE` in the master playlist: PQ, HLG
- Sound alone: ADTS AAC, FLAC, HLS
- AirPlay sound: 16-bit stereo at 44.1 kHz

## Checked by hand

Samples too big to commit, in `ignore/`:

- HEVC Main 10 HLG, 4K60, Dolby Vision 8.4, AAC (MOV)
- HEVC 4K Dolby Vision 7 FEL: Matroska; MP4 with AC-3 5.1; DTS 5.1
- HEVC Dolby Vision 8.1, 3840×2014, no sound: repackaged as it is for an
  Apple TV 4K, and as HDR10 alone, AVPlayer playing both
- HEVC Dolby Vision 20 (MV-HEVC), 24 fps: its first view, on VideoToolbox,
  given the base layer alone; cast as an Apple TV 4K gets it, HDR10 at 4K
  made twice as fast as it plays, AVPlayer playing it, and fitted to SDR,
  as Plays shows it
- HEVC Dolby Vision 5, 4K 59.94, E-AC-3 stereo: repackaged as it is for an
  Apple TV 4K, AVPlayer playing it
- AV1 4K PQ, Dolby Vision 10, DTS-HD MA 7.1
- AV1 Dolby Vision 10, 3840×1920, E-AC-3 Atmos 5.1, MJPEG cover; cast to
  a DLNA projector listing no codecs, fitted to SDR
- AV1 8K60 PQ, Opus stereo
- AAC LC 44.1 kHz stereo (M4A)

## Not tested

- PGS, CEA-708 captions: no encoder makes them; CEA-608 and CEA-708 in
  the video only as Plays' tests write them
- MV-HEVC in a made file: no encoder here makes it (x265 is built without
  multiview), so only the Dolby Vision 20 sample has a second view
- HDR10+ in a file
- Theora, VC-1
- DASH, encrypted HLS, HTTPS, RTSP, RTMP
- Hardware decoding off macOS, NVENC and VA-API encoding
