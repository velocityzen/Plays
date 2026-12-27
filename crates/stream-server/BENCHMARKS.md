# Stream server: benchmarks

```sh
cargo bench -p stream-server --features testing
script/kernel-code
```

The tables contain the median of each run: allocations, grows (reallocations),
allocated bytes, time, and time per blended or converted pixel. The
`AllocProfiler` of divan counts the allocations. The frames of a re-encoded
cast are 1080p here, in NV12 for SDR and in P010 for HDR10. The server draws a
subtitle once, when it appears, and then blends it into each frame. On Linux,
it blends parts of a frame on the CPU. On macOS, it blends a layer on the GPU
(`gpu::`).

Measured with MM-695 and MM-696, on an Apple M4 Max, macOS 27.2, Rust 1.100.
The GPU rows were measured with MM-703, and the HDR rows with MM-697.

## hdr, a frame's rows converted for a device

The input is a scaled frame from swscale, in RGB48 or in the 16-bit planes of
Dolby Vision. One thread converts it in place, as each core does with its part
of the rows. The output is SDR in BT.1886 for a TV, or HDR10. The HDR10 input
has a mastering peak of 1,000 nits. The Dolby Vision input uses the curves of
the first frame of a profile 5 video. The column Before is for one pixel at a
time. The other numbers are for the rows of the crate `hdr` (`TvMapper`), eight
at a time.

| | Allocations | Time | Per pixel | Before |
|-|-:|-:|-:|-:|
| `pq_to_sdr`, 1080p | 0 | 9.89 ms | 4.77 ns | 30.7 ns |
| `pq_to_sdr`, 4K | 0 | 36.2 ms | 4.37 ns | 30.7 ns |
| `hlg_to_sdr`, 1080p | 0 | 14.7 ms | 7.08 ns | 48.9 ns |
| `hlg_to_sdr`, 4K | 0 | 55.1 ms | 6.65 ns | 48.9 ns |
| `dolby_vision_to_sdr`, 1080p | 0 | 16.9 ms | 8.15 ns | 18.8 ns |
| `dolby_vision_to_sdr`, 4K | 0 | 66.7 ms | 8.04 ns | 18.7 ns |
| `dolby_vision_to_hdr10`, 1080p | 0 | 14.6 ms | 7.06 ns | 16.5 ns |
| `dolby_vision_to_hdr10`, 4K | 0 | 58.5 ms | 7.05 ns | 16.4 ns |
| `pq_to_sdr_on_every_core`: 4K, on 16 | 0 | 3.14 ms | 0.38 ns | 2.57 ns |

## overlay, drawn when it shows

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `pgs_line_drawn`: a PGS line, 1440 × 120, into a patch | 7 | 0 | 3.58 MB | 154 µs |
| `pgs_line_drawn_in_hdr10` | 7 | 0 | 3.58 MB | 155 µs |
| `text_drawn`: two lines of text into tiles, into patches | 84 | 3 | 2.18 MB | 758 µs |
| `text_tiles_into_patches`: of that, the tiles into patches | 24 | 3 | 369 KB | 148 µs |

## overlay, blended into a frame

| | Allocations | Time | Per pixel |
|-|-:|-:|-:|
| `pgs_line_into_nv12` | 0 | 99.4 µs | 0.57 ns |
| `pgs_line_into_p010` | 0 | 100 µs | 0.57 ns |
| `text_into_nv12` | 0 | 46.7 µs | 0.51 ns |
| `text_into_p010` | 0 | 46.8 µs | 0.51 ns |

## On the GPU, drawn when it shows

Each pass waited for. The median of three runs of 300 samples: a pass's time
swings with the GPU's clocks.

| | Allocations | Grows | Bytes | Time |
|-|-:|-:|-:|-:|
| `gpu::pgs_line_drawn`: its indices and palette uploaded, scaled into the layer | 5 | 0 | 37.8 KB | 235 µs |
| `gpu::pgs_line_drawn_in_hdr10` | 5 | 0 | 37.8 KB | 208 µs |
| `gpu::text_drawn`: drawn by gpui's renderer, into the layer | 38 | 10 | 34.9 KB | 444 µs |
| `gpu::text_drawn_in_hdr10` | 38 | 10 | 34.9 KB | 347 µs |

## On the GPU, blended into a frame

The server copies each frame into a pixel buffer. It then blends the parts of
the layer that contain something, while it copies the next frame. Before, the
VideoToolbox encoders of FFmpeg made the same copy, and the CPU did the blend
from the table above. The column Before contains both.

| | Allocations | Time | Before |
|-|-:|-:|-:|
| `gpu::nothing_into_nv12`: the copy alone | 0 | 78.5 µs | |
| `gpu::nothing_into_p010` | 0 | 143 µs | |
| `gpu::pgs_line_into_nv12` | 0 | 103 µs | 178 µs |
| `gpu::pgs_line_into_p010` | 0 | 166 µs | 243 µs |
| `gpu::text_into_nv12` | 0 | 96.3 µs | 125 µs |
| `gpu::text_into_p010` | 0 | 168 µs | 190 µs |

## The code

`script/kernel-code`, as in the hdr crate's. A patch keeps its chroma samples,
worked out once, for every frame it's blended into. On x86-64 the blend is also
built for AVX2, picked at run time (MM-690).

| Kernel | Instructions | Vector ops | Scalar float ops | Divides, roots | Bounds checks | Calls |
|-|-:|-:|-:|-:|-:|-|
| `blend::blend (luma and chroma)` | 910 | 324 | 70 | 0 | 0 | plane_mut 2, expect_failed 2 |
| `blend::patch` | 945 | 61 | 19 | 0 | 1 | placed 1, colors 1, from_elem 1, memset 1, new 1 |
| `Tiles::blend_span` | 134 | 5 | 10 | 0 | 0 | from_elem 1, into_boxed_slice 1 |
