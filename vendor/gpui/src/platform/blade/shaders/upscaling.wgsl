// Plays: where a picture's texture, `texels` big, is sampled through a
// linear filter to scale it up as `upscaling` says (gpui's `Upscaling`):
// at `position` itself, mixing the texels around it smoothly (0); at the
// middle of the texel it falls in, for nearest (2); there too for sharp
// (1), but over the screen pixel about a texel's edge, mixing the texels
// either side of it. `moved` is how far `position` moves from one screen
// pixel to the next (`fwidth`, taken where the fragment's flow is still
// uniform). Along a side drawn no bigger than the texture, it's mixed
// smoothly however it's scaled up. The same as `shaders/upscaling.metal`'s.
fn upscaled_position(position: vec2<f32>, texels: vec2<f32>, moved: vec2<f32>, upscaling: u32) -> vec2<f32> {
    let texel = position * texels;
    let per_pixel = max(moved * texels, vec2<f32>(1e-6));
    let nearest = (floor(texel) + 0.5) / texels;
    let edge = floor(texel + 0.5);
    let sharp = (edge + clamp((texel - edge) / per_pixel, vec2<f32>(-0.5), vec2<f32>(0.5))) / texels;
    var upscaled = position;
    if (upscaling == 2u) {
        upscaled = nearest;
    } else if (upscaling == 1u) {
        upscaled = sharp;
    }
    return select(position, upscaled, per_pixel < vec2<f32>(1.0));
}
