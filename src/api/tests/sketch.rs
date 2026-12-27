//! What commands hand back, as their reference sketches it: read, and
//! checked against what each command hands back.

use gpui::{Task, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::hooks::{check, fits, of};
use super::*;
use crate::api::{self, Invocation, Scope, Spec};
use crate::testing::{self, fixture};

#[test]
fn a_sketch_is_read_to_its_end_and_no_further() {
    assert_eq!(
        sketch("{a, b: [{c}] or null}: what it is."),
        Some(Shape::Object {
            like: None,
            fields: vec![
                ("a".to_owned(), Shape::Value),
                (
                    "b".to_owned(),
                    Shape::Or(vec![
                        Shape::List(Box::new(Shape::Object {
                            like: None,
                            fields: vec![("c".to_owned(), Shape::Value)]
                        })),
                        Shape::Null
                    ])
                ),
            ]
        })
    );
    assert_eq!(
        sketch("[as block.ls]."),
        Some(Shape::List(Box::new(Shape::As("block.ls".to_owned()))))
    );
    assert_eq!(
        sketch("{a?, b?: […]}"),
        Some(Shape::Object {
            like: None,
            fields: vec![
                ("a".to_owned(), Shape::Optional(Box::new(Shape::Value))),
                ("b".to_owned(), Shape::Optional(Box::new(Shape::Same))),
            ]
        }),
        "a field that may not be there"
    );
    for text in [
        "The path.",
        "{a",
        "{a,}",
        "[",
        "{a: }",
        "{as}",
        "[…",
        "{?}",
        "{a??}",
        "[a?]",
    ] {
        assert_eq!(sketch(text), None, "{text}");
    }
}

/// Whether `value` is as `text` sketches it.
fn fit(text: &str, value: Value) -> Result<(), String> {
    fits(&sketch(text).unwrap(), &value, "it")
}

#[test]
fn a_result_fits_its_sketch_field_for_field() {
    let sketched = "{a, b: [{c}] or null, d?: {e}, f?: […], g: {h} or {i}}";
    assert_eq!(
        fit(
            sketched,
            json!({"a": 1, "b": [{"c": 2}, {"c": null}], "d": {"e": 3}, "f": {"e": 4}, "g": {"h": 5}}),
        ),
        Ok(())
    );
    assert_eq!(
        fit(sketched, json!({"a": [1], "b": null, "g": {"i": 6}})),
        Ok(()),
        "null for b, and neither d nor f"
    );
    assert_eq!(
        fit("[{a, b?}]", json!([{"a": 1}, {"a": 2, "b": 3}])),
        Ok(())
    );
    assert_eq!(fit("[{a}]", json!([])), Ok(()), "no items");
    // A block, as block.ls lists one and more: its fields with them.
    let listed = json!({
        "id": "b1", "label": null, "title": "One", "file": null, "url": null, "playing": false,
        "opened": true, "error": null, "number": 1, "read": 1, "front": true, "floating": null,
    });
    let mut more = listed.as_object().unwrap().clone();
    more.insert("window".to_owned(), json!("w1"));
    assert_eq!(fit("{as block.ls, window}", Value::Object(more)), Ok(()));
    assert_eq!(fit("[as block.ls]", json!([listed])), Ok(()));
}

#[test]
fn a_result_with_a_key_its_sketch_lacks_or_without_one_it_names_does_not_fit() {
    assert_eq!(
        fit("{a, b}", json!({"a": 1, "b": 2, "c": 3})),
        Err(r#"it has ["c"], which it doesn't sketch, and has no []"#.to_owned())
    );
    assert_eq!(
        fit("{a, b}", json!({"a": 1})),
        Err(r#"it has [], which it doesn't sketch, and has no ["b"]"#.to_owned())
    );
    assert_eq!(
        fit("{a, b: [{c}]}", json!({"a": 1, "b": [{"c": 2}, {"d": 3}]})),
        Err(r#"it.b[1] has ["d"], which it doesn't sketch, and has no ["c"]"#.to_owned()),
        "in an item of a list"
    );
    assert_eq!(
        fit("{a?: {b}}", json!({"a": {}})),
        Err(r#"it.a has [], which it doesn't sketch, and has no ["b"]"#.to_owned()),
        "a field that may not be there, as sketched where it is"
    );
    assert!(
        fit(
            "{a, f: [{c}], g: […]}",
            json!({"a": 1, "f": [], "g": [{"d": 1}]})
        )
        .is_err()
    );
    assert!(fit("{a: {b} or null}", json!({"a": 1})).is_err());
    assert!(fit("{a: null}", json!({"a": 1})).is_err());
    assert!(fit("[{a}]", json!({"a": 1})).is_err(), "not a list");
    assert!(fit("{a}", json!([{"a": 1}])).is_err(), "not an object");
    let listed = json!({"id": "b1", "window": "w1"});
    assert!(
        fit("{as block.ls, window}", listed).is_err(),
        "without the fields of block.ls"
    );
}

/// Hands back what its reference doesn't sketch.
const UNSKETCHED: Spec = Spec::app_with(
    "test.unsketched",
    "Unsketched",
    "Hand back what its reference doesn't sketch.",
    &[],
    |_, _| Ok(json!({"a": 1, "c": 3})),
)
.returns("{a, b}: what it is.");

#[gpui::test]
#[should_panic(expected = "test.unsketched hands back what the command reference doesn't say")]
fn a_command_that_hands_back_what_its_reference_doesnt_sketch_fails_as_it_runs(
    cx: &mut TestAppContext,
) {
    let invocation = Invocation::new("test.unsketched");
    TestAppContext::update(cx, |cx| api::run_spec(&UNSKETCHED, invocation, cx)).ok();
}

#[gpui::test]
#[should_panic(expected = "test.unsketched hands back what the command reference doesn't say")]
fn an_answer_later_that_its_reference_doesnt_sketch_fails_as_it_comes(cx: &mut TestAppContext) {
    let later = Task::ready(Ok(json!({"a": 1, "c": 3})));
    let later = TestAppContext::update(cx, |cx| {
        <api::hooks::Hooked as api::Hooks>::answered_later(Some(&UNSKETCHED), later, cx)
    });
    cx.executor().block_test(later).ok();
}

/// Without a test's hooks, every command runs, none is noted, and no
/// answer is checked against its reference, now or later.
#[gpui::test]
fn without_a_tests_hooks_commands_run_unnoted_and_unchecked(cx: &mut TestAppContext) {
    use crate::api::Hooks;
    use crate::hooks::Unhooked;
    assert_eq!(size_of::<Unhooked>(), 0);
    let invocation = Invocation::new("test.unsketched");
    let unsketched = Ok(json!({"a": 1, "c": 3}));
    TestAppContext::update(cx, |cx| {
        api::hooks::intercept(cx);
        assert!(<Unhooked as Hooks>::running(&invocation, cx));
        assert!(api::hooks::recorded(cx).is_empty(), "noted");
        <Unhooked as Hooks>::ran(&UNSKETCHED, &unsketched, cx);
    });
    assert!(<Unhooked as Hooks>::checks(&invocation).is_none());
    let later = Task::ready(unsketched);
    let later = TestAppContext::update(cx, |cx| {
        <Unhooked as Hooks>::answered_later(Some(&UNSKETCHED), later, cx)
    });
    assert_eq!(
        cx.executor().block_test(later).unwrap(),
        json!({"a": 1, "c": 3})
    );
}

/// How many queries ran, each on `name`'s block where it acts on one, and
/// checked as it ran. Where there's no block, those on one don't run.
fn run_each(name: &str, cx: &mut VisualTestContext) -> usize {
    let mut ran = 0;
    for spec in api::all().filter(|spec| spec.query && of(spec).is_some()) {
        let invocation = Invocation::new(spec.id);
        let invocation = match spec.scope {
            Scope::Block => invocation.on_block(name),
            _ => invocation,
        };
        let ran_now = TestAppContext::update(cx, |cx| api::run(invocation, cx));
        cx.run_until_parked();
        let Ok(value) = ran_now else {
            continue;
        };
        // As it ran, and again here, so a check left out of running fails.
        check(spec, &value);
        ran += 1;
    }
    ran
}

#[gpui::test]
fn each_query_hands_back_what_its_reference_sketches(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let none = run_each("1", &mut cx);
    let paths = vec![fixture("clip-chapters.mkv"), fixture("clip-subs.mkv")];
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        TestAppContext::update(cx, |cx| {
            let players = window.read(cx).unwrap().all_blocks();
            players.len() == 2
                && players.iter().all(|player| {
                    let player = player.read(cx).player();
                    player.is_known() && player.subtitles_settled()
                })
        })
    });
    let queries = api::all()
        .filter(|spec| spec.query && of(spec).is_some())
        .count();
    assert_eq!(run_each("1", &mut cx), queries);
    assert_eq!(run_each("2", &mut cx), queries);
    assert!(none < queries, "with no block, those on one don't run");
}

/// A test's hooks check the answer later of the command run, and of none
/// where there's none by its name.
#[test]
fn a_tests_hooks_check_the_answer_later_of_the_command_run() {
    use crate::api::Hooks;
    use crate::api::hooks::Hooked;

    let spec = api::all().next().unwrap();
    let checks = Hooked::checks(&Invocation::new(spec.id));
    assert_eq!(checks.map(|checks| checks.id), Some(spec.id));
    assert!(Hooked::checks(&Invocation::new("no.such.command")).is_none());
}
