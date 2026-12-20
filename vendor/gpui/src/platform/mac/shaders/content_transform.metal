// Plays: where a point of a sprite, in fractions of its size, samples its
// texture (see `ContentTransform`).
float2 content_position(float2 unit_vertex, ContentTransform content) {
  return float2(content.origin[0], content.origin[1]) +
         unit_vertex.x * float2(content.across[0], content.across[1]) +
         unit_vertex.y * float2(content.down[0], content.down[1]);
}
