use super::*;

/// The names of the statics with changing state in `text`, whose structs are
/// the only ones there are.
fn found(text: &str) -> Vec<String> {
    (statics(text, &changing([text])).into_iter())
        .map(|(_, name)| name)
        .collect()
}

#[test]
fn each_static_that_can_change_is_counted_by_its_line() {
    let text = "static OWN: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());\n\n\
                pub(crate) static GAMMA: [AtomicU32; 2] = [ZERO, ZERO];\n\
                fn probed() {\n    static PROBED: OnceLock<Mutex<Probed>> = OnceLock::new();\n}\n";
    assert_eq!(
        statics(text, &BTreeSet::new()),
        [(1, "OWN".into()), (3, "GAMMA".into()), (5, "PROBED".into())]
    );
    for text in [
        "static A: std::sync::RwLock<u32> = RwLock::new(0);",
        "static A: LazyLock<Watched<u32>> = LazyLock::new(Watched::default);",
        "static mut A: u32 = 0;",
        "thread_local! { static A: Cell<u32> = const { Cell::new(0) }; }",
        "thread_local! {\n    /// Its own.\n    pub static A: RefCell<Vec<u32>> = RefCell::default();\n}",
    ] {
        assert_eq!(found(text), ["A"], "{text}");
    }
}

#[test]
fn one_that_holds_state_in_a_struct_is_counted() {
    let files = "static FILES: LazyLock<Files> = LazyLock::new(Files::new);";
    let direct = "struct Files { state: Mutex<State> }";
    assert_eq!(found(&format!("{files} {direct}")), ["FILES"]);
    let within = "struct Files { of: Option<Shared> } struct Shared { a: Inner } \
                  struct Inner { ended: AtomicBool }";
    assert_eq!(found(&format!("{files} {within}")), ["FILES"]);
    let constant = "struct Files { of: Vec<File> } struct File { name: String }";
    assert_eq!(found(&format!("{files} {constant}")), [""; 0]);
    let in_tests = "struct Files { #[cfg(test)] opened: Mutex<u32>, of: Vec<File> }";
    assert_eq!(found(&format!("{files} {in_tests}")), [""; 0]);
    // One of another file's.
    assert_eq!(
        statics(files, &changing([direct, files])),
        [(1, "FILES".into())]
    );
}

#[test]
fn a_constant_one_set_once_and_a_number_only_added_to_arent() {
    for text in [
        "static TABLES: LazyLock<Tables> = LazyLock::new(tables);",
        "static DONE: OnceLock<Result<(), Error>> = OnceLock::new();",
        "static ONCE: Once = Once::new();",
        "extern \"C\" { static kRealTime: CFStringRef; }",
        "fn a(name: &'static Mutex<u32>) -> &'static str { \"static A: Mutex<u32> = 0;\" }",
        "// static A: Mutex<u32> = Mutex::new(0);",
        "fn id() -> u64 { static NEXT: AtomicU64 = AtomicU64::new(0); NEXT.fetch_add(1, Relaxed) }",
    ] {
        assert_eq!(found(text), [""; 0], "{text}");
    }
    let set = "static NEXT: AtomicU64 = AtomicU64::new(0); \
               fn id() { NEXT.fetch_add(1, Relaxed); NEXT.store(0, Relaxed); }";
    assert_eq!(found(set), ["NEXT"]);
}

#[test]
fn one_only_tests_have_isnt_counted() {
    let text = "#[cfg(test)]\nthread_local! {\n    static LOOKED: Cell<usize> = Cell::new(0);\n}\n\
                #[cfg(any(test, feature = \"testing\"))]\n\
                pub static FOLLOWED: Mutex<Vec<u8>> = Mutex::new(Vec::new());\n\
                static KEPT: Mutex<u8> = Mutex::new(0);\n";
    assert_eq!(statics(text, &BTreeSet::new()), [(7, "KEPT".into())]);
}

#[test]
fn no_library_file_has_more_changing_statics_than_listed_nor_fewer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let allowed = LIST.allowed(include_str!("../../statics")).unwrap();
    let problems = LIST.problems(&scan(&root).unwrap(), &allowed);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
