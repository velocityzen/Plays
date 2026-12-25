//! What a menu's row is drawn in while it's lit, on a menu of a few.

use gpui::prelude::*;
use gpui::{Background, Context, Hsla, TestAppContext, VisualTestContext, Window, div, px, white};

use super::MenuRow;
use crate::components::Panel;
use crate::testing::{find, hover, set_up};
use crate::theme::controls::SECONDARY;
use crate::theme::{Look, PanelLook, Theme, ThemeMode};

const ROWS: [&str; 3] = ["clicked", "keys-on-it", "only-says"];

/// A menu of a row that can be clicked, one the keys are on, and one that
/// does nothing.
struct Menu;

impl Render for Menu {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let [clicked, keys, says] = ROWS;
        div().size_full().child(
            Panel::menu()
                .w(px(200.))
                .child(
                    MenuRow::new(clicked, clicked)
                        .detail("detail")
                        .on_click(|_, _, _| {}),
                )
                .child(MenuRow::new(keys, keys).lit(true).on_click(|_, _, _| {}))
                .child(MenuRow::new(says, says)),
        )
    }
}

/// The rows filled with the theme's selection, each with white text.
fn lit(cx: &mut VisualTestContext) -> Vec<&'static str> {
    let selection = cx.update(|window, cx| Theme::get(window, cx).selection);
    let (quads, texts) =
        cx.update(|window, _| (window.painted_quads(), window.painted_text_colors()));
    let white_text =
        |row: &str| (texts.iter()).any(|(text, color)| text.as_ref() == row && *color == white());
    ROWS.into_iter()
        .filter(|row| {
            let at = find(cx, row);
            let filled = quads.contains(&(at, Background::from(selection)));
            assert_eq!(
                filled,
                white_text(row),
                "{row}: white on the selection only"
            );
            filled
        })
        .collect()
}

/// The color the first row's detail is in.
fn detail(cx: &mut VisualTestContext) -> Hsla {
    let texts = cx.update(|window, _| window.painted_text_colors());
    let detail = texts.into_iter().find(|(text, _)| text == "detail");
    detail.expect("its detail").1
}

#[gpui::test]
fn a_row_lights_in_the_selection_color_hovered_or_with_the_keys_on_it(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (_, cx) = cx.add_window_view(|_, _| Menu);
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        cx.update(|_, cx| {
            Look {
                mode,
                panels: PanelLook::Frosted,
            }
            .set(cx)
        });
        hover(cx, "clicked");
        assert_eq!(lit(cx), ["clicked", "keys-on-it"], "{mode:?}");
        assert_eq!(detail(cx), white().opacity(SECONDARY), "{mode:?}");
        hover(cx, "only-says");
        assert_eq!(lit(cx), ["keys-on-it"], "{mode:?}: one that does nothing");
        let muted = cx.update(|window, cx| Theme::get(window, cx).text_muted);
        assert_eq!(detail(cx), muted, "{mode:?}");
    }
}
