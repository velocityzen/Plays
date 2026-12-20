// Plays: see `ContentTransform`.
struct ContentTransform {
    origin: vec2<f32>,
    across: vec2<f32>,
    down: vec2<f32>,
}

// Plays: where a point of a sprite, in fractions of its size, samples its
// texture.
fn content_position(unit_vertex: vec2<f32>, content: ContentTransform) -> vec2<f32> {
    return content.origin + unit_vertex.x * content.across + unit_vertex.y * content.down;
}
