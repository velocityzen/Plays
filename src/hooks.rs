//! The hooks that the files of the app share. They come from the crate
//! `test_hooks`.
//!
//! A hook is a place in the code that tells a test about an event, or counts
//! something for it. Hooks do nothing outside of tests. The hooks of one file
//! are in its `hooks` trait. The versions for tests are in
//! `tests/<file>_hooks.rs`.

pub(crate) use test_hooks::{Count, Counting, Unhooked, changed};
