//! Plays: how a window says what text it drew.

use super::*;
use crate::{
    Context, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    StyledText, TestAppContext, blue, div, green, point, px, red, size,
};

/// Lines of text: one in a box that clips it, red then blue, a row 20
/// pixels high; one in a row 40 high, green, clipped to the window; and one
/// cut short to fit 30 pixels. The no-op text system's letters are 6
/// pixels wide at a size of 10. None at all once it's `hidden`.
struct Lines {
    hidden: bool,
}

impl Render for Lines {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if self.hidden {
            return div().size_full();
        }
        let colored = |color| HighlightStyle {
            color: Some(color),
            ..Default::default()
        };
        let one = StyledText::new("One")
            .with_highlights([(0..1, colored(red())), (1..3, colored(blue()))]);
        div()
            .size_full()
            .text_size(px(10.))
            .child(
                div()
                    .id("clipped")
                    .absolute()
                    .left(px(20.))
                    .top(px(10.))
                    .w(px(100.))
                    .h(px(30.))
                    .overflow_hidden()
                    .line_height(px(20.))
                    .child(one),
            )
            .child(
                div()
                    .absolute()
                    .left(px(20.))
                    .top(px(50.))
                    .line_height(px(40.))
                    .text_color(green())
                    .child("Two"),
            )
            .child(
                div()
                    .absolute()
                    .left(px(20.))
                    .top(px(100.))
                    .w(px(30.))
                    .line_height(px(20.))
                    .truncate()
                    .child("Truncated"),
            )
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// The window says each line of text it drew: its bounds as it reads on
/// screen, after any truncation, what it's clipped to, where its baseline
/// is, and the color it starts in. A baseline is the font's ascent below
/// half of what the row leaves around its ascent and descent: 1.025 and
/// -0.275 of the no-op text system's size. Once it draws none, it says so,
/// frame after frame.
#[crate::test]
fn the_window_says_each_line_of_text_it_drew(cx: &mut TestAppContext) {
    let (lines, cx) = cx.add_window_view(|_, _| Lines { hidden: false });
    cx.run_until_parked();
    cx.update(|window, _| {
        let viewport = Bounds::new(Point::default(), window.viewport_size());
        let painted = window.painted_text();
        let texts: Vec<_> = painted.iter().map(|(text, _)| text.to_string()).collect();
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert_eq!(&texts[..2], ["One", "Two"]);
        assert!(texts[2].ends_with('…') && texts[2].len() < "Truncated".len() + 3);
        assert_eq!(painted[0].1, rect(20., 10., 18., 20.));
        assert_eq!(painted[1].1, rect(20., 50., 18., 40.));
        assert!(painted[2].1.size.width <= px(30.), "{:?}", painted[2].1);

        let clips = window.painted_text_clips();
        assert_eq!(clips[0], ("One".into(), rect(20., 10., 100., 30.)));
        assert_eq!(clips[1], ("Two".into(), viewport));

        let baselines = window.painted_text_baselines();
        // (20 - 10.25 + 2.75) / 2 + 10.25, then (40 - 7.5) / 2 + 10.25.
        assert_eq!(baselines[0], ("One".into(), px(10. + 16.5)));
        assert_eq!(baselines[1], ("Two".into(), px(50. + 26.5)));

        let colors = window.painted_text_colors();
        assert_eq!(colors[0], ("One".into(), red()));
        assert_eq!(colors[1], ("Two".into(), green()));
    });

    // Two frames: a window draws into the frame it drew the one before.
    for _ in 0..2 {
        lines.update(cx, |lines, cx| {
            lines.hidden = true;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, _| {
            assert_eq!(window.painted_text(), []);
            assert_eq!(window.painted_text_clips(), []);
            assert_eq!(window.painted_text_baselines(), []);
            assert_eq!(window.painted_text_colors(), []);
        });
    }
}
