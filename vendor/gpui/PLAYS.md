# gpui 0.2.2, patched for Plays

This is gpui 0.2.2 from crates.io, without its examples, with HDR video on
macOS, video frames converted on the GPU on Linux, turned and cropped
pictures, backdrops, visualizers, holes, videos drawn off the main thread
on macOS, and a few small fixes. Plays uses it through `[patch.crates-io]` in its
Cargo.toml. Everything Plays changed is marked "Plays" in the code;
`script/gpui-fork diff` shows it all, as a patch to crates.io's.

An addition to one of gpui's files goes in a module of its own beside
it, named for the addition, such as `src/scene/visualizer.rs` beside
`src/scene.rs`. The file keeps only the `mod` line and what can't move,
such as a field or a match arm, so an upgrade merges with few conflicts.

An addition's shaders go in a file of their own in `shaders/`, beside
`shaders.metal` or `shaders.wgsl`, named for it, such as
`src/platform/mac/shaders/visualizer.metal`, which an `#include` line at
the end of the shaders names. Metal's compiler reads those lines. For
WGSL, and for Metal compiled at runtime, `build/includes.rs` puts the
files in their place; `build.rs` writes the WGSL so put together to
`OUT_DIR`, and Blade compiles it from there.

## What changed

`src/platform/mac/metal_renderer.rs`, `src/platform/mac/shaders.metal`,
`build.rs` and `Cargo.toml`:

- The window's `CAMetalLayer` draws in `RGBA16Float` in the extended sRGB
  color space, instead of `BGRA8Unorm`. Values from 0 to 1 mean the same as
  before, so everything gpui draws looks exactly as it did; only HDR video
  goes above 1. Path rasterization still uses its own 8-bit texture.
  Alpha is blended over what's drawn, where gpui added it: half floats
  don't clamp it to 1, and a window that isn't opaque takes away what's
  behind it where alpha is past 1.
- `surface()` takes biplanar 4:2:0 YCbCr pixel buffers of 8 or 10 bits in
  either range (`kCVPixelFormatType_420YpCbCr8BiPlanarFullRange`, gpui's
  own, `...8BiPlanarVideoRange`, `...10BiPlanarVideoRange` and
  `...10BiPlanarFullRange`). `ycbcr.rs` (in
  `src/platform/mac/metal_renderer/`) makes the matrix that turns their
  samples into R'G'B', by the format and the buffer's YCbCr matrix tag, so a
  decoder's own buffers are drawn as they are. `surface_fragment` draws SDR
  by it, where gpui's had one for BT.601 in full range.
- 10-bit ones tagged with PQ or HLG are HDR. Those are drawn by a new `surface_hdr_fragment` shader, which reads the
  buffer's color tags (YCbCr matrix, primaries, transfer function), decodes
  PQ or HLG to light, converts BT.2020 or P3 to sRGB primaries, and tone maps
  it under the screen's current EDR headroom (`NSScreen
  maximumExtendedDynamicRangeColorComponentValue`), read every frame.
  HDR reference white (203 nits) lands on SDR white. The light, the
  curves and Dolby Vision's reshaping are Plays' `crates/hdr`'s, a
  dependency without its FFmpeg (`frames`): its prelude for Metal, which `build.rs` compiles `shaders.metal` after, and
  for WGSL, which `blade_renderer.rs` compiles `shaders.wgsl` after. The Metal renderer's side of it, the
  screen's headroom and what each surface is drawn by, is in
  `src/platform/mac/metal_renderer/hdr_video.rs`, and its shaders, with
  Dolby Vision's, in `src/platform/mac/shaders/hdr_video.metal`.
- 10-bit surfaces whose `SurfaceLook` has a `reshaping` are Dolby Vision
  profile 5, drawn by a third shader,
  `surface_dovi_fragment`. It holds the frame's reshaping curves
  and matrices exactly as the shader's `DoviParams`, passed with
  `set_fragment_bytes`. The shader turns the samples into BT.2020 light with
  them, then tone maps like `surface_hdr_fragment`.
- A one-plane 16-bit surface (`OneComponent16`) that carries a `PlaysRaw`
  attachment (a `CFData` of `RAW_PARAMS_SIZE`, 112 bytes, that Plays sets)
  is ProRes RAW's Bayer mosaic, red's sample at its top left, and counts
  as HDR. The kernel `raw_develop` develops it as Plays'
  `crates/media/src/raw.rs` does, by the attachment's parameters, exactly
  as the shader's
  `RawParams`: the camera's matrix to BT.2020's light, each color's scale
  and sensor white, the sensor's black, the camera's peak, the picture's
  crop, the mosaic's size and the frame's id. Each pixel is above black,
  white balanced, clipped at each color's sensor white, demosaiced by
  Malvar, He and Cutler's filters, a highlight past white rebuilt with its
  hue. It runs once a frame, in a command buffer ahead of the frame's,
  into an RGBA16Float texture of the picture's light kept by the frame's
  id while it's drawn (`develop_mosaics`), and the texture of a frame no
  longer drawn is used for the next. `surface_raw_fragment` samples it
  and tone maps like `surface_hdr_fragment`. The Metal renderer's side of
  it is in `src/platform/mac/metal_renderer/raw.rs`, and its shaders in
  `src/platform/mac/shaders/raw.metal`.
  `gpui::OffscreenSurfaces` (test support) draws surfaces off screen, on a
  screen of a given EDR headroom, frame after frame, reads the pixels back
  and says how many mosaics it developed;
  `gpui::render_offscreen_surfaces` draws once. These and the other
  `gpui::render_offscreen*` helpers are in `src/test/render_offscreen.rs`,
  and draw on Metal from
  `src/platform/mac/metal_renderer/render_offscreen.rs`.
- An HDR surface's `peak_nits`, in its `SurfaceLook`, is the
  brightest its video gets: tone mapping reaches the headroom there.
  Without it, BT.2390's and ST 2094-10's curves take 1,000 nits, and
  Reinhard's eases toward the headroom.
- A surface is drawn as the `SurfaceLook` handed over with it says
  (`src/video.rs`): with `VideoFrame`, `Window::paint_video` and the
  `PaintSurface` it makes. Its buffer is read off the main thread, and may
  be another surface's too, so how it's drawn isn't attached to it.
- An HDR surface's `tone_curve` picks which of Plays' curves
  (`hdr::ToneCurve`) tone maps where no curve of the video's own does:
  BT.2390's EETF in PQ, the default, reference white SDR white; ST 2094-10's
  with no shot's metadata, through black, the screen's middle and the
  video's peak, SDR white 100 nits or 203; Reinhard's from half the
  headroom. `ToneCurve::params` fits it to
  the screen (`HdrSurfaceParams::tone_curve`),
  its first float saying which: ST 2094-10's are a shot's parameters,
  followed as a shot's curve is.
- An HDR surface's `scene_curve` is HDR10+'s curve for the scene
  (`hdr::SceneCurve`). Fitted to the screen's peak
  as ST 2094-40's Annex B says (`SceneCurve::params`), it tone maps
  in place of the shader's own curve wherever the scene is brighter than
  the screen.
- An HDR surface's `shot_curve` is Dolby Vision's curve for the shot and
  the colorist's trims for displays (`hdr::ShotCurve`). Fitted to the screen's peak, its SDR white taken
  as Dolby's 100 nits, the parameters' fifteenth float
  (`ShotFit::params`), it tone maps in place of HDR10+'s curve
  and Plays' own: the brightest channel's PQ signal through ST 2094-10's
  curve, the trims, then saturation.
- Every surface is drawn with its `gamma`, 1 by default. It bends the
  encoded signal between black and SDR white, `signal^(1/gamma)`
  (`apply_gamma`, in `src/platform/mac/shaders/gamma.metal`); for HDR,
  tone mapping leaves room so highlights still end under the headroom:
  `bent_headroom` works that room out before the shader gets it.
- The layer asks for EDR (`wantsExtendedDynamicRangeContent`) only while HDR
  surfaces are on screen, and for 120 frames after, since EDR costs power.

Superellipse corners (`src/window/superellipse.rs`, hooked into
`src/styled.rs`, `src/style.rs`, `src/window.rs`, `src/scene.rs` and
`src/elements/img.rs`; the quad and image shaders in `shaders.metal` and
`shaders.wgsl`, and their own in `shaders/superellipse.metal` and
`shaders/superellipse.wgsl`):

- `.superellipse(radius)` rounds corners like `.rounded(radius)`, but as
  superellipses (squircles): the curve starts with no curvature and spreads
  along more of each side, so there is no kink where it meets them, like
  Apple's continuous corners. It sets the radii and `Style::corner_smoothing`
  to 0.6; `PaintQuad::superellipse` (or `corner_smoothing` for another
  amount) does the same for a quad painted directly.
- `Quad` carries `corner_smoothing`, and after it what was a pad (now
  `clip_shape`, below) so its size stays a multiple of 8 as WGSL lays it
  out. In the quad shaders, `squircle_corner` turns a
  radius and smoothing into the corner's extent and exponent, less when the
  quad has no room, so a corner as round as it allows (a pill) stays
  circular. `squircle_sdf` is its distance field, divided by its gradient so
  antialiasing and borders are even. Quads without smoothing, and so
  everything `.rounded`, take the old code and are drawn exactly as before.
- Images too: `PolychromeSprite` carries the smoothing (and after it what
  was a pad, now `clip_shape`), `img`
  passes its style's to the new `Window::paint_image_with_smoothing`, and
  the sprite shader cuts the corners with `quad_sdf_smoothed`, which is
  `quad_sdf` without smoothing.
- Not smoothed: shadows, the layout of dashes on dashed borders, and
  Windows, whose shaders only have the new fields.

Turned, mirrored and cropped pictures (`src/scene/content_transform.rs`
and `src/window/content_transform.rs`, hooked into `src/scene.rs`,
`src/window.rs` and `build.rs`; the sprite and surface vertex shaders in
`shaders.metal`, and the sprite ones in `shaders.wgsl` and `shaders.hlsl`,
and their own in `shaders/content_transform.metal` and
`shaders/content_transform.wgsl`):

- `ContentTransform` says how an image or surface is sampled where it's
  drawn: at the top left corner (`origin`), and what going across and down
  adds (`across`, `down`), in fractions of the image. `IDENTITY` shows the
  whole image as it is; others pick a part of it (cropping), or swap and
  reverse the directions (quarter turns and mirroring).
- `PolychromeSprite` and `PaintSurface` (and Metal's `SurfaceBounds`) carry
  one. `Window::paint_image_with_content` and
  `Window::paint_surface_with_content` take it, and everything else paints
  with `IDENTITY`. The vertex shaders run each corner of the unit square
  through it (`content_position`) before finding the atlas tile's or the
  surface's texture coordinates, so it costs nothing per pixel.
- cbindgen writes the Metal header's copy (`build.rs` lists the type). WGSL
  puts its vectors on 8-byte boundaries, so asserts in `scene.rs` keep
  `PolychromeSprite`'s `content` on one and its size a multiple of 8.

Upscaling (`src/scene/upscaling.rs` and `src/window/upscaling.rs`, hooked
into `src/scene.rs` and `src/window.rs`; `src/painter.rs`, both renderers
and their sprite and surface fragment shaders, whose own are in
`shaders/upscaling.metal` and `shaders/upscaling.wgsl`; Windows draws
none):

- `Upscaling` says how a picture drawn bigger than its texture fills the
  screen pixels between texels: `Smooth`, as gpui draws it; `Sharp`, each
  texel a block, mixed with the next over a screen pixel at its edge; or
  `Nearest`, each screen pixel its texel's. Drawn smaller, all mix
  smoothly.
- `PolychromeSprite` carries it as a number, in what was padding after
  `corner_smoothing`; `PaintSurface` carries it too.
  `Window::paint_image_upscaled`, `ScenePainter::paint_image_upscaled`,
  `Window::paint_surface_with_content` and `Window::paint_yuv_frame` take
  it, and everything else paints `Smooth`.
- Each fragment shader moves where it samples through the linear filter
  (`upscaled_position`): to the texel's middle, or that blended over the
  screen pixel at an edge, along each side drawn bigger. Chroma is sampled
  where luma is. WGSL takes `fwidth` before a fragment's clip returns.
- For tests: `Window::painted_upscalings`,
  `OffscreenSurfaces::draw_upscaled` (Metal) and
  `render_offscreen_frames_upscaled` (Blade).

Backdrops (`src/scene/backdrop.rs`, `src/window/backdrop.rs`, Metal's
`src/platform/mac/metal_renderer/backdrop.rs`, Blade's
`src/platform/blade/blade_renderer/backdrop.rs` and macOS's
`src/platform/mac/window/behind.rs`, hooked into `src/scene.rs`,
`src/style.rs`, `src/styled.rs`, `src/window.rs`, `build.rs`, both
renderers and macOS's window; both renderers' shaders, in
`shaders/backdrop.metal` and `shaders/backdrop.wgsl`, and Wayland's and
X11's windows; Windows draws none):

- `.backdrop(BackdropStyle)` (`Style::backdrop`) draws, under an element's
  background and in its shape, what was drawn under it: blurred `blur`
  pixels, with `saturation` and `brightness`, a `tint` mixed in by its
  alpha, and `average` of the colors around in place of it. Along its edge
  a bevel `edge` wide bends what shows through it by up to `refraction`,
  catches a `rim` of light, and with `glow` glows with the colors around,
  inside and `halo` pixels outside. `opacity` fades it, as does the
  element's. `Window::paint_backdrop` paints one directly, as a `Backdrop`
  primitive (cbindgen writes the Metal header's copy; `behind` keeps
  its size a multiple of 8, as WGSL lays it out).
- A backdrop's draw order is above everything drawn before it as far
  around as it reads (`Backdrop::reach`), not just under it, so all it
  shows is drawn first. Within one order, as in a layer, backdrops go
  first, under what's drawn on them.
- For each batch of backdrops the render pass ends. What's drawn so far is
  copied (Metal's layer is no longer `framebufferOnly`, and blade's surface
  is made with `COPY` usage too) and halved six times into `Rgba16Float`
  levels, each from the one before with the 13 taps of Jimenez's "Next
  generation post processing in Call of Duty: Advanced Warfare", only as
  far around the batch as later levels and the backdrops read
  (`Backdrop::region`, `backdrop_level_region`). The pass then goes on,
  loading what's drawn, and each backdrop is drawn from the levels: its
  blur mixes the two nearest, read through a tent filter, or the copy
  itself under 2 pixels; the last level gives the colors around. The
  textures are made when a frame first has backdrops, and again for a new
  size.
- The bevel's slope comes from the shape's distance field, and
  `backdrop_bend` is Snell's law through a quarter-circle bevel seen from
  above: what's just inside the edge shows magnified across it. A bevel
  that bends is polished, read from the sharp copy whatever the blur.
- `behind` (`Behind`) has the system blur what's behind a see-through
  window under it (`Blurred`), or lay its glass over it (`Glass`). After
  each draw, a `Transparent` window gathers them (`Scene::behind_regions`:
  each shape within its content mask, clipped corners square, and what
  it asks) and passes them to `PlatformWindow::set_behind_regions` when
  they change. macOS puts a view under the content view for each: a
  colorless `NSVisualEffectView` for a blur, its layer's corners rounded,
  and a clear `NSGlassEffectView` for glass, on macOS 26 and later, all
  its corners rounded by the largest; earlier, glass is blurred. Wayland
  sets `org_kde_kwin_blur`'s region and X11
  `_KDE_NET_WM_BLUR_BEHIND_REGION` to those at least half opaque, glass
  blurred, as rows stepping round their corners (`BehindRegion::rects`).
  Elsewhere nothing blurs, and no glass shows.
- `WindowBackgroundAppearance::Material { dark }` puts the window on the
  system's material: on macOS an `NSVisualEffectView` of the under-window
  material under all else in it (`set_material`), as see-through behind
  another window as in front (`NSVisualEffectStateActive`), its look following
  `dark`; on Linux all of its shape is a region to blur (`whole_window`).
  `Window::blurs_behind` says whether the system blurs at all: macOS does,
  Wayland where there's an `org_kde_kwin_blur_manager`, X11 where the root
  window has `_KDE_NET_WM_BLUR_BEHIND_REGION`.
- Test support: `Window::painted_backdrops` lists the backdrops the last
  frame drew, `VisualTestContext::behind_regions` the regions last passed,
  `VisualTestContext::set_blurs_behind` picks what `blurs_behind` says,
  and `gpui::render_offscreen` (macOS) draws quads and backdrops off screen
  with the Metal renderer and reads the pixels back.
  `Window::painted_backdrop_clips` lists each one's shape, where it draws,
  halo and all, and what that's clipped to, so a test can tell nothing cuts
  a panel's halo short.

Visualizers (`src/scene/visualizer.rs`, `src/window/visualizer.rs`, and
each renderer's `visualizer.rs`, hooked into `src/scene.rs`,
`src/window.rs`, `build.rs` and both renderers; their shaders, in
`shaders/visualizer.metal` and `shaders/visualizer.wgsl`; Windows draws
none):

- `Window::paint_visualizer(bounds, VisualizerShader, color)` paints a
  shader drawn whole on the GPU, as a `Visualizer` primitive: its kind,
  bounds, content mask, color, four parameters (`params`), its glow's
  colors and a wave's heights, which `Visualizer::new` fills, with the window's scale
  factor. cbindgen writes the Metal header's copy; asserts in
  `scene/visualizer.rs` keep `bounds` on an 8-byte boundary and its size 264
  bytes, as WGSL lays it out.
- `VisualizerShader::Speaker { level, colors, fill }`: a loudspeaker seen
  from the front, as large as fits in the middle of its bounds: two thin
  rings, blurred over a point, which move out with `level` (0 to 1): the
  basket's rim, a point wide and half as bright, and inside it the cone's
  edge, two points wide, which moves twice as far. They glow as the wave
  does, brighter with `level`, but half as much in the cone, for text there,
  which `fill` fills, less to its middle. The color it's painted in is half
  the rings'.
- `VisualizerShader::Wave { heights, rest, headroom, colors, fill }`: a
  line across its bounds, two points wide, a cubic B-spline by 32 heights,
  from `rest` above the bottom (0) to `headroom` below the top (1). It
  glows in four colors blended from the left to the right edge, and fills
  what's under it by `fill`. The color it's painted in is half the line's.
- `fs_visualizer` (WGSL) and `visualizer_fragment` (Metal) pick the shader
  by kind; the color's alpha is what the shader covers times its own.
- Test support: `Window::painted_visualizers` lists the visualizers the
  last frame drew, and `gpui::render_offscreen` draws them too, over its
  quads.

Holes and checkerboards (`src/window/hole.rs` and
`src/color/checkerboard.rs`, hooked into `src/scene.rs`, `src/window.rs`,
`src/color.rs`, `src/style.rs` and both renderers; `src/painter.rs`,
`src/test.rs` and the quad shaders; Windows draws no holes):

- `Window::paint_hole(bounds, corner_radii)` clears what's drawn under it,
  as much as it covers each pixel, as a quad in the scene's `holes`
  (`Primitive::Hole`, `PrimitiveKind::Hole`, after visualizers and before
  quads in one draw order). The renderers draw them with the quad shaders
  through the shape cut pipelines (`Blending::Cut`). In a window whose
  background isn't opaque, what's behind it shows there, and through
  what's drawn on it as far as that's see-through.
- `Window::set_background_appearance` keeps what it was given, and
  `Window::background_appearance` reads it back.
- `checkerboard(even, odd, square)` is a `Background` (`BackgroundTag::
  Checkerboard`) of squares `square` wide, `even` in the top left one:
  `fill_color` (Metal, HLSL) and `gradient_color` (WGSL) pick each pixel's
  color, the squares scaled to device pixels as a quad's painted
  (`Background::scale`).
- Test support: `Window::painted_holes` lists the holes the last frame
  drew, `painted_scene` has them, and `gpui::render_offscreen_holed`
  draws quads, then holes, then sprites.

Videos in layers of their own (`src/video.rs`, `src/window/video.rs`,
`src/platform/mac/video_layers.rs` and Metal's
`src/platform/mac/metal_renderer/layered_videos.rs`, hooked into
`src/scene.rs`, `src/window.rs`, the Metal renderer, macOS's `window.rs`
and `build.rs`; macOS's `display_link.rs`; macOS, not Blade):

- `Window::paint_video(bounds, image_buffer, content, upscaling, video)`
  paints a surface as `paint_surface_with_content` does, carrying a
  `Video`: its `VideoFeed`, which hands over the frame due off the main
  thread (`VideoFrame`: an id and the buffer), for when what it's drawn
  for shows where that's known, and the `Background` it's drawn over. A
  video is its feed's `Arc`, frame after frame.
- Each frame the window draws, before it draws, `VideoLayers::place` puts
  each video in a `CAMetalLayer` of its own, in a view over the window's
  own blur, under all else, over the whole pixels it shows in, in a Core
  Animation transaction without animations. A layer moved, or painted
  otherwise, is drawn there and then; while the window is resized, each
  frame is, presented with the transaction. Layers of videos no longer
  painted are taken away. The others go over one another as they're
  painted (`zPosition`), whichever was made first.
- The renderer leaves a hole (`Blending::Cut`) where a video with a layer
  that's drawn shows, and draws the others as surfaces. Before a batch of
  backdrops, it draws those videos, over what they're drawn over, under
  what it drew so far (`see_videos_under`), and halves that.
- A display link on a queue of its own (`DisplayLink::on_queue`, its
  source's cancel handler letting go of what it's given) asks each feed
  for its frame as the screen refreshes, for when the refresh shows as
  the display link says (`instant_of`), and draws a new one into its
  layer with a renderer of its own (`MetalRenderer::for_videos`,
  `draw_into`), under a lock the main thread shares. It runs while the
  window shows and has videos. `DisplayLink::start` and `stop` do nothing
  twice.
- Test support: `Window::painted_videos` lists the videos the last frame
  painted, their bounds, keys and what they're drawn over.
- `HostedVideo` (`src/platform/mac/hosted_video.rs`) is an `NSView` with one
  such video, for a program that draws no gpui window, such as a Quick Look
  extension: `show` takes what `paint_video` does, and puts it with
  `VideoLayers::place`, reading the screen's scale, headroom and primaries
  from the view's window (`light_of`, which the renderer reads its own
  window's with). While the view is resized, its frames go with the
  transaction, and `VideoLayers::settle` ends that.
- `HostedScene` (`src/platform/mac/hosted_scene.rs`) is an `NSView` for such
  a program too, which shows a `ScenePainter`'s scene, such as subtitles over
  the video: `MetalRenderer` draws it into the view's own layer. It has a text
  system of its own.

A window that has nothing to draw stands still (`src/window.rs`,
`src/platform.rs`, `src/platform/mac/window.rs`, `video_layers.rs`,
`src/platform/test/window.rs`, `src/app/test_context.rs`; macOS):

- After each frame, the window tells its platform window whether it's
  `idle`: nothing invalidated, no `on_next_frame` callback, nothing to
  present, no input in the last second, whether it's active or not.
  macOS's window then stops its display link, and its videos'
  (`VideoLayers::pause`), till the waker it gave
  (`PlatformWindow::frame_waker`) is called: by a view notified,
  `set_dirty`, `on_next_frame` or input. The first call while it's idle
  starts them again from the main queue, as it may come with the window's
  state locked. A frame left out keeps it stepping. Other platforms
  step as before.
- Presenting for a second after input is timed by the executor's clock,
  which tests move.
- Test support: the test window keeps its frame callback, and
  `VisualTestContext::simulate_step` steps it as a display would, saying
  whether it's idle after; `idling` says whether it's idle, and how many
  times it's been woken while it was.

`over()` in the quad shaders (Metal, WGSL and HLSL) returns clear when both
colors are clear. It divided by their combined alpha, so the corners of a
fully see-through rounded quad (any rounded element drawn at opacity 0, for
example while it fades in) came out 0 / 0. The NaN stayed in the
`RGBA16Float` drawable and showed as dashed arcs and marks.

Clip shapes (`src/scene/clip_shape.rs` and `src/window/clip_shape.rs`,
hooked into `src/scene.rs`, `src/window.rs` and `build.rs`;
`src/painter.rs`, `src/test.rs`, both renderers and their quad and sprite
shaders, whose own are in `shaders/clip_shape.metal` and
`shaders/clip_shape.wgsl`; Windows draws them unclipped):

- `Window::with_clip_shape(edges, inverse, f)` clips the quads, glyphs,
  emoji, images and SVGs `f` paints to the shape `edges` outline, or
  (`inverse`) to outside it: a pixel shows as much as the shape covers
  it, each edge counted by its direction, what's covered twice the same
  way covered once and twice opposite ways not at all, as libass fills a
  drawing. What's within two shapes shows as much as both show it.
  Plays clips ASS lines to their vector `\clip`s and `\iclip`s with it,
  and fills their drawings with it.
- The scene keeps the shapes (`ClipShape`: bounds, where its edges start,
  how many, inverse, the one it's within, where its bands are and how many
  rows each is), their edges (`ClipEdge`), level ones left out, and the
  edges each band of four rows of a shape crosses (`clip_bands`);
  `Quad`, `MonochromeSprite` and `PolychromeSprite` carry `clip_shape`,
  where a pad was, one past the shape's index, 0 for none. Replayed views
  take their shapes with them.
- Both renderers write a frame's shapes, edges and bands once, before its
  batches, and bind them to the quad and sprite shaders, whose
  `clip_shape_alpha` sums the signed share of the pixel
  (`clip_edge_right_of`) of each edge its band crosses, the others
  covering none of its row, within the shape's bounds, times the shape's
  it's within, out to the outermost. The edges' coverage
  is found by how far down an edge a row is, not its slope, which an edge
  all but level overflows.
- `Window::painted_clip_shapes` (test builds only) gives each shape drawn
  last, how much was clipped to it, and the one it's within;
  `render_offscreen_clipped` draws quads, and glyphs and images of white
  tiles, clipped to shapes each within the last, off screen, on Metal.

Views into spheres (`src/scene/sphere_view.rs`, hooked into `src/scene.rs`,
`src/painter.rs`, `build.rs` and what paints video and images; both
renderers and their sprite and surface fragment shaders, whose own are in
`shaders/sphere.metal` and `shaders/sphere.wgsl`; Windows' sprites only have
the new field):

- `Content` is what a video frame or an image shows in its bounds: a
  `ContentTransform`, its part, and a `SphereView`, a view into the sphere
  that part covers, `Flat` for none. What takes a `ContentTransform` to
  paint takes `impl Into<Content>`.
- `SphereView` has the direction in the middle of the view, what it gains to
  the right and to the bottom, which part of the sphere the picture covers,
  and its `SphereMapping`. The fragment shaders find each pixel's place in
  the picture from it (`sphere_sample`), before anything else is done to its
  samples, so HDR and Dolby Vision are as they are in a flat picture.
- The picture is never sampled nearer than a texel to its edges, or to those
  of a cube's faces. Where the ends of a whole sphere meet, both are mixed.
  Where the picture doesn't cover the sphere, black shows, its edge smooth.
- `PaintSurface` carries a `Content`. `PolychromeSprite` carries `sphere`,
  one past its index in the scene's `spheres`, 0 for none, in place of a pad.
  Replayed views take their spheres with them.
- `OffscreenSurfaces::draw_content` (Metal) and `render_offscreen_content`
  (Blade), test support, draw frames so off screen. Plays' tests check them
  against its own math on the CPU (`media::sphere::sampled`).

Projections (`src/scene/projection.rs` and `src/window/projection.rs`,
hooked into `src/scene.rs`, `src/window.rs` and `build.rs`;
`src/painter.rs`, `src/text_system/line.rs`, `src/test.rs`, both renderers
and their sprite shaders, whose own are in `shaders/projection.metal` and
`shaders/projection.wgsl`; Windows' only have the new fields and draw
sprites as they are):

- `Window::with_projection(projection, f)` draws the glyphs, emoji, SVGs
  and images `f` paints through `projection`, then through the one it's
  within. `Projection` is a 3×3 matrix, a point (x, y) showing at
  (X / W, Y / W), W at least its `floor`, and a `stretch`: glyphs drawn
  that many times as wide about their origins first. Plays turns, slants
  and stretches ASS lines with it, as libass does.
- The scene keeps a frame's projections in device pixels
  (`ProjectionMatrix`, its rows padded to four as WGSL lays them out;
  cbindgen writes the Metal header's copy). `MonochromeSprite` and
  `PolychromeSprite` carry `projection`, one past its index, 0 for none.
  Replayed views take their projections with them.
- The sprite vertex shaders run each corner through its projection
  (`project`) and give it W, so the tile is sampled in perspective; clip
  distances aren't. An image with rounded corners is rounded in its own
  plane, so they turn with it, and its edges are smoothed over a screen
  pixel (`projected_distance`); one with none is its tile's shape.
- A sprite, and a layer painted within a projection, are ordered by
  where they show (`ProjectionMatrix::bounds`); a line's glyphs are
  painted wherever its layer is, as they may show elsewhere
  (`Window::projected`).
- Test support: `Window::painted_projections` and
  `Window::painted_sprites` give each projection drawn last, in window
  coordinates, and each sprite with the projection it's drawn through;
  `render_offscreen_projected` draws sprites through one off screen, on
  Metal.

Blurs and shapes (`src/scene/blur.rs`, `src/window/blur.rs`, Metal's
`src/platform/mac/metal_renderer/blur.rs` and Blade's
`src/platform/blade/blade_renderer/blur.rs`, hooked into `src/scene.rs`,
`src/window.rs`, both renderers and `build.rs`; `src/bounds_tree.rs`,
`src/painter.rs`, `src/test.rs` and both renderers' shaders, whose own are
in `shaders/blur.metal` and `shaders/blur.wgsl`; Windows draws what's in
one as it is):

- `Window::with_blur(blur, f)` draws what `f` paints alone, blurred as
  libass blurs: a Gaussian of `Blur::sigma` across and down, cut at three
  deviations, then `passes` of [1 2 1] ⊗ [1 2 1] / 16, as far as libass
  pads them; then laid over what's under it within the content mask and
  clip shape it's painted in. What's painted in it is neither clipped by
  them nor blurred again by a blur within it. Plays blurs ASS lines'
  `\blur` and `\be` with it.
- `Blur::kernels` gives the kernels it's blurred by, one axis at a time,
  at most `BLUR_TAPS` taps each way: a wide Gaussian as a box, then its
  taps that far apart; passes as binomials, 64 at a time. Plays' raster
  blurs by them too. A Gaussian is no wider than reaches the 1e6 pixels
  `Blur::reach` does (`BLUR_SIGMA_MOST`).
- The scene draws a blur at a draw order of its own
  (`BoundsTree::reserve`, `insert_reserved`), where what it paints shows,
  grown by as far as it reaches, and takes out one that shows nowhere;
  layers within it are drawn in it. Batches stop at a blur's
  (`PrimitiveBatch::BlurStart`, `BlurEnd`); replayed views take their
  blurs with them.
- Both renderers draw what's in a blur to a texture the size of the
  viewport, blur it there kernel by kernel between it and another
  (`blur_pass`), nothing read past where it's drawn, then lay it over the
  frame (`blur_lay`). Nothing past the window is drawn, so nothing past
  it blurs onto it.
- `Window::with_shape(grown, blur, paint)` draws what `paint` paints
  first alone as one shape, each pixel the most of what's painted over
  it; grows it by an ellipse `grown` wide across and down, each pixel the
  most of those within it, those just past its edge as far as it reaches
  them; cuts it out by what `paint` paints then, as far as that covers
  it; then blurs and lays it as `with_blur` does. Within a blur, it's
  drawn as it is, and what cuts it out is left out. `Window::draws_shapes`
  says whether shapes and blurs are drawn so: not on Windows. Plays draws
  ASS lines' outlines and shadows, and the settings' outline, with it.
- The scene draws a shape at two draw orders, what's in it and what cuts
  it out (`Scene::push_shape`, `cut_shape`); batches stop between them
  too (`PrimitiveBatch::BlurCut`).
- Both renderers draw quads and sprites in a shape premultiplied, the
  most of each channel kept (`*_most_fragment` on Metal,
  `premultiplied_alpha` on Blade); grow it between the blur's textures
  (`grow_pass`), as far as `GROW_REACH` device pixels a pass, past that in
  even passes, which soften its edge a little apart from one, at most
  `GROWN_MOST`; then draw what cuts it out erasing it. An emoji in a shape
  grows in its own colors.
- Test support: `Window::painted_blurs` gives each blur drawn last, where,
  how much, and how many quads and sprites it blurs;
  `Window::painted_shapes` each shape, how far it's grown, and how many
  cut it out too; `render_offscreen_blurred` and
  `render_offscreen_shaped` draw quads and sprites blurred, or as a
  shape, off screen, on Metal.

`src/text_system/line.rs`: a line of text paints in a layer as wide as
the width it is aligned in, not just as wide as the text. Centered text
(Plays' subtitles) used to fall outside its layer, so a popover drawn over
it later could end up beneath it.

`src/elements/text.rs`: text is measured again for another width to
truncate to, as it is for another width to wrap to, and again whole once
no width is known (`TextLayoutInner` keeps `truncate_width`). Text that
doesn't wrap, such as a `truncate()`d label, was first measured whole with
no width known, and kept that size and its whole line once its width was
known, so a label in a row too narrow for it was clipped where the row
ended, without its "…". Its runs are cut short on a copy each time, as
runs cut for one width don't fit the text cut for another.
Text is painted in the color round it then (`TextLayoutInner::recolor`),
but for runs in a color of their own. It kept the color round it as it was
laid out, before what the mouse is over is known, so a text color in a
`hover` or `group_hover` style did nothing.

`src/text_system/line_layout.rs`: runs that don't cover a line exactly,
or end inside a character, are fitted to it, with an error logged, before
the platform's text system lays it out (`fit_runs`): it slices the text by
them, and panicked.

`src/text_system/line_wrapper.rs`: `truncate_line` cuts a line only where
a cluster of characters starts (`unicode-segmentation`, a dependency now,
not a dev-dependency), as long as fits with its suffix as drawn. It added
up each character's width alone, which cut joined letters (Arabic) and
emoji made of several too early, and could cut a letter from its mark or a
family emoji to one person. The line is laid out whole once, each cluster
as wide as its glyphs; the cut so found is laid out with its suffix and
moved back while it doesn't fit, or on while the next does. A wrapper
keeps these widths for up to 1024 lines (`Cuts`, in
`src/text_system/line_wrapper/cuts.rs`), so a line is laid out again only
for a cut not yet tried.
`Window::painted_text` (test builds only, `src/window/painted_text.rs`,
hooked into `src/window.rs` and `src/elements/text.rs`) lists each line
of text the window drew last, as it reads once truncated, and where, so
a test can tell; `Window::painted_text_clips`, what each was clipped to;
`Window::painted_text_baselines`, where its baseline is;
`Window::painted_text_colors`, the color it starts in.
`Window::painted_svgs` (test builds only, `src/window/painted_svgs.rs`,
hooked into `src/window.rs`) lists each SVG drawn last, by its path, where
and in what color, one the assets don't have too. A cached view drawn again
from the last frame (`Window::reuse_paint`) brings its text, its SVGs and
its `debug_bounds` with it, as it does its scene; before, a test found such
a view gone while it showed.

Text drawn into memory, for Plays' screenshots with subtitles:
`WrappedLine::glyphs` (`src/text_system/line/glyphs.rs`, hooked into
`src/text_system/line.rs`) lists the glyphs `paint` would draw, where, and
in what color, the same way `paint_line` places them;
`TextSystem::rasterize_line_glyph` (`src/text_system/glyph_raster.rs`,
hooked into `src/text_system.rs`) rasterizes one at a scale factor as
`Window::paint_glyph` or `paint_emoji` would, into a `GlyphRaster` of
coverage (or BGRA for emoji) and where it goes.

Scenes drawn off screen, for subtitles laid over video frames
(`src/painter.rs`, `src/offscreen.rs`, and each renderer's `offscreen.rs`
beside it, `src/platform/blade/blade_renderer/offscreen.rs` and
`src/platform/mac/metal_renderer/offscreen.rs`, hooked into
`src/window.rs`, `src/text_system/line.rs`, `src/platform.rs` and both
renderers):

- `Painter` paints quads, underlines, glyphs and images, in content masks,
  clip shapes, projections and blurs. `Window` and `ScenePainter` both
  make their primitives with one `Brush`, so a `ScenePainter` paints with
  no window the scene a window would. `WrappedLine::paint_into` paints a
  line through one.
- `OffscreenRenderer` draws a `ScenePainter`'s scene with the renderer
  windows draw with into a texture, and reads it back: half floats,
  extended sRGB premultiplied by alpha. It's `Send`, and keeps its
  pipelines and atlas from one render to the next. It gives out its
  device and that texture, for passes of one's own over it: Metal's on
  macOS, Blade's context and a view of it elsewhere, which can be read.
- Off screen, blade draws into `Rgba16Float`, premultiplied, its glyphs
  not corrected for gamma and contrast as a window's are. `MetalRenderer`
  has no layer then, and `BladeRenderer` no surface: its `draw` is
  `start_frame`, `encode` into a texture and `finish_frame`, with a
  window's frame acquired and presented between.
- `Window::scene_painter`, `Window::painted_scene` and
  `ScenePainter::painted` (test builds only) paint a window's scene with
  no window and print each, so a test can tell they match.

`TextSystem::font_id` (`src/text_system.rs`) is public, so Plays can tell
whether a font a subtitle file names is installed: it fails for one that
isn't, where `resolve_font` falls back to another.
`TextSystem::underline_position` and `underline_thickness`
(`src/text_system/subtitle_metrics.rs`, hooked into `src/text_system.rs`)
read a font's underline from its metrics, where subtitles draw theirs.
`TextSystem::win_metrics`, there too, reads a font's OS/2 win ascent and
descent once for each font, as subtitles are sized by them:
`PlatformTextSystem::win_metrics` (`src/platform.rs`) on macOS, read with
`win_metrics_from_os2`, none elsewhere.
`TextSystem::glyph_bounds`, there too, is where a glyph's ink is, as
karaoke is swept from it: `PlatformTextSystem::typographic_bounds`, which
on Linux (`src/platform/linux/text_system.rs`) is around the glyph's
outline, where upstream's has its advances.

`src/platform/mac/text_system.rs`: a font whose features turn `kern` off
is laid out with a kern of 0 (`kCTKernAttributeName`), as CoreText kerns
whatever its features say. A glyph's raster bounds are its bounds at the
size it's drawn at (`raster_bounds`), not font-kit's scaled from the size
its font was loaded at: the system font's outlines change with its size,
and a large glyph's side was cut off. Fonts are matched by their weights
on Apple's scale (`css_weight`, in
`src/platform/mac/text_system/css_weight.rs`), where font-kit's put a
Medium at 530 and a weight of 500 found the Regular.

Fonts added from bytes of their own (`Cow::Owned`), as subtitles bring
them (`src/platform/mac/text_system/embedded.rs`, hooked into
`src/platform/mac/text_system.rs`, and `src/text_system/added_fonts.rs`,
hooked into `src/text_system.rs`):

- each font of a collection is added, copied out of it once; a font of a
  PostScript name already added isn't again
- a family is found by its name among them first, in any case, as a font's
  Microsoft name records have it, else by a full or PostScript name; then
  installed, by family, else PostScript or full name
- the fonts found for the names an added font has are forgotten, and
  `TextSystem::add_fonts` forgets all it found, those it didn't find too
- `TextSystem::add_fonts` adds a font's bytes once, however often they're
  handed over, by a hash of them, and says how many were new

Video frames as Y'CbCr planes on Linux (`src/yuv_frame.rs`, `src/scene.rs`,
`src/window/yuv_frame.rs`, hooked into `src/window.rs`,
`src/platform/blade/blade_renderer/yuv.rs`, hooked into `blade_renderer.rs`,
and `src/platform/blade/shaders/yuv.wgsl`):

- A `YuvFrame` holds a frame's 4:2:0 planes as the decoder left them: Y,
  then Cb and Cr apart (`yuv420p`) or interleaved (`nv12`, `p010`), 8 or
  16 bits a sample, tightly packed, with a `YuvColor`: the matrix from
  samples to R'G'B' (the YCbCr matrix, range and where 10 bits sit in 16),
  the one from the video's primaries to sRGB's, the transfer (SDR, PQ or
  HLG), its peak if known, and where its chroma samples sit. Each frame
  gets an id.
- `Window::paint_yuv_frame` paints one, with a gamma, the video's own
  curves to follow, one of Plays' `ToneCurve`s and a `ContentTransform`; on
  Linux `PaintSurface` carries them instead of a `CVPixelBuffer`.
- Before the frame's render pass, the blade renderer copies each frame not
  yet on the GPU into textures of its own (`YuvTextures`), once per frame
  id, from an upload belt in a transfer pass. A frame not drawn in a frame
  gives its textures back once the GPU is done with it, to be reused for
  the next frames of the same size; spares beyond those in use (or 12) are
  destroyed.
- blade has no 16-bit unorm formats, so 16-bit samples go up as their two
  bytes in `Rg8Unorm` (or `Rgba8Unorm` for interleaved Cb and Cr), and
  `fs_yuv` filters them bilinearly itself, putting the bytes back together
  first. 8-bit ones use the sampler.
- `fs_yuv` samples chroma where the frame says its samples sit (in line
  with the even columns for most video, rather than between them), applies
  the matrix, then for HDR decodes PQ or HLG to light, converts BT.2020 to
  sRGB primaries, tone maps it to SDR by the Dolby Vision or HDR10+ curve
  `Window::paint_yuv_frame` was given (`YuvParams::shot_curve`, then
  `YuvParams::scene_curve`), else by its `ToneCurve` fitted with the
  screen's peak at SDR white (`YuvParams::tone_curve`), and encodes it as
  sRGB, by the prelude of Plays' `crates/hdr`. Last comes the gamma,
  `signal^(1/gamma)`. The swapchain isn't sRGB, so the encoded values are
  written as they are, but in its 8 bits most of video's fall between two
  values: `yuv_dithered` spreads them over both, by an 8 by 8 ordered
  dither. Half floats, off screen, get none (`YuvParams::step`).
- `YuvFrame::mosaic` (`YuvLayout::Mosaic`) holds ProRes RAW's Bayer
  mosaic: one plane of 16-bit samples, uploaded as the others are, and the
  same `RAW_PARAMS_SIZE` bytes of parameters as Metal's `PlaysRaw`, which
  go in `YuvParams::raw_*`. Once it's uploaded, `fs_raw_develop` develops
  it as Metal's `raw_develop` does, reading each sample's two bytes with
  `textureLoad`, into an Rgba16Float texture kept with its planes
  (`develop_mosaics`); `fs_yuv_raw` samples that, then fits and encodes
  the light as `fs_yuv` does (`yuv_hdr_encoded`). Both are in
  `src/platform/blade/shaders/raw.wgsl`.
  `gpui::render_offscreen_frames` (test support) draws frames off screen
  with the blade renderer and reads the pixels back, or says why there's
  no GPU to.

`src/platform/app_menu.rs` and `src/platform/mac/platform.rs`: a menu
item for an action can be `checked(true)`, which macOS shows with a check
mark (`setState:`), for the output device picked in the Audio menu. Other
platforms keep the flag and show nothing.

`src/app.rs` and `src/platform/app_menu.rs`: the app can say whether menu
items are enabled (`App::validate_menu_actions_with`, in
`src/app/menus.rs`), which `App::is_menu_action_enabled` asks first.
Plays' keys and menus all dispatch one action, which carries the command
to run, and a globally handled action is otherwise always available; the
validator asks Plays' API whether that command can run now.

`src/app.rs`, `src/platform/app_menu.rs` and
`src/platform/mac/platform.rs`: menus set while the menu bar is open are
set as it closes (`App::set_menus` keeps the last, and
`App::app_menu_tracking`, in `src/app/menus.rs`, sets it;
`Platform::on_app_menu_tracking`, on macOS the main menu's
`NSMenuDidBeginTrackingNotification` and
`NSMenuDidEndTrackingNotification`), as setting the main menu closes it
under the pointer, losing the click. Test support: the test platform keeps
the menus set, for `App::get_menus`, and
`TestAppContext::simulate_app_menu` opens and closes the menu bar.

`src/platform/mac/menu_actions.rs` and `src/platform/mac/platform.rs`: the
actions of the menu bar's items and the Dock menu's are kept apart, each
let go of as its menu is set again (`MenuActions::anew`), where one list
took every menu bar ever set. The Dock menu's items are tagged from -1 down,
and the status item's from 2³². The Dock menu is made as the Dock asks for
it (`applicationDockMenu:`), of what `App::set_dock_menu` last gave it, and
shows no keys. macOS doesn't tell the app that it's open, and an item picked
in it ran what the menu set since had at its place, or hung the app where
that had none. Test support: `TestAppContext::dock_menu`.

`src/app/status_item.rs`, `src/platform/mac/status_item.rs`, in place of a
file of gpui's that nothing built, and `src/platform/mac/platform.rs`: the
app's icon in the system's menu bar and the menu it opens
(`App::set_status_item`, `StatusItem` in `src/platform/app_menu.rs`), an
`NSStatusItem` whose icon is an SVG asset drawn as a template image. Set
while its menu is open, it changes a turn after the menu closes, as the item
picked runs by the actions the menu was made with
(`Platform::on_status_menu_tracking`). `App::set_in_dock` takes the app out
of the Dock and puts it back (`setActivationPolicy:`). macOS puts an app
behind the next one as it leaves, so one in front is activated again; and
lets its windows go full screen only where they ask to, as every one that can
be resized does (`src/platform/mac/window/on_top.rs`). The menu bar is then
the app's behind it, which macOS brings to the front at a click on the
icon; the app takes the front back (`Front` in
`src/platform/mac/status_item.rs`, `applicationDidResignActive:`). Other
platforms do nothing. Test support: `TestAppContext::status_item`, `status_icon`,
`simulate_status_menu` and `in_dock`.

`src/platform/mac/editing_keys.rs` and `src/platform/mac/platform.rs`:
⌘A, ⌘C, ⌘V and ⌘X select all, copy, paste and cut in macOS's own text
fields in the app, as the Help menu's search. With no Edit menu nothing
gave them those keys, and while a menu is open a key goes straight to its
field, no menu's key equivalents looked at. `GPUIApplication` takes each
event off the queue (`nextEventMatchingMask:untilDate:inMode:dequeue:`)
and, for one of those keys typed in a window whose first responder is an
`NSTextView`, never a gpui window's view, sends its command there in its
place.

`src/app.rs` and `src/platform/app_menu.rs`: `App::set_menus` doesn't set
menus the same as the ones set last, or to be set as the menu bar closes,
under the same keymap, whose keys they show: setting a menu bar the size
of Plays' takes AppKit 0.7 ms, telling it's the same 5 µs
(`benches/menus.rs`, `BENCHMARKS.md`). `Menu`, `MenuItem` and `OsMenu` are
`Clone` and `PartialEq`, an action compared as it says (`partial_eq`).
Test support: `TestAppContext::menus_set` counts the menu bars set.

`src/app.rs`, `src/platform/app_menu.rs` and
`src/platform/mac/platform.rs`: a menu item's key equivalent runs it only
where one of its action's key bindings would in the key window
(`App::is_menu_key_enabled`, in `src/app/menus.rs`, asked through
`Platform::on_validate_app_menu_key`; on macOS where a key down, the menu
bar closed, has an item with a key equivalent checked), so a key goes to
the window it's pressed in: arrows to Settings, About or the Open dialog
rather than seeking the player behind. A window with no key context, or
none of the app's, has only the bindings for no context in particular.
Test support: `TestAppContext::menu_key_enabled`.

`src/platform/keystroke.rs`, `src/platform/mac/events.rs` and
`src/platform/linux/platform.rs`: a key without cmd or ctrl (super on
Linux) is named by where it is on the keyboard, as the US layout names it
(`us_key`, on macOS in `src/platform/mac/events/us_layout.rs`), whatever
layout is on, and a keystroke matches a binding by that key alone, not
also by the character it types (`key_char`, still what text input gets).
With the Russian layout on, the US `` ` `` key types `]`, and matched a
`]` binding too. Keys with cmd or ctrl are read as before: on macOS
through a non-Latin layout's cmd layer, on Linux through the US table
where the layout types something not ASCII. Linux's table, `guess_ascii`
before, now has the digits, `-` and `=`, and shift with `,` and `.` the
right way round.

`src/keymap/context.rs`: a binding's context that holds of an empty
context, such as `!Recording`, holds in a window that sets no context, as
a binding without one does; before, any context failed there. Plays binds
the keys that work anywhere so (but while Settings records keys), and an
empty player window sets none.

`src/platform/test/window.rs`: a test window's `window_handle` returns
`HandleError::Unavailable` instead of panicking, so Plays' views, whose
native helpers give up on errors, can run in `#[gpui::test]`s. Its
`zoom` zooms it or puts it back, nothing moved, and `is_maximized` says
which, so a test can tell what a zoomed window does.
`src/window.rs`: `Frame::clear` clears `debug_bounds` (test builds only),
so they hold what the last frame drew, and a test can tell an element is
gone rather than finding where it was.
`src/app/test_context.rs` and `src/platform/test/platform.rs`:
`TestAppContext::with_native_text()` builds a test context whose text is
shaped and rasterized by the system's own text system (Core Text on macOS,
cosmic-text on Linux) rather than the no-op one, so Plays' tests can check
subtitles as they are drawn into screenshots. `TestPlatform::with_text_system`
takes the text system, and `TestPlatform::new` passes the no-op one as
before. The test platform counts `activate` calls, and
`TestAppContext::app_activations()` reads the count, so a test can tell the
app was brought forward; it counts `quit` calls too, which it doesn't
quit for, and `TestAppContext::quits()` reads them. An open dialog waits for
`TestAppContext::simulate_paths_selection` to pick its files, as a save
dialog does for `simulate_new_path_selection`. `TestAppContext::add_display` connects
another display, after the main one, and `remove_display` disconnects it;
`displays()` lists them all, and a window opens on the one its options ask
for (`src/platform/test/display.rs` too). `VisualTestContext::simulate_move_to`
drags the window onto another display and says it moved.
`src/interactive.rs`: `ExternalPaths::for_test` (test builds only) makes
the files the system drags in, whose paths are gpui's own to set, so a
test can drop them on a window with `FileDropEvent`, as the system does.

`src/platform.rs`, `src/window.rs`, and the macOS, X11 and test windows:
`Window::set_on_top` (in `src/window/on_top.rs`) keeps a window above
other apps' windows, or puts it back among them, and `Window::is_on_top`
says whether it is there now. On macOS it sets the window's level to
floating, and the window delegate drops it to normal while the window is
full screen and raises it again after. macOS leaves a window above the
normal level out of Mission Control and ⌘`'s round of the app's windows,
and won't let it go full screen, unless it asks, so a floating window asks
for all three in its collection behavior (managed, taking part in the
round, and, resizable, full screen primary, `floating_behavior`, in
`src/platform/mac/window/on_top.rs`); `Window::is_in_mission_control` says
whether it has them, by its level and collection behavior
(`in_mission_control`; always elsewhere). On X11 it asks the window
manager for `_NET_WM_STATE_ABOVE` and reads it back from `_NET_WM_STATE`.
The test window keeps the flag; Wayland has no protocol for it, so there
it does nothing.

`src/platform.rs`, `src/window.rs` and the X11 window:
`WindowOptions::keep_position` opens a window where its bounds say and
asks the window manager to keep it there: on X11 the window's size hints
carry its position as the user's (`USPosition`), which window managers
keep rather than place the window themselves, with static gravity, so the
position is the window's own inside their frame, as gpui reports it; and
the window opens there without the 2 px nudge to the right gpui gives
other windows. The X11 window asks the server where it is on the screen
whenever it is moved or resized: a window manager's frame around it makes
the position in the events relative to the frame, so windows reported
where they are inside it, and opened there again, crept down and right. macOS always opens windows
where they are asked to; Wayland lets the compositor place them.

`src/platform.rs`, `src/window.rs`, and the macOS and test windows:
`Window::set_fullscreen_style` (in `src/window/fullscreen.rs`) picks how
`toggle_fullscreen` goes full screen on macOS. `FullscreenStyle::OwnSpace`
is macOS's own full screen, in a Space of its own. With
`FullscreenStyle::OverDisplay` the window covers its display's whole frame
instead, in the Space it is in, at once (`toggle_covering`, in
`src/platform/mac/window/covering.rs`). While it does, it can't be moved
or resized, has no shadow or traffic lights, and stays at the normal
level. While it is key, the app's presentation options auto-hide the menu
bar and Dock; the window delegate restores them when it isn't key. Going
back restores the window's frame, style, shadow, level and the app's
presentation options. `is_fullscreen` is true either way, and
`window_bounds` gives the bounds from before. One full screen already
leaves the way it came. A window covering a display that goes away, which
macOS moves to another, covers that one instead; going back, a frame on no
screen any more is centered on the window's screen, as much of it as fits
(`on_screens`). A window leaving its own Space is full screen until macOS
says it has left (`windowDidExitFullScreen:`), then says it moved: macOS
puts it back in the Space it came from at the end, and one moved to
another display before that was in neither. On its way there,
`Window::is_entering_fullscreen` is true until macOS says it is there or
could not go (`windowDidEnterFullScreen:`,
`windowDidFailToEnterFullScreen:`), then the window says it moved: macOS
takes only one window there at a time. The test window keeps the style, and
goes there at once or, with `TestAppContext::set_slow_fullscreen`, at
`VisualTestContext::finish_fullscreen`.

`src/window/held_shape.rs`, hooked into `src/window.rs`,
`src/platform.rs` and every platform's window: `Window::hold_shape` has a
window hold a `HeldShape` as the user resizes it: past a base that stays as
big, such as a toolbar's height, a ratio of width to height, and a least
size. A side that's dragged leads and the other follows; a corner goes to
the size nearest the pointer (`ShapeHold`). On macOS the window delegate's
`windowWillResize:toSize:` gives each size, no bigger than the screen's
visible part, but only while the user drags
(`src/platform/mac/window/shaping.rs`). On Wayland a configure's size is
taken in the shape (`shaped_size`), as is the one that ends the resize,
which compositors send with the size they last asked for; not one that
tiles the window. X11 leaves it to the window manager, by the size hints'
aspect and base size (`shaped_hints`, in
`src/platform/linux/x11/window/shaping.rs`). A test window is dragged with
`VisualTestContext::simulate_drag_resize`.

`src/platform.rs`, `src/window.rs`, and the X11, Wayland and test
platforms: on X11 a display is a RandR monitor rather than an X screen,
which spans every monitor (`X11Display::all`, in
`src/platform/linux/x11/display/monitors.rs`). Its id is the atom of the
monitor's name, its bounds are where it is on the screen (as windows'
are), and a window's display is the monitor with its middle; the screen as
a whole is a display only where RandR lists no monitors. A window asked to
open on a monitor opens on the main screen. `PlatformDisplay::name` gives
a display's name: on X11 the product name in the EDID of the monitor's
first output, or else the monitor's own (its connector's), with the
connector added where two have the same name; on Wayland the output's
description, with its connector's name unless it has it; `None` elsewhere.
`Window::fullscreen_on(display)` (in `src/window/fullscreen.rs`, with
`Window::set_frame`) goes full screen on a display: X11 moves the window
there first, its middle to the monitor's, as window managers put a window
full screen on the monitor it is on (`fullscreen_frame`, in
`src/platform/linux/x11/window/placing.rs`); Wayland passes the output to
`xdg_toplevel.set_fullscreen`, which the compositor may ignore; macOS, and
any other platform, go full screen where the window is. The test window
moves to the display, and tells of the move once the update asking for it
is done, as a system would. `Window::set_frame(bounds)` moves and sizes a
window: on X11 with `_NET_MOVERESIZE_WINDOW` and static gravity
(`move_resize_data`), so the bounds are the window's own inside its frame;
the test window takes the bounds; elsewhere it does nothing. The X11
window keeps where it was when asked to go full screen, and
`window_bounds` gives that as `WindowBounds::Fullscreen` until it is out
again, as window managers say a window is full screen only after they have
moved it. The Wayland client forgets an output once the compositor removes
its global, and releases it, so a display unplugged leaves `displays()`
too. An output's size is its mode in use, not the last of those it lists,
and it keeps up with changes after its first `done`: a mode, a scale, a
place. A Wayland window tells gpui that it moved when it is on another
output, or on its first, as gpui asks for its display only then, and an
output it left is not its display while it is on another.

`src/platform.rs`, `src/platform/linux/wayland/display.rs`,
`src/platform/linux/x11/display.rs`, `src/platform/test/display.rs` and
`src/app/test_context.rs`: `PlatformDisplay::pixel_size` gives a display's
size in pixels where its bounds aren't that: a Wayland output's mode in use
or an X11 monitor's own size, its bounds being that at its scale, so a 4K
output at a scale of 2 is 3840×2160 in pixels and 1920×1080 in bounds.
Other platforms give none.
`TestAppContext::add_display_of` connects a test display that gives one.

`src/app.rs`, `src/platform.rs`, `src/app/test_context.rs` and every
platform: `App::on_displays_change` (in `src/app/displays.rs`) runs a
callback, in an update of its own, whenever the displays change: one
connected or disconnected, moved or resized, or its color profile or HDR
changed. macOS hears `NSApplicationDidChangeScreenParametersNotification`
and `NSScreenColorSpaceDidChangeNotification`; X11 RandR's screen, CRTC and
output notifications on every screen, and the root window configured anew,
as `xrandr --setmonitor` does, once for each batch of events; Wayland
each output's `done`, and its global removed (wlroots' compositors,
Sway's, put every output at 0, 0 in `wl_output`, so there a move changes
no bounds); Windows a window's `WM_DISPLAYCHANGE`, so only while one is
open; the test platform `TestAppContext::add_display` and
`remove_display`.

`src/platform/linux/x11/client.rs`: a window draws as often as the monitor
with its middle refreshes (`client/refresh_rate.rs`), not the first monitor
RandR lists, and looks again once the displays change: a refresh loop
running takes the new rate from its next frame on. gpui read the rate
once, as the window first showed.

`src/platform/linux/wayland/window.rs`: a window leaving full screen takes
back the size it had before when the compositor gives it no size: Weston
gives none (0×0) after `unset_fullscreen`, leaving the size to the window,
and it stayed as big as the output. Given a size, it takes that, as from
any configure. Leaving maximized, it already took back its size from
before, whatever it was given. `floating_size` decides, and its tests are
gpui's own, which cargo doesn't run, gpui being outside Plays' workspace.

Rounded windows where the app draws their decorations (`src/platform.rs`,
`src/window/client_decorations.rs`, hooked into `src/window.rs`,
`src/platform/linux/wayland/window/window_shape.rs`, hooked into
`src/platform/linux/wayland/window.rs`,
`src/platform/blade/blade_renderer/window_shape.rs`, hooked into
`blade_renderer.rs`, and `src/platform/blade/shaders/window_shape.wgsl`,
`src/platform/test/window.rs`, `src/app/test_context.rs`):

- `Window::set_client_corner_radius` rounds the corners of a window whose
  decorations the app draws, within its inset (`set_client_inset`), where
  neither side by a corner is tiled; `client_corner_radius` reads it back.
  On Wayland the window gives its renderer that rectangle and each
  corner's radius, in device pixels, before each frame (`window_shape`,
  whose tests are gpui's own); maximized or in full screen every side is
  tiled, so none is. Elsewhere it does nothing.
- The blade renderer's `GlobalParams` carry them (`window_shape`,
  `window_radii`), and every shader drawing on the window (quads,
  visualizers, paths, underlines, glyphs, images, video frames, backdrops
  and the blurs laid on it) shows a pixel as much as it's within them
  (`window_shown`), so what's square in a corner is cut to its curve.
  Shadows aren't, so the window's own shows under its corners. Zero radii,
  as a window has unless it sets one, clip nothing. gpui's clipping is
  rectangular, and an element rounding itself in a corner couldn't round
  a video frame.
- A test window can be given client decorations
  (`VisualTestContext::simulate_decorations`), keeps the inset and radius
  it's set, and records the edges `start_window_resize` was asked for
  (`VisualTestContext::resized_from`). `Window::hovered_cursor_style`
  (test builds only) is the pointer's style where the mouse is, which a
  test window, never hovered, doesn't give the platform;
  `Window::painted_borders` and `Window::painted_shadows`, each border
  and shadow drawn last, where, how wide or blurred, its color and its
  corners.
- On Wayland, where the compositor has no xdg-decoration, as GNOME's
  hasn't, a window's decorations are its own whatever it asked for, as
  upstream has them now (`request_decorations`): it kept server
  decorations no one drew. A
  resize sets the window geometry within the inset, in the surface's own
  pixels, as a configure does (`window_geometry`, tested with the rest),
  as upstream does now: it set the whole surface, in device pixels, so
  the compositor resized and placed the window by its shadow.

The macOS and test windows: `Window::start_window_move` moves a macOS
window with the mouse while its button is down, as its title bar does
(`performWindowDragWithEvent` with the event being handled, once it is
done); the test window has nowhere to move, where it panicked, and
counts the moves asked of it (`VisualTestContext::moves`).
`Window::is_moving` says that a window follows the mouse in this way
(`src/window/moving.rs`, hooked into `src/window.rs`). A press, a
release, or a move with the left button up ends it. The system can keep
the release, so a press or a move with the button up is taken as a
release there first. `Window::press_moved_window` says that the last
press moved the window, and that press is not a click (`div.rs`). On
macOS, gpui stops its made-up drag events (`synthetic_drag`) once the
window moves. With `WindowOptions::moved_by_title_bar` off, the view
says no to `mouseDownCanMoveWindow`, so macOS does not move the window by
a press in its see-through title bar. With it on, macOS moves the window
first, and the app still gets the press, also on a button there.
Minimizing it, which panicked,
marks it minimized (`VisualTestContext::is_minimized`).

`src/platform/test/window.rs` and `src/app/test_context.rs`: a test
window's look is light till a test changes it
(`VisualTestContext::simulate_appearance`), and the window is told, as a
system tells it; it was always light, and told nothing.

`src/platform/mac/metal_renderer/drawables.rs`, hooked into
`metal_renderer.rs`, and `src/platform/mac/window.rs`: the renderer asks
the layer for drawables on a thread of its own, and a frame waits for
one at most 50 ms. With every drawable holding a frame the screen
hasn't taken, `nextDrawable` blocks until it takes one: up to a
second for a window just gone under another, before macOS says it is
covered and gpui stops drawing it, as Plays' window does when it pauses
and floats only while playing. A frame with no drawable in time is left
out, as are those after it until one comes, and the window's next step
presents it again (`require_presentation`). A drawable that comes after
its frame was left out is let go and asked for again, as it may be for
another size. Its tests are gpui's own, which cargo doesn't run.

`src/window.rs` and `src/app.rs`: a platform window can still call once
its window has closed (macOS closes its own on the run loop's next turn).
The window's callbacks then do nothing (`update_from_platform`) rather than
log "window not found", and `App::dispatch_action`, as a menu does, takes a
closed window in front as none.

`src/elements/div.rs` and `src/app.rs`: a drag's `cursor_offset` is from
where the mouse was pressed, not where it had got to as the drag began, so
what's dragged moves with the mouse from where it was rather than lagging
the threshold. `App::active_drag_value` reads what's being dragged, as a
`T`, so the element it was dragged from can show its place empty
(`src/app/drag_value.rs`, hooked into `src/app.rs`).

`src/app.rs`, `src/elements/div.rs` and `src/window.rs`: a drag belongs to
the window it's dragged in (`AnyDrag::window`), files the system drags in
too, and only that window draws it or lights up where it would drop. Every
window drew the app's one drag where its own mouse was last, so one drawing
as something was dragged in another, as a playing one does, showed it too.
`Window::painted_quads` (test builds only, `src/window/test_frames.rs`,
hooked into `src/window.rs`) gives each quad drawn, its bounds and
background, so a test can tell what lit up.
`Window::active_drag_value` (`src/app/drag_value.rs` too) reads what's
dragged in that window, as a `T`, so a view can lay itself out for a
drag over it, as `drag_over` styles are only painted with. Files the
system drags out of a window draw it again, as nothing else would once
the mouse has left it.
`Window::run_next_frame` (test builds only, `test_frames.rs` too) does
what a window asked to do next frame, as the test platform never asks
for one, so a test can tell it animates. `Window::painted_paths` (test
builds only, `test_frames.rs` too) gives each path drawn, its bounds and
color, as `painted_quads` does each quad.

`src/elements/div.rs`: how far a box scrolls counts its border as well as
its padding, so a bordered box scrolls to its last pixels, where it
stopped short by its border's width. `Styled::overflow_clip_content_box`
(`src/style.rs`, `src/styled.rs`) clips what overflows a box inside its
padding, as CSS's `overflow-clip-margin: content-box`, so what scrolls
doesn't show in the padding.

`src/elements/div.rs`: a tooltip shows once the mouse has rested a second
(`TOOLTIP_SHOW_DELAY`), not half of one, so none shows as the mouse passes
over a row of buttons. A div's tooltip is placed by the div, not the
mouse, wherever on it the mouse is: `register_tooltip_mouse_handlers`
takes the div's bounds, which `AnyTooltip::anchor` (`src/app.rs`) carries,
and `src/window.rs` centers it `TOOLTIP_GAP` (8 px) under them, or over
them with no room under them, and as far inside the window's sides
(`anchored_tooltip_bounds`, in `src/window/tooltips.rs`). Text's tooltips
(`src/elements/text.rs`) have no anchor, and go by the mouse, as before. A
click keeps a tooltip still waiting from showing, as it takes one away
(`clear_active_tooltip_if_not_hoverable`).

`src/elements/div.rs`: Return or Space clicks the div focused only if it
was pressed there too (`InteractiveElementState::key_pressed`), where it
clicked whatever was focused as the key was let go; so the Return that
picks from a menu doesn't click the button the focus goes back to.

`src/window/tooltips.rs`, hooked into `src/window.rs` and `src/app.rs`: a
tooltip fades in as it shows, and out where it was once it goes, taking
nothing meanwhile (`TooltipFade`), over the times `App::set_tooltip_fades`
sets each way, from as far as it got and at the pace it set off at; with
none set, it shows and goes at once, as before. It goes by the executor's
clock, as a test moves it.

`Cargo.toml`: stacksafe 1.0, not 0.1, whose macros used proc-macro-error2,
which a future Rust rejects.

`Cargo.toml`: flume 0.12, not 0.11, as mdns-sd has it, and strum 0.26, not
0.27, as naga has it, so that each is built once.

`Cargo.toml`, `src/app.rs`, `src/app/test_context.rs`, `src/gpui.rs`,
`src/elements/img.rs`, `src/platform/linux/platform.rs` and the X11 and
Wayland clients: gpui's HTTP client (gpui_http_client, and with it reqwest,
tokio and quinn) is behind the `http-client` feature and Linux's keyring
(oo7) behind `keyring`, both off, as Plays uses neither. Without the first
there's no `App::http_client`, and an image from a URL fails to load; an
image's URI and an HTTP status come from the http crate, and files dropped
on Linux are read as URLs with the url crate. Without the second, writing
credentials fails and none are found. Cargo.lock still lists the client's
crates, as a lockfile does every optional one; nothing builds them.
wayland-protocols is 0.32, and wayland-protocols-plasma 0.3, as ashpd and
Plays use, so it's built once.
ashpd is 0.14, on zbus 6.10: one message could cut an earlier zbus off from
D-Bus or use up its memory (RUSTSEC-2026-0724, RUSTSEC-2026-0740). Its URIs
are its own, so the paths of the files picked are read from them with the
url crate, in `platform/picked_file.rs`.

`src/taffy.rs`: two float literals are typed as `f32`, which newer Rust
warns about otherwise.

`src/platform/linux/platform.rs`, `wayland/clipboard.rs` and
`wayland/client.rs`: a read of the clipboard or of files dropped gives up
once nothing has come for 2 seconds (`READ_FD_WAIT`, in
`platform/fd_read.rs`), as X11's clipboard does after 4, where an owner
that never answered hung the app. A clipboard read that gives up goes on
on the event loop (`LateRead`, in `wayland/clipboard/late_read.rs`), and
its offer isn't asked again till it ends, so what the owner sends late is
what the next read gets; a new selection drops it. An offer whose read
failed isn't read again. `read_fd` reads through its own descriptor, which
a `File` made from its number closed a second time.

`src/platform/linux/wayland/clipboard.rs`, `wayland/client.rs`,
`x11/clipboard.rs` and `x11/client.rs`: a picture written to the clipboard
reaches other programs, where they got an empty text. On Wayland
(`wayland/clipboard/sending.rs`), nothing is written to a pipe that waits
for its reader. That hung the app with a program that reads nothing. On X11
(`x11/clipboard/parts.rs`), data over 256 KB goes in parts (`INCR`). Data
over the server's 16 MB for one request ended the thread that serves the
clipboard. `App::promise_to_clipboard` (`platform/clipboard_promise.rs`) is
for a picture that takes a while to make. On Wayland, only an app with the
focus can set the clipboard, so `wayland/clipboard/promise.rs` offers the
picture at once, and a program that asks for it waits. The selection there
goes with the last press of a key or of a mouse button
(`SerialTracker::last_press`). With a key's alone, the compositor refused
what a click copied after another app had copied something.

`build.rs`: the compiled Metal shaders name their files from the crate's
folder and `OUT_DIR`, with no path of the computer they were built on.

`src/platform/mac/metal_atlas.rs`: removing an image's tile takes its key
out of the atlas whether its texture goes or not, as Blade's does. Its key
was kept while other tiles were on the texture, so an image dropped and
drawn again was looked up there uncounted, and once the texture went with
the others, drawing it panicked.

`src/elements/uniform_list.rs`: the padding at the top and bottom of a
uniform list is part of what scrolls, so its items scroll through it. The
bounds the items are laid out in took it off too, so it counted twice: the
first item sat twice the padding down, the list scrolled that much further,
and items still in view at its edges weren't drawn.

`src/platform/linux/x11/client.rs` and `x11/clipboard.rs`: the X client
handles the events already read in after each round of its event loop. A
request that waits for its reply, made by a task, a timer or a draw, reads
in the events that came before the reply. The socket then had nothing to
read, so nothing woke the loop for those events. They waited till
something else came, so a window resized as it opened kept its old bounds
and its title. `X11Client::connect` takes the display to connect to and
gives it to the clipboard. So a test can run a client of an Xvfb of its
own (`x11/tests/client.rs`).

`src/interactive.rs`, `src/platform/mac/events.rs` and
`src/platform/linux/wayland/fingers.rs`, hooked into `wayland/client.rs`:
a `ScrollWheelEvent` says whether the fingers or the wheel went the other
way than it scrolls (`inverted`), as natural scrolling has it, and whether
it scrolls on by itself after the fingers lifted (`coasting`). macOS says
both, and a touch that the system takes for itself ends too. On Wayland, a
touchpad's scroll starts and ends (`TouchPhase`), where each event of it
was a move, and `wl_seat` 9 says which way the fingers go. X11 and Windows
say neither.

`src/interactive/pinch.rs`, hooked into `src/interactive.rs`,
`src/window.rs` and `src/platform/test/window.rs`: a `PinchEvent` says that
two fingers on a touchpad go apart or together, how much, and where in the
pinch they are. gpui had no such event. macOS sends it to the window's view
(`magnifyWithEvent:`). On Wayland, it comes from `zwp_pointer_gestures_v1`,
where the compositor has it. On X11, it comes from XInput 2.4, which the
client now asks for in place of 2.1 (`x11/pinch.rs`). A window on an older
server asks for the pointer's events alone. Both say how far apart the
fingers are against the start, so `platform/linux/pinch.rs` keeps the last.
Windows says nothing of a pinch.

`src/app/try_update.rs`: `AsyncApp::try_update` runs an update, or fails if
the app is in the middle of one, where `update` panics. macOS calls Plays for
AppleScript at any time, also while a menu is open that gpui waits for.

`src/platform/mac/hidden_cursor.rs`, hooked into `mac/platform.rs` and
`mac/window.rs`: a hidden pointer (`CursorStyle::None`) stays hidden until
the mouse moves, or a window of the app loses the keys. macOS showed it
again at each press and release (`setHiddenUntilMouseMoves:`), till the next
draw hid it. The pointer is made an empty one too, so there is nothing to
show. AppKit sets the arrow by itself as a window changes under the mouse,
so the application makes the pointer empty again after each event
(`sendEvent:`), and a window's view answers `cursorUpdate:` the same way.

`src/window/moving.rs`, hooked into `src/window.rs`, and
`src/platform/test/window.rs`: on macOS, a window that is moved or resized
asks where the mouse is now (`find_mouse`), as macOS says nothing of it till
the mouse moves. So the pointer shows once the window has shrunk away from
it. A test window keeps the mouse where the last event had it on the screen
(`mouse_position`).

The tone mapping and the Dolby Vision reshaping are Plays' `crates/hdr`'s,
without FFmpeg: its curves, fitted to the screen, and its shaders' prelude,
whose tests check it against the CPU, which Plays uses for software
decoding on macOS, and for Dolby Vision on Linux.

## Updating gpui

`script/gpui-fork upgrade <version>` merges a release from crates.io into
this folder, three ways from the one it's patched from, and names the files
it left conflicts in.
