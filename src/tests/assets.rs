use super::*;

/// An icon left out of `icons!` draws as nothing.
#[test]
fn every_icon_is_built_in() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".svg").map(str::to_owned)
        })
        .collect();
    names.sort();
    assert!(!names.is_empty());
    for name in names {
        assert!(
            Assets.load(&format!("icons/{name}.svg")).unwrap().is_some(),
            "assets/icons/{name}.svg isn't in `icons!`"
        );
    }
}

#[test]
fn the_logo_is_built_in() {
    let logo = Assets.load(LOGO).unwrap().expect("the logo");
    assert!(logo.starts_with(b"<svg"), "assets/icon.svg");
}

/// Some versions of macOS cut an icon's layer at the bounds of its paths,
/// which leave out a stroke's width: a line there loses half of it.
#[test]
fn the_app_icon_has_no_strokes_for_macos_to_cut() {
    let icon = Assets
        .load("icons/app-glyph.svg")
        .unwrap()
        .expect("the icon");
    let icon = std::str::from_utf8(&icon).unwrap();
    assert!(
        !icon.contains("stroke="),
        "assets/AppIcon.icon has a stroke"
    );
    // What script/bundle-macos gives each icon color's glyph its color by.
    assert_eq!(icon.matches("fill=\"#FFFFFF\"").count(), 1);
}
