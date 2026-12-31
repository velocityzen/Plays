# Streams

This page lists what the tests play. The `ffmpeg` tool makes this media,
except for fixtures (`tests/fixtures`), samples in `ignore/` and media built
in code. If a sample is missing, the tests skip it.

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
| HEVC | Main, Main 10, Main 12, 4:2:2 10-bit, and with alpha in a second layer | MP4, Matroska, MPEG-TS |
| AV1 | Main, 8- and 10-bit | MP4, Matroska, WebM |
| VP9 | Profiles 0, 1 (4:4:4) and 2 (10-bit) | WebM |
| VP8 | | WebM |
| MPEG-4 Part 2 | Simple, as Xvid makes it | AVI |
| MPEG-2 | Main | VOB, M2TS |
| MPEG-1 | | MPG |
| MJPEG | Full range 4:2:2 | MOV |
| ProRes | Proxy, LT, 422, HQ, 4444 with alpha, 4444 XQ, HDR10, RAW (samples) | MOV, Matroska |
| DNxHR | LB, BT.709 | MXF |
| H.263 | | 3GP |
| Sorenson Spark | | FLV |
| WMV 8 | | WMV |
| FFV1 | 10-bit, colors without names (fixture) | Matroska |

- Pixel formats: yuv420p, yuvj420p, yuv422p, yuvj422p, yuv444p,
  yuv420p10le, yuv422p10le, yuv420p12le, yuv444p12le, yuva444p12le,
  bayer_rggb16le. NV12, P010 and BGRA in code
- Colors: untagged (SD as BT.601, HD as BT.709), BT.709, BT.601 and full
  range. Also the colors in a ProRes header, with the colors of its file for
  what the header leaves out
- Sizes: 160×120 to 1280×720, 3840×2160, odd sizes (159×119), 4096×2160
  ProRes RAW cropped from 4112×2176, and odd crops in code
- Pixel shapes: 4:3 in the stream, 2:1 in a Matroska file that overrides
  the stream, and the 12:11 of H.263 in a square container
- Rotation and flip in the display matrix, as phones write it
- Frame rates: 10, 24000/1001, 25, 30, 50, 60, 120, variable
- Interlaced H.264 with the top field first, and ProRes with the bottom
  field first
- Cover art: an attached PNG, and a PNG, JPG and TIFF beside the file

## HDR

- HDR10: PQ, limited and full range, mastering display, MaxCLL
- HLG
- Dolby Vision profile 7: base and enhancement layers in one track or in
  two, or only the base layer. Plays composes them in software and on the
  GPU
- The reshaping of Dolby Vision profile 5, in code
- Dolby Vision profile 20: IPT tagged IPT-C2 and PQ, reshaped, and decoded
  on the GPU and in software
- Tone mapping and PQ/HLG palettes, in code
- The scene peaks and curves of HDR10+, in code
- ProRes RAW:
  - Developed into PQ with the white balance, matrix and gain of its
    frames, as `plays info` and the console show them (sample)
  - In code: grays, and highlights past white in one color or two that keep
    their hue. Also highlights that the sensor clipped white, never past the
    peak of the camera. Also colors, crops and odd sizes
  - On the GPU, the same as in code, at its size and at twice its size, with
    Metal (sample) and with Blade
- The curves and trims of Dolby Vision for each shot (levels 1, 2, 3, 8 and
  10), in code and in the samples

## Audio

| Codec | Kinds | In |
| --- | --- | --- |
| AAC LC | Mono, stereo, 5.1 and 7.1, and channels that change mid-stream | MP4, M4A, Matroska, MPEG-TS, ADTS, HLS |
| AC-3, E-AC-3 | 5.1 (fixtures) | Matroska |
| DTS | 5.1 | MKA |
| TrueHD | 5.1 | MKA |
| Opus | Mono, stereo and 5.1, and a gap (fixture) | Ogg, Matroska, MKA, WebM |
| Vorbis | Stereo | Ogg |
| MP3 | 22.05 and 44.1 kHz | MP3, AVI, FLV |
| MP2 | 32 and 48 kHz | MP2, MPG, M2TS |
| FLAC | 44.1, 88.2 and 96 kHz, 24-bit, and a rate that changes mid-stream | FLAC |
| ALAC | Stereo | M4A |
| WMA 2 | Stereo | WMA, WMV |
| WavPack | | WV |
| PCM | s16 LE and BE, s24, s32, f32 and u8. 8 to 192 kHz. Channels out of order | WAV, AIFF, MOV, Matroska |

- Surround mixed down to stereo
- Tags in UTF-8 and Windows-1252

## Subtitles

- SubRip: in Matroska and beside the video, in UTF-8 and Windows-1251, with
  its markup. Also a line with no length, beside the video and in Matroska
- WebVTT: beside the video, placed by its line. Also in Matroska and WebM,
  and in MP4 and the `S_TEXT/WEBVTT` of Matroska, which FFmpeg cannot decode
- MP4 timed text: its default style, karaoke, links and blinking text
- ASS and SSA: beside the video and in Matroska, with styles, placement,
  karaoke and moves. Plays skips drawings
- VobSub in Matroska, in VOB and beside the video: forced subtitles only,
  custom colors and origin. Also the VOB of a title set with the palette of
  its IFO
- MPL2, RealText, JACOsub, PJS, AQTitle, Spruce STL, SCC and `.webvtt`
  beside the video. Also a `.mks` beside the video. Each stream is a track,
  cast as it is
- TTML (`.ttml`, `.dfxp`) beside the video, read as a whole, and in MP4: its
  styles, and its regions placed as WebVTT boxes
- DVB in MPEG-TS
- PGS: a `.sup` beside the video, with its segments timed as on a Blu-ray
- Samples from FFmpeg that are in `ignore/subtitles`: PGS (`.sup`,
  Matroska), VobSub, DVB, MP4 timed text, WebVTT, ASS, SSA, SAMI,
  SubRip, MicroDVD, SCTE-20 captions

## Network

- HTTP with and without ranges, and HTTP that stalls or fails
- HTTPS from a server whose certificate Plays was told. Plays refuses a
  server with another certificate
- HLS: VOD of MPEG-TS and of fragmented MP4 segments, live streams with a
  sliding window, master playlists with variants, redirects and missing
  variants, `EXT-X-DEFINE` variables, byte ranges, and HLS saved on disk

## Casting

- Files as they are: MP4, M4A, Matroska. To an AirPlay TV, an MP4 without
  subtitles and not tagged `hev1` or `dvhe`, and HLS once the TV cannot
  play it
- To another Plays: the file, its cover and its subtitle files over TLS
  only. The stream server makes the certificate, and the receiver takes no
  other. A TV gets plain HTTP on the same port
- HLS of MPEG-TS and fragmented MP4:
  - H.264 copied or re-encoded, FFV1 to HEVC 10-bit, AC-3 and E-AC-3
    copied, sound to AAC or AC-3, delayed, with sound effects, and live
  - WebVTT renditions, and closed captions that the video carries too
  - Picture subtitles drawn in, from the media or from a `.sup` or `.mks`
    file
  - Text subtitles drawn in as the player draws them, with an ASS line at
    its place and in its own font. This happens where the video is
    re-encoded, for ASS and SSA, for a DLNA TV, or always
  - Turned and cropped video, and gamma. A gamma alone leaves Dolby
    Vision that the device shows as it is, without the gamma. A crop of
    the black bars goes as the shape of the shot on screen when the cast
    starts or changes
  - Video fitted to the screen of a device that stretches it, with black
    around it (AirPlay TVs of other makes)
  - Lighter versions in the master playlist: 2160p (HEVC only), 1440p,
    1080p, 1080p at half a rate above 30, 720p and 540p, each made when
    the device asks for it, and the jobs of the others stopped once no
    request waits on them
  - Of a stream from a network, one lighter version at most: 1080p at
    30 frames a second or fewer
  - Each lighter version with a lower bandwidth than the one before it
  - The version the device moved from made on for 5 segments past where
    it moved, by the job of the one it moved to, from the same decode
  - Each version's segment k with the frames of the copied one's, also
    those of an open GOP that show before its keyframe, so a device
    that moves between versions at a segment gets each frame once
  - Video above 60 frames a second re-encoded at half its rate
- An HLS stream that ends, on MPEG-TS and fragmented MP4: cut where its
  playlist lists its segments, if these start with keyframes, else where
  reading it finds keyframes. Each segment is downloaded once for a cast
- MPEG-TS from a start time (DLNA), with SubRip
- HDR10 re-encoded as HDR10 keeps the mastering display and MaxCLL of
  each frame, on Linux
- HDR10 and HLG for a device that does not get them, in 8-bit or 10-bit:
  fitted to SDR in BT.709, and PQ fitted by the curves of the video itself
  where asked. Those are the curves of Dolby Vision with their trims, or
  else the curves of HDR10+. Also Dolby Vision as its base layer, HDR10 or
  HLG
- Dolby Vision in IPT (profiles 5, 10.0 and 20). Plays never sends it
  repackaged without its signaling. Plays reshapes it by its RPU into
  HDR10, or fits it to SDR. As HDR10, it carries the mastering display and
  MaxCLL of its levels 6 and 9, in code
- Dolby Vision 7 with a full enhancement layer, in one track or in two:
  both layers composed, as the player composes them, then sent as HDR10
  or fitted to SDR. A minimal enhancement layer adds nothing, so the base
  layer goes alone
- Dolby Vision 5, 8.1 and 8.4 repackaged as they are
  in fragmented MP4, as `dvh1`, or as `hvc1` and `SUPPLEMENTAL-CODECS`.
  Parameter sets that only the samples carry go into the record. The
  receiver applies their curves and trims with its own mapping
- The `VIDEO-RANGE` of HDR in the master playlist: PQ, HLG
- Sound only: ADTS AAC, FLAC, HLS
- AirPlay sound: ALAC at 44.1 or 48 kHz in 16 or 24-bit stereo, PCM from
  8 to 48 kHz in 16 or 24-bit, mono or stereo, AAC-LC, and on macOS
  AAC-ELD.
  Buffered over TCP and timed by the speaker's PTP clock, or in realtime.
  The best format that a speaker lists goes first, then each format lower
  that the speaker refuses

## Checked by hand

These samples are too big to commit. They are in `ignore/`:

- HEVC Main 10 HLG, 4K60, Dolby Vision 8.4, AAC (MOV), in open GOPs:
  its lighter versions made in HLG for an Apple TV 4K, and in H.264 SDR
  for a TV of 1080p. Also a device that changes the version at each segment
- HEVC 4K Dolby Vision 7 FEL: Matroska, MP4 with AC-3 5.1, and DTS 5.1
- HEVC 4K Dolby Vision 7 FEL in one track, no sound: cast composed from
  the middle, to an Apple TV 4K as HDR10, made 3.5 times as fast as it
  plays, and to an Apple TV 3 fitted to SDR. Both play it
- HEVC Dolby Vision 8.1, 3840×2014, no sound: repackaged as it is for an
  Apple TV 4K, and as HDR10 only. AVPlayer plays both. On an Apple TV 4K
  on tvOS 27.3, its level 1, `trim_slope`, `trim_power` and
  `trim_saturation_gain` change the picture, and `trim_offset`,
  `trim_chroma_weight` and `ms_weight` do not
- HEVC Dolby Vision 20 (MV-HEVC), 24 fps: its first view on VideoToolbox,
  which gets only the base layer. Cast in the form that an Apple TV 4K
  gets: HDR10 at 4K, made twice as fast as it plays, and AVPlayer plays it.
  Also cast fitted to SDR, as Plays shows it
- HEVC Dolby Vision 5, 4K 59.94, E-AC-3 stereo: repackaged as it is for an
  Apple TV 4K, and AVPlayer plays it
- AV1 4K PQ, Dolby Vision 10, DTS-HD MA 7.1
- AV1 Dolby Vision 10, 3840×1920, E-AC-3 Atmos 5.1, MJPEG cover. Cast to a
  DLNA projector that lists no codecs, fitted to SDR
- AV1 8K60 PQ, Opus stereo
- AAC LC 44.1 kHz stereo (M4A)

## Not tested

- PGS and CEA-708 captions: no encoder makes them. The tests play CEA-608
  and CEA-708 in the video only as they write them
- MV-HEVC in a file that the tests make: no encoder here makes it (the x265
  build has no multiview), so only the Dolby Vision 20 sample has a second
  view
- HDR10+ in a file
- Theora, VC-1
- Encrypted HLS, RTSP, RTMP, and HTTPS with a certificate that an authority
  signed
- Hardware decoding outside macOS, and NVENC and VA-API encoding
