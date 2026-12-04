use gpui::{Bounds, ContentTransform, Pixels, Window};

use crate::media::hdr::ToneMapping;
use crate::media::picture::Frame;

/// `frame` drawn at `shown`, its surface as it is, HDR tone mapped as
/// `tone` says.
pub fn paint(
    window: &mut Window,
    shown: Bounds<Pixels>,
    frame: Frame,
    tone: ToneMapping,
    content: ContentTransform,
) {
    window.paint_surface_with_content(shown, frame.for_drawing(tone), content);
}
