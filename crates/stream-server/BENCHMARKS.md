# Stream server: benchmarks

```sh
cargo bench -p stream-server --features testing
script/kernel-code
```

Each run's median: allocations, grows (reallocations), bytes allocated,
time, and time per pixel of what's blended. Divan's `AllocProfiler`
counts them. A cast's re-encoded frames are 1080p here, NV12 in SDR or
P010 in HDR10. What shows is drawn into patches of a frame once, when it
starts showing, and those are blended into each frame while it shows.

Measured with MM-695 and MM-696, on an Apple M4 Max, macOS 27.2, Rust
1.100.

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

## The code

`script/kernel-code`, as in the hdr crate's. A patch keeps its chroma
samples, worked out once, for every frame it's blended into. On x86-64
the blend is also built for AVX2, picked at run time (MM-690).

| Kernel | Instructions | Vector ops | Scalar float ops | Divides, roots | Bounds checks | Calls |
|-|-:|-:|-:|-:|-:|-|
| `overlay::blend (luma and chroma)` | 915 | 324 | 70 | 0 | 0 | extent 4, _av_frame_make_writable 2, expect_failed 2, ten_bit 1 |
| `overlay::patch` | 1095 | 75 | 53 | 8 | 1 | taps 2, bzero 1, encode 1, memset 1, new 1 |
| `Tiles::blend_span` | 164 | 6 | 10 | 0 | 0 | calloc 1, into_boxed_slice 1 |
