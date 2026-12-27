use super::Framing;

impl Framing {
    /// Returns the width and height of the visible part of the turned picture,
    /// as fractions of it. The part is centered.
    pub fn kept(&self) -> (f32, f32) {
        self.kept
    }
}
