# Screen bench: benchmarks

```sh
script/screen-bench
```

Plays driven by real mouse and key events, and timed by what its window
shows: ScreenCaptureKit takes the player's windows at each screen refresh,
each picture's video is shrunk to 16 × 9 grey and matched to a frame of
the clip, and events and pictures are timed on the same host clock. Each
row is the median of three runs, the player paused before each.

Measured with MM-1417 playing, MM-1389 clicks and memory, MM-1414
drags, MM-1415 → held, and MM-1448 `.` and `,` held, on an Apple M4
Max with a 120 Hz display, macOS 27.2, Rust 1.100, the Mac otherwise
idle: the window 1600 × 900 points, → seeking 1 s, keys repeating after
225 ms and then every 30 ms, the fastest macOS allows.

| Clip | | Keyframes |
|-|-|-|
| `Test Jellyfin 4K AVC 40M` | H.264, 3840 × 2160, 60 fps, 30 s | every 0.2 s |
| `Test Jellyfin 4K HEVC 8bit 40M` | HEVC, 3840 × 2160, 60 fps, 30 s | every 0.2 s |
| `bbb_sunflower_2160p_30fps_normal` | H.264, 3840 × 2160, 30 fps, 10:35 | 4.6 s apart, at most 8.3 s |

From [Jellyfin's test videos](https://repo.jellyfin.org/test-videos/SDR/)
and [Big Buck Bunny's](https://distribution.bbb3d.renderfarming.net/video/mp4/),
kept in `ignore/bench/`.

## Clicks

Twelve clicks on the seek bar, 1.6 s apart. Final: to the picture a click
settles on; First: to the first new one. Missed: clicks nothing new showed
after; Unmatched: clicks after which only pictures matching no frame
showed. Frames past keyframe: how far the frame clicked is from the
keyframe before it, the frames decoded to show it.

| Run | Clip | Final p50 | Final p90 | First p50 | Missed | Unmatched | Frames past keyframe |
|---|---|--:|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 140 ms | 183 ms | 140 ms | 0 of 12 | 0 | 4 |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 132 ms | 170 ms | 132 ms | 0 of 12 | 0 | 4 |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 397 ms | 986 ms | 397 ms | 0 of 12 | 0 | 87 |
| Plays Original | Test Jellyfin 4K AVC 40M | 132 ms | 188 ms | 132 ms | 0 of 12 | 0 | 4 |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 131 ms | 167 ms | 131 ms | 0 of 12 | 0 | 4 |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 402 ms | 1003 ms | 402 ms | 0 of 12 | 1 | 104 |

## Drags

Pressed at 5 %, swept to 95 % in 3 s, held there 0.5 s, swept back to 30 %
in 1.5 s and let go; then three drags of 1 s. Positions/s: new pictures a
second while pressed; Longest freeze: the longest the picture stood still
then; Settle: from letting go to the last new picture.

| Run | Clip | Positions/s | Longest freeze | Settle p50 | Settle max |
|---|---|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 11.3 | 633 ms | 102 ms | 127 ms |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 12.8 | 592 ms | 96 ms | 105 ms |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 4.5 | 892 ms | 385 ms | 557 ms |
| Plays Original | Test Jellyfin 4K AVC 40M | 7.7 | 618 ms | 104 ms | 132 ms |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 9.0 | 558 ms | 92 ms | 110 ms |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 4.3 | 908 ms | 394 ms | 554 ms |

## Keys held

`.` (Next Frame), `,` (Previous Frame) and → (Seek Forward) held 4 s, `.`
and `,` from halfway along the seek bar, clicked there first. Updates/s: new
pictures a second while held; First response: to the first; Settle: from
letting go to the last; Advanced: how far the picture moved in the clip.
→ is held on the long clip only: on the others its 127 seeks would pass
the end.

| Run | Clip | Key | Updates/s | First response | Longest freeze | Settle | Advanced |
|---|---|---|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | step | 26.3 | 245 ms | 75 ms | 0 ms | 1.9 s |
| Plays 1080p | Test Jellyfin 4K AVC 40M | back | 21.9 | 26 ms | 100 ms | 60 ms | -1.9 s |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | step | 26.7 | 245 ms | 75 ms | 0 ms | 1.9 s |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | back | 22.7 | 34 ms | 108 ms | 61 ms | -1.9 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | seek | 10.5 | 310 ms | 208 ms | 48 ms | 202.8 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | step | 27.1 | 30 ms | 100 ms | 0 ms | 3.8 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | back | 9.7 | 32 ms | 425 ms | 159 ms | -3.7 s |
| Plays Original | Test Jellyfin 4K AVC 40M | step | 26.4 | 37 ms | 75 ms | 0 ms | 1.9 s |
| Plays Original | Test Jellyfin 4K AVC 40M | back | 17.7 | 37 ms | 108 ms | 87 ms | -1.8 s |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | step | 26.9 | 33 ms | 67 ms | 0 ms | 1.9 s |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | back | 19.9 | 34 ms | 92 ms | 72 ms | -1.9 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | seek | 11.2 | 83 ms | 201 ms | 201 ms | 214.3 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | step | 26.9 | 34 ms | 100 ms | 0 ms | 3.7 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | back | 5.0 | 31 ms | 550 ms | 162 ms | -3.7 s |

Before MM-1388, `.` held showed 11.5 to 12.9 frames a second on the
Jellyfin clips, the first 81 to 103 ms in, and 0.5 to 1.2 on the long
clip, standing still up to 3.5 s. Before MM-1389, `,` held showed 10.7
to 12.7 on the Jellyfin clips and 3.7 on the long clip, the first 102 to
145 ms in. Before MM-1415, → held showed 0.2 a second, standing still
3.8 s, and went 260 to 266 s: each repeat went on from the keyframe the
seek before it landed on, where now the repeats pressed while one seek
is on its way go on together. Before MM-1448, `.` was held from where the
clip paused, on the long clip 1.5 s or 4.5 s in as its window showed it
sooner or later: from 4.5 s it read 17 to 18 frames a second, standing
still 1.2 s through a fade; from 1.5 s about 1, standing still 2.7 s
through a still shot and flat white frames the bench can't tell apart.
Plays showed each frame either way, 114 steps in 4 s. Held from halfway,
the Jellyfin clips' first step, frame 899, looks like 898 to the bench at
1080p, so their first response reads at the first repeat, 245 ms, though
Plays shows it at once. Measured again with MM-1417's build, `,` held
shows 22 to 23 a second on the Jellyfin clips at 1080p and 18 to 20 at
Original, where after MM-1415 it showed 17 to 18 and 11 to 13.

## Playing

Each speed played from where the clip's frames differ most from the one
before, 10 s, or 6.3 s at 4× on the 30 s clips, after 0.8 s to settle.
Moved at: how fast the picture went through the clip; Shown/s: new
pictures a second; Due/s: the clip's frames a second at the speed, or the
display's 120 if fewer; Skipped: frames passed over that the display had
room for; Jank/s: pictures up a refresh or more longer than due. CPU:
Plays' and its VideoToolbox decoders' CPU time, in percent of a core; On P
cores: the part of it on performance cores, the rest being on efficiency
cores; CPU power: the CPU's energy for them, as the kernel reckons it, not
the GPU's or the display's.

| Run | Clip | Speed | Moved at | Shown/s | Due/s | Skipped | Jank/s | CPU | On P cores | CPU power |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 59.7 | 60 | 3 | 12.4 | 39 % | 11 % | 0.08 W |
| Plays 1080p | Test Jellyfin 4K AVC 40M | 2× | 2.0× | 100.4 | 120 | 190 | 19.1 | 44 % | 18 % | 0.11 W |
| Plays 1080p | Test Jellyfin 4K AVC 40M | 4× | 4.0× | 89.7 | 120 | 669 | 29.3 | 44 % | 16 % | 0.12 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 59.9 | 60 | 2 | 10.6 | 38 % | 12 % | 0.08 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 2× | 2.0× | 105.8 | 120 | 135 | 14.2 | 45 % | 21 % | 0.12 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 4× | 4.0× | 94.5 | 120 | 620 | 25.1 | 48 % | 15 % | 0.11 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1× | 1.1× | 22.2 | 30 | 100 | 6.5 | 29 % | 12 % | 0.06 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 2× | 2.1× | 52.5 | 60 | 102 | 9.6 | 39 % | 13 % | 0.08 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 4× | 4.0× | 89.4 | 120 | 319 | 23.8 | 48 % | 13 % | 0.10 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 59.8 | 60 | 3 | 7.3 | 37 % | 14 % | 0.08 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 2× | 2.0× | 100.8 | 120 | 186 | 18.6 | 46 % | 13 % | 0.10 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 4× | 4.0× | 89.9 | 120 | 668 | 28.8 | 46 % | 15 % | 0.11 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 60.0 | 60 | 1 | 7.4 | 39 % | 13 % | 0.08 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 2× | 2.0× | 108.2 | 120 | 114 | 11.5 | 46 % | 18 % | 0.12 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 4× | 4.0× | 97.5 | 120 | 606 | 22.1 | 49 % | 16 % | 0.12 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1× | 1.1× | 20.3 | 30 | 135 | 6.7 | 29 % | 15 % | 0.06 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 2× | 2.1× | 50.0 | 60 | 152 | 9.6 | 40 % | 15 % | 0.09 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 4× | 4.1× | 95.8 | 120 | 301 | 18.0 | 35 % | 39 % | 0.24 W |

Before MM-1417, at 2× and 4× the Jellyfin clips moved at 1.7× (H.264)
to 1.9× (HEVC), showing 85 to 98 new pictures a second, and at 4× passed
none over: the picture fell behind the clock. The long clip moved at 3.5×
to 3.6× at 4×. At 1× nothing changed.

## Hovering

Played at 1× as above, the pointer off the window, then moving along the
seek bar from 5 % to 95 % and back, 2 s each way, not pressed: as Plays
shows a picture of the frame under it over the time (MM-1390).

| Run | Clip | Speed | Moved at | Shown/s | Due/s | Skipped | Jank/s | CPU | On P cores | CPU power |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 59.7 | 60 | 1 | 8.4 | 35 % | 16 % | 0.09 W |
| Plays 1080p | Test Jellyfin 4K AVC 40M | 1×, hovering | 1.0× | 59.9 | 60 | 1 | 8.4 | 50 % | 82 % | 0.41 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 59.8 | 60 | 1 | 7.7 | 35 % | 17 % | 0.10 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1×, hovering | 1.0× | 60.0 | 60 | 1 | 8.7 | 49 % | 90 % | 0.45 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1× | 1.1× | 22.3 | 30 | 99 | 6.6 | 25 % | 18 % | 0.07 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1×, hovering | 1.1× | 21.9 | 30 | 117 | 6.7 | 43 % | 82 % | 0.38 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 59.8 | 60 | 1 | 8.0 | 35 % | 17 % | 0.09 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 1×, hovering | 1.0× | 60.0 | 60 | 1 | 8.1 | 49 % | 88 % | 0.43 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 59.9 | 60 | 1 | 7.1 | 35 % | 18 % | 0.10 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1×, hovering | 1.0× | 60.0 | 60 | 0 | 7.8 | 51 % | 89 % | 0.45 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1× | 1.1× | 20.3 | 30 | 135 | 6.7 | 24 % | 21 % | 0.08 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1×, hovering | 1.1× | 18.7 | 30 | 150 | 6.9 | 42 % | 84 % | 0.42 W |

Before MM-1390, with the time alone over the seek bar, hovering showed
as many frames a second, and took 38 to 41 % of a core on the Jellyfin
clips and 34 % on the long clip, drawing 0.26 to 0.28 W.

## Memory

Plays' and its decoders' footprint 1.5 s and 6 s after the clip opened,
playing; after play was pressed, paused 10 s; and after a drag from 20 %
to 60 % of the seek bar in 1 s, paused. Paused: the footprint 10 s
paused, and the CPU and wakeups a second meanwhile, for MM-1392 to be
judged by.

| Run | Clip | Opened 1.5 s | Opened 6 s | Played 1.5 s | Played 6 s | Dragged 1.5 s | Dragged 6 s | Paused 10 s | Paused CPU | Paused wakeups/s |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 1079 MiB | 920 MiB | 972 MiB | 973 MiB | 1512 MiB | 1193 MiB | 935 MiB | 7 % | 270 |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1146 MiB | 987 MiB | 1055 MiB | 1056 MiB | 1600 MiB | 1319 MiB | 1053 MiB | 8 % | 269 |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1153 MiB | 1018 MiB | 1068 MiB | 1068 MiB | 1664 MiB | 1299 MiB | 1114 MiB | 6 % | 269 |
| Plays Original | Test Jellyfin 4K AVC 40M | 1197 MiB | 1040 MiB | 1083 MiB | 1082 MiB | 1535 MiB | 1281 MiB | 1062 MiB | 11 % | 270 |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1255 MiB | 1095 MiB | 1161 MiB | 1161 MiB | 1631 MiB | 1339 MiB | 1156 MiB | 10 % | 270 |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1217 MiB | 1068 MiB | 1135 MiB | 1134 MiB | 1716 MiB | 1413 MiB | 1163 MiB | 7 % | 268 |

Before MM-1389, which keeps frames around the playhead while paused,
Plays held 699 to 885 MiB paused 10 s, 895 to 1021 6 s after a drag and
954 to 1142 6 s after play was pressed, and used 1 to 2 % of the CPU
paused.

## What shows

- A click shows the frame it lands on and nothing between: on the long
  clip, slower the further that frame is from a keyframe: at 1080p,
  220 ms 16 frames past one and 870 ms 216 past.
- Dragging, the picture follows the pointer: 11 to 13 new pictures a
  second on the Jellyfin clips at 1080p, 8 to 9 at Original, and 4 to 5
  on the long clip, where the keyframe before the spot shows first while
  its frame decodes; it stands still up to 0.6 s on the Jellyfin clips
  and 0.9 s on the long one.
- → held shows where each seek lands, 10 to 11 a second on the long
  clip, the repeats pressed meanwhile going on together from there; it
  stands still up to 0.2 s.
- `.` held shows the next frame at most repeats, 26 to 27 of its 33 a
  second, on the long clip too, standing still up to 0.1 s, and nothing
  is left to show once let go.
- `,` held shows the frames kept as they were decoded, the first 26 to
  37 ms in: at 1080p, 22 to 23 a second on the Jellyfin clips and 10 on
  the long clip; at Original, where fewer fit, 18 to 20 and 5, seeking
  from the keyframe before where none is kept.
- Max Resolution at Original is slower than at 1080p, by up to a fifth on
  the long clip.
- At 1× the 60 fps clips show every frame, but 7 or 8 a second stay up a
  refresh too long, and about as many a refresh too short.
- At 2× and 4× they move through the clip at the speed: Plays shows 100
  to 108 frames a second at 2× and 90 to 98 at 4×, as many as
  VideoToolbox decodes, passing the rest over to keep up.
- At 1× the long clip shows 20 to 22 of its 30 frames a second: a frame
  stays up twice as long and the next is passed over.
- Plays' CPU time is mostly on efficiency cores, a tenth on performance
  ones, drawing a tenth of a watt.
- Hovering the seek bar while it plays, the frames under the pointer
  decoded for their pictures, the 60 fps clips show every frame as before,
  and the long clip up to 2 fewer a second; Plays takes half a core, 10
  points more than with the time alone, mostly on performance cores, and
  0.4 W.
- Paused, the frames kept around the playhead take up to 256 MiB more,
  filled within a second or two, the CPU busier meanwhile; once play is
  pressed they're let go of, and Plays holds 20 to 70 MiB more than it
  did without them.
- Paused, Plays and its decoders wake the CPU 268 to 270 times a second
  on every clip, over twice the display's refreshes.
