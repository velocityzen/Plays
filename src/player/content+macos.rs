use gpui::{Bounds, ContentTransform, Pixels, Window};

use crate::media::picture::Frame;

/// `frame` drawn at `shown`, its surface as it is.
pub fn paint(window: &mut Window, shown: Bounds<Pixels>, frame: Frame, content: ContentTransform) {
    window.paint_surface_with_content(shown, frame.for_drawing(), content);
}
