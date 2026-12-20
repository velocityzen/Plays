// Plays: where a picture's texture, `texels` big, is sampled through a
// linear filter to scale it up as `upscaling` says (gpui's `Upscaling`):
// at `position` itself, mixing the texels around it smoothly (0); at the
// middle of the texel it falls in, for nearest (2); there too for sharp
// (1), but over the screen pixel about a texel's edge, mixing the texels
// either side of it. `moved` is how far `position` moves from one screen
// pixel to the next. Along a side drawn no bigger than the texture, it's
// mixed smoothly however it's scaled up.
float2 upscaled_position(float2 position, float2 texels, float2 moved,
                         uint upscaling) {
  float2 texel = position * texels;
  float2 per_pixel = max(moved * texels, float2(1e-6));
  float2 nearest = (floor(texel) + 0.5) / texels;
  float2 edge = floor(texel + 0.5);
  float2 sharp = (edge + clamp((texel - edge) / per_pixel, -0.5, 0.5)) / texels;
  float2 upscaled = upscaling == 2 ? nearest : upscaling == 1 ? sharp : position;
  return select(position, upscaled, per_pixel < 1.0);
}

// Plays: `upscaled_position` for a fragment at `position` in `texture`.
float2 upscaled_in(texture2d<float> texture, float2 position, uint upscaling) {
  float2 texels = float2(texture.get_width(), texture.get_height());
  return upscaled_position(position, texels, fwidth(position), upscaling);
}
