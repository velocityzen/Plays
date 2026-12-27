# Screen bench: benchmarks

```sh
script/screen-bench
```

The bench controls Plays with real mouse and key events, and measures what the
window shows:

1. ScreenCaptureKit captures the windows of the player at each screen refresh.
2. The bench reduces the video in each picture to 16 × 9 gray cells. Each cell
   is the mean of its pixels.
3. It finds the frame of the clip that matches these cells.

Events and pictures use the same host clock. Each row is the median of three
runs. The player is paused before each run.

The bench and the build of MM-1418 gave these results, on an Apple M4 Max with
a 120 Hz display, macOS 27.2 and Rust 1.100. Nothing else used the Mac. The
rows for hovering come from the build of MM-1419, and those for playing from
the build of MM-1467. The window has 1600 × 900 points, and → seeks 1 s. Keys
repeat after 225 ms and then every 30 ms, which is the fastest rate of macOS.

Before MM-1418, the bench used 256 pixels of each cell and not the mean. In
clips with many details, it then confused a frame with the frames next to it.
At 1×, it read 20 to 22 frames a second for the long clip, but Plays showed all
30. At 2×, it read 100 for the H.264 Jellyfin clip, but Plays counted 95. All
numbers below from before MM-1418 have this error.

| Clip | | Keyframes |
|-|-|-|
| `Test Jellyfin 4K AVC 40M` | H.264, 3840 × 2160, 60 fps, 30 s | every 0.2 s |
| `Test Jellyfin 4K HEVC 8bit 40M` | HEVC, 3840 × 2160, 60 fps, 30 s | every 0.2 s |
| `bbb_sunflower_2160p_30fps_normal` | H.264, 3840 × 2160, 30 fps, 10:35 | 4.6 s apart, at most 8.3 s |

The clips are from the [test videos of
Jellyfin](https://repo.jellyfin.org/test-videos/SDR/) and from [Big Buck
Bunny](https://distribution.bbb3d.renderfarming.net/video/mp4/). Put them into
`ignore/bench/`.

## Clicks

The bench clicks twelve times on the seek bar, every 1.6 s. The columns:

- Final: the time to the last new picture after a click
- First: the time to the first new picture
- Missed: clicks without a new picture
- Unmatched: clicks after which no picture matched a frame of the clip
- Frames past keyframe: the distance from the previous keyframe to the clicked
  frame. The decoder must decode all of these frames.

| Run | Clip | Final p50 | Final p90 | First p50 | Missed | Unmatched | Frames past keyframe |
|---|---|--:|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 54 ms | 141 ms | 54 ms | 0 of 12 | 0 | 3 |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 45 ms | 133 ms | 45 ms | 0 of 12 | 0 | 3 |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 355 ms | 879 ms | 47 ms | 0 of 12 | 0 | 80 |
| Plays Original | Test Jellyfin 4K AVC 40M | 57 ms | 142 ms | 57 ms | 0 of 12 | 0 | 3 |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 49 ms | 74 ms | 49 ms | 0 of 12 | 0 | 3 |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 359 ms | 892 ms | 45 ms | 0 of 12 | 0 | 80 |

After MM-1389, the final picture was also the first one. It came after 131 to
140 ms for the Jellyfin clips and after 397 to 402 ms for the long clip. Since
MM-1414, Plays first shows a previous keyframe that is at least 0.5 s back.
Since MM-1417, the decoder does not wait for five more packets before it gives
a frame.

## Drags

The first drag goes from 5 % to 95 % in 3 s and waits there for 0.5 s. Then it
goes back to 30 % in 1.5 s. Three drags of 1 s follow. The columns:

- Positions/s: new pictures per second during the drag
- Longest freeze: the longest time without a new picture during the drag
- Settle: the time from the end of the drag to the last new picture

| Run | Clip | Positions/s | Longest freeze | Settle p50 | Settle max |
|---|---|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 13.8 | 692 ms | 79 ms | 94 ms |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 16.1 | 542 ms | 64 ms | 80 ms |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 4.9 | 825 ms | 344 ms | 514 ms |
| Plays Original | Test Jellyfin 4K AVC 40M | 10.8 | 675 ms | 77 ms | 87 ms |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 12.8 | 525 ms | 67 ms | 79 ms |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 4.8 | 717 ms | 346 ms | 521 ms |

## Keys held

The bench holds `.` (Next Frame), `,` (Previous Frame) and → (Seek Forward) for
4 s. For `.` and `,`, it first clicks the middle of the seek bar. It holds →
only for the long clip, because the 127 seeks go past the end of the other
clips. The columns:

- Updates/s: new pictures per second while the key is down
- First response: the time to the first new picture
- Longest freeze: the longest time without a new picture
- Settle: the time from the release of the key to the last new picture
- Advanced: how far the position moved in the clip

| Run | Clip | Key | Updates/s | First response | Longest freeze | Settle | Advanced |
|---|---|---|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | step | 28.2 | 30 ms | 42 ms | 0 ms | 1.9 s |
| Plays 1080p | Test Jellyfin 4K AVC 40M | back | 21.5 | 34 ms | 100 ms | 67 ms | -1.9 s |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | step | 28.3 | 33 ms | 42 ms | 0 ms | 1.9 s |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | back | 22.9 | 36 ms | 108 ms | 62 ms | -1.9 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | seek | 11.7 | 45 ms | 175 ms | 102 ms | 181.0 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | step | 27.6 | 34 ms | 67 ms | 0 ms | 3.8 s |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | back | 10.5 | 36 ms | 417 ms | 128 ms | -3.7 s |
| Plays Original | Test Jellyfin 4K AVC 40M | step | 28.0 | 37 ms | 42 ms | 0 ms | 1.9 s |
| Plays Original | Test Jellyfin 4K AVC 40M | back | 17.7 | 35 ms | 100 ms | 75 ms | -1.9 s |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | step | 27.8 | 31 ms | 42 ms | 0 ms | 1.9 s |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | back | 20.1 | 35 ms | 92 ms | 76 ms | -1.9 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | seek | 11.5 | 50 ms | 183 ms | 108 ms | 191.8 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | step | 27.5 | 37 ms | 67 ms | 0 ms | 3.7 s |
| Plays Original | bbb_sunflower_2160p_30fps_normal | back | 5.5 | 33 ms | 508 ms | 132 ms | -3.8 s |

Earlier results:

- Before MM-1388, `.` showed 11.5 to 12.9 frames per second for the Jellyfin
  clips, with the first after 81 to 103 ms. It showed 0.5 to 1.2 for the long
  clip, with a freeze of up to 3.5 s.
- Before MM-1389, `,` showed 10.7 to 12.7 frames per second for the Jellyfin
  clips and 3.7 for the long clip, with the first after 102 to 145 ms.
- Before MM-1415, → showed 0.2 pictures per second, with a freeze of 3.8 s, and
  moved 260 to 266 s. Each repeat started at the keyframe of the previous seek.
  Now Plays combines all repeats that arrive during one seek.
- Before MM-1448, `.` started where the clip paused, which was at 1.5 s or 4.5
  s in the long clip. From 4.5 s, the bench read 17 to 18 frames per second,
  with a freeze of 1.2 s in a fade. From 1.5 s, it read about 1, with a freeze
  of 2.7 s. That part has a still shot and white frames, which the bench cannot
  tell apart. Plays showed each frame in both cases, with 114 steps in 4 s.

## Playing

The bench plays each clip at each speed for 10 s, from the part with the
largest differences between frames. At 4×, it plays the 30 s clips for 6.3 s.
The first 0.8 s do not count. The columns:

- Moved at: the speed at which the picture went through the clip
- Shown/s: new pictures per second
- Due/s: the frames per second of the clip at this speed, up to the 120 of the
  display
- Skipped: frames that did not show, although the display had time for them
- Jank/s: pictures that stayed at least one refresh too long, per second
- CPU: the CPU time of Plays and its VideoToolbox decoders, in percent of a
  core
- On P cores: the part of the CPU time on performance cores. The rest is on
  efficiency cores.
- CPU power: the power of the CPU for this work, from the kernel, without the
  GPU and the display

| Run | Clip | Speed | Moved at | Shown/s | Due/s | Skipped | Jank/s | CPU | On P cores | CPU power |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 60.0 | 60 | 0 | 0.0 | 35 % | 18 % | 0.09 W |
| Plays 1080p | Test Jellyfin 4K AVC 40M | 2× | 2.0× | 119.8 | 120 | 0 | 0.1 | 50 % | 15 % | 0.12 W |
| Plays 1080p | Test Jellyfin 4K AVC 40M | 4× | 4.0× | 119.9 | 120 | 0 | 0.0 | 59 % | 25 % | 0.18 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 60.0 | 60 | 0 | 0.1 | 35 % | 18 % | 0.09 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 2× | 2.0× | 120.0 | 120 | 0 | 0.0 | 51 % | 14 % | 0.11 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 4× | 4.0× | 120.1 | 120 | 0 | 0.0 | 58 % | 26 % | 0.18 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1× | 1.0× | 29.9 | 30 | 2 | 0.2 | 25 % | 23 % | 0.08 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 2× | 2.0× | 59.9 | 60 | 2 | 0.1 | 40 % | 12 % | 0.08 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 4× | 4.0× | 119.9 | 120 | 0 | 0.0 | 52 % | 15 % | 0.13 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 60.0 | 60 | 0 | 0.3 | 35 % | 17 % | 0.09 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 2× | 2.0× | 120.0 | 120 | 0 | 0.1 | 52 % | 16 % | 0.12 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 4× | 4.0× | 119.9 | 120 | 0 | 0.0 | 60 % | 25 % | 0.19 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 60.0 | 60 | 0 | 0.2 | 35 % | 18 % | 0.09 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 2× | 2.0× | 119.9 | 120 | 0 | 0.1 | 54 % | 14 % | 0.12 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 4× | 4.0× | 120.1 | 120 | 0 | 0.0 | 58 % | 28 % | 0.19 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1× | 1.0× | 29.7 | 30 | 3 | 0.3 | 25 % | 21 % | 0.08 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 2× | 2.0× | 60.0 | 60 | 1 | 0.2 | 40 % | 13 % | 0.09 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 4× | 4.0× | 120.0 | 120 | 0 | 0.0 | 55 % | 15 % | 0.12 W |

### Before MM-1467

One VideoToolbox decoder decoded each frame. In the Jellyfin clips, other
frames refer to every frame, so none can be skipped. Plays also made a picture
of every frame, although a 120 Hz display shows only every second one at 4×. At
4×, these clips showed 98 to 109 new pictures per second, and skipped 399 to
510 frames. If macOS kept Plays on the performance cores, they showed 115 to
119.

Now two decoders take turns. Each one decodes the frames between two keyframes,
and Plays makes no picture of a frame that no refresh shows. Three runs with
each build gave the same results for all other measurements, within the noise
of a run. At 4× with the Jellyfin clips, the CPU time is 4 to 8 points of a
core higher.

### Before MM-1463

Plays converted each frame from the GPU before it decoded the next one, so a
frame took the time of both steps:

- At 2×, the Jellyfin clips showed 92 to 101 new pictures per second, and
  skipped 181 to 278 frames.
- At 4×, they showed 87 to 95, and skipped 680 to 763.
- At 4×, the long clip showed 95 to 98, skipped 183 to 210, and moved at 3.9×.

Three runs with each build gave the same results at 1×, and for clicks, drags,
keys and memory, within the noise of a run. Plays now shows more frames, so the
CPU time at 2× and 4× is 3 to 8 points of a core higher.

### Before MM-1419

Each refresh showed the frame for the time at which the queue of the display
link asked for it. On this display, this is 11.5 ms before the refresh shows.
Each frame was therefore late by this time, compared with the sound.

The bench measures when pictures change, and does not compare them with the
clock of the clip. Its results are the same before and after, within the noise
of a run. With both builds, 597 to 599 of the 599 frames of the HEVC Jellyfin
clip stayed for 2 refreshes at 1×. This was also the result with all cores
busy. The other frames were one refresh late, and the next frame was on time.

### Before MM-1417

At 2× and 4×, the Jellyfin clips moved at 1.7× (H.264) to 1.9× (HEVC), and
showed 85 to 98 new pictures per second. At 4×, Plays skipped no frames, so the
picture was behind the clock. At 4×, the long clip moved at 3.5× to 3.6×. At
1×, nothing changed.

## Hovering

The bench plays each clip at 1×, first with the pointer outside of the window.
Then it moves the pointer along the seek bar from 5 % to 95 % and back, 2 s in
each direction, without a click. Plays then shows a small picture of the frame
under the pointer (MM-1390).

| Run | Clip | Speed | Moved at | Shown/s | Due/s | Skipped | Jank/s | CPU | On P cores | CPU power |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 60.0 | 60 | 0 | 0.2 | 34 % | 17 % | 0.10 W |
| Plays 1080p | Test Jellyfin 4K AVC 40M | 1×, hovering | 1.0× | 60.1 | 60 | 0 | 0.3 | 38 % | 99 % | 0.49 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 60.0 | 60 | 0 | 0.1 | 35 % | 16 % | 0.10 W |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1×, hovering | 1.0× | 60.0 | 60 | 0 | 0.4 | 39 % | 99 % | 0.52 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1× | 1.0× | 29.8 | 30 | 2 | 0.2 | 27 % | 18 % | 0.07 W |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1×, hovering | 1.0× | 29.8 | 30 | 3 | 0.3 | 33 % | 99 % | 0.46 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 1× | 1.0× | 60.0 | 60 | 0 | 0.1 | 35 % | 16 % | 0.10 W |
| Plays Original | Test Jellyfin 4K AVC 40M | 1×, hovering | 1.0× | 60.1 | 60 | 0 | 0.5 | 38 % | 99 % | 0.49 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1× | 1.0× | 60.0 | 60 | 0 | 0.3 | 35 % | 16 % | 0.10 W |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1×, hovering | 1.0× | 60.1 | 60 | 0 | 0.3 | 39 % | 99 % | 0.55 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1× | 1.0× | 29.7 | 30 | 3 | 0.4 | 25 % | 22 % | 0.09 W |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1×, hovering | 1.0× | 29.7 | 30 | 3 | 0.4 | 33 % | 99 % | 0.50 W |

Before MM-1390, only the time showed above the seek bar. The number of frames
per second was the same. The CPU time was 38 to 41 % of a core for the Jellyfin
clips and 34 % for the long clip. The CPU power was 0.26 to 0.28 W.

## Memory

The table shows the memory footprint of Plays and its decoders, 1.5 s and 6 s
after each of these events:

- Opened: the clip opens and plays
- Played: playback starts again after a pause of 10 s
- Dragged: a drag from 20 % to 60 % of the seek bar in 1 s, while the clip is
  paused

The columns for Paused contain the footprint after a pause of 10 s, and the CPU
time and the wakeups per second during the pause. They are the baseline for
MM-1392.

| Run | Clip | Opened 1.5 s | Opened 6 s | Played 1.5 s | Played 6 s | Dragged 1.5 s | Dragged 6 s | Paused 10 s | Paused CPU | Paused wakeups/s |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 993 MiB | 833 MiB | 860 MiB | 861 MiB | 1404 MiB | 999 MiB | 823 MiB | 8 % | 29 |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1012 MiB | 852 MiB | 881 MiB | 881 MiB | 1427 MiB | 1018 MiB | 844 MiB | 7 % | 29 |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1038 MiB | 883 MiB | 931 MiB | 931 MiB | 1538 MiB | 1149 MiB | 947 MiB | 6 % | 29 |
| Plays Original | Test Jellyfin 4K AVC 40M | 1023 MiB | 865 MiB | 947 MiB | 947 MiB | 1583 MiB | 1080 MiB | 880 MiB | 10 % | 30 |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1089 MiB | 929 MiB | 979 MiB | 979 MiB | 1499 MiB | 1067 MiB | 954 MiB | 9 % | 30 |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1089 MiB | 935 MiB | 989 MiB | 989 MiB | 1662 MiB | 1258 MiB | 989 MiB | 5 % | 29 |

Since MM-1389, Plays keeps the frames around the position during a pause. The
footprint before this change was:

- 699 to 885 MiB after a pause of 10 s
- 895 to 1021 MiB, 6 s after a drag
- 954 to 1142 MiB, 6 s after playback started again

The CPU time during a pause was 1 to 2 %.

## Summary

- A click shows its frame after 45 to 57 ms in the Jellyfin clips. In the long
  clip, the previous keyframe shows first, after 45 to 47 ms. At 1080p, a frame
  15 frames after a keyframe then needs 170 ms, and a frame 220 frames after it
  needs 750 to 890 ms.
- During a drag, the picture follows the pointer. At 1080p, the Jellyfin clips
  show 14 to 16 new pictures per second, and at Original 11 to 13. The long
  clip shows 5, because the previous keyframe shows first. The longest freeze
  is 0.7 s in the Jellyfin clips and 0.8 s in the long clip.
- While → is down, the long clip shows the result of each seek, 11 to 12 times
  per second. The longest freeze is 0.2 s.
- While `.` is down, 28 of the 33 repeats per second show the next frame, also
  in the long clip. The longest freeze is 67 ms. After the release of the key,
  no more pictures follow.
- While `,` is down, Plays shows the frames that it kept, with the first after
  33 to 36 ms. At 1080p, this is 21 to 23 frames per second in the Jellyfin
  clips and 10.5 in the long clip. At Original, fewer frames fit into the
  memory, so it is 18 to 20 and 5.5. If Plays did not keep a frame, it seeks
  from the previous keyframe.
- With the resolution limit at Original, drags in the Jellyfin clips are a
  fifth slower than at 1080p. Clicks and `.` are as fast.
- At 1×, each clip shows every frame, except 2 or 3 in 10 s in the long clip.
  At most one picture in 2.5 s stays longer than its time.
- At 2× and 4×, all clips move at the selected speed.
- Most of the CPU time is on efficiency cores, and about a sixth is on
  performance cores. The CPU power is about a tenth of a watt.
- While the pointer moves over the seek bar, the clip shows the same frames.
  The CPU time is 3 to 8 points of a core higher, almost all of it on
  performance cores, and the CPU power is 0.5 W.
- After a pause of 10 s, the footprint is 823 to 989 MiB. This includes up to
  256 MiB for the frames around the position. During playback, it is 861 to 989
  MiB, which is less than before MM-1389.
- During a pause, Plays and its decoders wake the CPU 29 or 30 times per
  second, which is a quarter of the refreshes of the display.
