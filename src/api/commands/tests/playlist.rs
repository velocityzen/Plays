use std::fs;

use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::{self, Error, Invocation};
use crate::files::test_folder;
use crate::settings::{Save, Settings, SeveralFiles};
use crate::testing::{self, fixture};
use media::{Source, playlist_file};

/// A window's block playing `files` one after another, waiting, once its
/// first has opened.
fn playing(cx: &mut TestAppContext, files: &[&str]) -> VisualTestContext {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.autoplay = false;
            settings.several_files = SeveralFiles::Playlist;
        });
    });
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        let block = window
            .read_with(cx, |player_window, _| {
                player_window.all_blocks().first().cloned()
            })
            .unwrap();
        block.is_some_and(|block| block.read_with(cx, |block, _| block.player().is_known()))
    });
    cx
}

/// Run `command` on the block in front, given `args`, once it's settled.
fn run(cx: &mut VisualTestContext, command: &str, args: Value) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).with_args(args), cx)
    });
    cx.run_until_parked();
    done
}

/// The block in front's playlist, as `block.playlist.ls` lists it: each
/// file's place and name, the place of the one playing, and of the next.
fn listed(cx: &mut VisualTestContext) -> (Vec<(u64, String)>, Value, Value) {
    let ls = run(cx, "block.playlist.ls", Value::Null).unwrap();
    let items = (ls["items"].as_array().unwrap().iter())
        .map(|item| {
            let number = item["number"].as_u64().unwrap();
            (number, item["title"].as_str().unwrap().to_owned())
        })
        .collect();
    (items, ls["playing"].clone(), ls["next"].clone())
}

fn items(names: &[&str]) -> Vec<(u64, String)> {
    (1..)
        .zip(names.iter().map(|name| (*name).to_owned()))
        .collect()
}

#[gpui::test]
fn lists_its_files_the_one_playing_and_the_next(cx: &mut TestAppContext) {
    let mut cx = playing(cx, &["clip.mp4", "clip-subs.mkv", "tone.m4a"]);
    let ls = run(&mut cx, "block.playlist.ls", Value::Null).unwrap();
    assert_eq!(
        ls["items"][0],
        json!({
            "number": 1,
            "title": "clip.mp4",
            "file": fixture("clip.mp4").display().to_string(),
            "url": null,
        })
    );
    assert_eq!(
        listed(&mut cx),
        (
            items(&["clip.mp4", "clip-subs.mkv", "tone.m4a"]),
            json!(1),
            json!(2)
        )
    );

    // A stream, by its URL, without its query.
    let stream = "https://radio.example/live?id=1";
    run(&mut cx, "block.playlist.add", json!({"paths": [stream]})).unwrap();
    let ls = run(&mut cx, "block.playlist.ls", Value::Null).unwrap();
    assert_eq!(
        ls["items"][3],
        json!({
            "number": 4,
            "title": "radio.example/live",
            "file": null,
            "url": "https://radio.example/live",
        })
    );

    // The one playing taken out from among them: none in it plays, and
    // its first is next.
    let second = json!({"from": [1], "to": 2});
    run(&mut cx, "block.playlist.move", second).unwrap();
    run(&mut cx, "block.playlist.remove", json!({"numbers": [2]})).unwrap();
    let (listed, playing, next) = listed(&mut cx);
    assert_eq!(listed.len(), 3);
    assert_eq!((playing, next), (Value::Null, json!(1)));
}

#[gpui::test]
fn lists_a_file_alone_as_the_one_playing_with_none_next(cx: &mut TestAppContext) {
    let mut cx = playing(cx, &["clip.mp4"]);
    assert_eq!(
        listed(&mut cx),
        (items(&["clip.mp4"]), json!(1), Value::Null)
    );
}

#[gpui::test]
fn plays_moves_and_takes_out_only_what_is_in_it(cx: &mut TestAppContext) {
    let mut cx = playing(cx, &["clip.mp4", "clip-subs.mkv"]);
    run(
        &mut cx,
        "block.playlist.move",
        json!({"from": [2], "to": 1}),
    )
    .unwrap();
    assert_eq!(
        listed(&mut cx),
        (items(&["clip-subs.mkv", "clip.mp4"]), json!(2), Value::Null)
    );

    let not_found = |result: Result<Value, Error>| {
        let error = result.expect_err("turned down");
        assert!(matches!(error, Error::NotFound { .. }), "{error:?}");
    };
    not_found(run(&mut cx, "block.playlist.play", json!({"number": 3})));
    not_found(run(
        &mut cx,
        "block.playlist.remove",
        json!({"numbers": [1, 3]}),
    ));
    not_found(run(
        &mut cx,
        "block.playlist.move",
        json!({"from": [1], "to": 3}),
    ));
    not_found(run(
        &mut cx,
        "block.playlist.move",
        json!({"from": [3], "to": 1}),
    ));
    not_found(run(
        &mut cx,
        "block.playlist.move",
        json!({"from": [1, 2], "to": 2}),
    ));
    let bad = run(&mut cx, "block.playlist.play", json!({"number": 0}));
    assert!(matches!(bad, Err(Error::BadArgs { .. })), "{bad:?}");
    for numbers in [json!([]), json!([0]), json!(2), json!(["2"])] {
        let bad = run(
            &mut cx,
            "block.playlist.remove",
            json!({ "numbers": numbers }),
        );
        assert!(
            matches!(bad, Err(Error::BadArgs { .. })),
            "{numbers}: {bad:?}"
        );
    }
    assert_eq!(
        listed(&mut cx),
        (items(&["clip-subs.mkv", "clip.mp4"]), json!(2), Value::Null),
        "left as it was"
    );
}

#[gpui::test]
fn adds_and_saves_by_whole_paths_and_urls_only(cx: &mut TestAppContext) {
    let mut cx = playing(cx, &["clip.mp4"]);
    for paths in [json!(["clip-subs.mkv"]), json!(["radio.example/live"])] {
        let added = run(&mut cx, "block.playlist.add", json!({"paths": paths}));
        assert!(matches!(added, Err(Error::BadArgs { .. })), "{added:?}");
    }
    let saved = run(&mut cx, "block.playlist.save", json!({"path": "list.m3u8"}));
    assert!(matches!(saved, Err(Error::BadArgs { .. })), "{saved:?}");
    assert_eq!(listed(&mut cx).0, items(&["clip.mp4"]));

    let tone = fixture("tone.m4a").display().to_string();
    run(
        &mut cx,
        "block.playlist.add",
        json!({"paths": [tone], "at": 1}),
    )
    .unwrap();
    let folder = test_folder("playlist-command-saved");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("list.m3u8");
    let saved = json!({"path": path.display().to_string()});
    run(&mut cx, "block.playlist.save", saved).unwrap();
    assert_eq!(
        playlist_file::read(&path).unwrap(),
        [
            Source::File(fixture("tone.m4a")),
            Source::File(fixture("clip.mp4"))
        ]
    );
}

#[gpui::test]
fn moves_and_takes_out_several_together(cx: &mut TestAppContext) {
    let mut cx = playing(cx, &["clip.mp4", "clip-subs.mkv", "tone.m4a"]);
    run(
        &mut cx,
        "block.playlist.move",
        json!({"from": [3, 1], "to": 2}),
    )
    .unwrap();
    assert_eq!(
        listed(&mut cx),
        (
            items(&["clip-subs.mkv", "clip.mp4", "tone.m4a"]),
            json!(2),
            json!(3)
        ),
        "in their order, the first where it was asked"
    );
    run(&mut cx, "block.playlist.remove", json!({"numbers": [3, 1]})).unwrap();
    assert_eq!(
        listed(&mut cx),
        (items(&["clip.mp4"]), json!(1), Value::Null)
    );
}

#[gpui::test]
fn copies_and_shows_the_files_at_places_given(cx: &mut TestAppContext) {
    let mut cx = playing(cx, &["clip.mp4", "clip-subs.mkv"]);
    let stream = "https://someone:secret@radio.example/live?id=1";
    run(&mut cx, "block.playlist.add", json!({"paths": [stream]})).unwrap();
    let clip = Source::File(fixture("clip.mp4")).address();
    let subs = Source::File(fixture("clip-subs.mkv")).address();

    let copied = run(&mut cx, "block.playlist.copy", json!({"numbers": [3, 1]})).unwrap();
    assert_eq!(
        copied,
        json!(format!("{stream}\n{clip}")),
        "whole, as given"
    );
    let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clipboard.as_deref(), copied.as_str());
    let all = run(&mut cx, "block.playlist.copy", Value::Null).unwrap();
    assert_eq!(all, json!(format!("{clip}\n{subs}\n{stream}")));

    let shown = run(&mut cx, "block.playlist.reveal", json!({"numbers": [3, 1]})).unwrap();
    assert_eq!(shown, json!([fixture("clip.mp4")]), "streams left out");

    let failed = run(&mut cx, "block.playlist.reveal", json!({"numbers": [3]}));
    assert!(matches!(failed, Err(Error::Failed { .. })), "{failed:?}");
    for command in ["block.playlist.reveal", "block.playlist.copy"] {
        let missing = run(&mut cx, command, json!({"numbers": [1, 4]}));
        assert_eq!(
            missing,
            Err(Error::not_found("file in its playlist", "4")),
            "{command}"
        );
    }
    let kept = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(kept.as_deref(), all.as_str(), "none copied for one missing");
}
