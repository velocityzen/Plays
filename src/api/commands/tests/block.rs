use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::events::{self, Scope};
use crate::api::{self, Error, Invocation, Target};
use crate::block::Block;
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, fixture, press};

/// A window with `files`, and its blocks, keys going to the first.
fn opened(
    cx: &mut TestAppContext,
    files: &[&str],
) -> (PlayerWindowHandle, VisualTestContext, Vec<Entity<Block>>) {
    let (window, mut cx) = testing::start(cx);
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        testing::tick_and_check_started(window, files.len(), cx)
    });
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.all_blocks())
        .unwrap();
    (window, cx, blocks)
}

/// The API's name for `block`.
fn name(block: &Entity<Block>, cx: &VisualTestContext) -> String {
    block.read_with(cx, |block, _| block.id().to_string())
}

/// Run `command`, given `args`, on `block`, and what it hands back.
fn run(
    cx: &mut VisualTestContext,
    command: &str,
    args: Value,
    block: &Entity<Block>,
) -> Result<Value, Error> {
    let on = Invocation::new(command)
        .with_args(args)
        .on_block(name(block, cx));
    let done = TestAppContext::update(cx, |cx| api::run(on, cx));
    cx.run_until_parked();
    done
}

/// Where `block.ls` says `block` floats.
fn floating(cx: &mut VisualTestContext, block: &Entity<Block>) -> Value {
    let name = name(block, cx);
    let listed = TestAppContext::update(cx, |cx| api::run(Invocation::new("block.ls"), cx));
    let listed = listed.unwrap();
    let block = (listed.as_array().unwrap().iter()).find(|listed| listed["id"] == name);
    block.expect("it's listed")["floating"].clone()
}

/// What `command` says its state is, of the block keys go to.
fn state(cx: &VisualTestContext, command: &str) -> Value {
    TestAppContext::update(cx, |cx| api::state(command, &Target::default(), cx)).unwrap()
}

#[gpui::test]
fn the_block_in_front_floats_from_its_key_and_says_so(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = opened(cx, &["clip.mp4", "clip-ip.mkv"]);
    let [a, _] = &blocks[..] else {
        panic!("two blocks");
    };
    assert_eq!(state(&cx, "block.float.toggle"), json!(false));
    assert_eq!(state(&cx, "block.float.set_size"), Value::Null);
    assert_eq!(state(&cx, "block.float.set_position"), Value::Null);
    assert_eq!(state(&cx, "block.move"), json!(1));

    press(&mut cx, "secondary-alt-f");
    cx.run_until_parked();
    assert_eq!(state(&cx, "block.float.toggle"), json!(true));
    assert_eq!(
        floating(&mut cx, a),
        json!({"x": 100.0, "y": 100.0, "width": 33.0, "height": null})
    );
    assert_eq!(
        state(&cx, "block.float.set_position"),
        json!({"x": 100.0, "y": 100.0})
    );
    assert_eq!(
        state(&cx, "block.float.set_size"),
        json!({"width": 33.0, "height": null})
    );
    assert_eq!(state(&cx, "block.move"), Value::Null, "in no place");

    press(&mut cx, "secondary-alt-f");
    cx.run_until_parked();
    assert_eq!(state(&cx, "block.float.toggle"), json!(false));
    assert_eq!(floating(&mut cx, a), Value::Null);
    assert_eq!(state(&cx, "block.move"), json!(1), "back where it was");
}

#[gpui::test]
fn a_block_floats_where_and_as_big_as_told(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = opened(cx, &["clip.mp4", "clip-ip.mkv"]);
    let block = &blocks[1];
    // One that doesn't float starts to.
    let ran = run(
        &mut cx,
        "block.float.set_size",
        json!({"width": 40, "height": 50.5}),
        block,
    );
    assert_eq!(ran, Ok(Value::Null));
    assert_eq!(
        floating(&mut cx, block),
        json!({"x": 100.0, "y": 100.0, "width": 40.0, "height": 50.5})
    );
    // It stays as big, somewhere else; then where it is, as its picture is.
    run(
        &mut cx,
        "block.float.set_position",
        json!({"x": 0, "y": 12.5}),
        block,
    )
    .unwrap();
    assert_eq!(
        floating(&mut cx, block),
        json!({"x": 0.0, "y": 12.5, "width": 40.0, "height": 50.5})
    );
    run(&mut cx, "block.float.set_size", json!({"width": 20}), block).unwrap();
    let there = json!({"x": 0.0, "y": 12.5, "width": 20.0, "height": null});
    assert_eq!(floating(&mut cx, block), there);

    // Out of the window, or nothing given, nothing changes.
    for (command, args, why) in [
        ("set_size", json!({"width": 101}), "width is at most 100"),
        ("set_size", json!({"width": -1}), "width is at least 0"),
        ("set_size", json!({"height": 10}), "needs width"),
        ("set_position", json!({"x": 10}), "needs y"),
        (
            "set_position",
            json!({"x": 10, "y": 100.5}),
            "y is at most 100",
        ),
        (
            "set_position",
            json!({"x": "left", "y": 0}),
            "x is a number",
        ),
    ] {
        let command = format!("block.float.{command}");
        assert_eq!(
            run(&mut cx, &command, args, block),
            Err(Error::bad_args(command.as_str(), why))
        );
        assert_eq!(floating(&mut cx, block), there, "{command}: {why}");
    }

    // On already, and off already, they stay as they are.
    run(&mut cx, "block.float.on", Value::Null, block).unwrap();
    assert_eq!(floating(&mut cx, block), there);
    for _ in 0..2 {
        run(&mut cx, "block.float.off", Value::Null, block).unwrap();
        assert_eq!(floating(&mut cx, block), Value::Null);
    }
}

#[gpui::test]
fn a_windows_only_block_says_why_it_does_not_float(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = opened(cx, &["clip.mp4"]);
    for (command, args) in [
        ("block.float.toggle", Value::Null),
        ("block.float.on", Value::Null),
        ("block.float.set_size", json!({"width": 30})),
        ("block.float.set_position", json!({"x": 0, "y": 0})),
    ] {
        assert_eq!(
            run(&mut cx, command, args, &blocks[0]),
            Err(Error::bad_args(
                command,
                "the only block in a window has no other to float over"
            ))
        );
        assert_eq!(floating(&mut cx, &blocks[0]), Value::Null, "{command}");
    }
    let off = run(&mut cx, "block.float.off", Value::Null, &blocks[0]);
    assert_eq!(off, Ok(Value::Null), "as it is");
}

#[gpui::test]
fn no_block_goes_beside_one_that_floats(cx: &mut TestAppContext) {
    let (window, mut cx, blocks) = opened(cx, &["clip.mp4", "clip-ip.mkv"]);
    let [a, b] = &blocks[..] else {
        panic!("two blocks");
    };
    run(&mut cx, "block.float.on", Value::Null, b).unwrap();
    let beside = json!({"beside": name(b, &cx), "side": "left"});
    assert_eq!(
        run(&mut cx, "block.place", beside, a),
        Err(Error::bad_args(
            "block.place",
            "a block can't go beside one that floats"
        ))
    );
    // One place in the grid for the block there, two for the other.
    assert!(run(&mut cx, "block.move", json!({"position": 2}), a).is_err());
    run(&mut cx, "block.move", json!({"position": 2}), b).unwrap();
    let floats = window
        .read_with(&cx, |player_window, _| player_window.floats(b.entity_id()))
        .unwrap();
    assert!(!floats, "among the others");
}

/// Each floating and docking is told once, and each move after, with
/// where all that float are.
#[gpui::test]
fn floating_moving_and_docking_are_told(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = opened(cx, &["clip.mp4", "clip-ip.mkv"]);
    let [a, b] = [&blocks[0], &blocks[1]];
    let mut listener = TestAppContext::update(&cx, |cx| events::listen(Scope::All, false, cx));
    let mut told = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, events::look);
        std::iter::from_fn(|| listener.try_recv().ok())
            .filter(|event| event.kind.contains("float") || event.kind == "window.layout_changed")
            .map(|event| {
                let of = event
                    .payload
                    .get("block_id")
                    .or(event.payload.get("floating"));
                (event.kind, of.cloned().unwrap_or_default())
            })
            .collect::<Vec<_>>()
    };
    told(&mut cx);
    let (first, second) = (json!(name(a, &cx)), json!(name(b, &cx)));

    run(&mut cx, "block.float.on", Value::Null, b).unwrap();
    let corner = json!([{"block": second, "x": 100.0, "y": 100.0, "width": 33.0, "height": null}]);
    assert_eq!(
        told(&mut cx),
        [
            ("window.layout_changed", corner),
            ("block.float.on", second.clone()),
        ]
    );
    run(
        &mut cx,
        "block.float.set_position",
        json!({"x": 0, "y": 0}),
        b,
    )
    .unwrap();
    let moved = json!([{"block": second, "x": 0.0, "y": 0.0, "width": 33.0, "height": null}]);
    assert_eq!(told(&mut cx), [("window.layout_changed", moved.clone())]);
    run(&mut cx, "block.float.on", Value::Null, b).unwrap();
    assert_eq!(told(&mut cx), [], "it does already");

    // In its place, the other floats.
    run(&mut cx, "block.swap", json!({"with": second}), a).unwrap();
    let events = told(&mut cx);
    let mut swapped = moved;
    swapped[0]["block"] = first.clone();
    assert_eq!(events[0], ("window.layout_changed", swapped));
    assert!(events.contains(&("block.float.on", first.clone())));
    assert!(events.contains(&("block.float.off", second)));
    assert_eq!(events.len(), 3, "{events:?}");
    run(&mut cx, "block.float.off", Value::Null, a).unwrap();
    assert_eq!(
        told(&mut cx),
        [
            ("window.layout_changed", json!([])),
            ("block.float.off", first),
        ]
    );
}
