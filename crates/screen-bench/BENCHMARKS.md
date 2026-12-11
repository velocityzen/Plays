# Screen bench: benchmarks

```sh
script/screen-bench
```

Plays driven by real mouse and key events, and timed by what its window
shows: ScreenCaptureKit takes the player's windows at each screen refresh,
each picture's video is shrunk to 16 × 9 grey and matched to a frame of
the clip, and events and pictures are timed on the same host clock. Each
row is the median of three runs, the player paused before each.

Measured with MM-1384, on an Apple M4 Max with a 120 Hz display, macOS
27.2, Rust 1.100: the window 1600 × 900 points, → seeking 1 s, keys
repeating after 225 ms and then every 30 ms, the fastest macOS allows.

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

`.` (Next Frame) and → (Seek Forward) held 4 s. Updates/s: new pictures a
second while held; First response: to the first; Settle: from letting go
to the last; Advanced: how far the picture moved in the clip. → is held on
the long clip only: on the others its 127 seeks would pass the end.

| Run | Clip | Key | Updates/s | First response | Longest freeze | Settle | Advanced |
|---|---|---|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | step | 9.0 | 112 ms | 142 ms | 89 ms | 1.9 s |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | step | 11.2 | 110 ms | 114 ms | 102 ms | 1.9 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | seek | 0.2 | 101 ms | 3789 ms | 88 ms | 179.5 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | step | 1.2 | 506 ms | 1092 ms | 881 ms | 3.7 s |
| Plays Original | Test Jellyfin 4K AVC 40M | step | 8.9 | 134 ms | 142 ms | 170 ms | 1.9 s |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | step | 9.7 | 139 ms | 137 ms | 145 ms | 1.9 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | seek | 0.2 | 112 ms | 3793 ms | 129 ms | 179.1 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | step | 0.2 | 2027 ms | 3558 ms | 99 ms | 3.4 s |

Of the six runs of `.` held on the long clip, three show a frame half a
second in, and three nothing until about when it's let go: its medians
fall between.

## What shows

- A click shows the frame it lands on and nothing between: on the long
  clip, slower the further that frame is from a keyframe: at 1080p,
  220 ms 16 frames past one and 870 ms 216 past.
- Dragging, the bar follows the pointer but the picture doesn't: it shows
  the frame where the pointer stops, half a second later, or is let go.
- → held seeks on each repeat, but the picture shows the first and then
  nothing until let go.
- Max Resolution at Original is slower than at 1080p, by up to a fifth on
  the long clip.
