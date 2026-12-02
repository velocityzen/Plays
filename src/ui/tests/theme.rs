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
