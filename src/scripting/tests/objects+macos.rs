use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::api::socket::tests::allow_control;
use crate::scripting::tests::{DICTIONARY, attribute};
use crate::testing::{self, fixture};

/// Opens two files in a window that scripts can control, and returns the ids
/// of the window and of the blocks.
fn open(cx: &mut TestAppContext) -> (VisualTestContext, String, [String; 2]) {
    let (window, mut cx) = testing::start(cx);
    allow_control(&mut cx, true);
    let files = ["clip.mp4", "clip-ip.mkv"];
    window
        .update(&mut cx, |window, _, cx| {
            window.open_paths(files.map(fixture).to_vec(), cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        TestAppContext::update(cx, |cx| {
            let blocks = window.read(cx).unwrap().all_blocks();
            blocks.len() == files.len()
                && (blocks.iter()).all(|block| block.read(cx).player().is_known())
        })
    });
    let window_id = TestAppContext::update(&cx, |cx| windows(cx).remove(0));
    let blocks = TestAppContext::update(&cx, |cx| blocks(cx).try_into().unwrap());
    (cx, window_id, blocks)
}

fn get(subject: &Subject, key: &str, cx: &VisualTestContext) -> Got {
    TestAppContext::update(cx, |cx| subject.get(key, cx)).unwrap()
}

fn set(subject: &Subject, key: &str, value: Value, cx: &mut VisualTestContext) {
    TestAppContext::update(cx, |cx| subject.set(key, value, cx)).unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn a_script_reads_a_window_and_its_blocks(cx: &mut TestAppContext) {
    let (cx, window, [first, second]) = open(cx);
    let both = vec![first.clone(), second.clone()];
    let front = Got::Block(Some(first.clone()));
    assert_eq!(
        get(&Subject::App, "playsWindows", &cx),
        Got::Windows(vec![window.clone()])
    );
    assert_eq!(
        get(&Subject::App, "playsBlocks", &cx),
        Got::Blocks(both.clone())
    );
    assert_eq!(get(&Subject::App, "playsCurrentBlock", &cx), front);
    let of_window = Subject::Window(window.clone());
    assert_eq!(get(&of_window, "uniqueID", &cx), Got::Value(json!(window)));
    assert_eq!(get(&of_window, "playsIndex", &cx), Got::Value(json!(1)));
    assert_eq!(get(&of_window, "playsBlocks", &cx), Got::Blocks(both));
    assert_eq!(get(&of_window, "playsCurrentBlock", &cx), front);
    let of_first = Subject::Block(first);
    assert_eq!(
        get(&of_first, "playsFile", &cx),
        Got::File(fixture("clip.mp4"))
    );
    assert_eq!(get(&of_first, "playsURL", &cx), Got::Value(Value::Null));
    assert_eq!(
        get(&Subject::Block(second), "playsIndex", &cx),
        Got::Value(json!(2))
    );
}

#[gpui::test]
fn what_a_script_sets_it_reads_back(cx: &mut TestAppContext) {
    let (mut cx, window, [first, second]) = open(cx);
    let [of_first, of_second] = [first, second].map(Subject::Block);
    for (subject, key, value) in [
        (&of_second, "playsVolume", json!(35.0)),
        (&of_second, "playsMuted", json!(true)),
        (&of_second, "playsMuted", json!(false)),
        (&of_second, "playsSpeed", json!(1.5)),
        (&of_second, "playsLabel", json!("Right")),
        (&Subject::Window(window), "playsLabel", json!("Films")),
        // Of the block in front, the first.
        (&Subject::App, "playsVolume", json!(45.0)),
    ] {
        set(subject, key, value.clone(), &mut cx);
        assert_eq!(get(subject, key, &cx), Got::Value(value), "{key}");
    }
    let volume = |of: &Subject| get(of, "playsVolume", &cx);
    assert_eq!(volume(&of_first), Got::Value(json!(45.0)));
    assert_eq!(volume(&of_second), Got::Value(json!(35.0)));
}

#[gpui::test]
fn a_value_that_cannot_be_set_says_why(cx: &mut TestAppContext) {
    let (cx, _, [first, _]) = open(cx);
    let block = Subject::Block(first);
    let why = |subject: &Subject, key: &str, value: Value| {
        TestAppContext::update(&cx, |cx| subject.set(key, value, cx))
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        why(&block, "playsVolume", json!(900)),
        "block.audio.set_volume: volume is at most 200"
    );
    assert_eq!(
        why(&block, "playsMuted", json!("loud")),
        "the value must be true or false"
    );
    assert_eq!(
        why(&block, "playsDuration", json!(1)),
        "Plays has no playsDuration for scripts"
    );
    let gone = Subject::Block("00000000".to_owned());
    assert_eq!(why(&gone, "playsVolume", json!(1)), "no block 00000000");
}

#[gpui::test]
fn a_verb_acts_on_what_it_names_or_on_the_block_in_front(cx: &mut TestAppContext) {
    let (mut cx, window, [first, second]) = open(cx);
    let [first, second] = [first, second].map(Subject::Block);
    let act = |subject: &Subject, verb: &str, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| subject.act(verb, cx)).unwrap();
        cx.run_until_parked();
    };
    let playing = |cx: &VisualTestContext| {
        [&first, &second].map(|block| get(block, "playsPlaying", cx) == Got::Value(json!(true)))
    };
    let window = Subject::Window(window);
    act(&window, "pause", &mut cx);
    assert_eq!(playing(&cx), [false, false]);
    act(&second, "play", &mut cx);
    assert_eq!(playing(&cx), [false, true]);
    act(&Subject::App, "playpause", &mut cx);
    assert_eq!(playing(&cx), [true, true]);
    act(&first, "close", &mut cx);
    let left = get(&Subject::App, "playsBlocks", &cx);
    assert!(
        matches!(&left, Got::Blocks(ids) if ids.len() == 1),
        "{left:?}"
    );
    let refused = TestAppContext::update(&cx, |cx| second.act("dance", cx)).unwrap_err();
    assert_eq!(refused.to_string(), "Plays has no dance for scripts");
}

#[gpui::test]
fn nothing_is_read_set_or_run_while_settings_do_not_allow_it(cx: &mut TestAppContext) {
    let (mut cx, window, [first, _]) = open(cx);
    allow_control(&mut cx, false);
    let off = Error::control_off();
    for subject in [Subject::App, Subject::Window(window), Subject::Block(first)] {
        TestAppContext::update(&cx, |cx| {
            let read = subject.get("playsBlocks", cx).unwrap_err();
            let set = subject.set("playsVolume", json!(1), cx).unwrap_err();
            let ran = subject.act("pause", cx).unwrap_err();
            assert_eq!([&read, &set, &ran], [&off; 3], "{subject:?}");
        });
    }
}

#[gpui::test]
fn without_a_file_there_is_no_block_in_front(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    allow_control(&mut cx, true);
    assert_eq!(
        get(&Subject::App, "playsBlocks", &cx),
        Got::Blocks(Vec::new())
    );
    assert_eq!(
        get(&Subject::App, "playsCurrentBlock", &cx),
        Got::Block(None)
    );
    let refused = TestAppContext::update(&cx, |cx| Subject::App.get("playsVolume", cx));
    assert!(refused.unwrap_err().is_not_found());
}

/// Each property reads a field that its command has, and a command that there
/// is sets it, with an argument of that name.
#[gpui::test]
fn each_property_and_verb_has_its_command(cx: &mut TestAppContext) {
    let (cx, window, [first, _]) = open(cx);
    for (subject, properties) in [
        (Subject::Window(window), WINDOW),
        (Subject::Block(first), BLOCK),
    ] {
        let (query, kind) = match subject {
            Subject::Window(_) => ("window.inspect", "window"),
            _ => ("block.inspect", "block"),
        };
        let fields = TestAppContext::update(&cx, |cx| subject.run(query, Value::Null, cx)).unwrap();
        for property in properties {
            let field = match property.reads {
                Reads::Field(field) => field,
                Reads::File => "file",
                Reads::Id | Reads::Place | Reads::CurrentBlock | Reads::Blocks => "id",
            };
            assert!(fields.get(field).is_some(), "{query} has no {field}");
            match property.sets {
                Some(Sets::Argument(command, name)) => {
                    let spec = api::find(command).expect(command);
                    assert!(spec.args.iter().any(|arg| arg.name == name), "{command}");
                }
                Some(Sets::Switch { on, off }) => {
                    assert!(api::find(on).is_some() && api::find(off).is_some(), "{on}");
                }
                None => {}
            }
        }
        for (verb, end) in VERBS {
            assert!(
                api::find(&format!("{kind}.{end}")).is_some(),
                "{kind}: {verb}"
            );
        }
    }
}

/// The dictionary has each property under its key, and says of each if a
/// script can set it. It has no others.
#[test]
fn the_dictionary_has_the_same_properties_and_verbs() {
    let settable = |of: &[Property]| -> Vec<(&str, bool)> {
        let keys = of
            .iter()
            .map(|property| (property.key, property.sets.is_some()));
        keys.collect()
    };
    let classes = [
        ("application", app_keys()),
        ("window", settable(WINDOW)),
        ("block", settable(BLOCK)),
    ];
    for (name, mut expected) in classes {
        let start = format!("<class name=\"{name}\"");
        let (_, class) = DICTIONARY.split_once(&start).expect(name);
        let (class, _) = class.split_once("</class>").unwrap();
        let mut listed = Vec::new();
        let mut settable = false;
        for tag in class.split('<') {
            if tag.starts_with("property") || tag.starts_with("element") {
                settable = attribute(tag, "access") != Some("r");
            }
            // The other keys are those of Cocoa, such as `isActive`.
            if let Some(key) = attribute(tag, "key")
                && (key.starts_with("plays") || key == "uniqueID")
            {
                listed.push((key, settable));
            }
        }
        listed.sort_unstable();
        expected.sort_unstable();
        assert_eq!(listed, expected, "{name}");
        if name != "application" {
            for (verb, _) in VERBS {
                let responds =
                    format!("<responds-to command=\"{verb}\"><cocoa method=\"playsRun:\"/>");
                assert!(class.contains(&responds), "{name}: {verb}");
            }
        }
    }
    let ran = DICTIONARY.matches("<cocoa class=\"PlaysScriptCommand\"/>");
    assert_eq!(ran.count(), VERBS.len() + 1, "each verb, and run command");
}
