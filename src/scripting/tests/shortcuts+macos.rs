use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{TestAppContext, VisualTestContext};
use serde_json::Map;

use super::*;
use crate::api::socket::tests::allow_control;
use crate::testing::{self, fixture};

/// The actions, in Swift.
const ACTIONS: &str = include_str!("../intents/Actions.swift");

/// Takes an answer as the library does, for the test that waits for it.
unsafe extern "C" fn take(context: *mut c_void, answer: *const c_char) {
    // SAFETY: the context is that of `asked`, which comes back once.
    let told = unsafe { Box::from_raw(context.cast::<Sender<Value>>()) };
    // SAFETY: the answer is a text that ends with a zero byte.
    let answer = unsafe { CStr::from_ptr(answer) };
    told.send(serde_json::from_slice(answer.to_bytes()).unwrap())
        .ok();
}

/// A request, and where its answer comes.
fn asked(request: &Value) -> (Asked, Receiver<Value>) {
    let (tell, told) = channel::<Value>();
    let asked = Asked {
        request: request.to_string(),
        replies: Replies {
            context: Box::into_raw(Box::new(tell)).cast(),
            reply: Some(take),
        },
    };
    (asked, told)
}

/// Starts Plays with what takes the requests of actions.
fn start(cx: &mut TestAppContext) -> (UnboundedSender<Asked>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    allow_control(&mut cx, true);
    window
        .update(&mut cx, |window, _, cx| {
            window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        TestAppContext::update(cx, |cx| {
            let blocks = window.read(cx).unwrap().all_blocks();
            blocks.len() == 1 && blocks[0].read(cx).player().is_known()
        })
    });
    let (ask, requests) = unbounded();
    TestAppContext::update(&cx, |cx| answer(Requests(requests), cx));
    (ask, cx)
}

/// The answer to `request`, which comes without waiting for anything else.
fn now(request: Value, ask: &UnboundedSender<Asked>, cx: &mut VisualTestContext) -> Value {
    let (asked, told) = asked(&request);
    ask.unbounded_send(asked).unwrap();
    cx.run_until_parked();
    told.try_recv().expect("an answer")
}

#[gpui::test]
fn an_action_runs_a_command_and_gets_its_result(cx: &mut TestAppContext) {
    let (ask, mut cx) = start(cx);
    let set = json!({"ask": "run", "command": "block.audio.set_volume", "args": {"volume": 35}});
    assert_eq!(now(set, &ask, &mut cx), json!({"value": null}));
    let inspect = json!({"ask": "run", "command": "block.inspect"});
    let inspected = now(inspect, &ask, &mut cx);
    assert_eq!(inspected["value"]["volume"], 35.0);
}

#[gpui::test]
fn an_action_that_fails_gets_why(cx: &mut TestAppContext) {
    let (ask, mut cx) = start(cx);
    let run = |command: &str, args: Value| json!({"ask": "run", "command": command, "args": args});
    for (request, kind, message) in [
        (
            run("no.such", Value::Null),
            "no_such_command",
            "no command no.such",
        ),
        (
            run("block.audio.set_volume", json!({"volume": 900})),
            "bad_args",
            "block.audio.set_volume: volume is at most 200",
        ),
    ] {
        let told = now(request, &ask, &mut cx);
        assert_eq!(
            (&told["error"], &told["message"]),
            (&json!(kind), &json!(message))
        );
    }
    let told = now(json!({"ask": "dance"}), &ask, &mut cx);
    let message = told["message"].as_str().unwrap();
    assert!(message.starts_with("not a request: "), "{message}");

    allow_control(&mut cx, false);
    let told = now(run("block.playback.pause", Value::Null), &ask, &mut cx);
    assert_eq!(told["error"], "not_allowed");
    assert_eq!(told["message"], Error::control_off().to_string());
}

/// An action knows by the kind of the failure that no file is open.
#[gpui::test]
fn without_a_file_an_action_gets_that_there_is_no_block(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    allow_control(&mut cx, true);
    let (ask, requests) = unbounded();
    TestAppContext::update(&cx, |cx| answer(Requests(requests), cx));
    let play = json!({"ask": "run", "command": "block.playback.play"});
    let told = now(play, &ask, &mut cx);
    assert_eq!(
        (&told["error"], &told["what"]),
        (&json!("not_found"), &json!("block"))
    );
}

/// The one who chooses a command sees the commands even with control off.
#[gpui::test]
fn every_command_is_listed_by_its_id(cx: &mut TestAppContext) {
    let (ask, mut cx) = start(cx);
    allow_control(&mut cx, false);
    let listed = now(json!({"ask": "commands"}), &ask, &mut cx);
    let listed = listed["value"].as_array().unwrap();
    assert_eq!(listed.len(), api::by_id().len());
    let has_all = |command: &Value| {
        ["id", "title", "description"]
            .iter()
            .all(|&key| command[key].is_string())
    };
    assert!(listed.iter().all(has_all));
}

/// A command that answers once its work is done holds up no other action.
#[gpui::test]
fn an_answer_that_comes_later_reaches_its_action(cx: &mut TestAppContext) {
    let (ask, mut cx) = start(cx);
    let path = fixture("clip-ip.mkv");
    let open = json!({"ask": "run", "command": "app.open", "args": {"urls": [path]}});
    let (asked, told) = asked(&open);
    ask.unbounded_send(asked).unwrap();
    let mut opened = None;
    testing::wait_until(&mut cx, |_| {
        opened = opened.take().or_else(|| told.try_recv().ok());
        opened.is_some()
    });
    let opened = opened.unwrap();
    assert_eq!(
        opened["value"]["blocks"].as_array().unwrap().len(),
        1,
        "{opened}"
    );
}

/// An action waits with no end for an answer that is never sent.
#[test]
fn a_request_that_nothing_takes_is_answered_all_the_same() {
    let (asked, told) = asked(&json!({"ask": "commands"}));
    drop(asked);
    assert_eq!(
        told.recv().unwrap()["message"],
        "Plays quit before it was done"
    );
    assert!(told.recv().is_err(), "once");
}

#[test]
fn a_library_that_is_not_one_says_why() {
    let why = super::start(&fixture("clip.mp4")).unwrap_err();
    assert!(why.contains("clip.mp4"), "{why}");
    // One of the system's, without the function of ours.
    let why = super::start(Path::new("/usr/lib/libobjc.A.dylib")).unwrap_err();
    assert!(why.contains("plays_intents_start"), "{why}");
    assert_eq!(library(), None, "a test is no app");
}

/// Each action names a command that there is, and the arguments it takes.
#[test]
fn each_action_runs_a_command_that_plays_has() {
    let mut named = 0;
    for call in ACTIONS
        .split("Plays.run(\"")
        .chain(ACTIONS.split("Plays.value(of: \""))
        .skip(1)
    {
        let Some((id, rest)) = call.split_once('"') else {
            continue;
        };
        if !id.contains('.') || id.contains(' ') {
            continue;
        }
        let spec = api::find(id).unwrap_or_else(|| panic!("no command {id}"));
        named += 1;
        if let Some(args) = rest.strip_prefix(", with: [") {
            let (args, _) = args.split_once("])").unwrap();
            for name in args.split('"').skip(1).step_by(2) {
                assert!(
                    spec.args.iter().any(|arg| arg.name == name),
                    "{id} takes no {name}"
                );
            }
        }
    }
    assert_eq!(named, 7);
}

/// Get What Plays Now reads fields that `block.inspect` has.
#[gpui::test]
fn each_field_that_an_action_reads_is_there(cx: &mut TestAppContext) {
    let (ask, mut cx) = start(cx);
    let told = now(
        json!({"ask": "run", "command": "block.inspect"}),
        &ask,
        &mut cx,
    );
    let fields: &Map<String, Value> = told["value"].as_object().unwrap();
    let (_, block) = ACTIONS.split_once("struct Block: Decodable {").unwrap();
    let (block, _) = block.split_once('}').unwrap();
    let mut read = 0;
    for line in block
        .lines()
        .filter_map(|line| line.trim().strip_prefix("let "))
    {
        let (name, _) = line.split_once(':').unwrap();
        assert!(fields.contains_key(name), "block.inspect has no {name}");
        read += 1;
    }
    assert_eq!(read, 8);
}
