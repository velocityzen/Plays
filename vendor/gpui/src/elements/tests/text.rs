//! Plays: the color text is drawn in while the mouse is over what it's in.

use crate::{
    Context, HighlightStyle, Hsla, InteractiveElement, IntoElement, Modifiers, ParentElement,
    Render, Styled, StyledText, TestAppContext, VisualTestContext, Window, blue, div, green, point,
    px, red,
};

/// A row 20 pixels high, its text green, or red while hovered: one text all
/// in the row's color, one that ends in blue, and one all blue.
struct Row;

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let in_blue = |text: &'static str, from: usize| {
            let own = HighlightStyle {
                color: Some(blue()),
                ..Default::default()
            };
            StyledText::new(text).with_highlights([(from..text.len(), own)])
        };
        div().size_full().child(
            div()
                .id("row")
                .h(px(20.))
                .w_full()
                .flex()
                .text_color(green())
                .hover(|style| style.text_color(red()))
                .child("Round")
                .child(in_blue("Mixed", 2))
                .child(in_blue("Own", 0)),
        )
    }
}

/// The color each text starts in, once the mouse is `y` pixels down.
fn colors_at(y: f32, cx: &mut VisualTestContext) -> Vec<Hsla> {
    cx.simulate_mouse_move(point(px(5.), px(y)), None, Modifiers::none());
    // Drawn twice, as text keeps the color it was drawn in last.
    for _ in 0..2 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    let colors = cx.update(|window, _| window.painted_text_colors());
    colors.into_iter().map(|(_, color)| color).collect()
}

#[crate::test]
fn a_hovers_text_color_reaches_its_text_but_for_what_has_a_color_of_its_own(
    cx: &mut TestAppContext,
) {
    let (_, cx) = cx.add_window_view(|_, _| Row);
    let (out, over) = (vec![green(), green(), blue()], vec![red(), red(), blue()]);
    assert_eq!(colors_at(50., cx), out, "the mouse elsewhere");
    assert_eq!(colors_at(10., cx), over, "the mouse on it");
    assert_eq!(colors_at(50., cx), out, "gone again");
}
