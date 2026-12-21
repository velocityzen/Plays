use std::path::PathBuf;

use super::*;

/// The SVG `svg` read without fonts.
fn read(svg: &str) -> usvg::Tree {
    usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap()
}

#[test]
fn a_glyph_is_on_the_page_above_the_label() {
    for kind in [Kind::Video, Kind::Audio] {
        for (label, below) in [(None, BOTTOM), (Some("WEBM"), 170.0)] {
            let tree = read(&svg(kind, label, "Fira Sans").unwrap());
            // The page, its fold, and the glyph; the label needs a font.
            let parts = tree.root().children();
            assert_eq!(parts.len(), 3, "{kind:?} {label:?}");
            let glyph = parts[2].abs_stroke_bounding_box().unwrap();
            assert!(
                glyph.left() > LEFT && glyph.right() < RIGHT,
                "{kind:?} {glyph:?}"
            );
            assert!(
                glyph.top() > TOP + 20.0 && glyph.bottom() < below,
                "{kind:?} {glyph:?}"
            );
            let middle = f32::midpoint(glyph.left(), glyph.right());
            assert!((middle - SIZE / 2.0).abs() < 0.01, "{kind:?} {glyph:?}");
        }
    }
}

#[test]
fn the_label_is_in_the_family_at_the_bottom() {
    let svg = svg(Kind::Audio, Some("FLAC"), "Fira Code").unwrap();
    let text = svg.lines().find(|line| line.starts_with("<text")).unwrap();
    assert!(text.contains(r#"font-family="Fira Code""#), "{text}");
    assert!(text.ends_with(">FLAC</text>"), "{text}");
}

#[test]
fn a_glyph_is_white() {
    for kind in [Kind::Video, Kind::Audio] {
        let svg = svg(kind, None, "Fira Sans").unwrap();
        let tree = read(&svg);
        let mut painted = Vec::new();
        paints(tree.root(), &mut painted);
        // The page's gradient, the fold's white, and the glyph's white.
        assert!(painted.len() >= 3, "{kind:?} {painted:?}");
        assert!(
            painted[2..].iter().all(|p| *p == "#ffffff"),
            "{kind:?} {painted:?}"
        );
    }
}

/// The colors the paths in `group` are filled or stroked with, in order.
fn paints(group: &usvg::Group, painted: &mut Vec<String>) {
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => paints(group, painted),
            usvg::Node::Path(path) => {
                let fill = path.fill().map(usvg::Fill::paint);
                let stroke = path.stroke().map(usvg::Stroke::paint);
                for paint in fill.into_iter().chain(stroke) {
                    painted.push(match paint {
                        usvg::Paint::Color(c) => {
                            format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue)
                        }
                        _ => "a gradient".to_owned(),
                    });
                }
            }
            _ => {}
        }
    }
}

/// macOS's Arial, if this machine has it.
fn arial() -> Option<PathBuf> {
    let path = PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf");
    if path.exists() {
        Some(path)
    } else {
        test_skipped::skip(
            test_skipped::Need::Fonts,
            &format!("no {} here", path.display()),
        );
        None
    }
}

/// A label is written in the font named, as outlines, so the icon needs
/// no font.
#[test]
fn a_label_is_outlined_in_the_font_named() {
    let Some(arial) = arial() else {
        return;
    };
    let labels = Labels::find(Some(&arial)).unwrap();
    assert_eq!(labels.family(), "Arial");
    let icon = labels.icon(Kind::Video, Some("MKV")).unwrap();
    assert!(!icon.contains("<text"), "{icon}");
    // The page, its fold, the glyph, and the label, read without fonts.
    assert_eq!(read(&icon).root().children().len(), 4, "{icon}");
}

/// A font that isn't there, or a file that isn't a font, is said so.
#[test]
fn a_font_not_there_or_not_a_font_is_said_so() {
    let missing = std::env::temp_dir().join("file-types-no-such-font.ttf");
    let said = Labels::find(Some(&missing)).err().unwrap();
    assert!(said.contains("file-types-no-such-font.ttf"), "{said}");
    let not_a_font = std::env::temp_dir().join(format!("file-types-{}.ttf", std::process::id()));
    std::fs::write(&not_a_font, "not a font").unwrap();
    let said = Labels::find(Some(&not_a_font)).err();
    std::fs::remove_file(&not_a_font).unwrap();
    assert!(said.is_some_and(|said| said.contains("--font")));
}
