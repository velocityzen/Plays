# Subtitles: benchmarks

```sh
cargo bench -p subtitles --features gpui
```

Each run's median: allocations, grows (reallocations), bytes allocated,
time. Divan's `AllocProfiler` counts them; `benches/` has one file for each
part of the crate.

Measured with MM-617, on an Apple M4 Max, macOS 27.2, Rust 1.100.

## ass

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `header`: a script's header, two styles | 112 | 12 | 1.86 KB | 4.2 µs |
| `line`: a line of it | 8 | 6 | 1.90 KB | 1.3 µs |
| `line_without_a_script`: as other text formats come | 8 | 3 | 1.84 KB | 708 ns |
| `moving_line_at_a_moment`: worked out for a frame | 4 | 1 | 736 B | 173 ns |

## text

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `plain_line`: two rows | 4 | 5 | 628 B | 354 ns |

## bitmap

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `indices_into_pixels`: 1440 × 120 | 1 | 0 | 691 KB | 72 µs |
| `pixels_into_a_picture` | 2 | 0 | 152 B | 18 ns |

## cue, a frame

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `still_lines`: two | 1 | 0 | 32 B | 18 ns |
| `moving_line` | 7 | 1 | 1.44 KB | 213 ns |
| `karaoke` | 1 | 0 | 43 B | 16 ns |

## render, a frame

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `nothing_painted`: gpui's own, without subtitles | 5 | 0 | 4.50 KB | 1.8 µs |
| `plain_painted`: two rows in a 1280 × 720 block | 38 | 3 | 61.8 KB | 26 µs |
| `styled_painted`: the ASS line | 78 | 11 | 82.8 KB | 31 µs |
| `plain_laid_out`: for a 1920 × 1080 screenshot | 47 | 62 | 29.7 KB | 6.0 µs |
| `styled_laid_out` | 89 | 76 | 47.7 KB | 8.7 µs |
| `plain_into_pixels`: laid out, drawn | 393 | 0 | 345 KB | 671 µs |
| `styled_into_pixels` | 400 | 0 | 584 KB | 910 µs |
