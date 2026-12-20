// Plays: HDR video (see PLAYS.md), by the light and curves of Plays'
// crates/hdr, whose prelude this file is compiled after, and which
// src/media/hdr.rs uses on the CPU for an SDR screen.

// Matches HdrSurfaceParams in metal_renderer.rs.
struct HdrSurfaceParams {
  float4x4 ycbcr_to_rgb;
  float4x4 to_srgb_primaries;
  uint transfer;
  // The screen's EDR headroom, bent by the surface's gamma.
  float edr_headroom;
  // The brightest the video gets, in nits; 0 when it isn't known.
  float peak_nits;
  // HDR10+'s curve for the scene fitted under the headroom, as hdr's
  // SceneCurve::params: its degree, 0 without one; the scene's peak
  // relative to SDR white; its knee's x and y; then its control points
  // after black, the last 1.
  float scene_curve[20];
  // Dolby Vision's curve for the shot fitted under the headroom, as hdr's
  // ShotFit::params: 1, 0 without one; the shot's darkest and
  // brightest PQ signals; the curve's coefficients; the screen's black and
  // peak signals; the trims; the screen's peak relative to its SDR white;
  // that white in nits.
  float shot_curve[16];
  // Plays' curve fitted under the headroom, which tone maps by neither, as
  // hdr's ToneCurve::params: 1 for Reinhard's, then its knee; 2 for
  // BT.2390's, then its parameters; 3 for ST 2094-10's, then the rest of a
  // shot's.
  float tone_curve[16];
};

// sRGB's curve, extended past 1 and mirrored below 0 as extended sRGB is.
float3 srgb_encode_extended(float3 linear) {
  float3 magnitude = abs(linear);
  float3 encoded = select(1.055 * pow(magnitude, 1.0 / 2.4) - 0.055,
                          12.92 * magnitude, magnitude <= 0.0031308);
  return sign(linear) * encoded;
}

// Linear light in the video's primaries, relative to SDR white, fitted under
// the screen's headroom, with gamma.
float4 hdr_output(float3 light, constant HdrSurfaceParams *params, float gamma) {
  float3 rgb = (params->to_srgb_primaries * float4(light, 0.0)).rgb;
  // Tone map under the headroom that gamma then bends to the screen's own.
  rgb = tone_mapped(rgb, params->edr_headroom, params->peak_nits / REFERENCE_WHITE_NITS,
                    params->scene_curve, params->shot_curve, params->tone_curve);
  // Colors outside sRGB stay negative, which extended sRGB shows on wide
  // gamut screens.
  return float4(apply_gamma(srgb_encode_extended(rgb), gamma), 1.0);
}

fragment float4 surface_hdr_fragment(
    SurfaceFragmentInput input [[stage_in]],
    texture2d<float> y_texture [[texture(SurfaceInputIndex_YTexture)]],
    texture2d<float> cb_cr_texture [[texture(SurfaceInputIndex_CbCrTexture)]],
    constant HdrSurfaceParams *params [[buffer(SurfaceInputIndex_HdrParams)]],
    constant float &gamma [[buffer(SurfaceInputIndex_Gamma)]],
    constant uint &upscaling [[buffer(SurfaceInputIndex_Upscaling)]]) {
  constexpr sampler texture_sampler(mag_filter::linear, min_filter::linear);
  float2 position = upscaled_in(y_texture, input.texture_position, upscaling);
  float4 ycbcr = float4(
      y_texture.sample(texture_sampler, position).r,
      cb_cr_texture.sample(texture_sampler, position).rg, 1.0);
  float3 signal = saturate((params->ycbcr_to_rgb * ycbcr).rgb);

  // Linear light, relative to SDR white.
  float3 light;
  if (params->transfer == 1) {
    light = pq_to_nits(signal) / REFERENCE_WHITE_NITS;
  } else if (params->transfer == 2) {
    light = hlg_to_nits(signal) / REFERENCE_WHITE_NITS;
  } else {
    light = pow(signal, 2.4);
  }
  return hdr_output(light, params, gamma);
}

// Plays: Dolby Vision profile 5, whose pictures are IPT, not YCbCr, and need
// each frame's reshaping, the prelude's `dovi_light`, by the `DoviParams`
// Plays' crates/hdr packs.
fragment float4 surface_dovi_fragment(
    SurfaceFragmentInput input [[stage_in]],
    texture2d<float> y_texture [[texture(SurfaceInputIndex_YTexture)]],
    texture2d<float> cb_cr_texture [[texture(SurfaceInputIndex_CbCrTexture)]],
    constant HdrSurfaceParams *params [[buffer(SurfaceInputIndex_HdrParams)]],
    constant DoviParams *dovi [[buffer(SurfaceInputIndex_DoviParams)]],
    constant float &gamma [[buffer(SurfaceInputIndex_Gamma)]],
    constant uint &upscaling [[buffer(SurfaceInputIndex_Upscaling)]]) {
  constexpr sampler texture_sampler(mag_filter::linear, min_filter::linear);
  float2 position = upscaled_in(y_texture, input.texture_position, upscaling);
  // Each sample's code over 2^bit depth: the codes are the samples' top bits.
  float3 samples = float3(
      y_texture.sample(texture_sampler, position).r,
      cb_cr_texture.sample(texture_sampler, position).rg) *
      (65535.0 / 65536.0);
  return hdr_output(dovi_light(samples, *dovi) / REFERENCE_WHITE_NITS, params, gamma);
}
