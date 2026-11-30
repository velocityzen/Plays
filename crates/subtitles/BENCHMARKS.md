# Subtitles: benchmarks

```sh
cargo bench -p subtitles --features gpui
```

Each run's median: allocations, grows (reallocations), bytes allocated,
time. Divan's `AllocProfiler` counts them; `benches/` has one file for each
part of the crate. A frame painted keeps the text laid out before it, as
Plays draws frames.

Measured with MM-600, on an Apple M4 Max, macOS 27.2, Rust 1.100.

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

Measured with MM-682.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `indices_into_pixels`: 1440 × 120 | 1 | 0 | 691 KB | 66 µs |
| `pixels_into_a_picture` | 2 | 0 | 152 B | 21 ns |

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

Measured with MM-682.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `nothing_painted`: gpui's own, without subtitles | 5 | 0 | 4.50 KB | 1.6 µs |
| `plain_painted`: two rows in a 1280 × 720 block | 9 | 0 | 12.8 KB | 7.3 µs |
| `styled_painted`: the ASS line | 9 | 0 | 16.6 KB | 10 µs |
| `plain_laid_out`: for a 1920 × 1080 screenshot | 35 | 15 | 28.1 KB | 2.6 µs |
| `styled_laid_out` | 76 | 24 | 53.6 KB | 6.4 µs |
| `plain_into_pixels`: laid out, drawn | 36 | 0 | 302 KB | 763 µs |
| `styled_into_pixels`: its outline and shadow each one shape | 38 | 0 | 363 KB | 1.1 ms |
| `blurred_into_pixels`: `\blur4` | 40 | 0 | 1.09 MB | 8.2 ms |
| `turned_into_pixels`: `\frx`, `\fry` and `\frz` | 38 | 0 | 1.02 MB | 3.6 ms |

## The code

`script/kernel-code`: what the compiler makes of the drawing's loops, as
the benchmarks build them (release, thin LTO). Vector ops are NEON's, a
pixel's channels in one vector or several pixels at once; calls are each
pass's, not counting panics.

| Kernel | Instructions | Vector ops | Scalar float ops | Divides, roots | Bounds checks | Calls |
|-|-:|-:|-:|-:|-:|-|
| `convolved (a line blurred)` | 107 | 3 | 0 | 0 | 1 | none |
| `Blurring::along` | 136 | 0 | 0 | 0 | 2 | fold 1 |
| `Drawing::draw (glyphs, warps)` | 3200 | 412 | 515 | 39 | 5 | draw 6, memcpy 5, bzero 4, call_mut 4, extent 3, kernels 2, get 1, try_map 1, hypotf 1, shown_at 1 |
| `Layer::blend` | 98 | 3 | 11 | 0 | 1 | none |
| `Shaped::blend` | 47 | 4 | 15 | 0 | 0 | coverage 1 |
| `Unwarped::blend` | 49 | 6 | 8 | 0 | 1 | none |
| `Picture::blend (the bench's)` | 29 | 3 | 5 | 0 | 1 | none |
| `bitmap::pixels` | 122 | 0 | 0 | 0 | 0 | __rust_alloc 1, __rust_dealloc 1 |
