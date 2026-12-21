# blade-graphics 0.7.1, patched for Plays

This is blade-graphics 0.7.1 from crates.io, which gpui draws with on
Linux, without its `etc/` folder of the pictures and notes its README links.
It imports video's DMA-BUFs, for the stream server's subtitles blended into
a frame's planes in place (`crates/stream-server/src/vulkan.rs`). Plays uses
it through `[patch.crates-io]` in its Cargo.toml. Everything Plays changed
is marked "Plays" in the code.

## What changed

`src/vulkan/dma_buf.rs` (new, Linux):

- `Context::import_dma_buf` makes a texture of one plane of a DMA-BUF: an
  image of its DRM format modifier and explicit layout (offset, pitch),
  bound to memory imported from the buffer, of a type
  `vkGetMemoryFdPropertiesKHR` allows. The file is duplicated; the memory
  holds it till `destroy_texture`.
- `Context::export_dma_buf` makes a linear texture whose memory is handed
  out as a DMA-BUF, and says where its plane sits in it.
- `Context::supports_dma_buf_format` says whether a format, for a usage,
  can be imported or exported with a modifier; both calls check it first.
- A format or modifier the GPU can't take, a plane that isn't in its
  buffer, a Vulkan call that fails: each is a `DmaBufError`, not a panic.
- `CommandEncoder::acquire_dma_buf` and `release_dma_buf` take such a
  texture from outside Vulkan and hand it back
  (`VK_QUEUE_FAMILY_FOREIGN_EXT`, else `VK_QUEUE_FAMILY_EXTERNAL`).

`src/vulkan/init.rs`, `src/vulkan/mod.rs`:

- On Linux, `VK_EXT_external_memory_dma_buf` and
  `VK_EXT_image_drm_format_modifier` are enabled where they're there with
  external memory (and `VK_KHR_image_format_list` below Vulkan 1.2), and
  `VK_EXT_queue_family_foreign` where it is.
- `shaderStorageImageExtendedFormats` is enabled where it's there, for
  storage images of 8 and 16 bit integers.
- A context makes its instance and device, destroys them, and names an
  object holding one lock, `LOADER_DEVICES`. The Vulkan loader (1.4.309,
  as in Debian 13) looks a device up under one lock to name an object,
  adds or takes a device under another, and fills an instance's drivers
  under none, so contexts made and dropped on other threads crashed one
  naming an object.

`src/lib.rs`, `src/util.rs`, and each backend's formats: `R8Uint`,
`Rg8Uint`, `R16Uint` and `Rg16Uint`, as video's planes hold their samples.

Warnings a patched crate shows are gone: lifetimes elided as 0.7.1 elides
them and `unsafe` the objc2 it builds with makes needless are allowed, and
`u64::MAX` is used for `max_value()`.

Drop this copy once the Blade gpui uses imports DMA-BUF images itself.
