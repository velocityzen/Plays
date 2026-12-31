// Plays: how a direction of `Content`'s sphere is found in its picture (see
// `SphereView`), the same as `shaders/sphere.wgsl`'s and as Plays'
// `sphere::sampled` on the CPU.

// Where a direction is on the face of a cube that it goes through, from -1
// to 1 across and down it, and which face that is: its column and row.
struct CubePoint {
  float2 on_face;
  float2 cell;
};

CubePoint cube_point(float3 toward) {
  float3 size = abs(toward);
  if (size.z >= size.x && size.z >= size.y) {
    // In front, or behind, where right is the other way.
    return CubePoint{float2(toward.x * sign(toward.z), toward.y) / size.z,
                     float2(toward.z >= 0.0 ? 1.0 : 2.0, 1.0)};
  }
  if (size.x >= size.y) {
    return CubePoint{float2(-toward.z * sign(toward.x), toward.y) / size.x,
                     float2(toward.x >= 0.0 ? 0.0 : 1.0, 0.0)};
  }
  // Up has its top to the front, and down to the back.
  return CubePoint{float2(-toward.x, toward.z * sign(toward.y)) / size.y,
                   toward.y >= 0.0 ? float2(0.0, 1.0) : float2(2.0, 0.0)};
}

SphereSample sphere_sample(float2 unit, constant SphereView &view, float2 texels) {
  float2 off = unit * 2.0 - 1.0;
  float3 toward = float3(view.forward[0], view.forward[1], view.forward[2]) +
                  off.x * float3(view.across[0], view.across[1], view.across[2]) +
                  off.y * float3(view.down[0], view.down[1], view.down[2]);
  // Never nearer than a texel to an edge, so what's past it, another eye's
  // picture or another face, doesn't mix in, nor in chroma of half the size.
  float2 margin = min(1.0 / texels, 0.25);
  float2 at = float2(0.5);
  float2 beyond = float2(0.5);
  float mixed = 0.0;
  float outside = -1.0;
  if (view.mapping == SphereMapping_CubeMap) {
    CubePoint point = cube_point(toward);
    float2 inner = float2(view.covers[0], view.covers[1]);
    float2 held = min(margin * float2(3.0, 2.0), 0.25);
    float2 within = clamp(0.5 + 0.5 * point.on_face * inner, held, 1.0 - held);
    at = (point.cell + within) / float2(3.0, 2.0);
    beyond = at;
  } else if (view.mapping == SphereMapping_Fisheye) {
    float aside = length(toward.xy);
    float reach = atan2(aside, toward.z) / view.covers[0];
    float2 radius = float2(view.covers[1], view.covers[2]);
    at = 0.5 + radius * reach * toward.xy / max(aside, 1e-9);
    at = clamp(at, margin, 1.0 - margin);
    beyond = at;
    outside = reach - 1.0;
  } else {
    float level = length(toward.xz);
    // Straight up or down, any longitude will do.
    float longitude = level > 1e-6 ? atan2(toward.x, toward.z) : 0.0;
    float2 whole = float2(longitude * (0.5 / M_PI_F), atan2(toward.y, level) / M_PI_F) + 0.5;
    float2 start = float2(view.covers[0], view.covers[1]);
    float2 size = float2(view.covers[2], view.covers[3]);
    at = (whole - start) / size;
    float2 past = max(-at, at - 1.0);
    if (size.x >= 1.0) {
      // All the way round: at the back, both of its edges are mixed.
      float edge = min(at.x, 1.0 - at.x);
      mixed = 0.5 * saturate(1.0 - edge / margin.x);
      past.x = -1.0;
    }
    if (size.y >= 1.0) {
      past.y = -1.0;
    }
    outside = max(past.x, past.y);
    beyond = float2(at.x < 0.5 ? 1.0 : 0.0, at.y);
    at = clamp(at, margin, 1.0 - margin);
    beyond = clamp(beyond, margin, 1.0 - margin);
  }
  // A screen pixel at the edge of what's covered is covered in part.
  float shown = saturate(0.5 - outside / max(fwidth(outside), 1e-6));
  return SphereSample{at, beyond, mixed, shown};
}

// Where a fragment at `unit` of `content`, a view into a sphere, samples its
// picture, `size` texels big.
SphereSample sphere_content(float2 unit, constant Content &content, float2 size) {
  float2 across = float2(content.part.across[0], content.part.across[1]);
  float2 down = float2(content.part.down[0], content.part.down[1]);
  float2 texels = float2(length(across * size), length(down * size));
  SphereSample sample = sphere_sample(unit, content.sphere, texels);
  sample.position = content_position(sample.position, content.part);
  sample.beyond = content_position(sample.beyond, content.part);
  return sample;
}

// Where a fragment at `position` samples `texture`: there, or, for a view
// into a sphere, where that finds it.
SphereSample content_sample(float2 position, constant Content &content,
                            texture2d<float> texture, uint upscaling) {
  SphereSample sample = SphereSample{position, position, 0.0, 1.0};
  if (content.sphere.mapping != SphereMapping_Flat) {
    float2 size = float2(texture.get_width(), texture.get_height());
    sample = sphere_content(position, content, size);
  }
  sample.position = upscaled_in(texture, sample.position, upscaling);
  return sample;
}

// What an image that covers a sphere shows at `tile_position`, where it would
// sample its atlas drawn as it is: `content`'s view, over black.
float4 sphere_sprite(PolychromeSprite sprite, float2 tile_position,
                     constant Content &content, texture2d<float> atlas_texture) {
  constexpr sampler linear(mag_filter::linear, min_filter::linear);
  float2 atlas = float2(atlas_texture.get_width(), atlas_texture.get_height());
  float2 origin = float2(sprite.tile.bounds.origin.x, sprite.tile.bounds.origin.y);
  float2 size = float2(sprite.tile.bounds.size.width, sprite.tile.bounds.size.height);
  float2 unit = (tile_position * atlas - origin) / size;
  SphereSample at = sphere_content(unit, content, size);
  float2 position = upscaled_in(atlas_texture, (origin + at.position * size) / atlas,
                                sprite.upscaling);
  float4 color = mix(atlas_texture.sample(linear, position),
                     atlas_texture.sample(linear, (origin + at.beyond * size) / atlas), at.mixed);
  return mix(float4(0.0, 0.0, 0.0, 1.0), color, at.shown);
}
