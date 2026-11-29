# Subtitles: benchmarks

```sh
cargo bench -p subtitles --features gpui
```

Each run's median: allocations, grows (reallocations), bytes allocated,
time. Divan's `AllocProfiler` counts them; `benches/` has one file for each
part of the crate. A frame painted keeps the text laid out before it, as
Plays draws frames.

Measured with MM-600 (`styled_into_pixels` with MM-602), on an Apple M4 Max, macOS 27.2, Rust 1.100.

## ass

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `header`: a script's header, two styles | 38 | 3 | 1.09 KB | 2.2 µs |
| `line`: a line of it | 5 | 1 | 527 B | 1.4 µs |
| `line_without_a_script`: as other text formats come | 6 | 0 | 534 B | 828 ns |
| `moving_line_at_a_moment`: worked out for a frame | 2 | 0 | 270 B | 220 ns |

## text

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `plain_line`: two rows | 2 | 0 | 294 B | 205 ns |

## bitmap

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `indices_into_pixels`: 1440 × 120 | 1 | 0 | 691 KB | 75 µs |
| `pixels_into_a_picture` | 2 | 0 | 152 B | 18 ns |

## captions, a packet

Measured with MM-614.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `packet_read`: an SEI's pair and a 4 KB slice | 0 | 0 | 0 B | 34 ns |
| `pictures_ordered`: a picture's pair, of I, P, B, B | 0 | 0 | 0 B | 9.8 ns |

## webvtt, a cue written

Measured with MM-620.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `cue_written`: two rows at the top, one italic | 0 | 0 | 0 B | 359 ns |

## ttml, a file read

Measured with MM-615.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `document_read`: 100 paragraphs in a region, a span of each styled | 322 | 22 | 75.8 KB | 96 µs |

## demuxed, a packet

Measured with MM-615; timed text with MM-616.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `matroska_block`: a cue, its settings and identifier beside it | 3 | 0 | 621 B | 487 ns |
| `mov_text_karaoke`: four words sung, a cue each | 13 | 0 | 2.71 KB | 1.1 µs |
| `mov_text_sample`: two lines, a run styled | 3 | 0 | 686 B | 435 ns |
| `mp4_sample`: two cues, each placed | 5 | 0 | 1.71 KB | 998 ns |
| `ttml_sample`: two paragraphs | 20 | 3 | 3.60 KB | 2.1 µs |

## moov, a file's text tracks

Measured with MM-615.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `movie_read`: video, sound and WebVTT, after their media | 2 | 0 | 302 B | 188 ns |

## cue, a frame

`scrolling_line` measured with MM-616.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `still_lines`: two | 0 | 0 | 0 B | 20 ns |
| `moving_line` | 5 | 0 | 1.19 KB | 244 ns |
| `karaoke` | 0 | 0 | 0 B | 17 ns |
| `scrolling_line`: timed text through its box | 6 | 0 | 1.43 KB | 85 ns |

## render, a frame

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `nothing_painted`: gpui's own, without subtitles | 5 | 0 | 4.50 KB | 1.8 µs |
| `plain_painted`: two rows in a 1280 × 720 block | 9 | 0 | 36.6 KB | 24 µs |
| `styled_painted`: the ASS line | 9 | 0 | 40.1 KB | 27 µs |
| `plain_laid_out`: for a 1920 × 1080 screenshot | 47 | 62 | 29.7 KB | 6.0 µs |
| `styled_laid_out` | 78 | 69 | 49.7 KB | 8.8 µs |
| `plain_into_pixels`: laid out, drawn | 114 | 0 | 123 KB | 645 µs |
| `styled_into_pixels`: its outline and shadow each one shape | 38 | 0 | 363 KB | 1.1 ms |
