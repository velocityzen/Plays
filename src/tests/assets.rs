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

/// Every line of the logo, in the square the menu bar gives it.
#[test]
fn the_menu_bars_icon_is_the_whole_logo() {
    let icon = Assets.load(MENU_BAR_ICON).unwrap().expect("the icon");
    let icon = std::str::from_utf8(&icon).unwrap();
    assert!(icon.starts_with("<svg"), "assets/menu-bar.svg");
    let of = |name: &str| {
        let (_, rest) = icon.split_once(&format!(" {name}=\"")).unwrap();
        rest.split_once('"').unwrap().0
    };
    let sides: Vec<&str> = of("viewBox").split(' ').collect();
    assert_eq!(sides[2], sides[3], "{sides:?}");
    assert_eq!(of("width"), of("height"));
    let logo = Assets.load(LOGO).unwrap().unwrap();
    let lines = |svg: &str| svg[svg.find("<g").unwrap()..].trim().to_owned();
    assert_eq!(lines(icon), lines(std::str::from_utf8(&logo).unwrap()));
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
