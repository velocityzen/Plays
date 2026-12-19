use super::*;

/// The chevrons are there, as the window draws them; a path of no icon
/// is none.
#[test]
fn the_chevrons_are_there() {
    let chevrons = Assets.load("icons/chevron-up-down.svg").unwrap().unwrap();
    assert!(chevrons.starts_with(b"<svg"), "an SVG");
    assert!(Assets.load("icons/none.svg").unwrap().is_none());
    assert_eq!(
        Assets.list("icons/").unwrap(),
        [
            "icons/chevron-up-down.svg",
            "icons/chevron-down.svg",
            "icons/chevron-right.svg",
            "icons/chevron-up.svg",
        ]
        .map(SharedString::from)
    );
    assert!(Assets.list("sounds/").unwrap().is_empty());
}
