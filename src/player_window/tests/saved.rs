use gpui::{Bounds, Entity, TestAppContext, VisualTestContext, point, px, size};

use super::*;
use crate::player_window::arrangement::{Axis, Side};
use crate::player_window::tests::open;
use crate::testing::{self, fixture, wait_until};

/// Three blocks in a window: a video, another, and a sound.
const FILES: [&str; 3] = ["clip.mp4", "clip-ip.mkv", "tone.m4a"];

fn saved(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Option<SavedWindow> {
    cx.run_until_parked();
    window
        .update(cx, |player_window, window, cx| {
            player_window.saved(Saving::Quitting, window, cx)
        })
        .unwrap()
}

/// The window of `saved`, saved to a file and read again, once its files are
/// open.
fn brought_back(
    saved: &SavedWindow,
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, VisualTestContext) {
    let text = serde_json::to_string(saved).unwrap();
    let read: SavedWindow = serde_json::from_str(&text).unwrap();
    assert_eq!(read, *saved, "{text}");
    let window = cx
        .update(|cx| PlayerWindow::bring_back(&read, &mut Folders::default(), cx))
        .expect("opening a window");
    window
        .update(cx, |player_window, window, cx| {
            player_window.go_full_screen_as(&read, window, cx)
        })
        .unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    wait_until(&mut cx, |cx| {
        blocks(window, cx).iter().all(|block| {
            block.read_with(cx, |block, _| {
                let player = block.player();
                player.is_known() || player.error().is_some()
            })
        })
    });
    (window, cx)
}

fn blocks(window: PlayerWindowHandle, cx: &TestAppContext) -> Vec<Entity<Block>> {
    window
        .read_with(cx, |player_window, _| player_window.blocks.clone())
        .unwrap()
}

fn on<R>(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut PlayerWindow, &mut Context<PlayerWindow>) -> R,
) -> R {
    let done = window
        .update(cx, |player_window, _, cx| f(player_window, cx))
        .unwrap();
    cx.run_until_parked();
    done
}

/// A window with `FILES`, and the ids of its blocks.
fn with_files(cx: &mut TestAppContext) -> (PlayerWindowHandle, VisualTestContext, Vec<EntityId>) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &FILES, false);
    let ids = blocks(window, &cx).iter().map(Entity::entity_id).collect();
    (window, cx, ids)
}

#[gpui::test]
fn a_window_comes_back_as_it_was(cx: &mut TestAppContext) {
    let (window, mut visual, ids) = with_files(cx);
    on(window, &mut visual, |player_window, cx| {
        player_window.label = Some("wall".into());
        let label = Some("camera".to_owned());
        player_window.blocks[1].update(cx, |block, cx| block.set_label(label, cx));
        player_window.blocks[2].update(cx, |block, _| block.set_volume(0.2));
        let node = Node::Split(
            Axis::Column,
            vec![
                crate::player_window::arrangement::Part {
                    share: 0.7,
                    node: Node::Block(ids[2]),
                },
                crate::player_window::arrangement::Part {
                    share: 0.3,
                    node: Node::Block(ids[0]).with(ids[1], ids[0], Side::Left),
                },
            ],
        );
        player_window.arranged = Some(node);
        player_window.float_block(ids[0], |frame| frame.x = 12.5, cx);
        player_window.bring_block(ids[1], cx);
    });
    let was = saved(window, &mut visual).expect("a window with files");
    assert_eq!(was.blocks.len(), 3);
    assert_eq!(was.floating.len(), 1);
    assert_eq!(was.front, Some(1));
    // The labels are free again, as in the next launch.
    window
        .update(&mut visual, |_, window, _| window.remove_window())
        .unwrap();
    visual.run_until_parked();

    let (back, mut visual) = brought_back(&was, cx);
    assert_eq!(saved(back, &mut visual), Some(was));
    let playing = |block: &Entity<Block>| block.read_with(&visual, |block, _| block.is_playing());
    assert!(!blocks(back, &visual).iter().any(playing), "all paused");
}

#[gpui::test]
fn a_maximized_block_comes_back_maximized(cx: &mut TestAppContext) {
    let (window, mut visual, ids) = with_files(cx);
    on(window, &mut visual, |player_window, cx| {
        player_window.maximized = Some(ids[2]);
        player_window.bring_block(ids[2], cx);
    });
    let was = saved(window, &mut visual).unwrap();
    assert_eq!((was.maximized, was.front), (Some(2), Some(2)));
    let (back, mut visual) = brought_back(&was, cx);
    assert_eq!(saved(back, &mut visual), Some(was));
}

/// Once the block in front closes, the others come in front in order; and the
/// keyboard goes back to the one that was in front.
#[gpui::test]
fn the_blocks_of_a_window_that_came_back_come_in_front_in_order(cx: &mut TestAppContext) {
    let (window, mut visual, ids) = with_files(cx);
    on(window, &mut visual, |player_window, cx| {
        player_window.bring_block(ids[1], cx)
    });
    let was = saved(window, &mut visual).unwrap();

    let (back, mut visual) = brought_back(&was, cx);
    let ids: Vec<EntityId> = (blocks(back, &visual).iter())
        .map(Entity::entity_id)
        .collect();
    let front = |cx: &mut VisualTestContext| on(back, cx, |window, _| window.active);
    on(back, &mut visual, |window, cx| {
        window.bring_block(ids[2], cx);
        window.recent_block(cx);
    });
    assert_eq!(front(&mut visual), Some(ids[1]), "in front at the launch");

    let (back, mut visual) = brought_back(&was, cx);
    let ids: Vec<EntityId> = (blocks(back, &visual).iter())
        .map(Entity::entity_id)
        .collect();
    let mut closed = Vec::new();
    while let Some(id) = on(back, &mut visual, |window, _| window.active) {
        closed.push(id);
        on(back, &mut visual, |window, cx| window.close(id, cx));
        if closed.len() == ids.len() {
            break;
        }
    }
    assert_eq!(closed, [ids[1], ids[0], ids[2]]);
}

#[gpui::test]
fn an_empty_window_is_not_saved(cx: &mut TestAppContext) {
    let (window, mut visual) = testing::start(cx);
    assert_eq!(saved(window, &mut visual), None);
}

/// A block that another Plays casts to has nothing to come back to.
#[gpui::test]
fn a_window_is_saved_without_the_blocks_that_are_cast_to(cx: &mut TestAppContext) {
    let (window, mut visual, ids) = with_files(cx);
    on(window, &mut visual, |player_window, cx| {
        player_window.arranged = Some(Node::Block(ids[0]).with(ids[1], ids[0], Side::Right).with(
            ids[2],
            ids[1],
            Side::Below,
        ));
        player_window.bring_block(ids[2], cx);
        player_window.blocks[1].update(cx, |block, cx| {
            let source = block.player().source().clone();
            block.open_in_place(source, Default::default(), cx);
        });
    });
    let was = saved(window, &mut visual).unwrap();
    assert_eq!(was.blocks.len(), 2);
    assert_eq!(was.front, Some(1), "the index of what is saved");
    let steps = vec![Step::Row(vec![1., 1.]), Step::Block(0), Step::Block(1)];
    let shape = |steps: &[Step]| -> Vec<Option<usize>> {
        steps
            .iter()
            .map(|step| match step {
                Step::Block(index) => Some(*index),
                Step::Row(_) | Step::Column(_) => None,
            })
            .collect()
    };
    assert_eq!(shape(was.arranged.as_deref().unwrap()), shape(&steps));
    let (back, mut visual) = brought_back(&was, cx);
    assert_eq!(saved(back, &mut visual), Some(was));
}

/// What names no block, or a block twice, is left out: the rest comes back.
#[gpui::test]
fn what_is_not_right_in_a_saved_window_is_left_out(cx: &mut TestAppContext) {
    let (window, mut visual, _) = with_files(cx);
    let right = saved(window, &mut visual).unwrap();
    let float = |block, x| SavedFloat {
        block,
        frame: Frame {
            x,
            y: 50.,
            width: 30.,
            height: None,
        },
        place: 90,
        arranged: Some(vec![Step::Block(9)]),
    };
    let wrong = SavedWindow {
        label: Some("  ".into()),
        arranged: Some(vec![
            Step::Row(vec![1., 1.]),
            Step::Block(0),
            Step::Block(1),
        ]),
        floating: vec![float(0, 900.), float(0, 1.), float(7, 1.)],
        maximized: Some(3),
        front: Some(usize::MAX),
        ..right.clone()
    };
    let (back, mut visual) = brought_back(&wrong, cx);
    let again = saved(back, &mut visual).unwrap();
    // Those that float come last.
    let [first, second, third] = &right.blocks[..] else {
        panic!("three blocks");
    };
    assert_eq!(again.blocks, [second, third, first].map(Clone::clone));
    assert_eq!(again.label, None);
    assert_eq!(again.arranged, None, "one of its blocks floats");
    assert_eq!(again.floating.len(), 1);
    assert_eq!(again.floating[0].frame.x, 100., "in the window");
    assert_eq!(again.maximized, None);
    // The block docks without its old place.
    on(back, &mut visual, |player_window, cx| {
        let id = player_window.blocks[0].entity_id();
        player_window.dock_block(id, cx);
    });
}

/// A label that a window opened meanwhile has stays that window's.
#[gpui::test]
fn a_label_that_is_taken_is_left_out(cx: &mut TestAppContext) {
    let (window, mut visual, _) = with_files(cx);
    on(window, &mut visual, |player_window, cx| {
        player_window.label = Some("wall".into());
        cx.notify();
    });
    let was = saved(window, &mut visual).unwrap();
    let (back, mut visual) = brought_back(&was, cx);
    assert_eq!(saved(back, &mut visual).unwrap().label, None);
}

#[gpui::test]
fn a_window_in_full_screen_comes_back_in_full_screen(cx: &mut TestAppContext) {
    let (window, mut visual, _) = with_files(cx);
    visual.update(|window, _| window.toggle_fullscreen());
    let was = saved(window, &mut visual).unwrap();
    assert_eq!(was.shown, Shown::FullScreen);
    let (back, mut visual) = brought_back(&was, cx);
    assert!(visual.update(|window, _| window.is_fullscreen()));
    assert_eq!(saved(back, &mut visual), Some(was));
}

/// Output Device put it full screen on a TV: it comes back there, and goes
/// home from there.
#[gpui::test]
fn a_window_on_a_tv_comes_back_there_while_the_tv_is_connected(cx: &mut TestAppContext) {
    let (window, mut visual, _) = with_files(cx);
    let tv = visual.add_display(size(px(1920.), px(1080.)));
    window
        .update(&mut visual, |player_window, window, cx| {
            player_window.show_on_screen(tv.into(), window, cx)
        })
        .unwrap();
    let was = saved(window, &mut visual).unwrap();
    let Shown::FullScreenOn { screen, name } = &was.shown else {
        panic!("{:?}", was.shown);
    };
    assert_eq!(*screen, u32::from(tv));
    assert!(name.is_some(), "to know it by, numbered anew");
    let home = was.place.clone().expect("where it goes back to");
    assert_ne!(home.screen, u32::from(tv));

    let (back, mut there) = brought_back(&was, cx);
    let screen = |cx: &mut VisualTestContext| cx.update(|window, cx| screens::of(window, cx));
    assert_eq!(screen(&mut there), Some(tv.into()));
    assert!(there.update(|window, _| window.is_fullscreen()));
    assert_eq!(saved(back, &mut there), Some(was.clone()));

    // The TV is off at the next launch.
    cx.remove_display(tv);
    let (back, mut here) = brought_back(&was, cx);
    assert!(!here.update(|window, _| window.is_fullscreen()), "at home");
    let place = saved(back, &mut here).unwrap().place;
    assert_eq!(place.map(|place| place.bounds()), Some(home.bounds()));
}

/// Its screen is gone: it opens on the one there is, no larger than that.
#[gpui::test]
fn a_window_whose_screen_is_gone_fits_on_another(cx: &mut TestAppContext) {
    let (window, mut visual, _) = with_files(cx);
    let was = SavedWindow {
        place: Some(Place {
            screen: 77,
            name: Some("Gone".into()),
            x: 9000.,
            y: -4000.,
            width: 5000.,
            height: 4000.,
        }),
        ..saved(window, &mut visual).unwrap()
    };
    let (_, mut visual) = brought_back(&was, cx);
    let (at, screen) = visual.update(|window, cx| {
        let screen = window.display(cx).expect("a screen");
        (window.bounds(), screen.bounds())
    });
    let screen = Bounds::new(point(px(0.), px(0.)), screen.size);
    assert!(at.size.width <= screen.size.width, "{at:?} in {screen:?}");
    assert!(at.size.height <= screen.size.height, "{at:?} in {screen:?}");
    assert!(screen.contains(&at.center()), "{at:?} in {screen:?}");
}

/// The files of a disk that is gone keep their blocks, beside those that
/// play.
#[gpui::test]
fn a_file_that_is_gone_keeps_its_block(cx: &mut TestAppContext) {
    let (window, mut visual, _) = with_files(cx);
    let was = saved(window, &mut visual).unwrap();
    let gone = media::source::address(std::path::Path::new("/Volumes/Gone/film.mkv"));
    let first = media::source::address(&fixture(FILES[0]));
    let text = serde_json::to_string(&was).unwrap().replace(&first, &gone);
    let was: SavedWindow = serde_json::from_str(&text).unwrap();
    let (back, mut visual) = brought_back(&was, cx);
    let errors: Vec<bool> = (blocks(back, &visual).iter())
        .map(|block| block.read_with(&visual, |block, _| block.player().error().is_some()))
        .collect();
    assert_eq!(errors, [true, false, false]);
    assert_eq!(saved(back, &mut visual), Some(was), "saved again as it was");
}
