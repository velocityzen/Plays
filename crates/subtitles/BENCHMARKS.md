# Subtitles: benchmarks

```sh
cargo bench -p subtitles --features gpui
```

Each run's median: allocations, grows (reallocations), bytes allocated,
time. Divan's `AllocProfiler` counts them; `benches/` has one file for each
part of the crate. A frame painted keeps the text laid out before it, as
Plays draws frames.

Measured with MM-619, on an Apple M4 Max, macOS 27.2, Rust 1.100.

## ass

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `header`: a script's header, two styles | 112 | 12 | 1.86 KB | 4.4 µs |
| `line`: a line of it | 7 | 3 | 1.86 KB | 1.2 µs |
| `line_without_a_script`: as other text formats come | 7 | 0 | 1.81 KB | 630 ns |
| `moving_line_at_a_moment`: worked out for a frame | 3 | 0 | 678 B | 157 ns |

## text

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `plain_line`: two rows | 3 | 2 | 594 B | 280 ns |

## bitmap

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `indices_into_pixels`: 1440 × 120 | 1 | 0 | 691 KB | 72 µs |
| `pixels_into_a_picture` | 2 | 0 | 152 B | 19 ns |

## cue, a frame

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `still_lines`: two | 0 | 0 | 0 B | 14 ns |
| `moving_line` | 6 | 0 | 1.37 KB | 195 ns |
| `karaoke` | 0 | 0 | 11 B | 12 ns |

## render, a frame

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `nothing_painted`: gpui's own, without subtitles | 5 | 0 | 4.50 KB | 1.9 µs |
| `plain_painted`: two rows in a 1280 × 720 block | 9 | 0 | 36.6 KB | 24 µs |
| `styled_painted`: the ASS line | 9 | 0 | 40.1 KB | 27 µs |
| `plain_laid_out`: for a 1920 × 1080 screenshot | 47 | 62 | 29.7 KB | 6.1 µs |
| `styled_laid_out` | 77 | 76 | 47.2 KB | 8.7 µs |
| `plain_into_pixels`: laid out, drawn | 114 | 0 | 123 KB | 649 µs |
| `styled_into_pixels` | 90 | 0 | 140 KB | 878 µs |
