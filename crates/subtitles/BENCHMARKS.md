# Subtitles: benchmarks

```sh
cargo bench -p subtitles --features gpui
```

The tables contain the median of each run: allocations, grows (reallocations),
allocated bytes, and time. The `AllocProfiler` of divan counts the allocations.
`benches/` has one file for each part of the crate. A painted frame uses the
text layout of the frame before it, as in Plays.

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

Measured with MM-615. Timed text was measured with MM-616.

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

Measured with MM-682. The rows for pixels were measured with MM-687 to MM-689.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `nothing_painted`: gpui's own, without subtitles | 5 | 0 | 4.50 KB | 1.6 µs |
| `plain_painted`: two rows in a 1280 × 720 block | 9 | 0 | 12.8 KB | 7.3 µs |
| `styled_painted`: the ASS line | 9 | 0 | 16.6 KB | 10 µs |
| `plain_laid_out`: for a 1920 × 1080 screenshot | 35 | 15 | 28.1 KB | 2.6 µs |
| `styled_laid_out` | 76 | 24 | 53.6 KB | 6.4 µs |
| `plain_into_pixels`: laid out, drawn | 36 | 0 | 300 KB | 396 µs |
| `styled_into_pixels`: its outline and shadow each one shape | 38 | 0 | 361 KB | 546 µs |
| `blurred_into_pixels`: `\blur4` | 40 | 0 | 1.09 MB | 2.2 ms |
| `turned_into_pixels`: `\frx`, `\fry` and `\frz` | 38 | 0 | 1.02 MB | 1.8 ms |

## The code

`script/kernel-code` shows the machine code of the drawing loops, as the
benchmarks build them (release, thin LTO). Vector ops are NEON instructions,
with the channels of one pixel or with several pixels in a vector. Calls are
the calls in one pass, without panics.

| Kernel | Instructions | Vector ops | Scalar float ops | Divides, roots | Bounds checks | Calls |
|-|-:|-:|-:|-:|-:|-|
| `spread (a line blurred)` | 344 | 54 | 0 | 0 | 0 | none |
| `Blurring::along` | 341 | 0 | 0 | 0 | 0 | memcpy 5, spread 4, len_mismatch_fail 2 |
| `Drawing::draw (glyphs, warps)` | 3120 | 386 | 584 | 41 | 3 | draw 6, call_mut 4, extent 3, memcpy 3, bzero 2, kernels 2, get 1, hypotf 1, grow 1, shown_at 1, four_at_edges 1 |
| `Shapes::grow` | 1173 | 89 | 34 | 6 | 1 | memcpy 6, bzero 3 |
| `Layer::blend_span` | 176 | 21 | 11 | 0 | 0 | none |
| `Shaped::blend` | 47 | 4 | 15 | 0 | 0 | coverage 1 |
| `Unwarped::blend_span` | 107 | 26 | 12 | 0 | 0 | none |
| `Picture::blend_span (the bench's)` | 68 | 16 | 5 | 0 | 0 | none |
| `bitmap::pixels` | 122 | 0 | 0 | 0 | 0 | __rust_alloc 1, __rust_dealloc 1 |
