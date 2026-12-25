use super::*;

crate::actions!(menu_actions_test, [Open, Close, Play, Pause, Quit]);

/// The name of the action of the item tagged `tag`, if any.
fn named(actions: &MenuActions, tag: NSInteger) -> Option<&'static str> {
    actions.get(tag).map(|action| action.name())
}

#[test]
fn a_menu_set_again_lets_go_of_the_actions_it_had() {
    let mut actions = MenuActions::default();
    let mut bar = actions.anew(MenuKind::Bar);
    let tags = [Open.boxed_clone(), Close.boxed_clone(), Play.boxed_clone()].map(|a| bar.tag(a));
    assert_eq!(tags, [0, 1, 2]);
    assert_eq!(named(&actions, 1), Some("menu_actions_test::Close"));

    let mut bar = actions.anew(MenuKind::Bar);
    let tags = [Pause.boxed_clone(), Quit.boxed_clone()].map(|a| bar.tag(a));
    assert_eq!(tags, [0, 1], "tagged from the start again");
    assert_eq!(named(&actions, 0), Some("menu_actions_test::Pause"));
    assert_eq!(named(&actions, 1), Some("menu_actions_test::Quit"));
    assert_eq!(named(&actions, 2), None, "the old ones gone");
}

#[test]
fn the_menu_bar_and_the_dock_menu_each_keep_their_own_as_the_other_is_set_again() {
    let mut actions = MenuActions::default();
    actions.anew(MenuKind::Bar).tag(Open.boxed_clone());
    let mut dock = actions.anew(MenuKind::Dock);
    let tags = [Play.boxed_clone(), Pause.boxed_clone()].map(|a| dock.tag(a));
    assert_eq!(tags, [-1, -2]);

    actions.anew(MenuKind::Bar).tag(Close.boxed_clone());
    assert_eq!(named(&actions, 0), Some("menu_actions_test::Close"));
    assert_eq!(named(&actions, -1), Some("menu_actions_test::Play"));
    assert_eq!(named(&actions, -2), Some("menu_actions_test::Pause"));
    assert_eq!(named(&actions, -3), None);

    actions.anew(MenuKind::Dock).tag(Quit.boxed_clone());
    assert_eq!(named(&actions, 0), Some("menu_actions_test::Close"));
    assert_eq!(named(&actions, -1), Some("menu_actions_test::Quit"));
    assert_eq!(named(&actions, -2), None);
}

#[test]
fn a_status_items_menu_keeps_its_own_as_the_others_are_set_again() {
    let mut actions = MenuActions::default();
    let mut status = actions.anew(MenuKind::Status);
    let tags = [Play.boxed_clone(), Pause.boxed_clone()].map(|a| status.tag(a));
    actions.anew(MenuKind::Bar).tag(Open.boxed_clone());
    actions.anew(MenuKind::Dock).tag(Close.boxed_clone());
    assert_eq!(
        tags.map(|tag| named(&actions, tag)),
        [
            Some("menu_actions_test::Play"),
            Some("menu_actions_test::Pause")
        ]
    );
    assert_eq!(named(&actions, 0), Some("menu_actions_test::Open"));
    assert_eq!(named(&actions, -1), Some("menu_actions_test::Close"));

    let again = actions.anew(MenuKind::Status).tag(Quit.boxed_clone());
    assert_eq!(again, tags[0], "tagged from the start again");
    assert_eq!(named(&actions, again), Some("menu_actions_test::Quit"));
    assert_eq!(named(&actions, tags[1]), None, "the old ones gone");
    assert_eq!(named(&actions, 0), Some("menu_actions_test::Open"));
}
