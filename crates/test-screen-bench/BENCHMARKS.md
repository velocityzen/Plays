# Screen bench: benchmarks

```sh
script/screen-bench
```

Plays driven by real mouse and key events, and timed by what its window
shows: ScreenCaptureKit takes the player's windows at each screen refresh,
each picture's video is shrunk to 16 × 9 grey, each cell the mean of its
pixels, and matched to a frame of the clip, and events and pictures are
timed on the same host clock. Each row is the median of three runs, the
player paused before each.

Measured with MM-1418's bench and build, hovering with MM-1419's build
and playing with MM-1467's, on an Apple M4 Max with a 120 Hz display,
macOS 27.2, Rust 1.100, the Mac otherwise idle: the window
1600 × 900 points, → seeking 1 s, keys repeating after 225 ms and then
every 30 ms, the fastest macOS allows.

Before MM-1418, the bench took 256 pixels of each cell where it now
takes their mean, and pictures of detailed frames moving looked as much
like the frames on either side: at 1× the long clip read 20 to 22 frames
a second, a few standing twice as long, where Plays showed all 30 in
turn, and at 2× the H.264 Jellyfin clip read 100, more than the 95 Plays
counted showing. The numbers before it below were read that way.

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
| Plays 1080p | Test Jellyfin 4K AVC 40M | 54 ms | 141 ms | 54 ms | 0 of 12 | 0 | 3 |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 45 ms | 133 ms | 45 ms | 0 of 12 | 0 | 3 |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 355 ms | 879 ms | 47 ms | 0 of 12 | 0 | 80 |
| Plays Original | Test Jellyfin 4K AVC 40M | 57 ms | 142 ms | 57 ms | 0 of 12 | 0 | 3 |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 49 ms | 74 ms | 49 ms | 0 of 12 | 0 | 3 |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 359 ms | 892 ms | 45 ms | 0 of 12 | 0 | 80 |

After MM-1389, clicks settled 131 to 140 ms in on the Jellyfin clips and
397 to 402 ms on the long clip, nothing new showing first. Since
MM-1414, pressing the bar shows the keyframe before the spot first where
it's 0.5 s or more back, and since MM-1417 a frame isn't held back five
packets while it decodes.

## Drags

Pressed at 5 %, swept to 95 % in 3 s, held there 0.5 s, swept back to 30 %
in 1.5 s and let go; then three drags of 1 s. Positions/s: new pictures a
second while pressed; Longest freeze: the longest the picture stood still
then; Settle: from letting go to the last new picture.

| Run | Clip | Positions/s | Longest freeze | Settle p50 | Settle max |
|---|---|--:|--:|--:|--:|
| Plays 1080p | Test Jellyfin 4K AVC 40M | 13.8 | 692 ms | 79 ms | 94 ms |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 16.1 | 542 ms | 64 ms | 80 ms |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 4.9 | 825 ms | 344 ms | 514 ms |
| Plays Original | Test Jellyfin 4K AVC 40M | 10.8 | 675 ms | 77 ms | 87 ms |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 12.8 | 525 ms | 67 ms | 79 ms |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 4.8 | 717 ms | 346 ms | 521 ms |

## Keys held

`.` (Next Frame), `,` (Previous Frame) and → (Seek Forward) held 4 s, `.`
and `,` from halfway along the seek bar, clicked there first. Updates/s: new
pictures a second while held; First response: to the first; Settle: from
letting go to the last; Advanced: how far the picture moved in the clip.
→ is held on the long clip only: on the others its 127 seeks would pass
the end.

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
Plays showed each frame either way, 114 steps in 4 s.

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

Before MM-1467, one VideoToolbox decoder decoded each frame, all of them
referred to by others in the Jellyfin clips, and every frame was made
into a picture, though at 4× on a 120 Hz display only every other one
shows: at 4× they showed 98 to 109 new pictures a second, passing 399 to
510 over, and 115 to 119 where macOS kept Plays on its performance cores.
Now two decoders take turns, a run between keyframes each, and frames no
refresh shows aren't made. Measured with HEAD's build and this one, three
runs each: at 1× and 2×, the long clip at 4×, and clicks, drags, keys
held, hovering and memory, read the same within a run's noise. At 4× on
the Jellyfin clips, CPU is 4 to 8 points of a core higher.

Before MM-1463, a frame decoded on the GPU was converted before the next
one decoded, so each frame took the two together: at 2× the Jellyfin
clips showed 92 to 101 new pictures a second, passing 181 to 278 over,
and at 4× 87 to 95, passing 680 to 763. The long clip at 4× showed 95 to
98, passing 183 to 210, and moved at 3.9×. Measured with HEAD's build
and this one, three runs each: at 1×, and clicks, drags, keys held and
memory, read the same within a run's noise. With more frames shown, CPU
at 2× and 4× is 3 to 8 points of a core higher.

Before MM-1419, each refresh showed the frame due when the display link's
queue called for it, 11.5 ms before the refresh shows on this display, so
each frame went on screen that much after its time, behind the sound.
The bench times when pictures change, not where they are against the
clip's clock, and reads the same before and after within a run's noise:
at 1× on the HEVC Jellyfin clip, 597 to 599 of its 599 frames stayed up
2 refreshes each with either build, every core kept busy too, the rest
a frame shown a refresh late and the next on time.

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
| Plays 1080p | Test Jellyfin 4K AVC 40M | 993 MiB | 833 MiB | 860 MiB | 861 MiB | 1404 MiB | 999 MiB | 823 MiB | 8 % | 29 |
| Plays 1080p | Test Jellyfin 4K HEVC 8bit 40M | 1012 MiB | 852 MiB | 881 MiB | 881 MiB | 1427 MiB | 1018 MiB | 844 MiB | 7 % | 29 |
| Plays 1080p | bbb_sunflower_2160p_30fps_normal | 1038 MiB | 883 MiB | 931 MiB | 931 MiB | 1538 MiB | 1149 MiB | 947 MiB | 6 % | 29 |
| Plays Original | Test Jellyfin 4K AVC 40M | 1023 MiB | 865 MiB | 947 MiB | 947 MiB | 1583 MiB | 1080 MiB | 880 MiB | 10 % | 30 |
| Plays Original | Test Jellyfin 4K HEVC 8bit 40M | 1089 MiB | 929 MiB | 979 MiB | 979 MiB | 1499 MiB | 1067 MiB | 954 MiB | 9 % | 30 |
| Plays Original | bbb_sunflower_2160p_30fps_normal | 1089 MiB | 935 MiB | 989 MiB | 989 MiB | 1662 MiB | 1258 MiB | 989 MiB | 5 % | 29 |

Before MM-1389, which keeps frames around the playhead while paused,
Plays held 699 to 885 MiB paused 10 s, 895 to 1021 6 s after a drag and
954 to 1142 6 s after play was pressed, and used 1 to 2 % of the CPU
paused.

## What shows

- A click shows the frame it lands on, 45 to 57 ms in on the Jellyfin
  clips. On the long clip the keyframe before it shows first, 45 to 47
  ms in, and the frame later the further it is past it: at 1080p, 170 ms
  15 frames past one and 750 to 890 ms 220 past.
- Dragging, the picture follows the pointer: 14 to 16 new pictures a
  second on the Jellyfin clips at 1080p, 11 to 13 at Original, and 5 on
  the long clip, where the keyframe before the spot shows first while
  its frame decodes; it stands still up to 0.7 s on the Jellyfin clips
  and 0.8 s on the long one.
- → held shows where each seek lands, 11 to 12 a second on the long
  clip, the repeats pressed meanwhile going on together from there; it
  stands still up to 0.2 s.
- `.` held shows the next frame at most repeats, 28 of its 33 a second,
  on the long clip too, standing still up to 67 ms, and nothing is left
  to show once let go.
- `,` held shows the frames kept as they were decoded, the first 33 to
  36 ms in: at 1080p, 21 to 23 a second on the Jellyfin clips and 10.5
  on the long clip; at Original, where fewer fit, 18 to 20 and 5.5,
  seeking from the keyframe before where none is kept.
- Max Resolution at Original drags a fifth slower than at 1080p on the
  Jellyfin clips; clicks and `.` held are as quick.
- At 1× each clip shows every frame, but for 2 or 3 in 10 s on the long
  clip, each up as long as it's due but for at most one in 2.5 s, and
  each picked for when the refresh it's drawn for shows.
- At 2× and 4× the Jellyfin clips move through the clip at the speed:
  Plays shows 94 to 101 frames a second at 2× and 86 to 94 at 4×,
  passing the rest over to keep up. The long clip shows all 60 at 2×
  and 94 to 96 at 4×.
- Plays' CPU time is mostly on efficiency cores, about a sixth on
  performance ones, drawing a tenth of a watt.
- Hovering the seek bar while it plays, the frames under the pointer
  decoded for their pictures, each clip shows its frames as before;
  Plays takes 3 to 8 points more of a core, nearly all on performance
  cores, and 0.5 W.
- Paused 10 s, Plays holds 823 to 989 MiB with the frames kept around
  the playhead, up to 256 MiB of them; playing, 861 to 989 MiB, less
  than before MM-1389 kept them.
- Paused, Plays and its decoders wake the CPU 29 or 30 times a second
  on every clip, a quarter of the display's refreshes.
