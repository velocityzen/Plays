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

#[test]
fn the_front_blocks_name_glows_as_glow_panels_do_in_the_accent_through_no_glass() {
    let glow = backdrop::for_look(PanelLook::Glow).unwrap();
    let accent = gpui::hsla(0.6, 0.8, 0.5, 1.);
    let name = backdrop::front_name(accent);
    assert_eq!((name.glow, name.edge), (glow.glow, glow.edge));
    assert!(
        name.halo > gpui::px(0.) && name.halo < glow.halo,
        "a halo nearer a line than a panel's: {:?}",
        name.halo
    );
    assert_eq!(name.glow_color, accent);
    assert_eq!(
        gpui::BackdropStyle {
            glow: 0.,
            glow_color: gpui::Hsla::transparent_black(),
            halo: gpui::px(0.),
            edge: gpui::px(0.),
            ..name
        },
        gpui::BackdropStyle::default(),
        "the picture under it as it is"
    );
}

/// How the name of the block in front glows, drawn off screen by the
/// renderer windows use on macOS (Linux's has the same shaders in WGSL).
#[cfg(target_os = "macos")]
#[path = "theme+macos.rs"]
mod glows;
