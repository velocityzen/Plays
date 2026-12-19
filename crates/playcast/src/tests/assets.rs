use super::*;

/// The dropdown's chevrons are there, as the button draws them; a path of
/// no icon is none.
#[test]
fn the_dropdown_s_chevrons_are_there() {
    let chevrons = Assets.load("icons/chevron-up-down.svg").unwrap().unwrap();
    assert!(chevrons.starts_with(b"<svg"), "an SVG");
    assert!(Assets.load("icons/none.svg").unwrap().is_none());
    assert_eq!(
        Assets.list("icons/").unwrap(),
        vec![SharedString::from("icons/chevron-up-down.svg")]
    );
    assert!(Assets.list("sounds/").unwrap().is_empty());
}
