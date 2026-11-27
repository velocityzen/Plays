# Subtitles: benchmarks

```sh
cargo bench -p subtitles --features gpui
```

Each run's median: allocations, grows (reallocations), bytes allocated,
time. Divan's `AllocProfiler` counts them; `benches/` has one file for each
part of the crate. A frame painted keeps the text laid out before it, as
Plays draws frames.

Measured with MM-596, on an Apple M4 Max, macOS 27.2, Rust 1.100.

## ass

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `header`: a script's header, two styles | 38 | 3 | 993 B | 2.1 µs |
| `line`: a line of it | 5 | 1 | 495 B | 1.3 µs |
| `line_without_a_script`: as other text formats come | 6 | 0 | 502 B | 735 ns |
| `moving_line_at_a_moment`: worked out for a frame | 2 | 0 | 238 B | 160 ns |

## text

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `plain_line`: two rows | 2 | 0 | 262 B | 167 ns |

## bitmap

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `indices_into_pixels`: 1440 × 120 | 1 | 0 | 691 KB | 72 µs |
| `pixels_into_a_picture` | 2 | 0 | 152 B | 18 ns |

## cue, a frame

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `still_lines`: two | 0 | 0 | 0 B | 13 ns |
| `moving_line` | 5 | 0 | 1.06 KB | 205 ns |
| `karaoke` | 0 | 0 | 14 B | 12 ns |

## render, a frame

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `nothing_painted`: gpui's own, without subtitles | 5 | 0 | 4.50 KB | 1.9 µs |
| `plain_painted`: two rows in a 1280 × 720 block | 9 | 0 | 36.6 KB | 24 µs |
| `styled_painted`: the ASS line | 9 | 0 | 40.1 KB | 27 µs |
| `plain_laid_out`: for a 1920 × 1080 screenshot | 47 | 62 | 29.7 KB | 6.4 µs |
| `styled_laid_out` | 80 | 75 | 47.9 KB | 8.8 µs |
| `plain_into_pixels`: laid out, drawn | 114 | 0 | 123 KB | 640 µs |
| `styled_into_pixels` | 90 | 0 | 140 KB | 878 µs |
