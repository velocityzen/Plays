use gpui::prelude::*;
use gpui::{Bounds, Context, TestAppContext, VisualizerShader, Window, div, point, px, red};

use super::speaker;

/// A speaker at 0.3 in a block drawn half see-through.
struct Faded;

impl Render for Faded {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .opacity(0.5)
            .child(speaker(0.3, red().opacity(0.8)))
    }
}

/// It fills what it's in, in its color, as see-through as that and what
/// it's in together.
#[gpui::test]
fn a_speaker_is_as_see_through_as_what_its_in(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Faded);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let (painted, viewport) =
        cx.update(|window, _| (window.painted_visualizers(), window.viewport_size()));
    assert_eq!(
        painted,
        [(
            Bounds::new(point(px(0.), px(0.)), viewport),
            VisualizerShader::Speaker { level: 0.3 },
            red().opacity(0.4)
        )]
    );
}

/// The speaker, drawn off screen by the renderer windows use on macOS
/// (Linux's has the same shader in WGSL), at a point a pixel.
#[cfg(target_os = "macos")]
#[path = "visualizer+macos.rs"]
mod drawn;
