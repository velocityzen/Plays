# gpui, patched for Plays: benchmarks

```sh
cargo bench -p gpui --bench menus
```

With `vendor/gpui` among the workspace's members, which it isn't in the
checkout. On macOS, in a running app. Each case's median of 200 runs.

Measured with MM-1003, on an Apple M4 Max, macOS 27.2, Rust 1.100.

## menus, a menu bar the size of Plays' (210 items)

| | Time |
|-|-:|
| `set`: set, as it differs from the one set by a check mark | 737 µs |
| `same`: not set, the same as the one set, and let go of | 5.4 µs |
| `compare`: told the same as the one set | 1.6 µs |
| `copy`: kept, to tell the next by | 6.4 µs |
