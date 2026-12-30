use super::*;

/// The names of what holds the locks in `text`.
fn found(text: &str) -> Vec<String> {
    locks(text).into_iter().map(|(_, name)| name).collect()
}

#[test]
fn each_kind_of_lock_is_counted_by_its_line() {
    let text = "struct Shared {\n    state: Mutex<State>,\n    /// Rung.\n    \
                pub(crate) changed: Condvar,\n    names: std::sync::RwLock<Names>,\n    \
                pub done: network::sync::Watched<bool>,\n}\n";
    assert_eq!(
        locks(text),
        [
            (2, "state".into()),
            (4, "changed".into()),
            (5, "names".into()),
            (6, "done".into())
        ]
    );
}

#[test]
fn one_is_counted_whatever_holds_it() {
    for (text, name) in [
        (
            "struct A { state: Arc<parking_lot::Mutex<State>> }",
            "state",
        ),
        (
            "struct A { state: Option<Arc<Mutex<State>>>, of: u32 }",
            "state",
        ),
        (
            "struct A { by_id: HashMap<(u32, Id), Mutex<State>> }",
            "by_id",
        ),
        ("struct A { pair: (u32, Mutex<State>, Condvar) }", "pair"),
        ("struct A { each: [Mutex<State>; 2] }", "each"),
        ("struct Events<T>(Arc<Mutex<Option<T>>>);", "Events"),
        ("pub(super) struct Stopped(u32, Mutex<State>);", "Stopped"),
        ("enum Seat { Empty, Taken(Arc<Mutex<State>>) }", "Taken"),
        ("pub enum Seat<T: Copy> { Taken { by: Mutex<T> } }", "by"),
        ("type Backlog = Arc<Mutex<VecDeque<u8>>>;", "Backlog"),
        ("type Kept<T> = Mutex<T>;", "Kept"),
        (
            "static KEPT: Mutex<State> = Mutex::new(State::new());",
            "KEPT",
        ),
        (
            "static KEPT: OnceLock<Mutex<State>> = OnceLock::new();",
            "KEPT",
        ),
        (
            "fn a() { let asked = Arc::new(Mutex::new(asked)); }",
            "asked",
        ),
        ("fn a() { let mut asked = Watched::default(); }", "asked"),
        (
            "fn a() { let asked = Arc::<Mutex<State>>::default(); }",
            "asked",
        ),
        (
            "fn a() { let asked: Arc<Mutex<State>> = Arc::default(); }",
            "asked",
        ),
        (
            "fn a() { let asked: Mutex<State> = Mutex::new(state); }",
            "asked",
        ),
    ] {
        assert_eq!(found(text), [name], "{text}");
    }
}

#[test]
fn one_in_a_field_and_made_for_it_counts_once() {
    let shared = "struct Shared { state: Arc<Mutex<State>> }";
    for makes in [
        "fn new() -> Shared { Shared { state: Arc::new(Mutex::new(State::new())) } }",
        "fn new() -> Shared { let state = Arc::new(Mutex::default()); Shared { state } }",
        "fn new() -> Shared { let state = Arc::<Mutex<State>>::default(); Shared { state } }",
        "fn new() -> Shared { Shared { state: Arc::<Mutex<State>>::default() } }",
    ] {
        assert_eq!(found(&format!("{shared} {makes}")), ["state"], "{makes}");
    }
    // Another that no field is for.
    let other = "fn go() { let asked = Mutex::new(0); }";
    assert_eq!(found(&format!("{shared} {other}")), ["state", "asked"]);
}

#[test]
fn what_only_names_a_lock_isnt_one() {
    for text in [
        "use std::sync::{Arc, Condvar, Mutex, RwLock};",
        "pub use network::sync::Watched;",
        "fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> { mutex.lock() }",
        "fn new(on_screen: Arc<Mutex<OnScreen>>, changed: Condvar) {}",
        "fn named() -> &'static Mutex<State> { &NAMED }",
        "fn made() -> Mutex<State> { Mutex::new(State::new()) }",
        "fn made() -> Arc<Mutex<State>> { Arc::default() }",
        "struct Reads<'a> { changed: &'a Condvar, state: &'a Mutex<State> }",
        "struct Locked<'a> { guard: MutexGuard<'a, State>, of: MutexLike<u32> }",
        "impl<T> Watched<T> { fn a() {} }",
        "pub struct Watched<T> { value: T }",
        "enum Seat { Empty } fn a() { Some(Mutex::new(0)); }",
        "// state: Mutex<State>\n/* changed: Condvar, */",
        "fn a() { let says = \"state: Mutex<State>\"; }",
    ] {
        assert_eq!(found(text), [""; 0], "{text}");
    }
}

#[test]
fn one_only_tests_have_isnt_counted() {
    let text = "struct Shared {\n    #[cfg(test)]\n    waits: Mutex<HashMap<u32, State>>,\n    \
                state: Mutex<State>,\n    #[cfg(any(test, feature = \"testing\"))]\n    \
                pub(crate) seen: Watched<usize>\n}\n#[cfg(test)]\n\
                pub(crate) static BREAKS: Mutex<Vec<u8>> = Mutex::new(Vec::new());\n\
                #[cfg(test)]\nmod told { static TOLD: Mutex<u32> = Mutex::new(0); }\n\
                struct After(Condvar);\n";
    assert_eq!(locks(text), [(4, "state".into()), (12, "After".into())]);
    // What ships too, on some systems or with some feature.
    for when in ["any(target_os = \"macos\", test)", "not(test)", "unix"] {
        let text = format!("struct A {{ #[cfg({when})] state: Mutex<State> }}");
        assert_eq!(found(&text), ["state"], "{when}");
    }
}

#[test]
fn a_file_that_gains_a_lock_fails_naming_it_and_one_that_loses_one_asks_for_less() {
    let listed = |count| BTreeMap::from([("crates/a/src/a.rs".to_owned(), count)]);
    let found = BTreeMap::from([(
        "crates/a/src/a.rs".to_owned(),
        locks("struct A {\n    state: Mutex<u32>,\n    changed: Condvar,\n}"),
    )]);
    assert_eq!(LIST.problems(&found, &listed(2)), [""; 0]);
    assert_eq!(
        LIST.problems(&found, &listed(1)),
        [
            "crates/a/src/a.rs: 2 locks, where crates/test-flags/locks allows 1: a crate gives \
          methods, and its caller holds the state\n  crates/a/src/a.rs:2: state\n  \
          crates/a/src/a.rs:3: changed"
        ]
    );
    assert_eq!(
        LIST.problems(&found, &listed(3)),
        ["crates/a/src/a.rs: 2 locks, where crates/test-flags/locks allows 3: write 2"]
    );
}

#[test]
fn no_library_file_has_more_locks_than_listed_nor_fewer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let allowed = LIST.allowed(include_str!("../../locks")).unwrap();
    let problems = LIST.problems(&scan(&root).unwrap(), &allowed);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
