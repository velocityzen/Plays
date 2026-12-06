use super::*;

#[test]
fn a_menu_under_a_medium_button_opens_a_menus_gap_below_it() {
    assert_eq!(settings::MENU_TOP, controls::HEIGHT[1] + menu::GAP);
}

#[test]
fn glow_is_glass_whose_edge_glows() {
    let glass = backdrop::for_look(PanelLook::Glass).unwrap();
    let glow = backdrop::for_look(PanelLook::Glow).unwrap();
    assert!(glow.rim > glass.rim && glow.glow > 0. && glow.halo > gpui::px(0.));
    assert_eq!(
        gpui::BackdropStyle {
            rim: glass.rim,
            glow: glass.glow,
            halo: glass.halo,
            ..glow
        },
        glass
    );
}

#[test]
fn panels_have_whats_behind_a_see_through_window_blurred_or_under_glass_by_their_look() {
    let behind = |look| backdrop::for_look(look).map(|style| style.behind);
    assert_eq!(behind(PanelLook::Plain), None);
    assert_eq!(behind(PanelLook::Frosted), Some(gpui::Behind::Blurred));
    assert_eq!(behind(PanelLook::Glass), Some(gpui::Behind::Glass));
    assert_eq!(behind(PanelLook::Glow), Some(gpui::Behind::Glass));
    assert_eq!(behind(PanelLook::Tint), Some(gpui::Behind::Blurred));
}
