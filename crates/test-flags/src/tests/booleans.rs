use std::path::Path;

use super::*;

/// The names of the booleans side by side under a lock in `text`.
fn found(text: &str) -> Vec<String> {
    booleans(text).into_iter().map(|(_, name)| name).collect()
}

/// A struct with `fields`, which a lock guards.
fn guarded(fields: &str) -> String {
    format!(
        "struct Shared {{\n    state: Mutex<State>,\n}}\n\nstruct State {{\n    of: u32,\n{fields}\n}}\n"
    )
}

#[test]
fn two_side_by_side_under_a_lock_are_counted() {
    let two = "    running: bool,\n    /// It did.\n    pub ended: Option<bool>,";
    assert_eq!(
        booleans(&guarded(two)),
        [(7, "running".into()), (9, "ended".into())]
    );
    for lock in [
        "Mutex<State>",
        "Arc<parking_lot::RwLock<Option<State>>>",
        "Watched<(u32, State)>",
        "Mutex<HashMap<u32, Box<State>>>",
        "Mutex<(Box<dyn Fn() -> bool>, State)>",
    ] {
        let text = format!(
            "struct State<T: Copy> {{ running: bool, ended: bool }} struct Shared {{ state: {lock} }}"
        );
        assert_eq!(found(&text), ["running", "ended"], "{text}");
    }
    let each = "struct A { a: bool, b: bool } struct B { c: bool, d: bool } \
                struct Shared { a: Mutex<A>, b: Mutex<B> }";
    assert_eq!(found(each), ["a", "b", "c", "d"]);
}

#[test]
fn one_alone_or_one_only_tests_have_isnt() {
    assert_eq!(found(&guarded("    running: bool,")), [""; 0]);
    let tests = "    running: bool,\n    #[cfg(test)]\n    held: bool,";
    assert_eq!(found(&guarded(tests)), [""; 0]);
    let says = "    running: bool,\n    // ended: bool,\n    ended: Option<Ended>,";
    assert_eq!(found(&guarded(says)), [""; 0]);
}

#[test]
fn what_no_lock_guards_isnt() {
    let state = "struct State { running: bool, ended: bool }";
    assert_eq!(found(state), [""; 0]);
    for beside in [
        "struct Shared { state: State, of: Mutex<u32> }",
        // Another of a longer name.
        "struct Shared { state: Mutex<StateOf> }",
        // One and the same to all that have it: which one, the lock guards.
        "struct Shared { state: Mutex<Option<Arc<State>>> }",
        "fn change(state: &mut MutexGuard<'_, State>) {}",
        "// state: Mutex<State>",
    ] {
        assert_eq!(found(&format!("{state} {beside}")), [""; 0], "{beside}");
    }
    let both = "struct Shared { state: Mutex<(Arc<u32>, State)> }";
    assert_eq!(found(&format!("{state} {both}")), ["running", "ended"]);
}

#[test]
fn what_isnt_a_field_or_a_boolean_isnt() {
    let others = "    asks: Box<dyn Fn(bool) -> bool>,\n    by: HashMap<bool, bool>,\n    \
                  bools: Vec<bool>,\n    boolean: Boolean,\n    of: fn(ended: bool, gone: bool),";
    assert_eq!(found(&guarded(others)), [""; 0]);
    let unnamed = "struct State(bool, bool); struct None; struct Shared { state: Mutex<State> }";
    assert_eq!(found(unnamed), [""; 0]);
    let cut_short =
        "struct Shared { state: Mutex<State> } struct State { running: bool, ended: bool";
    assert_eq!(found(cut_short), [""; 0]);
}

#[test]
fn no_file_has_more_booleans_side_by_side_under_a_lock_than_listed_nor_fewer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let allowed = LIST.allowed(include_str!("../../booleans")).unwrap();
    let problems = LIST.problems(&scan(&root).unwrap(), &allowed);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
