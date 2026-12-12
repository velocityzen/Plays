# Screen bench: benchmarks

```sh
script/screen-bench
```

Plays driven by real mouse and key events, and timed by what its window
shows: ScreenCaptureKit takes the player's windows at each screen refresh,
each picture's video is shrunk to 16 × 9 grey and matched to a frame of
the clip, and events and pictures are timed on the same host clock. Each
row is the median of three runs, the player paused before each.

Measured with MM-1384, playing and memory with MM-1385, `.` and `,` held
with MM-1388, on an Apple M4 Max with a 120 Hz display, macOS 27.2, Rust
1.100, the Mac otherwise idle: the window 1600 × 900 points, → seeking
1 s, keys repeating after 225 ms and then every 30 ms, the fastest macOS
allows.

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
| Plays 1080p | Test Jellyfin 4K AVC 40M | 152 ms | 185 ms | 152 ms | 0 of 12 | 0 | 4 |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 152 ms | 170 ms | 152 ms | 0 of 12 | 0 | 4 |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 385 ms | 887 ms | 385 ms | 0 of 12 | 0 | 87 |
| Plays Original | Test Jellyfin 4K AVC 40M | 164 ms | 193 ms | 164 ms | 0 of 12 | 0 | 4 |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 158 ms | 180 ms | 158 ms | 0 of 12 | 0 | 4 |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 449 ms | 1031 ms | 449 ms | 0 of 12 | 1 | 104 |

## Drags

Pressed at 5 %, swept to 95 % in 3 s, held there 0.5 s, swept back to 30 %
in 1.5 s and let go; then three drags of 1 s. Positions/s: new pictures a
second while pressed; Longest freeze: the longest the picture stood still
then; Settle: from letting go to the last new picture.

| Run | Clip | Positions/s | Longest freeze | Settle p50 | Settle max |
|---|---|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 0.4 | 3001 ms | 117 ms | 133 ms |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 0.8 | 3000 ms | 111 ms | 120 ms |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 0.1 | 3006 ms | 369 ms | 535 ms |
| Plays Original | Test Jellyfin 4K AVC 40M | 0.4 | 3004 ms | 128 ms | 153 ms |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 0.8 | 3004 ms | 117 ms | 136 ms |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 0.1 | 3005 ms | 450 ms | 633 ms |

## Keys held

`.` (Next Frame), `,` (Previous Frame) and → (Seek Forward) held 4 s, `,`
from halfway along the seek bar, clicked there first. Updates/s: new
pictures a second while held; First response: to the first; Settle: from
letting go to the last; Advanced: how far the picture moved in the clip.
→ is held on the long clip only: on the others its 127 seeks would pass
the end.

| Run | Clip | Key | Updates/s | First response | Longest freeze | Settle | Advanced |
|---|---|---|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | step | 27.1 | 21 ms | 75 ms | 0 ms | 1.9 s |
| Plays 1080p | Test Jellyfin 4K AVC 40M | back | 11.0 | 116 ms | 144 ms | 145 ms | -1.9 s |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | step | 27.0 | 22 ms | 67 ms | 0 ms | 1.9 s |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | back | 12.5 | 100 ms | 117 ms | 113 ms | -1.9 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | seek | 0.2 | 101 ms | 3789 ms | 88 ms | 179.5 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | step | 17.2 | 21 ms | 583 ms | 0 ms | 3.7 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | back | 4.0 | 137 ms | 492 ms | 156 ms | -3.7 s |
| Plays Original | Test Jellyfin 4K AVC 40M | step | 27.1 | 18 ms | 75 ms | 0 ms | 1.9 s |
| Plays Original | Test Jellyfin 4K AVC 40M | back | 10.9 | 119 ms | 142 ms | 109 ms | -1.9 s |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | step | 27.1 | 18 ms | 67 ms | 0 ms | 1.9 s |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | back | 12.6 | 104 ms | 123 ms | 96 ms | -1.9 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | seek | 0.2 | 112 ms | 3793 ms | 129 ms | 179.1 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | step | 16.2 | 446 ms | 725 ms | 0 ms | 3.7 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | back | 4.0 | 131 ms | 483 ms | 282 ms | -3.7 s |

Before MM-1388, `.` held showed 11.5 to 12.9 frames a second on the
Jellyfin clips, the first 81 to 103 ms in, and 0.5 to 1.2 on the long
clip, standing still up to 3.5 s.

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
| Plays 1080p | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 60.0 | 60 | 0 | 7.6 | 36 % | 12 % | 0.08 W |
| Plays 1080p | Test Jellyfin 4K AVC 40M | 2× | 1.7× | 95.2 | 120 | 87 | 24.3 | 46 % | 12 % | 0.09 W |
| Plays 1080p | Test Jellyfin 4K AVC 40M | 4× | 1.7× | 85.3 | 120 | 0 | 32.8 | 46 % | 13 % | 0.10 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 59.9 | 60 | 1 | 7.4 | 38 % | 10 % | 0.07 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 2× | 1.9× | 99.9 | 120 | 159 | 19.8 | 49 % | 12 % | 0.10 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 4× | 1.9× | 88.4 | 120 | 1 | 30.1 | 48 % | 13 % | 0.11 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1× | 1.1× | 22.2 | 30 | 100 | 6.5 | 27 % | 12 % | 0.06 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 2× | 2.1× | 52.5 | 60 | 103 | 9.9 | 40 % | 11 % | 0.08 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 4× | 3.6× | 87.8 | 120 | 209 | 24.5 | 47 % | 12 % | 0.10 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 59.9 | 60 | 2 | 8.2 | 37 % | 11 % | 0.07 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 2× | 1.7× | 96.6 | 120 | 78 | 22.8 | 47 % | 13 % | 0.10 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 4× | 1.7× | 89.2 | 120 | 1 | 29.3 | 47 % | 13 % | 0.10 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 59.9 | 60 | 1 | 8.1 | 38 % | 10 % | 0.07 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 2× | 1.9× | 101.3 | 120 | 156 | 18.5 | 50 % | 13 % | 0.11 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 4× | 2.0× | 91.4 | 120 | 1 | 27.7 | 49 % | 14 % | 0.11 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1× | 1.1× | 20.3 | 30 | 135 | 6.7 | 28 % | 11 % | 0.06 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 2× | 2.1× | 50.2 | 60 | 152 | 9.4 | 40 % | 11 % | 0.08 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 4× | 3.7× | 86.7 | 120 | 248 | 22.4 | 48 % | 12 % | 0.11 W |

## Memory

Plays' and its decoders' footprint 1.5 s and 6 s after the clip opened,
playing; after play was pressed, paused 10 s; and after a drag from 20 %
to 60 % of the seek bar in 1 s, paused. Paused: the footprint 10 s
paused, and the CPU and wakeups a second meanwhile, for MM-1392 to be
judged by.

| Run | Clip | Opened 1.5 s | Opened 6 s | Played 1.5 s | Played 6 s | Dragged 1.5 s | Dragged 6 s | Paused 10 s | Paused CPU | Paused wakeups/s |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 1081 MiB | 923 MiB | 916 MiB | 916 MiB | 1070 MiB | 890 MiB | 698 MiB | 1 % | 267 |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1150 MiB | 990 MiB | 1023 MiB | 1023 MiB | 1181 MiB | 964 MiB | 769 MiB | 1 % | 267 |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1153 MiB | 1013 MiB | 1002 MiB | 1005 MiB | 1174 MiB | 987 MiB | 798 MiB | 2 % | 268 |
| Plays Original | Test Jellyfin 4K AVC 40M | 1196 MiB | 1039 MiB | 1045 MiB | 1045 MiB | 1151 MiB | 986 MiB | 813 MiB | 2 % | 268 |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1226 MiB | 1067 MiB | 1085 MiB | 1086 MiB | 1179 MiB | 1000 MiB | 839 MiB | 2 % | 267 |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1206 MiB | 1056 MiB | 1053 MiB | 1067 MiB | 1206 MiB | 1024 MiB | 829 MiB | 1 % | 267 |

## What shows

- A click shows the frame it lands on and nothing between: on the long
  clip, slower the further that frame is from a keyframe: at 1080p,
  220 ms 16 frames past one and 870 ms 216 past.
- Dragging, the bar follows the pointer but the picture doesn't: it shows
  the frame where the pointer stops, half a second later, or is let go.
- → held seeks on each repeat, but the picture shows the first and then
  nothing until let go.
- `.` held shows the next frame at most repeats, 27 of its 33 a second,
  and nothing is left to show once let go; on the long clip 16 to 17 a
  second, standing still up to 0.7 s.
- `,` held seeks from the keyframe before at each step: 11 to 13 frames a
  second on the Jellyfin clips, 4 on the long clip.
- Max Resolution at Original is slower than at 1080p, by up to a fifth on
  the long clip.
- At 1× the 60 fps clips show every frame, but 7 or 8 a second stay up a
  refresh too long, and about as many a refresh too short.
- At 2× and 4× they move through the clip at 1.7× (H.264) to 2× (HEVC):
  Plays shows 85 to 100 frames a second, and at 4× passes none over to
  keep up.
- At 1× the long clip shows 20 to 22 of its 30 frames a second: a frame
  stays up twice as long and the next is passed over.
- Plays' CPU time is mostly on efficiency cores, a tenth on performance
  ones, drawing a tenth of a watt.
- Paused, Plays and its decoders wake the CPU 267 times a second on every
  clip, over twice the display's refreshes.
