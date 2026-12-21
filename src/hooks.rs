//! What the app's hooks share, from `test_hooks`: where code tells a test
//! that something may have changed, counts a test reads, and no hooks at
//! all. Each does nothing but in a test. A file's own hooks are in its
//! `hooks` trait, and a test's in `tests/<file>_hooks.rs` beside it.

pub(crate) use test_hooks::{Count, Counting, Unhooked, changed};
