use gpui::{App, Pixels, Size, Window};

/// None: the display's size, less the desktop's panels and docks, is the
/// room there is.
pub fn room(_: &Window) -> Option<Size<Pixels>> {
    None
}

/// No: the window is resized as gpui resizes it.
pub fn set_content_size(_: &Window, _: Size<Pixels>, _: &App) -> bool {
    false
}
