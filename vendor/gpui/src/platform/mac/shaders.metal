#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

float4 hsla_to_rgba(Hsla hsla);
float3 srgb_to_linear(float3 color);
float3 linear_to_srgb(float3 color);
float4 srgb_to_oklab(float4 color);
float4 oklab_to_srgb(float4 color);
float4 to_device_position(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          constant Size_DevicePixels *viewport_size);
float4 to_device_position_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          TransformationMatrix transformation,
                          constant Size_DevicePixels *input_viewport_size);

float2 to_tile_position(float2 unit_vertex, AtlasTile tile,
                        constant Size_DevicePixels *atlas_size);
float4 distance_from_clip_rect(float2 unit_vertex, Bounds_ScaledPixels bounds,
                               Bounds_ScaledPixels clip_bounds);
float4 distance_from_clip_rect_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                               Bounds_ScaledPixels clip_bounds, TransformationMatrix transformation);
float clip_shape_alpha(float2 position, uint shape,
                       constant ClipShape *clip_shapes,
                       constant ClipEdge *clip_edges,
                       constant uint *clip_bands);
float clip_edge_right_of(ClipEdge edge, float right, float y);
float4 premultiplied(float4 color);
struct Projected {
  float4 position;
  float4 clip_distance;
};
Projected project(float2 position, uint projection,
                  constant ProjectionMatrix *projections,
                  Bounds_ScaledPixels clip_bounds,
                  constant Size_DevicePixels *viewport_size);
float clip_filled(float left);
float corner_dash_velocity(float dv1, float dv2);
float dash_alpha(float t, float period, float length, float dash_velocity,
                 float antialias_threshold);
float quarter_ellipse_sdf(float2 point, float2 radii);
float pick_corner_radius(float2 center_to_point, Corners_ScaledPixels corner_radii);
float quad_sdf(float2 point, Bounds_ScaledPixels bounds,
               Corners_ScaledPixels corner_radii);
float quad_sdf_impl(float2 center_to_point, float corner_radius);
float quad_sdf_smoothed(float2 point, Bounds_ScaledPixels bounds,
                        Corners_ScaledPixels corner_radii, float smoothing);
float2 squircle_corner(float corner_radius, float2 half_size, float smoothing);
float squircle_corner_sdf(float2 corner_center_to_point, float2 radii, float exponent);
float squircle_sdf(float2 corner_center_to_point, float extent, float exponent);
float gaussian(float x, float sigma);
float2 erf(float2 x);
float blur_along_x(float x, float y, float sigma, float corner,
                   float2 half_size);
float4 over(float4 below, float4 above);
float radians(float degrees);
float4 fill_color(Background background, float2 position, Bounds_ScaledPixels bounds,
  float4 solid_color, float4 color0, float4 color1);

struct GradientColor {
  float4 solid;
  float4 color0;
  float4 color1;
};
GradientColor prepare_fill_color(uint tag, uint color_space, Hsla solid, Hsla color0, Hsla color1);

struct QuadVertexOutput {
  uint quad_id [[flat]];
  float4 position [[position]];
  float4 border_color [[flat]];
  float4 background_solid [[flat]];
  float4 background_color0 [[flat]];
  float4 background_color1 [[flat]];
  float clip_distance [[clip_distance]][4];
};

struct QuadFragmentInput {
  uint quad_id [[flat]];
  float4 position [[position]];
  float4 border_color [[flat]];
  float4 background_solid [[flat]];
  float4 background_color0 [[flat]];
  float4 background_color1 [[flat]];
};

vertex QuadVertexOutput quad_vertex(uint unit_vertex_id [[vertex_id]],
                                    uint quad_id [[instance_id]],
                                    constant float2 *unit_vertices
                                    [[buffer(QuadInputIndex_Vertices)]],
                                    constant Quad *quads
                                    [[buffer(QuadInputIndex_Quads)]],
                                    constant Size_DevicePixels *viewport_size
                                    [[buffer(QuadInputIndex_ViewportSize)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  Quad quad = quads[quad_id];
  float4 device_position =
      to_device_position(unit_vertex, quad.bounds, viewport_size);
  float4 clip_distance = distance_from_clip_rect(unit_vertex, quad.bounds,
                                                 quad.content_mask.bounds);
  float4 border_color = hsla_to_rgba(quad.border_color);

  GradientColor gradient = prepare_fill_color(
    quad.background.tag,
    quad.background.color_space,
    quad.background.solid,
    quad.background.colors[0].color,
    quad.background.colors[1].color
  );

  return QuadVertexOutput{
      quad_id,
      device_position,
      border_color,
      gradient.solid,
      gradient.color0,
      gradient.color1,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w}};
}

// Plays: what a quad draws, unmultiplied.
float4 quad_color(QuadFragmentInput input, constant Quad *quads,
                  constant ClipShape *clip_shapes,
                  constant ClipEdge *clip_edges,
                  constant uint *clip_bands) {
  Quad quad = quads[input.quad_id];
  // Plays: how much of it its clip shape lets show.
  float shown = clip_shape_alpha(input.position.xy, quad.clip_shape,
                                 clip_shapes, clip_edges, clip_bands);
  float4 background_color = fill_color(quad.background, input.position.xy, quad.bounds,
    input.background_solid, input.background_color0, input.background_color1);

  bool unrounded = quad.corner_radii.top_left == 0.0 &&
    quad.corner_radii.bottom_left == 0.0 &&
    quad.corner_radii.top_right == 0.0 &&
    quad.corner_radii.bottom_right == 0.0;

  // Fast path when the quad is not rounded and doesn't have any border
  if (quad.border_widths.top == 0.0 &&
      quad.border_widths.left == 0.0 &&
      quad.border_widths.right == 0.0 &&
      quad.border_widths.bottom == 0.0 &&
      unrounded) {
    return background_color * float4(1.0, 1.0, 1.0, shown);
  }

  float2 size = float2(quad.bounds.size.width, quad.bounds.size.height);
  float2 half_size = size / 2.0;
  float2 point = input.position.xy - float2(quad.bounds.origin.x, quad.bounds.origin.y);
  float2 center_to_point = point - half_size;

  // Signed distance field threshold for inclusion of pixels. 0.5 is the
  // minimum distance between the center of the pixel and the edge.
  const float antialias_threshold = 0.5;

  // Radius of the nearest corner. Plays: for a superellipse corner, how far
  // along the sides it curves, and its exponent (2 for a circular arc).
  float2 corner = squircle_corner(
    pick_corner_radius(center_to_point, quad.corner_radii), half_size,
    quad.corner_smoothing);
  float corner_radius = corner.x;
  float corner_exponent = corner.y;

  // Width of the nearest borders
  float2 border = float2(
    center_to_point.x < 0.0 ? quad.border_widths.left : quad.border_widths.right,
    center_to_point.y < 0.0 ? quad.border_widths.top : quad.border_widths.bottom
  );

  // 0-width borders are reduced so that `inner_sdf >= antialias_threshold`.
  // The purpose of this is to not draw antialiasing pixels in this case.
  float2 reduced_border = float2(
    border.x == 0.0 ? -antialias_threshold : border.x,
    border.y == 0.0 ? -antialias_threshold : border.y);

  // Vector from the corner of the quad bounds to the point, after mirroring
  // the point into the bottom right quadrant. Both components are <= 0.
  float2 corner_to_point = fabs(center_to_point) - half_size;

  // Vector from the point to the center of the rounded corner's circle, also
  // mirrored into bottom right quadrant.
  float2 corner_center_to_point = corner_to_point + corner_radius;

  // Whether the nearest point on the border is rounded
  bool is_near_rounded_corner =
    corner_center_to_point.x >= 0.0 &&
    corner_center_to_point.y >= 0.0;

  // Vector from straight border inner corner to point.
  //
  // 0-width borders are turned into width -1 so that inner_sdf is > 1.0 near
  // the border. Without this, antialiasing pixels would be drawn.
  float2 straight_border_inner_corner_to_point = corner_to_point + reduced_border;

  // Whether the point is beyond the inner edge of the straight border
  bool is_beyond_inner_straight_border =
    straight_border_inner_corner_to_point.x > 0.0 ||
    straight_border_inner_corner_to_point.y > 0.0;


  // Whether the point is far enough inside the quad, such that the pixels are
  // not affected by the straight border.
  bool is_within_inner_straight_border =
    straight_border_inner_corner_to_point.x < -antialias_threshold &&
    straight_border_inner_corner_to_point.y < -antialias_threshold;

  // Fast path for points that must be part of the background
  if (is_within_inner_straight_border && !is_near_rounded_corner) {
    return background_color * float4(1.0, 1.0, 1.0, shown);
  }

  // Signed distance of the point to the outside edge of the quad's border
  float outer_sdf = corner_exponent == 2.0
    ? quad_sdf_impl(corner_center_to_point, corner_radius)
    : squircle_sdf(corner_center_to_point, corner_radius, corner_exponent);

  // Approximate signed distance of the point to the inside edge of the quad's
  // border. It is negative outside this edge (within the border), and
  // positive inside.
  //
  // This is not always an accurate signed distance:
  // * The rounded portions with varying border width use an approximation of
  //   nearest-point-on-ellipse.
  // * When it is quickly known to be outside the edge, -1.0 is used.
  float inner_sdf = 0.0;
  if (corner_center_to_point.x <= 0.0 || corner_center_to_point.y <= 0.0) {
    // Fast paths for straight borders
    inner_sdf = -max(straight_border_inner_corner_to_point.x,
                     straight_border_inner_corner_to_point.y);
  } else if (is_beyond_inner_straight_border) {
    // Fast path for points that must be outside the inner edge
    inner_sdf = -1.0;
  } else if (reduced_border.x == reduced_border.y) {
    // Fast path for circular inner edge.
    inner_sdf = -(outer_sdf + reduced_border.x);
  } else {
    float2 ellipse_radii = max(float2(0.0), float2(corner_radius) - reduced_border);
    inner_sdf = corner_exponent == 2.0
      ? quarter_ellipse_sdf(corner_center_to_point, ellipse_radii)
      : -squircle_corner_sdf(corner_center_to_point, ellipse_radii, corner_exponent);
  }

  // Negative when inside the border
  float border_sdf = max(inner_sdf, outer_sdf);

  float4 color = background_color;
  if (border_sdf < antialias_threshold) {
    float4 border_color = input.border_color;

    // Dashed border logic when border_style == 1
    if (quad.border_style == 1) {
      // Position along the perimeter in "dash space", where each dash
      // period has length 1
      float t = 0.0;

      // Total number of dash periods, so that the dash spacing can be
      // adjusted to evenly divide it
      float max_t = 0.0;

      // Border width is proportional to dash size. This is the behavior
      // used by browsers, but also avoids dashes from different segments
      // overlapping when dash size is smaller than the border width.
      //
      // Dash pattern: (2 * border width) dash, (1 * border width) gap
      const float dash_length_per_width = 2.0;
      const float dash_gap_per_width = 1.0;
      const float dash_period_per_width = dash_length_per_width + dash_gap_per_width;

      // Since the dash size is determined by border width, the density of
      // dashes varies. Multiplying a pixel distance by this returns a
      // position in dash space - it has units (dash period / pixels). So
      // a dash velocity of (1 / 10) is 1 dash every 10 pixels.
      float dash_velocity = 0.0;

      // Dividing this by the border width gives the dash velocity
      const float dv_numerator = 1.0 / dash_period_per_width;

      if (unrounded) {
        // When corners aren't rounded, the dashes are separately laid
        // out on each straight line, rather than around the whole
        // perimeter. This way each line starts and ends with a dash.
        bool is_horizontal = corner_center_to_point.x < corner_center_to_point.y;

        // Choosing the right border width for dashed borders.
        // TODO: A better solution exists taking a look at the whole file.
        // this does not fix single dashed borders at the corners
        float2 dashed_border = float2(
        fmax(quad.border_widths.bottom, quad.border_widths.top),
        fmax(quad.border_widths.right, quad.border_widths.left));

        float border_width = is_horizontal ? dashed_border.x : dashed_border.y;
        dash_velocity = dv_numerator / border_width;
        t = is_horizontal ? point.x : point.y;
        t *= dash_velocity;
        max_t = is_horizontal ? size.x : size.y;
        max_t *= dash_velocity;
      } else {
        // When corners are rounded, the dashes are laid out clockwise
        // around the whole perimeter.

        float r_tr = quad.corner_radii.top_right;
        float r_br = quad.corner_radii.bottom_right;
        float r_bl = quad.corner_radii.bottom_left;
        float r_tl = quad.corner_radii.top_left;

        float w_t = quad.border_widths.top;
        float w_r = quad.border_widths.right;
        float w_b = quad.border_widths.bottom;
        float w_l = quad.border_widths.left;

        // Straight side dash velocities
        float dv_t = w_t <= 0.0 ? 0.0 : dv_numerator / w_t;
        float dv_r = w_r <= 0.0 ? 0.0 : dv_numerator / w_r;
        float dv_b = w_b <= 0.0 ? 0.0 : dv_numerator / w_b;
        float dv_l = w_l <= 0.0 ? 0.0 : dv_numerator / w_l;

        // Straight side lengths in dash space
        float s_t = (size.x - r_tl - r_tr) * dv_t;
        float s_r = (size.y - r_tr - r_br) * dv_r;
        float s_b = (size.x - r_br - r_bl) * dv_b;
        float s_l = (size.y - r_bl - r_tl) * dv_l;

        float corner_dash_velocity_tr = corner_dash_velocity(dv_t, dv_r);
        float corner_dash_velocity_br = corner_dash_velocity(dv_b, dv_r);
        float corner_dash_velocity_bl = corner_dash_velocity(dv_b, dv_l);
        float corner_dash_velocity_tl = corner_dash_velocity(dv_t, dv_l);

        // Corner lengths in dash space
        float c_tr = r_tr * (M_PI_F / 2.0) * corner_dash_velocity_tr;
        float c_br = r_br * (M_PI_F / 2.0) * corner_dash_velocity_br;
        float c_bl = r_bl * (M_PI_F / 2.0) * corner_dash_velocity_bl;
        float c_tl = r_tl * (M_PI_F / 2.0) * corner_dash_velocity_tl;

        // Cumulative dash space upto each segment
        float upto_tr = s_t;
        float upto_r = upto_tr + c_tr;
        float upto_br = upto_r + s_r;
        float upto_b = upto_br + c_br;
        float upto_bl = upto_b + s_b;
        float upto_l = upto_bl + c_bl;
        float upto_tl = upto_l + s_l;
        max_t = upto_tl + c_tl;

        if (is_near_rounded_corner) {
          float radians = atan2(corner_center_to_point.y, corner_center_to_point.x);
          float corner_t = radians * corner_radius;

          if (center_to_point.x >= 0.0) {
            if (center_to_point.y < 0.0) {
              dash_velocity = corner_dash_velocity_tr;
              // Subtracted because radians is pi/2 to 0 when
              // going clockwise around the top right corner,
              // since the y axis has been flipped
              t = upto_r - corner_t * dash_velocity;
            } else {
              dash_velocity = corner_dash_velocity_br;
              // Added because radians is 0 to pi/2 when going
              // clockwise around the bottom-right corner
              t = upto_br + corner_t * dash_velocity;
            }
          } else {
            if (center_to_point.y >= 0.0) {
              dash_velocity = corner_dash_velocity_bl;
              // Subtracted because radians is pi/1 to 0 when
              // going clockwise around the bottom-left corner,
              // since the x axis has been flipped
              t = upto_l - corner_t * dash_velocity;
            } else {
              dash_velocity = corner_dash_velocity_tl;
              // Added because radians is 0 to pi/2 when going
              // clockwise around the top-left corner, since both
              // axis were flipped
              t = upto_tl + corner_t * dash_velocity;
            }
          }
        } else {
          // Straight borders
          bool is_horizontal = corner_center_to_point.x < corner_center_to_point.y;
          if (is_horizontal) {
            if (center_to_point.y < 0.0) {
              dash_velocity = dv_t;
              t = (point.x - r_tl) * dash_velocity;
            } else {
              dash_velocity = dv_b;
              t = upto_bl - (point.x - r_bl) * dash_velocity;
            }
          } else {
            if (center_to_point.x < 0.0) {
              dash_velocity = dv_l;
              t = upto_tl - (point.y - r_tl) * dash_velocity;
            } else {
              dash_velocity = dv_r;
              t = upto_r + (point.y - r_tr) * dash_velocity;
            }
          }
        }
      }

      float dash_length = dash_length_per_width / dash_period_per_width;
      float desired_dash_gap = dash_gap_per_width / dash_period_per_width;

      // Straight borders should start and end with a dash, so max_t is
      // reduced to cause this.
      max_t -= unrounded ? dash_length : 0.0;
      if (max_t >= 1.0) {
        // Adjust dash gap to evenly divide max_t
        float dash_count = floor(max_t);
        float dash_period = max_t / dash_count;
        border_color.a *= dash_alpha(t, dash_period, dash_length, dash_velocity,
                                     antialias_threshold);
      } else if (unrounded) {
        // When there isn't enough space for the full gap between the
        // two start / end dashes of a straight border, reduce gap to
        // make them fit.
        float dash_gap = max_t - dash_length;
        if (dash_gap > 0.0) {
          float dash_period = dash_length + dash_gap;
          border_color.a *= dash_alpha(t, dash_period, dash_length, dash_velocity,
                                       antialias_threshold);
        }
      }
    }

    // Blend the border on top of the background and then linearly interpolate
    // between the two as we slide inside the background.
    float4 blended_border = over(background_color, border_color);
    color = mix(background_color, blended_border,
                saturate(antialias_threshold - inner_sdf));
  }

  return color * float4(1.0, 1.0, 1.0,
                        shown * saturate(antialias_threshold - outer_sdf));
}

fragment float4 quad_fragment(QuadFragmentInput input [[stage_in]],
                              constant Quad *quads
                              [[buffer(QuadInputIndex_Quads)]],
                              constant ClipShape *clip_shapes
                              [[buffer(QuadInputIndex_ClipShapes)]],
                              constant ClipEdge *clip_edges
                              [[buffer(QuadInputIndex_ClipEdges)]],
                              constant uint *clip_bands
                              [[buffer(QuadInputIndex_ClipBands)]]) {
  return quad_color(input, quads, clip_shapes, clip_edges, clip_bands);
}

// Plays: as one shape (see `BlurLayer` in scene.rs), premultiplied, as
// what it's drawn over keeps the most of it and that.
fragment float4 quad_most_fragment(QuadFragmentInput input [[stage_in]],
                              constant Quad *quads
                              [[buffer(QuadInputIndex_Quads)]],
                              constant ClipShape *clip_shapes
                              [[buffer(QuadInputIndex_ClipShapes)]],
                              constant ClipEdge *clip_edges
                              [[buffer(QuadInputIndex_ClipEdges)]],
                              constant uint *clip_bands
                              [[buffer(QuadInputIndex_ClipBands)]]) {
  return premultiplied(quad_color(input, quads, clip_shapes, clip_edges, clip_bands));
}

// Returns the dash velocity of a corner given the dash velocity of the two
// sides, by returning the slower velocity (larger dashes).
//
// Since 0 is used for dash velocity when the border width is 0 (instead of
// +inf), this returns the other dash velocity in that case.
//
// An alternative to this might be to appropriately interpolate the dash
// velocity around the corner, but that seems overcomplicated.
float corner_dash_velocity(float dv1, float dv2) {
  if (dv1 == 0.0) {
    return dv2;
  } else if (dv2 == 0.0) {
    return dv1;
  } else {
    return min(dv1, dv2);
  }
}

// Returns alpha used to render antialiased dashes.
// `t` is within the dash when `fmod(t, period) < length`.
float dash_alpha(
    float t, float period, float length, float dash_velocity,
    float antialias_threshold) {
  float half_period = period / 2.0;
  float half_length = length / 2.0;
  // Value in [-half_period, half_period]
  // The dash is in [-half_length, half_length]
  float centered = fmod(t + half_period - half_length, period) - half_period;
  // Signed distance for the dash, negative values are inside the dash
  float signed_distance = abs(centered) - half_length;
  // Antialiased alpha based on the signed distance
  return saturate(antialias_threshold - signed_distance / dash_velocity);
}

// This approximates distance to the nearest point to a quarter ellipse in a way
// that is sufficient for anti-aliasing when the ellipse is not very eccentric.
// The components of `point` are expected to be positive.
//
// Negative on the outside and positive on the inside.
float quarter_ellipse_sdf(float2 point, float2 radii) {
  // Scale the space to treat the ellipse like a unit circle
  float2 circle_vec = point / radii;
  float unit_circle_sdf = length(circle_vec) - 1.0;
  // Approximate up-scaling of the length by using the average of the radii.
  //
  // TODO: A better solution would be to use the gradient of the implicit
  // function for an ellipse to approximate a scaling factor.
  return unit_circle_sdf * (radii.x + radii.y) * -0.5;
}

struct ShadowVertexOutput {
  float4 position [[position]];
  float4 color [[flat]];
  uint shadow_id [[flat]];
  float clip_distance [[clip_distance]][4];
};

struct ShadowFragmentInput {
  float4 position [[position]];
  float4 color [[flat]];
  uint shadow_id [[flat]];
};

vertex ShadowVertexOutput shadow_vertex(
    uint unit_vertex_id [[vertex_id]], uint shadow_id [[instance_id]],
    constant float2 *unit_vertices [[buffer(ShadowInputIndex_Vertices)]],
    constant Shadow *shadows [[buffer(ShadowInputIndex_Shadows)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(ShadowInputIndex_ViewportSize)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  Shadow shadow = shadows[shadow_id];

  float margin = 3. * shadow.blur_radius;
  // Set the bounds of the shadow and adjust its size based on the shadow's
  // spread radius to achieve the spreading effect
  Bounds_ScaledPixels bounds = shadow.bounds;
  bounds.origin.x -= margin;
  bounds.origin.y -= margin;
  bounds.size.width += 2. * margin;
  bounds.size.height += 2. * margin;

  float4 device_position =
      to_device_position(unit_vertex, bounds, viewport_size);
  float4 clip_distance =
      distance_from_clip_rect(unit_vertex, bounds, shadow.content_mask.bounds);
  float4 color = hsla_to_rgba(shadow.color);

  return ShadowVertexOutput{
      device_position,
      color,
      shadow_id,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w}};
}

fragment float4 shadow_fragment(ShadowFragmentInput input [[stage_in]],
                                constant Shadow *shadows
                                [[buffer(ShadowInputIndex_Shadows)]]) {
  Shadow shadow = shadows[input.shadow_id];

  float2 origin = float2(shadow.bounds.origin.x, shadow.bounds.origin.y);
  float2 size = float2(shadow.bounds.size.width, shadow.bounds.size.height);
  float2 half_size = size / 2.;
  float2 center = origin + half_size;
  float2 point = input.position.xy - center;
  float corner_radius;
  if (point.x < 0.) {
    if (point.y < 0.) {
      corner_radius = shadow.corner_radii.top_left;
    } else {
      corner_radius = shadow.corner_radii.bottom_left;
    }
  } else {
    if (point.y < 0.) {
      corner_radius = shadow.corner_radii.top_right;
    } else {
      corner_radius = shadow.corner_radii.bottom_right;
    }
  }

  float alpha;
  if (shadow.blur_radius == 0.) {
    float distance = quad_sdf(input.position.xy, shadow.bounds, shadow.corner_radii);
    alpha = saturate(0.5 - distance);
  } else {
    // The signal is only non-zero in a limited range, so don't waste samples
    float low = point.y - half_size.y;
    float high = point.y + half_size.y;
    float start = clamp(-3. * shadow.blur_radius, low, high);
    float end = clamp(3. * shadow.blur_radius, low, high);

    // Accumulate samples (we can get away with surprisingly few samples)
    float step = (end - start) / 4.;
    float y = start + step * 0.5;
    alpha = 0.;
    for (int i = 0; i < 4; i++) {
      alpha += blur_along_x(point.x, point.y - y, shadow.blur_radius,
                            corner_radius, half_size) *
               gaussian(y, shadow.blur_radius) * step;
      y += step;
    }
  }

  return input.color * float4(1., 1., 1., alpha);
}

// Plays: visualizers, each a quad drawn by a shader of its own, which its
// `kind` names (see `Visualizer`).

struct VisualizerVertexOutput {
  float4 position [[position]];
  float4 color [[flat]];
  uint visualizer_id [[flat]];
  float clip_distance [[clip_distance]][4];
};

struct VisualizerFragmentInput {
  float4 position [[position]];
  float4 color [[flat]];
  uint visualizer_id [[flat]];
};

vertex VisualizerVertexOutput visualizer_vertex(
    uint unit_vertex_id [[vertex_id]], uint visualizer_id [[instance_id]],
    constant float2 *unit_vertices [[buffer(VisualizerInputIndex_Vertices)]],
    constant Visualizer *visualizers
    [[buffer(VisualizerInputIndex_Visualizers)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(VisualizerInputIndex_ViewportSize)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  Visualizer visualizer = visualizers[visualizer_id];
  float4 device_position =
      to_device_position(unit_vertex, visualizer.bounds, viewport_size);
  float4 clip_distance = distance_from_clip_rect(
      unit_vertex, visualizer.bounds, visualizer.content_mask.bounds);
  return VisualizerVertexOutput{
      device_position,
      hsla_to_rgba(visualizer.color),
      visualizer_id,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w}};
}

// How much of the pixel `distance` from the middle a ring of `radius`
// covers: `width` wide, its edges blurred over `blur` either side.
float ring(float distance, float radius, float width, float blur) {
  float x = distance - radius;
  return smoothstep(-blur, blur, x + width / 2.) -
         smoothstep(-blur, blur, x - width / 2.);
}

// A speaker seen from the front, in the middle of `bounds`, as wide as
// fits: two thin rings, blurred over a point (`scale` device pixels),
// which move out with `level`, from 0 to 1 (as `VisualizerShader::encode`
// clamps it): its basket's rim, a point wide, and inside it its cone's
// edge, two points wide, which moves twice as far. How much of the pixel
// at `position` it covers.
float speaker(float2 position, Bounds_ScaledPixels bounds, float level,
              float scale) {
  float2 size = float2(bounds.size.width, bounds.size.height);
  float2 center = float2(bounds.origin.x, bounds.origin.y) + size / 2.;
  float radius = max(0.46 * min(size.x, size.y), 1.);
  float distance = length(position - center);
  float blur = max(scale, 0.5);
  float rim = ring(distance, (0.96 + 0.04 * level) * radius, scale, blur);
  float cone =
      ring(distance, (0.84 + 0.08 * level) * radius, 2. * scale, blur);
  return max(rim, cone);
}

fragment float4 visualizer_fragment(
    VisualizerFragmentInput input [[stage_in]],
    constant Visualizer *visualizers
    [[buffer(VisualizerInputIndex_Visualizers)]]) {
  Visualizer visualizer = visualizers[input.visualizer_id];
  float coverage;
  switch (visualizer.kind) {
  case VisualizerKind_Speaker:
  default:
    coverage = speaker(input.position.xy, visualizer.bounds,
                       visualizer.params[0], visualizer.params[1]);
    break;
  }
  return float4(input.color.rgb, input.color.a * coverage);
}

struct UnderlineVertexOutput {
  float4 position [[position]];
  float4 color [[flat]];
  uint underline_id [[flat]];
  float clip_distance [[clip_distance]][4];
};

struct UnderlineFragmentInput {
  float4 position [[position]];
  float4 color [[flat]];
  uint underline_id [[flat]];
};

vertex UnderlineVertexOutput underline_vertex(
    uint unit_vertex_id [[vertex_id]], uint underline_id [[instance_id]],
    constant float2 *unit_vertices [[buffer(UnderlineInputIndex_Vertices)]],
    constant Underline *underlines [[buffer(UnderlineInputIndex_Underlines)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(ShadowInputIndex_ViewportSize)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  Underline underline = underlines[underline_id];
  float4 device_position =
      to_device_position(unit_vertex, underline.bounds, viewport_size);
  float4 clip_distance = distance_from_clip_rect(unit_vertex, underline.bounds,
                                                 underline.content_mask.bounds);
  float4 color = hsla_to_rgba(underline.color);
  return UnderlineVertexOutput{
      device_position,
      color,
      underline_id,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w}};
}

fragment float4 underline_fragment(UnderlineFragmentInput input [[stage_in]],
                                   constant Underline *underlines
                                   [[buffer(UnderlineInputIndex_Underlines)]]) {
  const float WAVE_FREQUENCY = 2.0;
  const float WAVE_HEIGHT_RATIO = 0.8;

  Underline underline = underlines[input.underline_id];
  if (underline.wavy) {
    float half_thickness = underline.thickness * 0.5;
    float2 origin =
        float2(underline.bounds.origin.x, underline.bounds.origin.y);

    float2 st = ((input.position.xy - origin) / underline.bounds.size.height) -
                float2(0., 0.5);
    float frequency = (M_PI_F * WAVE_FREQUENCY * underline.thickness) / underline.bounds.size.height;
    float amplitude = (underline.thickness * WAVE_HEIGHT_RATIO) / underline.bounds.size.height;

    float sine = sin(st.x * frequency) * amplitude;
    float dSine = cos(st.x * frequency) * amplitude * frequency;
    float distance = (st.y - sine) / sqrt(1. + dSine * dSine);
    float distance_in_pixels = distance * underline.bounds.size.height;
    float distance_from_top_border = distance_in_pixels - half_thickness;
    float distance_from_bottom_border = distance_in_pixels + half_thickness;
    float alpha = saturate(
        0.5 - max(-distance_from_bottom_border, distance_from_top_border));
    return input.color * float4(1., 1., 1., alpha);
  } else {
    return input.color;
  }
}

struct MonochromeSpriteVertexOutput {
  float4 position [[position]];
  float2 tile_position;
  float4 color [[flat]];
  float4 clip_distance;
  // Plays: see `ClipShape`.
  uint clip_shape [[flat]];
};

struct MonochromeSpriteFragmentInput {
  float4 position [[position]];
  float2 tile_position;
  float4 color [[flat]];
  // Plays: as far inside its clip as it shows, in perspective or not.
  float4 clip_distance [[center_no_perspective]];
  uint clip_shape [[flat]];
};

vertex MonochromeSpriteVertexOutput monochrome_sprite_vertex(
    uint unit_vertex_id [[vertex_id]], uint sprite_id [[instance_id]],
    constant float2 *unit_vertices [[buffer(SpriteInputIndex_Vertices)]],
    constant MonochromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(SpriteInputIndex_ViewportSize)]],
    constant Size_DevicePixels *atlas_size
    [[buffer(SpriteInputIndex_AtlasTextureSize)]],
    constant ProjectionMatrix *projections
    [[buffer(SpriteInputIndex_Projections)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  MonochromeSprite sprite = sprites[sprite_id];
  float2 position =
      unit_vertex * float2(sprite.bounds.size.width, sprite.bounds.size.height) +
      float2(sprite.bounds.origin.x, sprite.bounds.origin.y);
  TransformationMatrix transformation = sprite.transformation;
  position = float2(
      position.x * transformation.rotation_scale[0][0] +
          position.y * transformation.rotation_scale[0][1] +
          transformation.translation[0],
      position.x * transformation.rotation_scale[1][0] +
          position.y * transformation.rotation_scale[1][1] +
          transformation.translation[1]);
  // Plays: drawn through its projection, if it has one.
  Projected projected = project(position, sprite.projection, projections,
                                sprite.content_mask.bounds, viewport_size);
  float4 clip_distance = projected.clip_distance;
  float2 tile_position = to_tile_position(unit_vertex, sprite.tile, atlas_size);
  float4 color = hsla_to_rgba(sprite.color);
  return MonochromeSpriteVertexOutput{
      projected.position,
      tile_position,
      color,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w},
      sprite.clip_shape};
}

// Plays: what a glyph draws, unmultiplied.
float4 monochrome_sprite_color(MonochromeSpriteFragmentInput input,
    constant MonochromeSprite *sprites, texture2d<float> atlas_texture,
    constant ClipShape *clip_shapes, constant ClipEdge *clip_edges,
    constant uint *clip_bands) {
  if (any(input.clip_distance < float4(0.0))) {
    return float4(0.0);
  }

  constexpr sampler atlas_texture_sampler(mag_filter::linear,
                                          min_filter::linear);
  float4 sample =
      atlas_texture.sample(atlas_texture_sampler, input.tile_position);
  float4 color = input.color;
  // Plays: as much of it as its clip shape lets show.
  color.a *= sample.a * clip_shape_alpha(input.position.xy, input.clip_shape,
                                         clip_shapes, clip_edges, clip_bands);
  return color;
}

fragment float4 monochrome_sprite_fragment(
    MonochromeSpriteFragmentInput input [[stage_in]],
    constant MonochromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    texture2d<float> atlas_texture [[texture(SpriteInputIndex_AtlasTexture)]],
    constant ClipShape *clip_shapes [[buffer(SpriteInputIndex_ClipShapes)]],
    constant ClipEdge *clip_edges [[buffer(SpriteInputIndex_ClipEdges)]],
    constant uint *clip_bands [[buffer(SpriteInputIndex_ClipBands)]]) {
  return monochrome_sprite_color(input, sprites, atlas_texture, clip_shapes, clip_edges, clip_bands);
}

// Plays: as one shape (see `BlurLayer` in scene.rs), premultiplied, as
// what it's drawn over keeps the most of it and that.
fragment float4 monochrome_sprite_most_fragment(
    MonochromeSpriteFragmentInput input [[stage_in]],
    constant MonochromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    texture2d<float> atlas_texture [[texture(SpriteInputIndex_AtlasTexture)]],
    constant ClipShape *clip_shapes [[buffer(SpriteInputIndex_ClipShapes)]],
    constant ClipEdge *clip_edges [[buffer(SpriteInputIndex_ClipEdges)]],
    constant uint *clip_bands [[buffer(SpriteInputIndex_ClipBands)]]) {
  return premultiplied(monochrome_sprite_color(input, sprites, atlas_texture, clip_shapes, clip_edges, clip_bands));
}

struct PolychromeSpriteVertexOutput {
  float4 position [[position]];
  float2 tile_position;
  uint sprite_id [[flat]];
  float clip_distance [[clip_distance]][4];
};

struct PolychromeSpriteFragmentInput {
  float4 position [[position]];
  float2 tile_position;
  uint sprite_id [[flat]];
};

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

// Plays: where a point of a sprite, in fractions of its size, samples its
// texture (see `ContentTransform`).
float2 content_position(float2 unit_vertex, ContentTransform content) {
  return float2(content.origin[0], content.origin[1]) +
         unit_vertex.x * float2(content.across[0], content.across[1]) +
         unit_vertex.y * float2(content.down[0], content.down[1]);
}

vertex PolychromeSpriteVertexOutput polychrome_sprite_vertex(
    uint unit_vertex_id [[vertex_id]], uint sprite_id [[instance_id]],
    constant float2 *unit_vertices [[buffer(SpriteInputIndex_Vertices)]],
    constant PolychromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(SpriteInputIndex_ViewportSize)]],
    constant Size_DevicePixels *atlas_size
    [[buffer(SpriteInputIndex_AtlasTextureSize)]],
    constant ProjectionMatrix *projections
    [[buffer(SpriteInputIndex_Projections)]]) {

  float2 unit_vertex = unit_vertices[unit_vertex_id];
  PolychromeSprite sprite = sprites[sprite_id];
  float2 position =
      unit_vertex * float2(sprite.bounds.size.width, sprite.bounds.size.height) +
      float2(sprite.bounds.origin.x, sprite.bounds.origin.y);
  // Plays: drawn through its projection, if it has one, and clipped as far
  // off as it shows, as the clip distances are clip space's.
  Projected projected = project(position, sprite.projection, projections,
                                sprite.content_mask.bounds, viewport_size);
  float4 device_position = projected.position;
  float4 clip_distance = projected.clip_distance * device_position.w;
  // Plays: the part of the image shown, turned or mirrored.
  float2 tile_position = to_tile_position(
      content_position(unit_vertex, sprite.content), sprite.tile, atlas_size);
  return PolychromeSpriteVertexOutput{
      device_position,
      tile_position,
      sprite_id,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w}};
}

// Plays: what an image draws, unmultiplied.
float4 polychrome_sprite_color(PolychromeSpriteFragmentInput input,
    constant PolychromeSprite *sprites, texture2d<float> atlas_texture,
    constant ClipShape *clip_shapes, constant ClipEdge *clip_edges,
    constant uint *clip_bands) {
  PolychromeSprite sprite = sprites[input.sprite_id];
  constexpr sampler atlas_texture_sampler(mag_filter::linear,
                                          min_filter::linear);
  // Plays: scaled up as the sprite says.
  float2 tile_position =
      upscaled_in(atlas_texture, input.tile_position, sprite.upscaling);
  float4 sample = atlas_texture.sample(atlas_texture_sampler, tile_position);
  // Plays: one drawn through a projection is its tile's shape, unrounded.
  float distance = sprite.projection != 0
      ? -1.0
      : quad_sdf_smoothed(input.position.xy, sprite.bounds,
                          sprite.corner_radii, sprite.corner_smoothing);

  float4 color = sample;
  if (sprite.grayscale) {
    float grayscale = 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    color.r = grayscale;
    color.g = grayscale;
    color.b = grayscale;
  }
  color.a *= sprite.opacity * saturate(0.5 - distance) *
             clip_shape_alpha(input.position.xy, sprite.clip_shape,
                              clip_shapes, clip_edges, clip_bands);
  return color;
}

fragment float4 polychrome_sprite_fragment(
    PolychromeSpriteFragmentInput input [[stage_in]],
    constant PolychromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    texture2d<float> atlas_texture [[texture(SpriteInputIndex_AtlasTexture)]],
    constant ClipShape *clip_shapes [[buffer(SpriteInputIndex_ClipShapes)]],
    constant ClipEdge *clip_edges [[buffer(SpriteInputIndex_ClipEdges)]],
    constant uint *clip_bands [[buffer(SpriteInputIndex_ClipBands)]]) {
  return polychrome_sprite_color(input, sprites, atlas_texture, clip_shapes, clip_edges, clip_bands);
}

// Plays: as one shape (see `BlurLayer` in scene.rs), premultiplied, as
// what it's drawn over keeps the most of it and that.
fragment float4 polychrome_sprite_most_fragment(
    PolychromeSpriteFragmentInput input [[stage_in]],
    constant PolychromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    texture2d<float> atlas_texture [[texture(SpriteInputIndex_AtlasTexture)]],
    constant ClipShape *clip_shapes [[buffer(SpriteInputIndex_ClipShapes)]],
    constant ClipEdge *clip_edges [[buffer(SpriteInputIndex_ClipEdges)]],
    constant uint *clip_bands [[buffer(SpriteInputIndex_ClipBands)]]) {
  return premultiplied(polychrome_sprite_color(input, sprites, atlas_texture, clip_shapes, clip_edges, clip_bands));
}

struct PathRasterizationVertexOutput {
  float4 position [[position]];
  float2 st_position;
  uint vertex_id [[flat]];
  float clip_rect_distance [[clip_distance]][4];
};

struct PathRasterizationFragmentInput {
  float4 position [[position]];
  float2 st_position;
  uint vertex_id [[flat]];
};

vertex PathRasterizationVertexOutput path_rasterization_vertex(
  uint vertex_id [[vertex_id]],
  constant PathRasterizationVertex *vertices [[buffer(PathRasterizationInputIndex_Vertices)]],
  constant Size_DevicePixels *atlas_size [[buffer(PathRasterizationInputIndex_ViewportSize)]]
) {
  PathRasterizationVertex v = vertices[vertex_id];
  float2 vertex_position = float2(v.xy_position.x, v.xy_position.y);
  float4 position = float4(
    vertex_position * float2(2. / atlas_size->width, -2. / atlas_size->height) + float2(-1., 1.),
    0.,
    1.
  );
  return PathRasterizationVertexOutput{
      position,
      float2(v.st_position.x, v.st_position.y),
      vertex_id,
      {
        v.xy_position.x - v.bounds.origin.x,
        v.bounds.origin.x + v.bounds.size.width - v.xy_position.x,
        v.xy_position.y - v.bounds.origin.y,
        v.bounds.origin.y + v.bounds.size.height - v.xy_position.y
      }
  };
}

fragment float4 path_rasterization_fragment(
  PathRasterizationFragmentInput input [[stage_in]],
  constant PathRasterizationVertex *vertices [[buffer(PathRasterizationInputIndex_Vertices)]]
) {
  float2 dx = dfdx(input.st_position);
  float2 dy = dfdy(input.st_position);

  PathRasterizationVertex v = vertices[input.vertex_id];
  Background background = v.color;
  Bounds_ScaledPixels path_bounds = v.bounds;
  float alpha;
  if (length(float2(dx.x, dy.x)) < 0.001) {
    alpha = 1.0;
  } else {
    float2 gradient = float2(
      (2. * input.st_position.x) * dx.x - dx.y,
      (2. * input.st_position.x) * dy.x - dy.y
    );
    float f = (input.st_position.x * input.st_position.x) - input.st_position.y;
    float distance = f / length(gradient);
    alpha = saturate(0.5 - distance);
  }

  GradientColor gradient_color = prepare_fill_color(
    background.tag,
    background.color_space,
    background.solid,
    background.colors[0].color,
    background.colors[1].color
  );

  float4 color = fill_color(
    background,
    input.position.xy,
    path_bounds,
    gradient_color.solid,
    gradient_color.color0,
    gradient_color.color1
  );
  return float4(color.rgb * color.a * alpha, alpha * color.a);
}

struct PathSpriteVertexOutput {
  float4 position [[position]];
  float2 texture_coords;
};

vertex PathSpriteVertexOutput path_sprite_vertex(
  uint unit_vertex_id [[vertex_id]],
  uint sprite_id [[instance_id]],
  constant float2 *unit_vertices [[buffer(SpriteInputIndex_Vertices)]],
  constant PathSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
  constant Size_DevicePixels *viewport_size [[buffer(SpriteInputIndex_ViewportSize)]]
) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  PathSprite sprite = sprites[sprite_id];
  // Don't apply content mask because it was already accounted for when
  // rasterizing the path.
  float4 device_position =
      to_device_position(unit_vertex, sprite.bounds, viewport_size);

  float2 screen_position = float2(sprite.bounds.origin.x, sprite.bounds.origin.y) + unit_vertex * float2(sprite.bounds.size.width, sprite.bounds.size.height);
  float2 texture_coords = screen_position / float2(viewport_size->width, viewport_size->height);

  return PathSpriteVertexOutput{
    device_position,
    texture_coords
  };
}

fragment float4 path_sprite_fragment(
  PathSpriteVertexOutput input [[stage_in]],
  texture2d<float> intermediate_texture [[texture(SpriteInputIndex_AtlasTexture)]]
) {
  constexpr sampler intermediate_texture_sampler(mag_filter::linear, min_filter::linear);
  return intermediate_texture.sample(intermediate_texture_sampler, input.texture_coords);
}

struct SurfaceVertexOutput {
  float4 position [[position]];
  float2 texture_position;
  float clip_distance [[clip_distance]][4];
};

struct SurfaceFragmentInput {
  float4 position [[position]];
  float2 texture_position;
};

vertex SurfaceVertexOutput surface_vertex(
    uint unit_vertex_id [[vertex_id]], uint surface_id [[instance_id]],
    constant float2 *unit_vertices [[buffer(SurfaceInputIndex_Vertices)]],
    constant SurfaceBounds *surfaces [[buffer(SurfaceInputIndex_Surfaces)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(SurfaceInputIndex_ViewportSize)]],
    constant Size_DevicePixels *texture_size
    [[buffer(SurfaceInputIndex_TextureSize)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  SurfaceBounds surface = surfaces[surface_id];
  float4 device_position =
      to_device_position(unit_vertex, surface.bounds, viewport_size);
  float4 clip_distance = distance_from_clip_rect(unit_vertex, surface.bounds,
                                                 surface.content_mask.bounds);
  // Plays: the part of the surface shown, turned or mirrored, rather than
  // all of it as it is.
  float2 texture_position = content_position(unit_vertex, surface.content);
  return SurfaceVertexOutput{
      device_position,
      texture_position,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w}};
}

// Plays: gamma (see PLAYS.md), which bends the encoded signal between black
// and SDR white, and beyond white alike. The same as Plays' apply_gamma.
float3 apply_gamma(float3 signal, float gamma) {
  if (gamma == 1.0) {
    return signal;
  }
  return sign(signal) * pow(abs(signal), 1.0 / gamma);
}

fragment float4 surface_fragment(SurfaceFragmentInput input [[stage_in]],
                                 texture2d<float> y_texture
                                 [[texture(SurfaceInputIndex_YTexture)]],
                                 texture2d<float> cb_cr_texture
                                 [[texture(SurfaceInputIndex_CbCrTexture)]],
                                 constant float &gamma
                                 [[buffer(SurfaceInputIndex_Gamma)]],
                                 constant uint &upscaling
                                 [[buffer(SurfaceInputIndex_Upscaling)]]) {
  constexpr sampler texture_sampler(mag_filter::linear, min_filter::linear);
  const float4x4 ycbcrToRGBTransform =
      float4x4(float4(+1.0000f, +1.0000f, +1.0000f, +0.0000f),
               float4(+0.0000f, -0.3441f, +1.7720f, +0.0000f),
               float4(+1.4020f, -0.7141f, +0.0000f, +0.0000f),
               float4(-0.7010f, +0.5291f, -0.8860f, +1.0000f));
  // Plays: scaled up as Plays says, chroma at luma's texel.
  float2 position = upscaled_in(y_texture, input.texture_position, upscaling);
  float4 ycbcr = float4(
      y_texture.sample(texture_sampler, position).r,
      cb_cr_texture.sample(texture_sampler, position).rg, 1.0);

  float4 rgb = ycbcrToRGBTransform * ycbcr;
  return float4(apply_gamma(rgb.rgb, gamma), rgb.a);
}

// Plays: HDR video (see PLAYS.md). The same math and constants as Plays'
// crates/hdr, whose tests read them here, and which src/media/hdr.rs uses
// on the CPU for an SDR screen.

// Matches HdrSurfaceParams in metal_renderer.rs.
struct HdrSurfaceParams {
  float4x4 ycbcr_to_rgb;
  float4x4 to_srgb_primaries;
  uint transfer;
  // The screen's EDR headroom, bent by the surface's gamma.
  float edr_headroom;
  // The brightest the video gets, in nits; 0 when it isn't known.
  float peak_nits;
  // HDR10+'s curve for the scene fitted under the headroom, as gpui's
  // SceneCurve::shader_params: its degree, 0 without one; the scene's peak
  // relative to SDR white; its knee's x and y; then its control points
  // after black, the last 1.
  float scene_curve[20];
  // Dolby Vision's curve for the shot fitted under the headroom, as gpui's
  // ShotCurve::shader_params: 1, 0 without one; the shot's darkest and
  // brightest PQ signals; the curve's coefficients; the screen's black and
  // peak signals; the trims; the screen's peak relative to its SDR white;
  // that white in nits.
  float shot_curve[16];
  // Plays' curve fitted under the headroom, which tone maps by neither, as
  // gpui's ToneCurve::shader_params: 1 for Reinhard's, then its knee; 2 for
  // BT.2390's, then its parameters; 3 for ST 2094-10's, then the rest of a
  // shot's.
  float tone_curve[16];
};

// HDR reference white (BT.2408) is shown as SDR white.
constant float REFERENCE_WHITE_NITS = 203.0;
// HLG is rendered for BT.2100's nominal 1000-nit display, gamma 1.2.
constant float HLG_PEAK_NITS = 1000.0;
constant float HLG_GAMMA = 1.2;

// e^x − 1 for x in −0.21..=0, which Metal has no function for: its series
// to x⁶, within 1.5e-8 of it there.
float3 expm1_near_zero(float3 x) {
  return x * (1.0 + x / 2.0 * (1.0 + x / 3.0 * (1.0 + x / 4.0 * (1.0 + x / 5.0 * (1.0 + x / 6.0)))));
}

// As Plays' crates/hdr: 1 − the signal's m2th root worked out apart, as
// taking c1 and c3 times it from numbers near them leaves f32 a few bits
// of a bright signal's light. No signal below c1^m2 (7.3e-7) has any.
float3 pq_to_nits(float3 signal) {
  const float m1 = 2610.0 / 16384.0;
  const float m2 = 2523.0 / 4096.0 * 128.0;
  const float c1 = 3424.0 / 4096.0;
  const float c2 = 2413.0 / 4096.0 * 32.0;
  const float c3 = 2392.0 / 4096.0 * 32.0;
  float3 q = -expm1_near_zero(log(max(signal, 1e-7)) / m2);
  return 10000.0 * pow(max((1.0 - c1) - q, 0.0) / ((c2 - c3) + c3 * q), 1.0 / m1);
}

float3 hlg_to_nits(float3 signal) {
  const float a = 0.17883277;
  const float b = 1.0 - 4.0 * a;
  const float c = 0.5599107;
  float3 scene = select((exp((signal - c) / a) + b) / 12.0,
                        signal * signal / 3.0, signal <= 0.5);
  float luma = dot(scene, float3(0.2627, 0.6780, 0.0593));
  return HLG_PEAK_NITS * pow(max(luma, 0.0), HLG_GAMMA - 1.0) * scene;
}

// Reinhard's: unchanged up to the knee, `share` of the headroom, then
// rolled off: reaching the headroom at the video's peak (relative to SDR
// white) if that's known (above 0), easing toward it if not.
float reinhard(float x, float share, float headroom, float peak) {
  float knee = share * headroom;
  if (x <= knee) {
    return x;
  }
  float room = headroom - knee;
  float past = (x - knee) / room;
  if (peak > 0.0) {
    float white = max((peak - knee) / room, 1.0);
    return knee + room * min(past * (1.0 + past / (white * white)) / (1.0 + past), 1.0);
  }
  return knee + room * (1.0 - exp(-past));
}

// The brightest channel follows the curve and the others scale with it,
// which keeps the hue.
float3 tone_map(float3 rgb, float share, float headroom, float peak) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
  if (brightest <= 0.0) {
    return rgb;
  }
  return rgb * (reinhard(brightest, share, headroom, peak) / brightest);
}

// Light relative to SDR white by HDR10+'s curve for the scene, as a part of
// the headroom: a straight line to the knee, then the Bézier curve in
// Bernstein's form, each term from the one before, from whichever end it's
// nearer (as Plays' crates/hdr works it out).
float scene_curve(float light, constant float *curve) {
  float x = saturate(light / curve[1]);
  float knee_x = curve[2];
  float knee_y = curve[3];
  if (x <= knee_x && knee_x > 0.0) {
    return x * knee_y / knee_x;
  }
  float t = (x - knee_x) / (1.0 - knee_x);
  int degree = int(curve[0]);
  bool from_end = t > 0.5;
  float near = from_end ? 1.0 - t : t;
  float ratio = near / (1.0 - near);
  float term = pow(1.0 - near, float(degree));
  float sum = 0.0;
  for (int p = 0; p <= degree; p++) {
    int i = from_end ? degree - p : p;
    // Control point i: black, then the curve's floats from the fifth.
    float point = i > 0 ? curve[3 + i] : 0.0;
    sum += term * point;
    term *= float(degree - p) / float(p + 1) * ratio;
  }
  return knee_y + (1.0 - knee_y) * sum;
}

// As tone_map, by HDR10+'s curve for the scene.
float3 scene_tone_map(float3 rgb, float headroom, constant float *curve) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
  if (brightest <= 0.0) {
    return rgb;
  }
  return rgb * (scene_curve(brightest, curve) * headroom / brightest);
}

// PQ's inverse EOTF: nits to a signal in 0..=1.
float nits_to_pq(float nits) {
  const float m1 = 2610.0 / 16384.0;
  const float m2 = 2523.0 / 4096.0 * 128.0;
  const float c1 = 3424.0 / 4096.0;
  const float c2 = 2413.0 / 4096.0 * 32.0;
  const float c3 = 2392.0 / 4096.0 * 32.0;
  float y = pow(saturate(nits / 10000.0), m1);
  return pow((c1 + c2 * y) / (1.0 + c3 * y), m2);
}

// Light relative to SDR white by Dolby Vision's curve for the shot and its
// trims, as Plays' crates/hdr/src/shot.rs: the brightest channel's PQ
// signal through the curve, then the trims between the screen's black and
// peak, the others scaled with it; then the colors' saturation (SMPTE ST
// 2094-10's equation 9). Relative to the screen's SDR white, which Dolby
// grades at 100 nits, so up to the headroom.
float3 shot_tone_map(float3 rgb, constant float *shot) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
  if (brightest <= 0.0) {
    return rgb;
  }
  float low = shot[1];
  float x = clamp(nits_to_pq(brightest * REFERENCE_WHITE_NITS), low, shot[2]);
  float u = x - low;
  float black = shot[6];
  float peak = shot[7];
  float range = peak - black;
  float y = clamp((shot[3] + shot[4] * u) / (1.0 + shot[5] * u), black, peak);
  float trimmed = pow(saturate(shot[8] * (y - black) / range + shot[9]), shot[10]);
  float nits = pq_to_nits(float3(black + trimmed * range)).x;
  float3 fitted = rgb * (nits / shot[14] / brightest);
  float gain = shot[12];
  if (gain == 0.0) {
    return fitted;
  }
  float luminance = dot(fitted, float3(0.2126, 0.7152, 0.0722));
  if (luminance <= 0.0) {
    return fitted;
  }
  float3 ratio = (1.0 + shot[11]) * fitted / luminance;
  float3 saturated = min(fitted * pow(max(ratio, 1e-30), gain), shot[13]);
  return select(fitted, saturated, ratio > 0.0);
}

// Light relative to SDR white by BT.2390's EETF, as Plays' crates/hdr/src/
// profile.rs: the brightest channel's PQ signal, relative to the video's
// peak's, left alone up to the knee, then Hermite's spline to the screen's
// peak, black raised to the screen's; the others scaled with it.
float3 bt2390_tone_map(float3 rgb, constant float *curve) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
  if (brightest <= 0.0) {
    return rgb;
  }
  float peak = curve[1];
  float black = curve[2];
  float top = curve[3];
  float knee = curve[4];
  float e1 = nits_to_pq(brightest * REFERENCE_WHITE_NITS) / peak;
  float e2 = top;
  if (e1 < knee) {
    e2 = e1;
  } else if (e1 < 1.0) {
    float t = (e1 - knee) / (1.0 - knee);
    float t2 = t * t;
    float t3 = t2 * t;
    e2 = (2.0 * t3 - 3.0 * t2 + 1.0) * knee + (t3 - 2.0 * t2 + t) * (1.0 - knee) +
         (-2.0 * t3 + 3.0 * t2) * top;
  }
  e2 = min(e2, top);
  float e3 = e2 + black * pow(max(1.0 - e2, 0.0), 4.0);
  float nits = pq_to_nits(float3(e3 * peak)).x;
  return rgb * (nits / curve[5] / brightest);
}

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
  float headroom = params->edr_headroom;
  if (params->shot_curve[0] > 0.0) {
    rgb = shot_tone_map(rgb, params->shot_curve);
  } else if (params->scene_curve[0] > 0.0) {
    rgb = scene_tone_map(rgb, headroom, params->scene_curve);
  } else if (params->tone_curve[0] == 3.0) {
    rgb = shot_tone_map(rgb, params->tone_curve);
  } else if (params->tone_curve[0] == 2.0) {
    rgb = bt2390_tone_map(rgb, params->tone_curve);
  } else {
    rgb = tone_map(rgb, params->tone_curve[1], headroom, params->peak_nits / REFERENCE_WHITE_NITS);
  }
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
// each frame's reshaping. The same math as Plays' crates/hdr/src/dovi.rs,
// which packs DoviParams.

// A polynomial's coefficients of x^0, x^1 and x^2, or MMR's constant, then
// MMR's order (0 for a polynomial); MMR's weights for each power: of s0, s1,
// s2, then of s0s1, s0s2, s1s2, s0s1s2.
struct DoviPiece {
  float4 poly;
  float4 mmr[6];
};

// The first and last pivot and the number of pieces; the pivots between
// pieces, padded with 2.
struct DoviCurve {
  float4 bounds;
  float4 pivots[2];
  DoviPiece pieces[8];
};

struct DoviParams {
  // Rows from reshaped IPT (and 1) to PQ-encoded LMS.
  float4 ipt_to_lms[3];
  // Rows from linear LMS to linear BT.2020 RGB.
  float4 lms_to_rgb[3];
  DoviCurve curves[3];
};

float dovi_reshape(constant DoviCurve &curve, float own, float3 sig) {
  float4 one = float4(1.0);
  float above = dot(select(float4(0.0), one, own >= curve.pivots[0]), one) +
                dot(select(float4(0.0), one, own >= curve.pivots[1]), one);
  constant DoviPiece &piece =
      curve.pieces[int(min(above, curve.bounds.z - 1.0))];
  float order = piece.poly.w;
  float value;
  if (order == 0.0) {
    value = (piece.poly.z * own + piece.poly.y) * own + piece.poly.x;
  } else {
    float4 cross = float4(sig.x * sig.y, sig.x * sig.z, sig.y * sig.z,
                          sig.x * sig.y * sig.z);
    value = piece.poly.x + dot(piece.mmr[0].xyz, sig) + dot(piece.mmr[1], cross);
    if (order >= 2.0) {
      float3 sig2 = sig * sig;
      float4 cross2 = cross * cross;
      value += dot(piece.mmr[2].xyz, sig2) + dot(piece.mmr[3], cross2);
      if (order >= 3.0) {
        value += dot(piece.mmr[4].xyz, sig2 * sig) + dot(piece.mmr[5], cross2 * cross);
      }
    }
  }
  return saturate(value);
}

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
  constant DoviCurve *curves = dovi->curves;
  float3 sig = clamp(samples,
                     float3(curves[0].bounds.x, curves[1].bounds.x, curves[2].bounds.x),
                     float3(curves[0].bounds.y, curves[1].bounds.y, curves[2].bounds.y));
  float4 ipt = float4(dovi_reshape(curves[0], sig.x, sig),
                      dovi_reshape(curves[1], sig.y, sig),
                      dovi_reshape(curves[2], sig.z, sig), 1.0);
  float3 lms = pq_to_nits(saturate(float3(dot(dovi->ipt_to_lms[0], ipt),
                                          dot(dovi->ipt_to_lms[1], ipt),
                                          dot(dovi->ipt_to_lms[2], ipt))));
  float3 rgb = max(float3(dot(dovi->lms_to_rgb[0].xyz, lms),
                          dot(dovi->lms_to_rgb[1].xyz, lms),
                          dot(dovi->lms_to_rgb[2].xyz, lms)), 0.0);
  return hdr_output(rgb / REFERENCE_WHITE_NITS, params, gamma);
}

// Plays: ProRes RAW, developed from its Bayer mosaic (red's sample at its
// top left) as Plays' src/media/raw.rs develops it on the CPU. Matches
// `RAW_PARAMS_SIZE` in metal_renderer.rs; Plays packs it.
struct RawParams {
  // Rows from the camera's RGB, each a part of white, to BT.2020's linear
  // light, a part of PQ's peak.
  float4 matrix[3];
  // Red's, green's and blue's scale from a code above black to a part of
  // white, white balanced; black's code last.
  float4 scales;
  // Each color's sensor white, white balanced, as a part of white; last,
  // the brightest light the camera gets, a part of PQ's peak.
  float4 clips;
  // The picture's left, top, width and height in the mosaic.
  uint4 window;
  // The mosaic's width and height, then the frame's id, low word first,
  // which it's developed once by, however often it's drawn.
  uint4 mosaic;
};

constant float PQ_PEAK_NITS = 10000.0;
// A color at this part of its sensor white or past it is taken as clipped.
constant float RAW_CLIPPED = 0.99;

// The sample at `at`, mirrored into the mosaic about its first and last row
// and column, a part of white, white balanced, up to its color's sensor
// white.
float raw_sample(texture2d<float> mosaic, int2 at, constant RawParams *raw) {
  int2 last = int2(raw->mosaic.xy) - 1;
  at = clamp(last - abs(last - abs(at)), int2(0), last);
  float code = mosaic.read(uint2(at)).r * 65535.0;
  int color = (at.x & 1) + (at.y & 1);
  return clamp((code - raw->scales.w) * raw->scales[color], 0.0, raw->clips[color]);
}

// The camera's RGB at a pixel of `site` (0 red, 1 green by red, 2 green by
// blue, 3 blue) by Malvar, He and Cutler's linear filters (2004), from the
// 13 samples of its 5x5 they read: its own, those to its left, right, up
// and down, those two away, then its corners.
float3 raw_demosaic(thread const float *v, int site) {
  float own = v[0];
  float corners = v[9] + v[10] + v[11] + v[12];
  float far = v[5] + v[6] + v[7] + v[8];
  float green = (4.0 * own + 2.0 * (v[1] + v[2] + v[3] + v[4]) - far) / 8.0;
  float across = (6.0 * own + 2.0 * corners - 1.5 * far) / 8.0;
  float along_row =
      (5.0 * own + 4.0 * (v[1] + v[2]) - (v[5] + v[6]) - corners + 0.5 * (v[7] + v[8])) / 8.0;
  float along_column =
      (5.0 * own + 4.0 * (v[3] + v[4]) - (v[7] + v[8]) - corners + 0.5 * (v[5] + v[6])) / 8.0;
  switch (site) {
  case 0:
    return float3(own, green, across);
  case 1:
    return float3(along_row, own, along_column);
  case 2:
    return float3(along_column, own, along_row);
  default:
    return float3(across, green, own);
  }
}

// `color`, white at most, with `hue`'s hue: as bright, and as colorful as
// it is or as keeps it between none and white; grey where `hue` has none.
float3 raw_with_hue(float3 color, float3 hue) {
  float bright = (color.r + color.g + color.b) / 3.0;
  float3 direction = hue - (hue.r + hue.g + hue.b) / 3.0;
  // Rounding its mean leaves it a little along grey, which isn't a hue: a
  // grey's, magnified, would make it brighter or darker.
  direction -= (direction.r + direction.g + direction.b) / 3.0;
  float along = length(direction);
  // Within what rounding its mean can leave, it's grey.
  float most = max(max(abs(hue.r), abs(hue.g)), abs(hue.b));
  if (along <= 4.0 * 1.1920929e-7 * most) {
    return float3(bright);
  }
  float colorful = length(color - bright) / along;
  for (int c = 0; c < 3; c++) {
    float d = direction[c];
    float room = d > 0.0 ? 1.0 - bright : bright;
    if (abs(d) * colorful > room) {
      colorful = room / abs(d);
    }
  }
  return bright + direction * colorful;
}

// The camera's RGB at `at` in the mosaic. Where a sample it reads is past
// white, as bright and as colorful as the samples clipped at white make
// it, with the hue of the samples as they are, a color the sensor clipped
// taken as its brightest.
float3 raw_camera(texture2d<float> mosaic, int2 at, constant RawParams *raw) {
  const int2 taps[13] = {int2(0, 0),   int2(-1, 0), int2(1, 0),  int2(0, -1), int2(0, 1),
                         int2(-2, 0),  int2(2, 0),  int2(0, -2), int2(0, 2),  int2(-1, -1),
                         int2(1, -1),  int2(-1, 1), int2(1, 1)};
  float v[13];
  float most = 0.0;
  for (int k = 0; k < 13; k++) {
    v[k] = raw_sample(mosaic, at + taps[k], raw);
    most = max(most, v[k]);
  }
  int site = (at.y & 1) * 2 + (at.x & 1);
  float3 camera = raw_demosaic(v, site);
  if (most <= 1.0) {
    return camera;
  }
  for (int k = 0; k < 13; k++) {
    v[k] = min(v[k], 1.0);
  }
  float3 clipped = raw_demosaic(v, site);
  float brightest = max(camera.r, max(camera.g, camera.b));
  float3 hue = select(camera, float3(brightest), camera >= RAW_CLIPPED * raw->clips.rgb);
  return raw_with_hue(clipped, hue);
}

// Linear light relative to SDR white at pixel `pixel` of the picture: none
// below none, none past the camera's peak.
float3 raw_light(texture2d<float> mosaic, int2 pixel, constant RawParams *raw) {
  float3 camera = raw_camera(mosaic, int2(raw->window.xy) + pixel, raw);
  float3 light = float3(dot(raw->matrix[0].xyz, camera), dot(raw->matrix[1].xyz, camera),
                        dot(raw->matrix[2].xyz, camera));
  return clamp(light, 0.0, raw->clips.w) * (PQ_PEAK_NITS / REFERENCE_WHITE_NITS);
}

// Plays: ProRes RAW's mosaic developed into its picture's linear light,
// relative to SDR white, a pixel a thread: once a frame, however often it's
// drawn.
kernel void raw_develop(texture2d<float> mosaic [[texture(0)]],
                        texture2d<half, access::write> developed [[texture(1)]],
                        constant RawParams *raw [[buffer(0)]],
                        uint2 pixel [[thread_position_in_grid]]) {
  if (pixel.x >= raw->window.z || pixel.y >= raw->window.w) {
    return;
  }
  developed.write(half4(half3(raw_light(mosaic, int2(pixel), raw)), 1.0h), pixel);
}

// Plays: ProRes RAW's picture, developed by `raw_develop`, mixed as a
// texture's linear filter mixes it and tone mapped as other HDR video.
fragment float4 surface_raw_fragment(
    SurfaceFragmentInput input [[stage_in]],
    texture2d<float> developed [[texture(SurfaceInputIndex_YTexture)]],
    constant HdrSurfaceParams *params [[buffer(SurfaceInputIndex_HdrParams)]],
    constant float &gamma [[buffer(SurfaceInputIndex_Gamma)]],
    constant uint &upscaling [[buffer(SurfaceInputIndex_Upscaling)]]) {
  constexpr sampler linear_clamp(filter::linear, address::clamp_to_edge);
  float2 position = upscaled_in(developed, input.texture_position, upscaling);
  return hdr_output(developed.sample(linear_clamp, position).rgb, params, gamma);
}

float4 hsla_to_rgba(Hsla hsla) {
  float h = hsla.h * 6.0; // Now, it's an angle but scaled in [0, 6) range
  float s = hsla.s;
  float l = hsla.l;
  float a = hsla.a;

  float c = (1.0 - fabs(2.0 * l - 1.0)) * s;
  float x = c * (1.0 - fabs(fmod(h, 2.0) - 1.0));
  float m = l - c / 2.0;

  float r = 0.0;
  float g = 0.0;
  float b = 0.0;

  if (h >= 0.0 && h < 1.0) {
    r = c;
    g = x;
    b = 0.0;
  } else if (h >= 1.0 && h < 2.0) {
    r = x;
    g = c;
    b = 0.0;
  } else if (h >= 2.0 && h < 3.0) {
    r = 0.0;
    g = c;
    b = x;
  } else if (h >= 3.0 && h < 4.0) {
    r = 0.0;
    g = x;
    b = c;
  } else if (h >= 4.0 && h < 5.0) {
    r = x;
    g = 0.0;
    b = c;
  } else {
    r = c;
    g = 0.0;
    b = x;
  }

  float4 rgba;
  rgba.x = (r + m);
  rgba.y = (g + m);
  rgba.z = (b + m);
  rgba.w = a;
  return rgba;
}

float3 srgb_to_linear(float3 color) {
  return pow(color, float3(2.2));
}

float3 linear_to_srgb(float3 color) {
  return pow(color, float3(1.0 / 2.2));
}

// Converts a sRGB color to the Oklab color space.
// Reference: https://bottosson.github.io/posts/oklab/#converting-from-linear-srgb-to-oklab
float4 srgb_to_oklab(float4 color) {
  // Convert non-linear sRGB to linear sRGB
  color = float4(srgb_to_linear(color.rgb), color.a);

  float l = 0.4122214708 * color.r + 0.5363325363 * color.g + 0.0514459929 * color.b;
  float m = 0.2119034982 * color.r + 0.6806995451 * color.g + 0.1073969566 * color.b;
  float s = 0.0883024619 * color.r + 0.2817188376 * color.g + 0.6299787005 * color.b;

  float l_ = pow(l, 1.0/3.0);
  float m_ = pow(m, 1.0/3.0);
  float s_ = pow(s, 1.0/3.0);

  return float4(
   	0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
   	1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
   	0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
   	color.a
  );
}

// Converts an Oklab color to the sRGB color space.
float4 oklab_to_srgb(float4 color) {
  float l_ = color.r + 0.3963377774 * color.g + 0.2158037573 * color.b;
  float m_ = color.r - 0.1055613458 * color.g - 0.0638541728 * color.b;
  float s_ = color.r - 0.0894841775 * color.g - 1.2914855480 * color.b;

  float l = l_ * l_ * l_;
  float m = m_ * m_ * m_;
  float s = s_ * s_ * s_;

  float3 linear_rgb = float3(
   	4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
   	-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
   	-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
  );

  // Convert linear sRGB to non-linear sRGB
  return float4(linear_to_srgb(linear_rgb), color.a);
}

float4 to_device_position(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          constant Size_DevicePixels *input_viewport_size) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);
  float2 viewport_size = float2((float)input_viewport_size->width,
                                (float)input_viewport_size->height);
  float2 device_position =
      position / viewport_size * float2(2., -2.) + float2(-1., 1.);
  return float4(device_position, 0., 1.);
}

float4 to_device_position_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          TransformationMatrix transformation,
                          constant Size_DevicePixels *input_viewport_size) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);

  // Apply the transformation matrix to the position via matrix multiplication.
  float2 transformed_position = float2(0, 0);
  transformed_position[0] = position[0] * transformation.rotation_scale[0][0] + position[1] * transformation.rotation_scale[0][1];
  transformed_position[1] = position[0] * transformation.rotation_scale[1][0] + position[1] * transformation.rotation_scale[1][1];

  // Add in the translation component of the transformation matrix.
  transformed_position[0] += transformation.translation[0];
  transformed_position[1] += transformation.translation[1];

  float2 viewport_size = float2((float)input_viewport_size->width,
                                (float)input_viewport_size->height);
  float2 device_position =
      transformed_position / viewport_size * float2(2., -2.) + float2(-1., 1.);
  return float4(device_position, 0., 1.);
}


float2 to_tile_position(float2 unit_vertex, AtlasTile tile,
                        constant Size_DevicePixels *atlas_size) {
  float2 tile_origin = float2(tile.bounds.origin.x, tile.bounds.origin.y);
  float2 tile_size = float2(tile.bounds.size.width, tile.bounds.size.height);
  return (tile_origin + unit_vertex * tile_size) /
         float2((float)atlas_size->width, (float)atlas_size->height);
}

// Selects corner radius based on quadrant.
float pick_corner_radius(float2 center_to_point, Corners_ScaledPixels corner_radii) {
  if (center_to_point.x < 0.) {
    if (center_to_point.y < 0.) {
      return corner_radii.top_left;
    } else {
      return corner_radii.bottom_left;
    }
  } else {
    if (center_to_point.y < 0.) {
      return corner_radii.top_right;
    } else {
      return corner_radii.bottom_right;
    }
  }
}

// Signed distance of the point to the quad's border - positive outside the
// border, and negative inside.
float quad_sdf(float2 point, Bounds_ScaledPixels bounds,
               Corners_ScaledPixels corner_radii) {
    float2 half_size = float2(bounds.size.width, bounds.size.height) / 2.0;
    float2 center = float2(bounds.origin.x, bounds.origin.y) + half_size;
    float2 center_to_point = point - center;
    float corner_radius = pick_corner_radius(center_to_point, corner_radii);
    float2 corner_to_point = fabs(center_to_point) - half_size;
    float2 corner_center_to_point = corner_to_point + corner_radius;
    return quad_sdf_impl(corner_center_to_point, corner_radius);
}

// Implementation of quad signed distance field
float quad_sdf_impl(float2 corner_center_to_point, float corner_radius) {
    if (corner_radius == 0.0) {
        // Fast path for unrounded corners
        return max(corner_center_to_point.x, corner_center_to_point.y);
    } else {
        // Signed distance of the point from a quad that is inset by corner_radius
        // It is negative inside this quad, and positive outside
        float signed_distance_to_inset_quad =
            // 0 inside the inset quad, and positive outside
            length(max(float2(0.0), corner_center_to_point)) +
            // 0 outside the inset quad, and negative inside
            min(0.0, max(corner_center_to_point.x, corner_center_to_point.y));

        return signed_distance_to_inset_quad - corner_radius;
    }
}

// Plays: the extent and exponent of a corner of `corner_radius` with
// `smoothing` (see `Quad::corner_smoothing`). A smoothed corner is a
// superellipse, |x|^n + |y|^n = extent^n from the corner's center: it curves
// over (1 + e) times the radius with exponent 2 + e * 10/3, where e is the
// smoothing, or less when the quad has no room for it. Its curvature is zero
// where it meets the straight sides, so there is no kink there. 0.6 makes
// exponent 4 over 1.6 times the radius, close to Apple's continuous corners.
// A corner as round as the quad allows, or without smoothing, stays a
// circular arc (exponent 2), drawn exactly as before.
float2 squircle_corner(float corner_radius, float2 half_size, float smoothing) {
  float room = min(half_size.x, half_size.y);
  if (smoothing <= 0.0 || corner_radius <= 0.0 || room <= 0.0) {
    return float2(corner_radius, 2.0);
  }
  float radius = min(corner_radius, room);
  float e = clamp(room / radius - 1.0, 0.0, smoothing);
  return float2(radius * (1.0 + e), 2.0 + e * (10.0 / 3.0));
}

// Plays: `quad_sdf`, with the corners as far superellipses as `smoothing`
// says (see `squircle_corner`); without smoothing it is `quad_sdf`.
float quad_sdf_smoothed(float2 point, Bounds_ScaledPixels bounds,
                        Corners_ScaledPixels corner_radii, float smoothing) {
  float2 half_size = float2(bounds.size.width, bounds.size.height) / 2.0;
  float2 center = float2(bounds.origin.x, bounds.origin.y) + half_size;
  float2 center_to_point = point - center;
  float2 corner = squircle_corner(pick_corner_radius(center_to_point, corner_radii),
                                  half_size, smoothing);
  float2 corner_center_to_point = fabs(center_to_point) - half_size + corner.x;
  return corner.y == 2.0
    ? quad_sdf_impl(corner_center_to_point, corner.x)
    : squircle_sdf(corner_center_to_point, corner.x, corner.y);
}

// Plays: signed distance of a point from a superellipse corner, positive
// outside. `corner_center_to_point` is from the corner's center, both
// components > 0, and `radii` its extent along x and y.
float squircle_corner_sdf(float2 corner_center_to_point, float2 radii, float exponent) {
  float2 r = max(radii, float2(0.001));
  float2 a = corner_center_to_point / r;
  float norm = pow(pow(a.x, exponent) + pow(a.y, exponent), 1.0 / exponent);
  if (norm < 0.001) {
    return -min(r.x, r.y);
  }
  // Divided by the length of the gradient, so near the edge it is a
  // distance in pixels and antialiasing and borders are even all round.
  float2 gradient = pow(a / norm, float2(exponent - 1.0)) / r;
  return (norm - 1.0) / max(length(gradient), 0.0001);
}

// Plays: `quad_sdf_impl` for a superellipse corner.
float squircle_sdf(float2 corner_center_to_point, float extent, float exponent) {
  if (corner_center_to_point.x > 0.0 && corner_center_to_point.y > 0.0) {
    return squircle_corner_sdf(corner_center_to_point, float2(extent), exponent);
  }
  return max(corner_center_to_point.x, corner_center_to_point.y) - extent;
}

// A standard gaussian function, used for weighting samples
float gaussian(float x, float sigma) {
  return exp(-(x * x) / (2. * sigma * sigma)) / (sqrt(2. * M_PI_F) * sigma);
}

// This approximates the error function, needed for the gaussian integral
float2 erf(float2 x) {
  float2 s = sign(x);
  float2 a = abs(x);
  float2 r1 = 1. + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
  float2 r2 = r1 * r1;
  return s - s / (r2 * r2);
}

float blur_along_x(float x, float y, float sigma, float corner,
                   float2 half_size) {
  float delta = min(half_size.y - corner - abs(y), 0.);
  float curved =
      half_size.x - corner + sqrt(max(0., corner * corner - delta * delta));
  float2 integral =
      0.5 + 0.5 * erf((x + float2(-curved, curved)) * (sqrt(0.5) / sigma));
  return integral.y - integral.x;
}

float4 distance_from_clip_rect(float2 unit_vertex, Bounds_ScaledPixels bounds,
                               Bounds_ScaledPixels clip_bounds) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);
  return float4(position.x - clip_bounds.origin.x,
                clip_bounds.origin.x + clip_bounds.size.width - position.x,
                position.y - clip_bounds.origin.y,
                clip_bounds.origin.y + clip_bounds.size.height - position.y);
}

float4 distance_from_clip_rect_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                               Bounds_ScaledPixels clip_bounds, TransformationMatrix transformation) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);
  float2 transformed_position = float2(0, 0);
  transformed_position[0] = position[0] * transformation.rotation_scale[0][0] + position[1] * transformation.rotation_scale[0][1];
  transformed_position[1] = position[0] * transformation.rotation_scale[1][0] + position[1] * transformation.rotation_scale[1][1];
  transformed_position[0] += transformation.translation[0];
  transformed_position[1] += transformation.translation[1];

  return float4(transformed_position.x - clip_bounds.origin.x,
                clip_bounds.origin.x + clip_bounds.size.width - transformed_position.x,
                transformed_position.y - clip_bounds.origin.y,
                clip_bounds.origin.y + clip_bounds.size.height - transformed_position.y);
}

float4 over(float4 below, float4 above) {
  float4 result;
  float alpha = above.a + below.a * (1.0 - above.a);
  // Plays: two clear colors blend to clear, not 0 / 0. The NaN would stay in
  // the RGBA16Float drawable and show at the corners of see-through quads.
  if (alpha <= 0.0) {
    return float4(0.0);
  }
  result.rgb =
      (above.rgb * above.a + below.rgb * below.a * (1.0 - above.a)) / alpha;
  result.a = alpha;
  return result;
}

GradientColor prepare_fill_color(uint tag, uint color_space, Hsla solid,
                                     Hsla color0, Hsla color1) {
  GradientColor out;
  if (tag == 0 || tag == 2) {
    out.solid = hsla_to_rgba(solid);
  } else if (tag == 3) {
    // Plays: a checkerboard's two colors, as they are.
    out.color0 = hsla_to_rgba(color0);
    out.color1 = hsla_to_rgba(color1);
  } else if (tag == 1) {
    out.color0 = hsla_to_rgba(color0);
    out.color1 = hsla_to_rgba(color1);

    // Prepare color space in vertex for avoid conversion
    // in fragment shader for performance reasons
    if (color_space == 1) {
      // Oklab
      out.color0 = srgb_to_oklab(out.color0);
      out.color1 = srgb_to_oklab(out.color1);
    }
  }

  return out;
}

float2x2 rotate2d(float angle) {
    float s = sin(angle);
    float c = cos(angle);
    return float2x2(c, -s, s, c);
}

float4 fill_color(Background background,
                      float2 position,
                      Bounds_ScaledPixels bounds,
                      float4 solid_color, float4 color0, float4 color1) {
  float4 color;

  switch (background.tag) {
    case 0:
      color = solid_color;
      break;
    case 1: {
      // -90 degrees to match the CSS gradient angle.
      float gradient_angle = background.gradient_angle_or_pattern_height;
      float radians = (fmod(gradient_angle, 360.0) - 90.0) * (M_PI_F / 180.0);
      float2 direction = float2(cos(radians), sin(radians));

      // Expand the short side to be the same as the long side
      if (bounds.size.width > bounds.size.height) {
          direction.y *= bounds.size.height / bounds.size.width;
      } else {
          direction.x *=  bounds.size.width / bounds.size.height;
      }

      // Get the t value for the linear gradient with the color stop percentages.
      float2 half_size = float2(bounds.size.width, bounds.size.height) / 2.;
      float2 center = float2(bounds.origin.x, bounds.origin.y) + half_size;
      float2 center_to_point = position - center;
      float t = dot(center_to_point, direction) / length(direction);
      // Check the direction to determine whether to use x or y
      if (abs(direction.x) > abs(direction.y)) {
          t = (t + half_size.x) / bounds.size.width;
      } else {
          t = (t + half_size.y) / bounds.size.height;
      }

      // Adjust t based on the stop percentages
      t = (t - background.colors[0].percentage)
        / (background.colors[1].percentage
        - background.colors[0].percentage);
      t = clamp(t, 0.0, 1.0);

      switch (background.color_space) {
        case 0:
          color = mix(color0, color1, t);
          break;
        case 1: {
          float4 oklab_color = mix(color0, color1, t);
          color = oklab_to_srgb(oklab_color);
          break;
        }
      }
      break;
    }
    case 2: {
        float gradient_angle_or_pattern_height = background.gradient_angle_or_pattern_height;
        float pattern_width = (gradient_angle_or_pattern_height / 65535.0f) / 255.0f;
        float pattern_interval = fmod(gradient_angle_or_pattern_height, 65535.0f) / 255.0f;
        float pattern_height = pattern_width + pattern_interval;
        float stripe_angle = M_PI_F / 4.0;
        float pattern_period = pattern_height * sin(stripe_angle);
        float2x2 rotation = rotate2d(stripe_angle);
        float2 relative_position = position - float2(bounds.origin.x, bounds.origin.y);
        float2 rotated_point = rotation * relative_position;
        float pattern = fmod(rotated_point.x, pattern_period);
        float distance = min(pattern, pattern_period - pattern) - pattern_period * (pattern_width / pattern_height) /  2.0f;
        color = solid_color;
        color.a *= saturate(0.5 - distance);
        break;
    }
    case 3: {
        // Plays: a checkerboard, the first color in the top left square.
        float2 square = floor((position - float2(bounds.origin.x, bounds.origin.y))
            / max(background.gradient_angle_or_pattern_height, 1.0));
        color = fmod(abs(square.x + square.y), 2.0) < 0.5 ? color0 : color1;
        break;
    }
  }

  return color;
}

// Plays: backdrops (see `Backdrop` in scene.rs). What is drawn under a
// batch of them is halved six times (`BACKDROP_LEVELS`), each level from
// the one before, by `backdrop_pass_*`; `backdrop_*` then draws each one
// from those levels.

// The last level, a 64th of the viewport: `BACKDROP_LEVELS` - 1.
constant uint BACKDROP_LAST_LEVEL = 5;
constant float3 BACKDROP_LUMA = float3(0.2126, 0.7152, 0.0722);
// How strongly the colors around glow inside the edge, and outside it.
constant float BACKDROP_GLOW_INSIDE = 0.6;
constant float BACKDROP_GLOW_OUTSIDE = 0.6;
// Glass's index of refraction, and how far its bevel bends light at most,
// a part of the bevel's width (see `backdrop_bend`).
constant float BACKDROP_IOR = 1.5;
constant float BACKDROP_BEND_PEAK = 0.23126;

// What's drawn, its alpha how much of the window it covers: a window's
// layer adds what's drawn over to its alpha (`AlphaBlend::Added`), past
// all of it.
float4 backdrop_covering(float4 color) {
  return float4(color.rgb, min(color.a, 1.0));
}

// What's drawn, its colors unmultiplied by its alpha: none where the
// window is clear.
float3 backdrop_unmultiplied(float4 color) {
  return color.a > 0.0 ? color.rgb / color.a : float3(0.0);
}

// What a pass makes, in the viewport's pixels: `region` (origin, size),
// and `texels`: a texel of the source, a texel of the level it makes, and
// that level's size in texels. As `BackdropPassParams` in Rust.
struct BackdropPassParams {
  float4 region;
  float4 texels;
};

struct BackdropPassVertexOutput {
  float4 position [[position]];
};

vertex BackdropPassVertexOutput backdrop_pass_vertex(
    uint unit_vertex_id [[vertex_id]],
    constant float2 *unit_vertices [[buffer(BackdropPassInputIndex_Vertices)]],
    constant BackdropPassParams *params [[buffer(BackdropPassInputIndex_Params)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  float texel = params->texels.y;
  float2 size = params->texels.zw;
  // The region in the level's texels.
  float2 low = clamp(floor(params->region.xy / texel), float2(0.0), size);
  float2 high = clamp(ceil((params->region.xy + params->region.zw) / texel),
                      float2(0.0), size);
  float2 position = mix(low, high, unit_vertex);
  float2 clip = position / size * float2(2.0, -2.0) + float2(-1.0, 1.0);
  return BackdropPassVertexOutput{float4(clip, 0.0, 1.0)};
}

float4 backdrop_tap(texture2d<float> source, float2 point, float2 to_uv) {
  constexpr sampler linear_clamp(filter::linear, address::clamp_to_edge);
  return backdrop_covering(source.sample(linear_clamp, point * to_uv));
}

// Halves the source with the 13 taps of Jimenez's "Next generation post
// processing in Call of Duty: Advanced Warfare" (2014): each tap the
// average of four of its texels, weighted toward the middle, so what's
// small and bright doesn't flicker as it moves.
fragment float4 backdrop_pass_fragment(
    BackdropPassVertexOutput input [[stage_in]],
    constant BackdropPassParams *params [[buffer(BackdropPassInputIndex_Params)]],
    texture2d<float> source [[texture(BackdropPassInputIndex_Source)]]) {
  float o = params->texels.x;
  // The middle of this texel, in the viewport's pixels.
  float2 center = input.position.xy * params->texels.y;
  float2 to_uv = 1.0 / (float2(source.get_width(), source.get_height()) * o);
  float4 color = backdrop_tap(source, center, to_uv) * 0.125;
  color += (backdrop_tap(source, center + float2(-2.0, -2.0) * o, to_uv) +
            backdrop_tap(source, center + float2(2.0, -2.0) * o, to_uv) +
            backdrop_tap(source, center + float2(-2.0, 2.0) * o, to_uv) +
            backdrop_tap(source, center + float2(2.0, 2.0) * o, to_uv)) * 0.03125;
  color += (backdrop_tap(source, center + float2(0.0, -2.0) * o, to_uv) +
            backdrop_tap(source, center + float2(-2.0, 0.0) * o, to_uv) +
            backdrop_tap(source, center + float2(2.0, 0.0) * o, to_uv) +
            backdrop_tap(source, center + float2(0.0, 2.0) * o, to_uv)) * 0.0625;
  color += (backdrop_tap(source, center + float2(-1.0, -1.0) * o, to_uv) +
            backdrop_tap(source, center + float2(1.0, -1.0) * o, to_uv) +
            backdrop_tap(source, center + float2(-1.0, 1.0) * o, to_uv) +
            backdrop_tap(source, center + float2(1.0, 1.0) * o, to_uv)) * 0.125;
  return color;
}

struct BackdropVertexOutput {
  uint backdrop_id [[flat]];
  float4 position [[position]];
  float clip_distance [[clip_distance]][4];
};

struct BackdropFragmentInput {
  uint backdrop_id [[flat]];
  float4 position [[position]];
};

vertex BackdropVertexOutput backdrop_vertex(
    uint unit_vertex_id [[vertex_id]], uint backdrop_id [[instance_id]],
    constant float2 *unit_vertices [[buffer(BackdropInputIndex_Vertices)]],
    constant Backdrop *backdrops [[buffer(BackdropInputIndex_Backdrops)]],
    constant Size_DevicePixels *viewport_size [[buffer(BackdropInputIndex_ViewportSize)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  Backdrop backdrop = backdrops[backdrop_id];
  float4 device_position = to_device_position(unit_vertex, backdrop.bounds, viewport_size);
  float4 clip_distance = distance_from_clip_rect(unit_vertex, backdrop.bounds,
                                                 backdrop.content_mask.bounds);
  return BackdropVertexOutput{
      backdrop_id,
      device_position,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w}};
}

// A level at `point` (in the viewport's pixels), through a tent over the
// texels around it so they don't show.
float4 backdrop_level_sample(texture2d<float> texture, uint index, float2 point) {
  constexpr sampler linear_clamp(filter::linear, address::clamp_to_edge);
  float texel = float(2u << index);
  float2 to_uv = 1.0 / (float2(texture.get_width(), texture.get_height()) * texel);
  float4 color = texture.sample(linear_clamp, point * to_uv) * 4.0;
  color += (texture.sample(linear_clamp, (point + float2(texel, 0.0)) * to_uv) +
            texture.sample(linear_clamp, (point - float2(texel, 0.0)) * to_uv) +
            texture.sample(linear_clamp, (point + float2(0.0, texel)) * to_uv) +
            texture.sample(linear_clamp, (point - float2(0.0, texel)) * to_uv)) * 2.0;
  color += texture.sample(linear_clamp, (point + float2(texel, texel)) * to_uv) +
           texture.sample(linear_clamp, (point + float2(-texel, texel)) * to_uv) +
           texture.sample(linear_clamp, (point + float2(texel, -texel)) * to_uv) +
           texture.sample(linear_clamp, (point + float2(-texel, -texel)) * to_uv);
  return color / 16.0;
}

// The frame as it was before the backdrops, at `point`, sharp.
float4 backdrop_frame(texture2d<float> frame, float2 point) {
  constexpr sampler linear_clamp(filter::linear, address::clamp_to_edge);
  return backdrop_covering(
      frame.sample(linear_clamp, point / float2(frame.get_width(), frame.get_height())));
}

float4 backdrop_level(uint index, float2 point, texture2d<float> level0,
                      texture2d<float> level1, texture2d<float> level2,
                      texture2d<float> level3, texture2d<float> level4,
                      texture2d<float> level5) {
  switch (index) {
    case 0: return backdrop_level_sample(level0, 0, point);
    case 1: return backdrop_level_sample(level1, 1, point);
    case 2: return backdrop_level_sample(level2, 2, point);
    case 3: return backdrop_level_sample(level3, 3, point);
    case 4: return backdrop_level_sample(level4, 4, point);
    default: return backdrop_level_sample(level5, 5, point);
  }
}

// The colors around, as bright and colorful as they can be: what glows.
// Dark ones stay dim.
float3 backdrop_vivid(float3 color) {
  color = clamp(color, float3(0.0), float3(1.0));
  float luma = dot(color, BACKDROP_LUMA);
  float3 vivid = max(mix(float3(luma), color, 1.8), float3(0.0));
  float peak = max(max(vivid.r, vivid.g), vivid.b);
  return vivid / max(peak, 0.35) * 0.95;
}

// How far light bends through a bevel of a quarter circle, by Snell's law,
// looking straight down at it: where `slope` of it (1 at the edge, where it
// is steepest, down to 0 where it meets the flat top) shows what's under it
// from, inward, as a part of the farthest it does (`BACKDROP_BEND_PEAK`).
float backdrop_bend(float slope) {
  float height = sqrt(max(1.0 - slope * slope, 0.0));
  float bent = asin(slope) - asin(slope / BACKDROP_IOR);
  return height * tan(bent) / BACKDROP_BEND_PEAK;
}

float backdrop_sdf(float2 point, Backdrop backdrop) {
  return quad_sdf_smoothed(point, backdrop.shape, backdrop.corner_radii,
                           backdrop.corner_smoothing);
}

fragment float4 backdrop_fragment(
    BackdropFragmentInput input [[stage_in]],
    constant Backdrop *backdrops [[buffer(BackdropInputIndex_Backdrops)]],
    texture2d<float> level0 [[texture(0)]], texture2d<float> level1 [[texture(1)]],
    texture2d<float> level2 [[texture(2)]], texture2d<float> level3 [[texture(3)]],
    texture2d<float> level4 [[texture(4)]], texture2d<float> level5 [[texture(5)]],
    texture2d<float> frame [[texture(6)]]) {
  Backdrop backdrop = backdrops[input.backdrop_id];
  float2 point = input.position.xy;
  float sdf = backdrop_sdf(point, backdrop);
  float coverage = saturate(0.5 - sdf);
  float4 around = backdrop_level(BACKDROP_LAST_LEVEL, point, level0, level1, level2,
                                 level3, level4, level5);
  // What glows: the colors around, or the color given in their place.
  float4 glow_color = hsla_to_rgba(backdrop.glow_color);
  float3 vivid = mix(backdrop_vivid(backdrop_unmultiplied(around)), glow_color.rgb,
                     glow_color.a);
  // Where the window is clear, nothing glows, but the color given.
  float lit = mix(around.a, 1.0, glow_color.a);

  float halo = 0.0;
  if (backdrop.halo > 0.0 && sdf > 0.0) {
    float t = sdf / backdrop.halo;
    halo = backdrop.glow * BACKDROP_GLOW_OUTSIDE * exp(-4.0 * t * t) * (1.0 - coverage) * lit;
  }
  if (coverage <= 0.0 && halo <= 0.0) {
    return float4(0.0);
  }

  float3 color = float3(0.0);
  // How much of the window under it is drawn, and how much of it shows:
  // all of both where the window is drawn all over.
  float drawn = 1.0;
  float opaque = 1.0;
  if (coverage > 0.0) {
    // The band along the edge: 1 at the edge, down to 0 `edge` inside.
    float band = backdrop.edge > 0.0 ? saturate(1.0 + sdf / backdrop.edge) : 0.0;
    // Out of the shape, square to its edge.
    float2 normal = float2(0.0);
    if (band > 0.0) {
      float2 gradient = float2(
          backdrop_sdf(point + float2(1.0, 0.0), backdrop) -
              backdrop_sdf(point - float2(1.0, 0.0), backdrop),
          backdrop_sdf(point + float2(0.0, 1.0), backdrop) -
              backdrop_sdf(point - float2(0.0, 1.0), backdrop));
      float length_ = length(gradient);
      normal = length_ > 0.0001 ? gradient / length_ : float2(0.0);
    }
    // Light bends through the bevel as through a rounded glass edge seen
    // from above, showing what's just inside it magnified across it.
    float2 seen = point - normal * backdrop.refraction * backdrop_bend(band);
    // Which level to read, -1 being the frame itself: the first level's
    // texels are 2 pixels.
    float lod = clamp(log2(max(backdrop.blur, 1.0)) - 1.0, -1.0,
                      float(BACKDROP_LAST_LEVEL));
    // A bevel that bends light is polished, clear however frosted the top.
    if (backdrop.refraction > 0.0) {
      lod = mix(lod, -1.0, band);
    }
    float4 under;
    if (lod < 0.0) {
      under = mix(backdrop_frame(frame, seen),
                  backdrop_level(0, seen, level0, level1, level2, level3, level4, level5),
                  lod + 1.0);
    } else {
      uint below = uint(floor(lod));
      uint above = min(below + 1, BACKDROP_LAST_LEVEL);
      under = mix(
          backdrop_level(below, seen, level0, level1, level2, level3, level4, level5),
          backdrop_level(above, seen, level0, level1, level2, level3, level4, level5),
          lod - floor(lod));
    }
    under = mix(under, around, backdrop.average);
    // How much of the window under it is drawn: none where it's clear.
    drawn = under.a;
    color = backdrop_unmultiplied(under);
    // Brighter than SDR white (HDR video) shows as white.
    color = min(color, float3(1.0));
    float luma = dot(color, BACKDROP_LUMA);
    color = max(mix(float3(luma), color, backdrop.saturation), float3(0.0));
    color *= backdrop.brightness;
    float4 tint = hsla_to_rgba(backdrop.tint);
    color = mix(color, tint.rgb, tint.a);
    float band2 = band * band;
    float3 light = vivid * lit * backdrop.glow * band2 * BACKDROP_GLOW_INSIDE;
    // The rim of light, brightest where the edge faces the top left or the
    // bottom right.
    float facing = abs(dot(normal, float2(-0.70710678, -0.70710678)));
    float rim = backdrop.rim * band2 * band2 * band2 * (0.3 + 0.7 * facing * facing);
    light += mix(float3(1.0), vivid * lit, saturate(backdrop.glow)) * rim;
    color = saturate(color + light);
    // Where the window under it is clear, what's behind the window shows
    // through, sharp, darkened and tinted as what's drawn would be, with
    // the light along the edge: so much of it shows through.
    float through = saturate(backdrop.brightness * (1.0 - tint.a)) * (1.0 - drawn);
    float3 clear = tint.rgb * tint.a + light;
    float shown = 1.0 - through;
    if (shown <= 0.0) {
      return float4(0.0);
    }
    color = saturate((color * drawn + clear * (1.0 - drawn)) / shown);
    opaque = shown;
  }
  float inside = coverage * backdrop.opacity * opaque;
  float outside = halo * backdrop.opacity * (1.0 - inside);
  float alpha = inside + outside;
  if (alpha <= 0.0) {
    return float4(0.0);
  }
  return float4((color * inside + vivid * outside) / alpha, alpha);
}

// Plays: how much of the pixel at `position` a clip shape lets show, its
// `shape` numbered from 1 (0 for none, which lets it all show): as much of
// it as the shape's edges cover, or for an inverse one as much as they
// don't. See `ClipShape`.
float clip_shape_alpha(float2 position, uint shape,
                       constant ClipShape *clip_shapes,
                       constant ClipEdge *clip_edges,
                       constant uint *clip_bands) {
  float2 corner = floor(position);
  float shown = 1.0;
  // It and each it's within, out to the outermost, each numbered lower.
  uint at = shape;
  while (at != 0) {
    ClipShape clip = clip_shapes[at - 1];
    float2 origin = float2(clip.bounds.origin.x, clip.bounds.origin.y);
    float2 end = origin + float2(clip.bounds.size.width, clip.bounds.size.height);
    float covered = 0.0;
    if (all(corner + 1.0 > origin) && all(corner < end)) {
      // The edges its band crosses, the others covering none of its row.
      uint band = (uint)(corner.y - floor(origin.y)) / clip.rows;
      uint first = clip_bands[clip.bands + band];
      uint last = clip_bands[clip.bands + band + 1];
      float sum = 0.0;
      for (uint i = first; i < last; i++) {
        sum += clip_edge_right_of(clip_edges[clip_bands[i]], corner.x + 1.0, corner.y);
      }
      covered = min(abs(sum), 1.0);
    }
    shown *= clip.inverse != 0 ? 1.0 - covered : covered;
    at = clip.outer < at ? clip.outer : 0;
  }
  return shown;
}

// Plays: a sprite's corner, at `position` in device pixels, drawn through
// `projection`, numbered from 1, if it isn't 0 (see `Projection`): where
// it shows in clip space, as far off as it is, so what's sampled across
// the sprite is in perspective; and how far inside each edge of
// `clip_bounds` it shows.
Projected project(float2 position, uint projection,
                  constant ProjectionMatrix *projections,
                  Bounds_ScaledPixels clip_bounds,
                  constant Size_DevicePixels *viewport_size) {
  float w = 1.0;
  if (projection != 0) {
    ProjectionMatrix matrix = projections[projection - 1];
    float3 at = float3(position, 1.0);
    float3 across = float3(matrix.rows[0][0], matrix.rows[0][1], matrix.rows[0][2]);
    float3 down = float3(matrix.rows[1][0], matrix.rows[1][1], matrix.rows[1][2]);
    float3 far = float3(matrix.rows[2][0], matrix.rows[2][1], matrix.rows[2][2]);
    w = max(dot(far, at), matrix.least);
    position = float2(dot(across, at), dot(down, at)) / w;
  }
  float2 viewport = float2((float)viewport_size->width,
                           (float)viewport_size->height);
  float2 shown = position / viewport * float2(2., -2.) + float2(-1., 1.);
  float4 distance = float4(position.x - clip_bounds.origin.x,
                           clip_bounds.origin.x + clip_bounds.size.width - position.x,
                           position.y - clip_bounds.origin.y,
                           clip_bounds.origin.y + clip_bounds.size.height - position.y);
  return Projected{float4(shown * w, 0., w), distance};
}

// Plays: how much of the row of a pixel from `y` to `y + 1` is right of
// `edge` and left of `right`, the pixel's right side: positive where the
// edge goes down, negative where it goes up.
float clip_edge_right_of(ClipEdge edge, float right, float y) {
  float2 from = float2(edge.from.x, edge.from.y);
  float2 to = float2(edge.to.x, edge.to.y);
  float direction = 1.0;
  if (to.y < from.y) {
    float2 lower = from;
    from = to;
    to = lower;
    direction = -1.0;
  }
  float top = max(from.y, y);
  float bottom = min(to.y, y + 1.0);
  float height = bottom - top;
  if (height <= 0.0) {
    return 0.0;
  }
  // How far left of `right` the edge is down the row, found by how far
  // down it that is, which a slope too steep to hold can't give; what of
  // the pixel is right of it is that, no less than none and no more than
  // all of it.
  float across = to.x - from.x;
  float tall = to.y - from.y;
  float a = right - (from.x + across * ((top - from.y) / tall));
  float b = right - (from.x + across * ((bottom - from.y) / tall));
  float covered = abs(b - a) > 1e-6
    ? (clip_filled(b) - clip_filled(a)) / (b - a)
    : saturate((a + b) / 2.0);
  return direction * height * covered;
}

// Plays: the integral of how much of a pixel is covered `left` of its
// right side, none to all of it.
float clip_filled(float left) {
  if (left <= 0.0) {
    return 0.0;
  }
  if (left < 1.0) {
    return left * left / 2.0;
  }
  return left - 0.5;
}

// Plays: blurs (see `BlurLayer` in scene.rs). What's in one is drawn
// alone, blurred by `blur_pass_*` a kernel at a time, across then down,
// and laid over what's under it by `blur_lay_*`.

// A kernel's weights, its middle and up to 64 taps each way of it, padded
// to a multiple of four.
constant uint BLUR_PASS_WEIGHTS = 68;

// What a pass makes, in the viewport's pixels: its `region` (left, top,
// right and bottom), nothing past which is read; how far apart its taps
// are, across and down; how many each way of the middle; and their
// weights, from the middle out. As `BlurPassParams` in Rust.
struct BlurPassParams {
  float4 region;
  float2 step;
  uint taps;
  uint pad;
  float weights[BLUR_PASS_WEIGHTS];
};

// Where a blur's laid, in the viewport's pixels (left, top, right and
// bottom), and the clip shape it's laid within. As `BlurLayParams` in
// Rust.
struct BlurLayParams {
  float4 region;
  uint clip_shape;
  uint pad[3];
};

struct BlurVertexOutput {
  float4 position [[position]];
};

// A corner of `region`, in the viewport's pixels, in clip space.
BlurVertexOutput blur_region_vertex(float2 unit_vertex, float4 region,
                                    constant Size_DevicePixels *viewport_size) {
  float2 size = float2(viewport_size->width, viewport_size->height);
  float2 position = mix(region.xy, region.zw, unit_vertex);
  return BlurVertexOutput{
      float4(position / size * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0)};
}

vertex BlurVertexOutput blur_pass_vertex(
    uint unit_vertex_id [[vertex_id]],
    constant float2 *unit_vertices [[buffer(BlurPassInputIndex_Vertices)]],
    constant BlurPassParams *params [[buffer(BlurPassInputIndex_Params)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(BlurPassInputIndex_ViewportSize)]]) {
  return blur_region_vertex(unit_vertices[unit_vertex_id], params->region,
                            viewport_size);
}

// Each tap's texel times its weight, none past the region.
fragment float4 blur_pass_fragment(
    BlurVertexOutput input [[stage_in]],
    constant BlurPassParams *params [[buffer(BlurPassInputIndex_Params)]],
    texture2d<float> source [[texture(BlurPassInputIndex_Source)]]) {
  float2 pixel = floor(input.position.xy);
  int taps = int(params->taps);
  float4 sum = float4(0.0);
  for (int i = -taps; i <= taps; i++) {
    float2 at = pixel + params->step * float(i);
    if (all(at >= params->region.xy) && all(at < params->region.zw)) {
      sum += source.read(uint2(at)) * params->weights[abs(i)];
    }
  }
  return sum;
}

vertex BlurVertexOutput blur_lay_vertex(
    uint unit_vertex_id [[vertex_id]],
    constant float2 *unit_vertices [[buffer(BlurLayInputIndex_Vertices)]],
    constant BlurLayParams *params [[buffer(BlurLayInputIndex_Params)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(BlurLayInputIndex_ViewportSize)]]) {
  return blur_region_vertex(unit_vertices[unit_vertex_id], params->region,
                            viewport_size);
}

// What's blurred, premultiplied, as much as its clip shape shows it. What's
// drawn over what's drawn in it adds up its alpha, so past all of it.
fragment float4 blur_lay_fragment(
    BlurVertexOutput input [[stage_in]],
    constant BlurLayParams *params [[buffer(BlurLayInputIndex_Params)]],
    texture2d<float> blurred [[texture(BlurLayInputIndex_Source)]],
    constant ClipShape *clip_shapes [[buffer(BlurLayInputIndex_ClipShapes)]],
    constant ClipEdge *clip_edges [[buffer(BlurLayInputIndex_ClipEdges)]],
    constant uint *clip_bands [[buffer(BlurLayInputIndex_ClipBands)]]) {
  float4 color = blurred.read(uint2(input.position.xy));
  float shown = clip_shape_alpha(input.position.xy, params->clip_shape,
                                 clip_shapes, clip_edges, clip_bands);
  return float4(color.rgb, min(color.a, 1.0)) * shown;
}

// Plays: `color`, unmultiplied, premultiplied.
float4 premultiplied(float4 color) {
  return float4(color.rgb * color.a, color.a);
}

// Plays: shapes (see `BlurLayer` and `Grown` in scene.rs). What's in one is
// drawn alone, each pixel the most of what's drawn over it, premultiplied,
// grown by `grow_pass_*` an ellipse at a time, cut out by what's drawn over
// it then, which takes away as much of it as it covers, and blurred and
// laid over what's under it as a blur is.

// What a pass grows, in the viewport's pixels: its `region` (left, top,
// right and bottom), nothing past which is read, and how far it grows it
// across and down. As `GrowPassParams` in Rust.
struct GrowPassParams {
  float4 region;
  float2 grown;
  float2 pad;
};

vertex BlurVertexOutput grow_pass_vertex(
    uint unit_vertex_id [[vertex_id]],
    constant float2 *unit_vertices [[buffer(BlurPassInputIndex_Vertices)]],
    constant GrowPassParams *params [[buffer(BlurPassInputIndex_Params)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(BlurPassInputIndex_ViewportSize)]]) {
  return blur_region_vertex(unit_vertices[unit_vertex_id], params->region,
                            viewport_size);
}

// The most of what's within an ellipse `grown` wide across and down of each
// pixel, none past the region, as Plays' raster grows shapes: of each row
// it reaches, all of it within it, and the pixels just past it as far as it
// reaches them; of a row past its top or bottom, as much as it reaches it.
// Of what's as much, the first.
fragment float4 grow_pass_fragment(
    BlurVertexOutput input [[stage_in]],
    constant GrowPassParams *params [[buffer(BlurPassInputIndex_Params)]],
    texture2d<float> source [[texture(BlurPassInputIndex_Source)]]) {
  float2 pixel = floor(input.position.xy);
  float4 region = params->region;
  float across = params->grown.x;
  float down = params->grown.y;
  float4 most = float4(0.0);
  int rows = int(ceil(down));
  for (int row = 0; row <= rows && most.a < 1.0; row++) {
    float half_width = 0.0;
    float weight = 1.0;
    if (float(row) <= down) {
      float tall = down > 0.0 ? float(row) / down : 0.0;
      half_width = across * sqrt(max(1.0 - tall * tall, 0.0));
    } else {
      weight = max(down + 1.0 - float(row), 0.0);
    }
    if (weight <= 0.0) {
      continue;
    }
    float whole = floor(half_width);
    float part = half_width - whole;
    int reach = int(whole) + (part > 0.0 ? 1 : 0);
    for (int side = -1; side <= 1; side += 2) {
      float y = pixel.y + float(side * row);
      if ((row == 0 && side > 0) || y < region.y || y >= region.w) {
        continue;
      }
      for (int i = -reach; i <= reach; i++) {
        float x = pixel.x + float(i);
        if (x < region.x || x >= region.z) {
          continue;
        }
        float scale = weight * (float(abs(i)) > whole ? part : 1.0);
        float4 texel = source.read(uint2(uint(x), uint(y))) * scale;
        if (texel.a > most.a) {
          most = texel;
        }
      }
    }
  }
  return most;
}
