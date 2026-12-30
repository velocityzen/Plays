use std::path::Path;

use super::*;

/// The names of the flags in `text`.
fn found(text: &str) -> Vec<String> {
    flags(text).into_iter().map(|(_, name)| name).collect()
}

/// `fields` of a thread's state, in a file that starts the thread and has
/// a lock.
fn beside(fields: &str) -> String {
    format!(
        "struct Shared {{\n    state: Mutex<State>,\n{fields}\n}}\n\
         fn start() {{ thread::Builder::new().spawn(run); }}\n"
    )
}

#[test]
fn a_flag_beside_a_lock_is_counted_where_a_thread_is_started() {
    let kept = "ended: AtomicBool,\n    pub gone: Arc<std::sync::atomic::AtomicBool>,\n    till: AtomicUsize,";
    assert_eq!(
        flags(&beside(kept)),
        [(3, "ended".into()), (4, "gone".into()), (5, "till".into())]
    );
    for thread in [
        "thread::spawn(run)",
        "std::thread::Builder::new()",
        "threads::start(name, work, ended)",
        "state.runs = Runs::default()",
    ] {
        for lock in [
            "Mutex<State>",
            "parking_lot::RwLock<State>",
            "Watched<State>",
        ] {
            let text =
                format!("struct A {{ state: {lock}, ended: AtomicBool }} fn a() {{ {thread}; }}");
            assert_eq!(found(&text), ["ended"], "{text}");
        }
    }
}

#[test]
fn one_with_no_lock_or_no_thread_beside_it_isnt() {
    let flag = "struct A { ended: AtomicBool }";
    let lock = "struct B { state: Mutex<State> }";
    let thread = "fn a() { thread::spawn(run); }";
    assert_eq!(found(&format!("{flag} {lock}")), [""; 0]);
    assert_eq!(found(&format!("{flag} {thread}")), [""; 0]);
    assert_eq!(found(&format!("{lock} {thread}")), [""; 0]);
    assert_eq!(found(&format!("{flag} {lock} {thread}")), ["ended"]);
    // Nor do names that only have those in them.
    let others = "struct MutexLike; fn thread::spawner() {} struct RunsOut;";
    assert_eq!(found(&format!("{flag} {others}")), [""; 0]);
}

#[test]
fn a_flag_to_stop_and_a_number_only_added_to_arent() {
    assert_eq!(
        found(&beside("stop: AtomicBool, stopping: Arc<AtomicBool>,")),
        [""; 0]
    );
    let told = "stop_reading: AtomicBool, STOPPING: AtomicBool,";
    assert_eq!(found(&beside(told)), [""; 0]);
    let did = "stopped: AtomicBool, stops: AtomicUsize, unstopped: AtomicBool,";
    assert_eq!(found(&beside(did)), ["stopped", "stops", "unstopped"]);
    let next = beside("next: AtomicU64,");
    let adds = "fn id(&self) -> u64 { self.next\n    .fetch_add(1, Relaxed) }";
    assert_eq!(found(&format!("{next}{adds}")), [""; 0]);
    let sets = "fn again(&self) { self.next.store(0, Relaxed) }";
    assert_eq!(found(&format!("{next}{adds}{sets}")), ["next"]);
    let takes = "fn less(&self) { self.next.fetch_sub(1, Relaxed); }";
    assert_eq!(found(&format!("{next}{adds}{takes}")), ["next"]);
    // Another's of a longer name isn't its own.
    let others = "fn again(&self) { self.next_after.store(0, Relaxed) }";
    assert_eq!(found(&format!("{next}{adds}{others}")), [""; 0]);
    // Never written here: written elsewhere.
    assert_eq!(found(&next), ["next"]);
}

#[test]
fn one_is_counted_where_its_kept_not_where_its_handed_on_or_made() {
    let text = beside("ended: Arc<AtomicBool>,");
    let made = "fn new() -> Self { let ended = Arc::new(AtomicBool::new(false)); \
                Self { ended: AtomicBool::new(false), ended } } \
                fn run(ended: Arc<AtomicBool>, other: &AtomicBool) {} \
                use std::sync::atomic::{AtomicBool, Ordering};";
    assert_eq!(found(&format!("{text}{made}")), ["ended"]);
    // One a thread is handed, kept nowhere else.
    let local = "fn go() { let mut done = Arc::new(sync::atomic::AtomicBool::new(false)); \
                 let shared = Shared { gone: AtomicBool::new(false) }; }";
    assert_eq!(found(&format!("{}{local}", beside(""))), ["done"]);
    let typed = "fn go() { let done: Arc<AtomicBool> = Arc::new(AtomicBool::new(false)); }";
    assert_eq!(found(&format!("{}{typed}", beside(""))), ["done"]);
    let unnamed = "struct Over(Arc<AtomicBool>);\n struct Seats(AtomicUsize); \
                   fn take(AtomicBool) {} fn wait(&AtomicBool) {}";
    assert_eq!(
        found(&format!("{}{unnamed}", beside(""))),
        ["Over", "Seats"]
    );
    let global = "static CAUGHT: AtomicBool = AtomicBool::new(false);";
    assert_eq!(found(&format!("{}{global}", beside(""))), ["CAUGHT"]);
}

#[test]
fn one_only_tests_have_or_in_a_comment_or_a_string_isnt() {
    let fields = "    #[cfg(test)]\n    waits: AtomicUsize,\n    #[cfg(test)]\n    pub seen: AtomicBool,\n    \
                  // ended: AtomicBool,\n    /* gone: AtomicBool, */ name: &'static str,";
    let says = "fn a() { let says = \"over: AtomicBool\"; }";
    assert_eq!(found(&format!("{}{says}", beside(fields))), [""; 0]);
}

#[test]
fn plays_code_is_read_not_its_tests() {
    for path in ["src/cast/link.rs", "crates/media/src/output.rs"] {
        assert!(is_read(path), "{path}");
    }
    for path in [
        "src/cast/tests/link.rs",
        "crates/dlna/src/fake.rs",
        "crates/test-hooks/src/lib.rs",
        "crates/media/src/decoder/bench/pool.rs",
        "crates/test-flags/allowed",
    ] {
        assert!(!is_read(path), "{path}");
    }
}

#[test]
fn a_library_is_a_crates_code_not_a_programs() {
    for path in ["crates/media/src/output.rs", "crates/ui/src/a/b.rs"] {
        assert!(is_in_library(path), "{path}");
    }
    for path in [
        "src/cast/link.rs",
        "crates/playcast/src/plays.rs",
        "crates/dlna/examples/dlna.rs",
        "crates/dlna/build.rs",
        "crates/dlna/src/fake.rs",
        "crates/dlna/src/tests/browser.rs",
        "crates/test-hooks/src/lib.rs",
    ] {
        assert!(!is_in_library(path), "{path}");
    }
}

#[test]
fn what_only_tests_have_is_left_out_and_the_rest_stays_where_it_is() {
    let kept = "fn a() {}\n";
    for only in [
        "#[cfg(test)]\nuse std::sync::{Arc, Mutex};\n",
        "#[cfg(test)]\n#[path = \"tests/a.rs\"]\nmod tests;\n",
        "#[cfg(test)] #[derive(Default)] pub struct A<T: Fn() -> u8, U>(T, U);\n",
        "#[cfg(all(test, target_os = \"macos\"))]\nfn b<T>(a: [u8; 2]) -> A<T, T> { if a < b { c } }\n",
        "#[cfg(any(test, feature = \"testing\", feature = \"fake\",))]\nimpl A { /* é } */ }\n",
    ] {
        let code = shipped(&format!("{kept}{only}{kept}"));
        assert_eq!(
            code.trim_end().matches(kept.trim_end()).count(),
            2,
            "{only}"
        );
        assert_eq!(code.split_whitespace().count(), 6, "{only}: {code}");
        assert_eq!(code.len(), kept.len() * 2 + only.len(), "{only}");
        assert_eq!(code.matches('\n').count(), 2 + only.matches('\n').count());
    }
    // The last of a list ends with the bracket it's in.
    assert_eq!(
        shipped("f(a, #[cfg(test)] b)")
            .split_whitespace()
            .collect::<String>(),
        "f(a,)"
    );
    for ships in [
        "#[cfg(not(test))] fn b() {}",
        "#[cfg(any(test, feature = \"receiver\"))] fn b() {}",
        "#[cfg(any(test, debug_assertions))] fn b() {}",
        "#[cfg(all(unix, not(any(test, feature = \"testing\"))))] fn b() {}",
        "#[cfg(latest)] fn b() {}",
    ] {
        assert!(shipped(ships).contains("fn b() {}"), "{ships}");
    }
}

#[test]
fn no_file_has_more_flags_beside_a_lock_than_listed_nor_fewer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let allowed = LIST.allowed(include_str!("../../allowed")).unwrap();
    let problems = LIST.problems(&scan(&root).unwrap(), &allowed);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
