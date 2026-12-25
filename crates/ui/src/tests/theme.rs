use super::*;

#[test]
fn a_menu_under_a_medium_button_opens_a_menus_gap_below_it() {
    assert_eq!(settings::MENU_TOP, controls::HEIGHT[1] + menu::GAP);
}

#[test]
fn glow_is_glass_whose_edge_glows() {
    for dark in [true, false] {
        let glass = backdrop::for_look(PanelLook::Glass, dark).unwrap();
        let glow = backdrop::for_look(PanelLook::Glow, dark).unwrap();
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
}

#[test]
fn the_light_along_a_panels_edge_is_half_as_strong_on_black() {
    for look in [PanelLook::Frosted, PanelLook::Glass, PanelLook::Glow] {
        let rim = |dark| backdrop::for_look(look, dark).unwrap().rim;
        assert!(rim(true) > 0., "{look:?} has one in dark mode too");
        assert_eq!(rim(true) * 2., rim(false), "{look:?}");
    }
    for dark in [true, false] {
        assert_eq!(backdrop::for_look(PanelLook::Tint, dark).unwrap().rim, 0.);
    }
}

#[test]
fn panels_have_whats_behind_a_see_through_window_blurred_or_under_glass_by_their_look() {
    for dark in [true, false] {
        let behind = |look| backdrop::for_look(look, dark).map(|style| style.behind);
        assert_eq!(behind(PanelLook::Plain), None);
        assert_eq!(behind(PanelLook::Frosted), Some(gpui::Behind::Blurred));
        assert_eq!(behind(PanelLook::Glass), Some(gpui::Behind::Glass));
        assert_eq!(behind(PanelLook::Glow), Some(gpui::Behind::Glass));
        assert_eq!(behind(PanelLook::Tint), Some(gpui::Behind::Blurred));
    }
}

const LOOKS: [PanelLook; 5] = [
    PanelLook::Plain,
    PanelLook::Frosted,
    PanelLook::Glass,
    PanelLook::Glow,
    PanelLook::Tint,
];

/// How much brighter one color is than another, as WCAG 2 has it: 1 for
/// the same, up to 21.
fn contrast(a: Hsla, b: Hsla) -> f32 {
    let light = |part: f32| match part {
        ..=0.04045 => part / 12.92,
        _ => ((part + 0.055) / 1.055).powf(2.4),
    };
    let light = |color: Hsla| {
        let color = color.to_rgb();
        0.2126 * light(color.r) + 0.7152 * light(color.g) + 0.0722 * light(color.b)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// A panel drawn so, over a picture of one gray, `picture`.
fn panel(look: PanelLook, dark: bool, picture: f32) -> Hsla {
    let (brightness, tint) = backdrop::for_look(look, dark)
        .map_or((1., backdrop::plain(dark)), |style| {
            (style.brightness, style.tint)
        });
    gpui::hsla(0., 0., picture * brightness, 1.).blend(tint)
}

/// A menu in a window is over the window's own text.
#[test]
fn a_windows_text_shows_through_a_plain_panel_too_faint_to_read() {
    for dark in [true, false] {
        let palette = Palette::standard(dark);
        let window = palette.background;
        let through = |under: Hsla| under.blend(backdrop::plain(dark));
        let faint = contrast(through(window.blend(palette.text)), through(window));
        assert!((1.01..1.5).contains(&faint), "dark {dark}: {faint}");
    }
}

/// The theme's text on a panel, over the picture it reads worst on: white
/// in dark mode, black in light mode.
#[test]
fn text_reads_on_every_look_over_any_picture() {
    for dark in [true, false] {
        let picture = if dark { 1. } else { 0. };
        let palette = Palette::standard(dark);
        for look in LOOKS {
            let panel = panel(look, dark, picture);
            for (what, color, least) in [
                ("text", palette.text, 4.),
                ("muted text", palette.text_muted, 2.5),
            ] {
                let contrast = contrast(panel.blend(color), panel);
                assert!(
                    contrast >= least,
                    "{look:?}, dark {dark}: {what} at {contrast} on {panel}"
                );
            }
        }
    }
}

/// The row picked is see-through, over any picture, and white reads on it
/// as on no less than a large control must have it, 3 to 1.
#[test]
fn white_reads_on_a_see_through_selection_on_every_look_over_any_picture() {
    for dark in [true, false] {
        let theme = Theme::new("".into(), Palette::standard(dark), dark);
        assert!(theme.selection.a < theme.accent.a, "dark {dark}");
        for (look, picture) in LOOKS.into_iter().flat_map(|look| [(look, 0.), (look, 1.)]) {
            let row = panel(look, dark, picture).blend(theme.selection);
            let contrast = contrast(gpui::white(), row);
            assert!(
                contrast >= 3.,
                "{look:?}, dark {dark}, over {picture}: {contrast}"
            );
        }
    }
}

#[test]
fn the_front_blocks_name_glows_as_glow_panels_do_in_the_accent_through_no_glass() {
    let glow = backdrop::for_look(PanelLook::Glow, true).unwrap();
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

/// On Linux, the UI's font is the first installed of those it's picked
/// from, whatever order they're installed in.
#[test]
fn the_ui_font_is_the_first_preferred_font_installed() {
    let installed = ["Arial", "DejaVu Sans", "Noto Sans", "Ubuntu"].map(SharedString::from);
    assert_eq!(pick_installed(&installed), "Noto Sans");
}

/// With none of them installed, it's the first font installed, and with
/// no fonts at all, the system's.
#[test]
fn with_no_preferred_font_the_ui_font_is_the_first_installed_or_the_systems() {
    let installed = ["Comic Neue", "Zapfino"].map(SharedString::from);
    assert_eq!(pick_installed(&installed), "Comic Neue");
    assert_eq!(pick_installed(&[]), ".SystemUIFont");
}

/// The UI's font is found by its own name, as subtitles find the font
/// they name: one installed, not one of the fonts gpui falls back to,
/// which it lists whether they're installed or not.
#[test]
fn the_ui_font_is_installed() {
    let cx = gpui::TestAppContext::with_native_text();
    let (picked, found) = cx.update(|cx| {
        let picked = pick_ui_font(cx);
        let found = cx
            .text_system()
            .font_id(&gpui::font(picked.clone()))
            .is_ok();
        (picked, found)
    });
    assert!(found, "{picked} isn't installed");
}

#[test]
fn over_the_systems_material_a_window_has_no_color_on_macos_and_elsewhere_lets_a_blur_through() {
    for dark in [true, false] {
        let theme = Theme::new("".into(), Palette::standard(dark), dark);
        let over = theme.over_material();
        if cfg!(target_os = "macos") {
            assert_eq!(over.a, 0.);
        } else {
            assert_eq!(gpui::Hsla { a: 1., ..over }, theme.background);
            // Enough of it for the text to read over any picture.
            assert!(over.a >= 0.75 && over.a < 1., "{over:?}");
        }
    }
}
