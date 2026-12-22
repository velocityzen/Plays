use super::*;

/// The chevrons and the panels are there, as the window draws them; a
/// path of no icon is none.
#[test]
fn the_chevrons_and_panels_are_there() {
    for path in ["icons/chevron-up-down.svg", "icons/panel-left.svg"] {
        let icon = Assets.load(path).unwrap().unwrap();
        assert!(icon.starts_with(b"<svg"), "{path} an SVG");
    }
    assert!(Assets.load("icons/none.svg").unwrap().is_none());
    assert_eq!(
        Assets.list("icons/").unwrap(),
        [
            "icons/chevron-up-down.svg",
            "icons/chevron-down.svg",
            "icons/chevron-right.svg",
            "icons/chevron-up.svg",
            "icons/panel-left.svg",
            "icons/panel-bottom.svg",
            "icons/panel-right.svg",
        ]
        .map(SharedString::from)
    );
    assert!(Assets.list("sounds/").unwrap().is_empty());
}

/// Some versions of macOS cut an icon's layer at the bounds of its paths,
/// which leave out a stroke's width: a line there loses half of it.
#[test]
fn the_app_icon_has_no_strokes_for_macos_to_cut() {
    let icon = include_str!("../../assets/AppIcon.icon/Assets/icon.svg");
    assert!(icon.contains("fill=\"#FFFFFF\""));
    assert!(
        !icon.contains("stroke="),
        "PlayCast's AppIcon.icon has a stroke"
    );
}
