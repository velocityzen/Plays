// Plays: HDR video (see PLAYS.md), by the light and curves of Plays'
// crates/hdr, whose prelude this file is compiled after, and which
// src/media/hdr.rs uses on the CPU for an SDR screen.

// Matches HdrSurfaceParams in metal_renderer.rs.
struct HdrSurfaceParams {
  float4x4 ycbcr_to_rgb;
  float4x4 to_srgb_primaries;
  // 1 for PQ, 2 for HLG.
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
  // ShotFit::params: 1 or 2 by its curve, 0 without one, then its parts.
  float shot_curve[32];
  // Plays' curve fitted under the headroom, which tone maps by neither, as
  // hdr's ToneCurve::params: 1 for Reinhard's, then its knee; 2 for
  // BT.2390's, then its parameters; 3 for ST 2094-10's, then the rest of a
  // shot's.
  float tone_curve[32];
  // The screen's SDR white in nits where the shot's colors are squeezed into
  // the screen's gamut, by the table the fragment's `gamut` texture holds; 0
  // where they aren't.
  float gamut_white;
  // The part of its frames the shot's picture fills, as hdr's
  // ShotFit::picture, which tone detail is held within.
  float picture[4];
};

// sRGB's curve, extended past 1 and mirrored below 0 as extended sRGB is.
float3 srgb_encode_extended(float3 linear) {
  float3 magnitude = abs(linear);
  float3 encoded = select(1.055 * pow(magnitude, 1.0 / 2.4) - 0.055,
                          12.92 * magnitude, magnitude <= 0.0031308);
  return sign(linear) * encoded;
}

// Linear light in the video's primaries, relative to SDR white, fitted under
// the screen's headroom, with gamma, with the shot's tone detail by
// `detail`, as the prelude's `shot_detail` gives it, and its colors
// squeezed into the screen's gamut by `gamut`'s table.
float4 hdr_output(float3 light, constant HdrSurfaceParams *params, float gamma, float2 detail,
                  texture2d<float> gamut) {
  float3 rgb = (params->to_srgb_primaries * float4(light, 0.0)).rgb;
  // Tone map under the headroom that gamma then bends to the screen's own.
  rgb = tone_mapped(rgb, params->edr_headroom, params->peak_nits / REFERENCE_WHITE_NITS,
                    params->scene_curve, params->shot_curve, params->tone_curve, detail);
  rgb = gamut_squeezed(rgb, params->gamut_white, gamut);
  // Colors outside sRGB stay negative, which extended sRGB shows on wide
  // gamut screens.
  return float4(apply_gamma(srgb_encode_extended(rgb), gamma), 1.0);
}

// The light of an HDR surface at `position`, relative to SDR white, in its
// video's primaries.
float3 hdr_surface_light(texture2d<float> y_texture, texture2d<float> cb_cr_texture,
                         float2 position, constant HdrSurfaceParams *params) {
  constexpr sampler texture_sampler(mag_filter::linear, min_filter::linear);
  float4 ycbcr = float4(
      y_texture.sample(texture_sampler, position).r,
      cb_cr_texture.sample(texture_sampler, position).rg, 1.0);
  float3 signal = saturate((params->ycbcr_to_rgb * ycbcr).rgb);
  if (params->transfer == 2) {
    return hlg_to_nits(signal) / REFERENCE_WHITE_NITS;
  }
  return pq_to_nits(signal) / REFERENCE_WHITE_NITS;
}

// Plays: Dolby Vision profile 5's light at `position`, relative to SDR
// white: its pictures are IPT, not YCbCr, and need each frame's reshaping,
// the prelude's `dovi_light`, by the `DoviParams` Plays' crates/hdr packs.
float3 dovi_surface_light(texture2d<float> y_texture, texture2d<float> cb_cr_texture,
                          float2 position, constant DoviParams *dovi) {
  constexpr sampler texture_sampler(mag_filter::linear, min_filter::linear);
  // Each sample's code over 2^bit depth: the codes are the samples' top bits.
  float3 samples = float3(
      y_texture.sample(texture_sampler, position).r,
      cb_cr_texture.sample(texture_sampler, position).rg) *
      (65535.0 / 65536.0);
  return dovi_light(samples, *dovi) / REFERENCE_WHITE_NITS;
}

// An HDR surface at `at`, as `hdr_output` draws it.
float4 hdr_surface_color(texture2d<float> y_texture, texture2d<float> cb_cr_texture,
                         texture2d<float> detail, texture2d<float> gamut, float2 at,
                         constant HdrSurfaceParams *params, float gamma) {
  float3 light = hdr_surface_light(y_texture, cb_cr_texture, at, params);
  return hdr_output(light, params, gamma, shot_detail_at(detail, at), gamut);
}

// The same, of a Dolby Vision profile 5 one.
float4 dovi_surface_color(texture2d<float> y_texture, texture2d<float> cb_cr_texture,
                          texture2d<float> detail, texture2d<float> gamut, float2 at,
                          constant HdrSurfaceParams *params, constant DoviParams *dovi,
                          float gamma) {
  float3 light = dovi_surface_light(y_texture, cb_cr_texture, at, dovi);
  return hdr_output(light, params, gamma, shot_detail_at(detail, at), gamut);
}

fragment float4 surface_hdr_fragment(
    SurfaceFragmentInput input [[stage_in]],
    texture2d<float> y_texture [[texture(SurfaceInputIndex_YTexture)]],
    texture2d<float> cb_cr_texture [[texture(SurfaceInputIndex_CbCrTexture)]],
    texture2d<float> detail [[texture(SurfaceInputIndex_DetailTexture)]],
    texture2d<float> gamut [[texture(SurfaceInputIndex_GamutTexture)]],
    constant HdrSurfaceParams *params [[buffer(SurfaceInputIndex_HdrParams)]],
    constant float &gamma [[buffer(SurfaceInputIndex_Gamma)]],
    constant uint &upscaling [[buffer(SurfaceInputIndex_Upscaling)]],
    constant Content &content [[buffer(SurfaceInputIndex_Content)]]) {
  SphereSample at = content_sample(input.texture_position, content, y_texture, upscaling);
  float4 color =
      hdr_surface_color(y_texture, cb_cr_texture, detail, gamut, at.position, params, gamma);
  if (at.mixed > 0.0) {
    float4 beyond =
        hdr_surface_color(y_texture, cb_cr_texture, detail, gamut, at.beyond, params, gamma);
    color = mix(color, beyond, at.mixed);
  }
  return float4(color.rgb * at.shown, 1.0);
}

fragment float4 surface_dovi_fragment(
    SurfaceFragmentInput input [[stage_in]],
    texture2d<float> y_texture [[texture(SurfaceInputIndex_YTexture)]],
    texture2d<float> cb_cr_texture [[texture(SurfaceInputIndex_CbCrTexture)]],
    texture2d<float> detail [[texture(SurfaceInputIndex_DetailTexture)]],
    texture2d<float> gamut [[texture(SurfaceInputIndex_GamutTexture)]],
    constant HdrSurfaceParams *params [[buffer(SurfaceInputIndex_HdrParams)]],
    constant DoviParams *dovi [[buffer(SurfaceInputIndex_DoviParams)]],
    constant float &gamma [[buffer(SurfaceInputIndex_Gamma)]],
    constant uint &upscaling [[buffer(SurfaceInputIndex_Upscaling)]],
    constant Content &content [[buffer(SurfaceInputIndex_Content)]]) {
  SphereSample at = content_sample(input.texture_position, content, y_texture, upscaling);
  float4 color = dovi_surface_color(y_texture, cb_cr_texture, detail, gamut, at.position, params,
                                    dovi, gamma);
  if (at.mixed > 0.0) {
    float4 beyond = dovi_surface_color(y_texture, cb_cr_texture, detail, gamut, at.beyond, params,
                                       dovi, gamma);
    color = mix(color, beyond, at.mixed);
  }
  return float4(color.rgb * at.shown, 1.0);
}

// The part of its frames a surface's picture fills.
float4 surface_picture(constant HdrSurfaceParams *params) {
  return float4(params->picture[0], params->picture[1], params->picture[2], params->picture[3]);
}

// Plays: the differences tone detail blurs (the prelude's
// `shot_detail_difference`) of an HDR surface, at each texel of its luma,
// into `differences`, of its size, which `shot_detail_blur` then blurs,
// held within its picture (`shot_detail_held`).
kernel void surface_hdr_differences(
    texture2d<float> y_texture [[texture(0)]],
    texture2d<float> cb_cr_texture [[texture(1)]],
    texture2d<float, access::write> differences [[texture(2)]],
    constant HdrSurfaceParams *params [[buffer(0)]],
    uint2 at [[thread_position_in_grid]]) {
  float2 size = float2(differences.get_width(), differences.get_height());
  if (at.x >= size.x || at.y >= size.y) {
    return;
  }
  float2 position = shot_detail_held((float2(at) + 0.5) / size, surface_picture(params), size);
  float3 light = hdr_surface_light(y_texture, cb_cr_texture, position, params);
  float3 rgb = (params->to_srgb_primaries * float4(light, 0.0)).rgb;
  differences.write(float4(shot_detail_difference(rgb, params->shot_curve)), at);
}

// The same for Dolby Vision profile 5's.
kernel void surface_dovi_differences(
    texture2d<float> y_texture [[texture(0)]],
    texture2d<float> cb_cr_texture [[texture(1)]],
    texture2d<float, access::write> differences [[texture(2)]],
    constant HdrSurfaceParams *params [[buffer(0)]],
    constant DoviParams *dovi [[buffer(1)]],
    uint2 at [[thread_position_in_grid]]) {
  float2 size = float2(differences.get_width(), differences.get_height());
  if (at.x >= size.x || at.y >= size.y) {
    return;
  }
  float2 position = shot_detail_held((float2(at) + 0.5) / size, surface_picture(params), size);
  float3 light = dovi_surface_light(y_texture, cb_cr_texture, position, dovi);
  float3 rgb = (params->to_srgb_primaries * float4(light, 0.0)).rgb;
  differences.write(float4(shot_detail_difference(rgb, params->shot_curve)), at);
}
