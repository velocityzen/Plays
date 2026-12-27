use gpui::{App, Pixels, Size, Window};

/// Returns `None`. The caller then uses the size of the screen, minus a margin
/// for panels and docks.
pub fn room(_: &Window) -> Option<Size<Pixels>> {
    None
}

/// Returns `false`. The caller then resizes the window with gpui.
pub fn set_content_size(_: &Window, _: Size<Pixels>, _: &App) -> bool {
    false
}
