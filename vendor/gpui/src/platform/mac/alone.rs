//! Plays: a test run in a process of its own. AppKit and the text input
//! source API can't be called from two threads at once: AppKit crashes,
//! and the text input source API aborts the process. gpui's tests and the
//! fork's call them from test threads, so a test that calls them runs
//! alone, in a process of its own.

/// The environment variable a test is run with in a process of its own.
const ALONE: &str = "GPUI_TEST_ALONE";

/// Whether this is the process of its own that the test `name` runs in,
/// in `module`, its `module_path!()`. If not, the test is run in one,
/// alone, and must pass there.
pub(crate) fn alone(module: &str, name: &str) -> bool {
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let (_, module) = module.split_once("::").unwrap();
    let name = format!("{module}::{name}");
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name.as_str(), "--exact", "--test-threads=1"])
        .env(ALONE, "1")
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{name}, alone:\n{output}");
    assert!(output.contains("1 passed"), "{name} didn't run:\n{output}");
    false
}
