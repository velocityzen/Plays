//! Plays: how a picture drawn bigger than its texture fills the screen
//! pixels between its texels (see `Window::paint_image_upscaled`).

/// Plays: how a picture drawn bigger than its texture fills the screen
/// pixels between its texels. One drawn smaller is mixed smoothly, however
/// it's scaled up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Upscaling {
    /// Mixed from the texels around each screen pixel, softly.
    #[default]
    Smooth = 0,
    /// Each texel a block of its own, edges mixed over a screen pixel, so
    /// blocks look as wide as each other at any scale.
    Sharp = 1,
    /// Each screen pixel the texel it falls in: blocks with hard edges,
    /// some a screen pixel wider than others where the scale isn't whole.
    Nearest = 2,
}

#[cfg(test)]
#[path = "tests/upscaling.rs"]
mod tests;
