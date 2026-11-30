# HDR: benchmarks

```sh
cargo bench -p hdr --features testing
script/kernel-code
```

Each run's median: allocations, bytes allocated, time, and time per value
or pixel over a row of a 4K picture (3,840), its values ramping from one
end to the other. Divan's `AllocProfiler` counts the allocations;
`benches/` has one file for each part of the crate. A row is one thread's
share of a picture: Plays shares a picture's rows out among up to 8.

Measured with MM-682, on an Apple M4 Max, macOS 27.2, Rust 1.100.

## mapper, a 4K row fitted to an SDR screen

| | Allocations | Bytes | Time | Per pixel |
|-|-:|-:|-:|-:|
| `pq_row`: RGB48, mastered at 1,000 nits | 0 | 0 B | 44.7 µs | 11.7 ns |
| `pq_row_without_a_peak` | 0 | 0 B | 47.7 µs | 12.4 ns |
| `hlg_row` | 0 | 0 B | 75.4 µs | 19.6 ns |
| `reshaped_row_of_polynomials`: Dolby Vision, profile 5's first frame's curves | 0 | 0 B | 96.6 µs | 25.2 ns |
| `reshaped_row_streamed`: eight pieces of luma, MMR chroma | 0 | 0 B | 117 µs | 30.4 ns |
| `made`: its encoding table | 1 | 16.4 KB | 54.7 µs | |
| `gamma_set`: its table made again | 1 | 16.4 KB | 119 µs | |

## dovi

| | Allocations | Bytes | Time | Per pixel |
|-|-:|-:|-:|-:|
| `lms_signal_of_polynomials` | 0 | 0 B | 25.0 µs | 6.52 ns |
| `lms_signal_streamed` | 0 | 0 B | 40.9 µs | 10.7 ns |
| `lms_to_rgb` | 0 | 0 B | 4.42 µs | 1.15 ns |
| `reshaping_of_a_frame`: its RPU read | 7 | 588 B | 123 ns | |
| `shader_params` | 0 | 0 B | 235 ns | |

## light, worked out

| | Allocations | Bytes | Time | Per value |
|-|-:|-:|-:|-:|
| `pq_to_nits` | 0 | 0 B | 26.7 µs | 6.95 ns |
| `nits_to_pq` | 0 | 0 B | 26.5 µs | 6.91 ns |
| `hlg_to_scene` | 0 | 0 B | 4.96 µs | 1.29 ns |
| `scene_to_hlg` | 0 | 0 B | 6.33 µs | 1.65 ns |
| `srgb_encode` | 0 | 0 B | 8.71 µs | 2.27 ns |
| `srgb_decode` | 0 | 0 B | 9.04 µs | 2.36 ns |
| `bt2020_to_bt709`: a color | 0 | 0 B | 1.29 µs | 0.34 ns |
| `hlg_scene_to_nits`: a color | 0 | 0 B | 10.8 µs | 2.81 ns |
| `sdr_to_pq`: a color | 0 | 0 B | 115 µs | 29.9 ns |
| `sdr_to_hlg`: a color | 0 | 0 B | 91.1 µs | 23.7 ns |

## tables, read

| | Allocations | Bytes | Time | Per value |
|-|-:|-:|-:|-:|
| `pq_nits` | 0 | 0 B | 3.23 µs | 0.84 ns |
| `pq_signal` | 0 | 0 B | 6.83 µs | 1.78 ns |
| `hlg_scene` | 0 | 0 B | 3.23 µs | 0.84 ns |

## tone, to 2,000 nits

| | Allocations | Bytes | Time | Per value |
|-|-:|-:|-:|-:|
| `tone_curve_to_a_peak` | 0 | 0 B | 1.42 µs | 0.37 ns |
| `tone_curve_without_a_peak` | 0 | 0 B | 4.54 µs | 1.18 ns |
| `tone_map`: a color | 0 | 0 B | 2.71 µs | 0.71 ns |

## The code

`script/kernel-code`: what the compiler makes of each, as the benchmarks
build it (release, thin LTO). Vector ops are NEON's, a pixel's channels
in one vector or four pixels at once (`ld3.4s`, `fdiv.4s`); calls are
each pass's, not counting panics. Instructions in a loop take in divan's
timing around it.

| Kernel | Instructions | Vector ops | Scalar float ops | Divides, roots | Bounds checks | Calls |
|-|-:|-:|-:|-:|-:|-|
| `ToneMapper::row` | 130 | 15 | 21 | 8 | 0 | try_map 2, output 2, powf 1 |
| `ToneMapper::reshaped_row` | 79 | 13 | 5 | 0 | 0 | try_map 2, lms_signal 1, output 1 |
| `ToneMapper::output` | 154 | 3 | 83 | 3 | 3 | expf 1 |
| `Reshaping::lms_signal` | 247 | 44 | 77 | 0 | 2 | none |
| `pq_to_nits in a loop` | 351 | 45 | 17 | 2 | 0 | powf 10 |
| `nits_to_pq in a loop` | 350 | 45 | 17 | 4 | 0 | powf 10 |
| `hlg_to_scene in a loop` | 331 | 37 | 18 | 6 | 0 | expf 5 |
| `srgb_encode in a loop` | 239 | 5 | 9 | 0 | 0 | powf 1 |
| `bt2020_to_bt709 in a loop` | 301 | 38 | 7 | 0 | 0 | none |
| `hlg_scene_to_nits in a loop` | 338 | 38 | 15 | 0 | 0 | powf 5 |
| `Tables::pq_nits in a loop` | 251 | 6 | 13 | 0 | 2 | none |
| `Tables::pq_signal in a loop` | 256 | 6 | 16 | 3 | 2 | none |
| `tone_curve in a loop` | 264 | 23 | 17 | 4 | 0 | none |
| `tone_map in a loop` | 307 | 44 | 26 | 6 | 0 | none |
