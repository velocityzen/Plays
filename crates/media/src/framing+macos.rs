use super::Framing;

impl Framing {
    /// The part of the turned picture kept, across and down, centered.
    pub fn kept(&self) -> (f32, f32) {
        self.kept
    }
}
