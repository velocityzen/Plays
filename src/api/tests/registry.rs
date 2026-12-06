use super::*;

#[test]
fn a_windows_command_for_its_blocks_has_its_twin_for_every_window() {
    let window = find("window.playback.play_pause").unwrap();
    let twin = find("app.playback.play_pause").unwrap();
    assert_eq!(twin.title, "Play/Pause in Every Window");
    assert_eq!(
        twin.description,
        "Pause every file in every window if any plays, else play them all."
    );
    assert_eq!(twin.scope, Scope::EveryBlock);
    assert_eq!(twin.namespace(), "app.playback");
    assert!(window.keys.is_empty());
    assert_eq!(twin.keys, ["shift-space"]);
    assert_eq!((twin.tells, twin.keywords), (window.tells, window.keywords));
    // A window's own keys are its alone.
    assert_eq!(find("window.fit.toggle").unwrap().keys, ["ctrl-|"]);
    assert!(find("app.fit.toggle").unwrap().keys.is_empty());
    // A block's command for every block in its window has none.
    assert_eq!(find("block.close_all").unwrap().scope, Scope::Blocks);
    assert!(find("app.close_all").is_none());
}

#[test]
fn twins_are_listed_with_the_namespace_theyre_in() {
    let ids: Vec<&str> = all().map(|spec| spec.id).collect();
    let at = |id| ids.iter().position(|&listed| listed == id).unwrap();
    assert!(at("app.fit") > at("app.quit"), "with the app's");
    assert!(at("app.fit") < at("block.close"), "before the block's");
}
