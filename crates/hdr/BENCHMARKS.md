# HDR: benchmarks

```sh
cargo bench -p hdr --features testing
script/kernel-code
```

The tables contain the median of each run: allocations, allocated bytes, time,
and time per value or pixel. The input is one row of a 4K picture (3,840
pixels), with values that go from one end of the range to the other. The
`AllocProfiler` of divan counts the allocations. `benches/` has one file for
each part of the crate. Plays converts the rows of a picture on up to 8
threads.

Measured with MM-682, on an Apple M4 Max, macOS 27.2, Rust 1.100.

## mapper, a 4K row fitted to an SDR screen or TV

Measured with MM-683 to MM-686. The rows for a TV were measured with MM-697.
They use the same blocks as the rows for a screen, which are not slower. The
rows of a Dolby Vision shot were measured with MM-1781, in a run in which
`pq_row` took 19.7 µs. All colors in the row are strongly saturated, so each of
them needs the change of gamut. A picture with fewer saturated colors takes
less time.

| | Allocations | Bytes | Time | Per pixel |
|-|-:|-:|-:|-:|
| `pq_row`: RGB48, mastered at 1,000 nits | 0 | 0 B | 14.2 µs | 3.69 ns |
| `pq_row_without_a_peak` | 0 | 0 B | 16.1 µs | 4.20 ns |
| `hlg_row` | 0 | 0 B | 17.2 µs | 4.47 ns |
| `shot_row_in_bt709s_gamut`: by a shot's curve and trims, without a level 9 | 0 | 0 B | 50.0 µs | 13.0 ns |
| `shot_row_squeezed_from_bt2020s`: its colors squeezed from BT.2020's gamut (level 9) | 0 | 0 B | 234 µs | 60.8 ns |
| `shot_row_squeezed_from_p3s` | 0 | 0 B | 234 µs | 60.8 ns |
| `reshaped_row_of_polynomials`: Dolby Vision, profile 5's first frame's curves | 0 | 0 B | 22.4 µs | 5.83 ns |
| `reshaped_row_streamed`: eight pieces of luma, MMR chroma | 0 | 0 B | 27.9 µs | 7.26 ns |
| `tv_pq_row`: in place, RGB48 coded for a TV (`TvMapper`) | 0 | 0 B | 16.2 µs | 4.21 ns |
| `tv_hlg_row` | 0 | 0 B | 23.9 µs | 6.22 ns |
| `tv_reshaped_row_of_polynomials` | 0 | 0 B | 30.7 µs | 8.01 ns |
| `hdr10_reshaped_row_of_polynomials`: into HDR10's PQ | 0 | 0 B | 28.0 µs | 7.30 ns |
| `made`: its encoding table | 1 | 16.4 KB | 52.6 µs | |
| `gamma_set`: its table made again | 1 | 16.4 KB | 82 µs | |

## dovi

Measured with MM-685 and MM-686.

| | Allocations | Bytes | Time | Per pixel |
|-|-:|-:|-:|-:|
| `lms_signal_of_polynomials` | 0 | 0 B | 16.2 µs | 4.22 ns |
| `lms_signal_streamed` | 0 | 0 B | 28.9 µs | 7.54 ns |
| `lms_signals_of_polynomials`: eight pixels at a time, as a row reshapes them | 0 | 0 B | 6.39 µs | 1.66 ns |
| `lms_signals_streamed` | 0 | 0 B | 12.4 µs | 3.23 ns |
| `lms_to_rgb` | 0 | 0 B | 4.29 µs | 1.12 ns |
| `reshaping_of_a_frame`: its RPU read | 0 | 0 B | 121 ns | |
| `shader_params` | 0 | 0 B | 224 ns | |

## light, worked out

`pq_to_nits` measured with MM-805, which works out `1 − p` apart. `nits_to_pq`
and `sdr_to_pq` measured with MM-1581, which puts back what PQ's ratio loses to
rounding.

| | Allocations | Bytes | Time | Per value |
|-|-:|-:|-:|-:|
| `pq_to_nits` | 0 | 0 B | 24.3 µs | 6.33 ns |
| `nits_to_pq` | 0 | 0 B | 28.2 µs | 7.34 ns |
| `hlg_to_scene` | 0 | 0 B | 4.96 µs | 1.29 ns |
| `scene_to_hlg` | 0 | 0 B | 6.33 µs | 1.65 ns |
| `srgb_encode` | 0 | 0 B | 8.71 µs | 2.27 ns |
| `srgb_decode` | 0 | 0 B | 9.04 µs | 2.36 ns |
| `bt2020_to_bt709`: a color | 0 | 0 B | 1.29 µs | 0.34 ns |
| `hlg_scene_to_nits`: a color | 0 | 0 B | 10.8 µs | 2.81 ns |
| `sdr_to_pq`: a color | 0 | 0 B | 124 µs | 32.3 ns |
| `sdr_to_hlg`: a color | 0 | 0 B | 91.1 µs | 23.7 ns |

## tables, read

Measured with MM-683 and MM-684.

| | Allocations | Bytes | Time | Per value |
|-|-:|-:|-:|-:|
| `pq_nits` | 0 | 0 B | 2.94 µs | 0.77 ns |
| `pq_signal` | 0 | 0 B | 6.04 µs | 1.57 ns |
| `hlg_scene` | 0 | 0 B | 3.23 µs | 0.84 ns |
| `hlg_gain`: HLG's gain for a luma | 0 | 0 B | 3.45 µs | 0.90 ns |

## tone, to 2,000 nits

| | Allocations | Bytes | Time | Per value |
|-|-:|-:|-:|-:|
| `tone_curve_to_a_peak` | 0 | 0 B | 1.42 µs | 0.37 ns |
| `tone_curve_without_a_peak` | 0 | 0 B | 4.54 µs | 1.18 ns |
| `tone_map`: a color | 0 | 0 B | 2.71 µs | 0.71 ns |

## The code

`script/kernel-code` shows the machine code of each function, as the benchmarks
build it (release, thin LTO). Vector ops are NEON instructions, with the
channels of one pixel or with four pixels in a vector (`ld3.4s`, `fdiv.4s`).
Calls are the calls in one pass, without panics. The instructions of a loop
include the time measurement of divan. On x86-64, there is also a version for
AVX2 and FMA, which is selected at run time (MM-690). The calls in a row copy
the short last block, before and after the loop.

| Kernel | Instructions | Vector ops | Scalar float ops | Divides, roots | Bounds checks | Calls |
|-|-:|-:|-:|-:|-:|-|
| `ToneMapper::row` | 1199 | 636 | 43 | 8 | 0 | memcpy 2 |
| `ToneMapper::reshaped_row` | 1530 | 892 | 54 | 6 | 0 | try_map 1, memcpy 1 |
| `TvMapper::row` | 1093 | 610 | 66 | 8 | 0 | memcpy 2 |
| `TvMapper::reshaped_row` | 1564 | 893 | 54 | 6 | 0 | try_map 1, memcpy 1 |
| `TvMapper::reshaped_hdr10_row` | 1365 | 862 | 46 | 18 | 0 | try_map 1, memcpy 1 |
| `Reshaping::lms_signal` | 352 | 127 | 54 | 0 | 0 | none |
| `pq_to_nits in a loop` | 244 | 6 | 17 | 2 | 0 | logf 1, expm1f 1, powf 1 |
| `nits_to_pq in a loop` | 367 | 57 | 23 | 6 | 0 | powf 10 |
| `hlg_to_scene in a loop` | 331 | 37 | 18 | 6 | 0 | expf 5 |
| `srgb_encode in a loop` | 239 | 5 | 9 | 0 | 0 | powf 1 |
| `bt2020_to_bt709 in a loop` | 301 | 38 | 7 | 0 | 0 | none |
| `hlg_scene_to_nits in a loop` | 338 | 38 | 15 | 0 | 0 | powf 5 |
| `Tables::pq_nits in a loop` | 237 | 5 | 16 | 0 | 0 | none |
| `Tables::pq_signal in a loop` | 242 | 5 | 19 | 3 | 0 | none |
| `Tables::hlg_gain in a loop` | 238 | 5 | 17 | 1 | 0 | none |
| `tone_curve in a loop` | 264 | 23 | 17 | 4 | 0 | none |
| `tone_map in a loop` | 307 | 44 | 26 | 6 | 0 | none |
