use super::*;

fn renderer() -> SvgRenderer {
    SvgRenderer::new(Arc::new(()))
}

/// How many of `pixmap`'s pixels are drawn on.
fn drawn(pixmap: &Pixmap) -> usize {
    pixmap.pixels().iter().filter(|p| p.alpha() > 0).count()
}

#[test]
fn an_svg_is_drawn_at_the_size_asked() {
    let square = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
    let size = Size::new(DevicePixels(40), DevicePixels(40));
    let pixmap = renderer()
        .render_pixmap(square, SvgSize::Size(size))
        .unwrap();
    assert_eq!((pixmap.width(), pixmap.height()), (40, 40));
    assert_eq!(drawn(&pixmap), 40 * 40);
    let pixmap = renderer()
        .render_pixmap(square, SvgSize::ScaleFactor(0.5))
        .unwrap();
    assert_eq!((pixmap.width(), pixmap.height()), (5, 5));
}

/// Text is drawn in the system's fonts, found once it needs them.
#[test]
fn text_is_drawn_in_the_systems_fonts() {
    let mut fonts = usvg::fontdb::Database::new();
    fonts.load_system_fonts();
    if fonts.is_empty() {
        eprintln!("no system fonts here: text can't be drawn");
        return;
    }
    let text = br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="60"><text x="5" y="50" font-family="sans-serif" font-size="48">Ag</text></svg>"#;
    let pixmap = renderer()
        .render_pixmap(text, SvgSize::ScaleFactor(1.0))
        .unwrap();
    assert!(drawn(&pixmap) > 100, "{} pixels drawn", drawn(&pixmap));
}

/// What isn't an SVG, or is drawn at no size, isn't drawn.
#[test]
fn what_isnt_an_svg_or_has_no_size_isnt_drawn() {
    assert!(
        renderer()
            .render_pixmap(b"not an svg", SvgSize::ScaleFactor(1.0))
            .is_err()
    );
    let square = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
    assert!(matches!(
        renderer().render_pixmap(square, SvgSize::ScaleFactor(0.0)),
        Err(usvg::Error::InvalidSize)
    ));
}
