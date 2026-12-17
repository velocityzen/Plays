//! What the app's hooks share: where code tells a test that something may
//! have changed, counts a test reads, and no hooks at all.
//! Each does nothing but in a test. A file's own hooks are in its
//! `hooks` trait, and a test's in `tests/<file>_hooks.rs` beside it.

/// Tell a test waiting for something to change that it may have: nothing,
/// but in a test.
pub(crate) fn changed() {
    #[cfg(test)]
    crate::testing::changed();
}

/// A count a test reads, such as of a thread waiting: none, but in a
/// test.
#[cfg(not(test))]
pub(crate) type Count = Unhooked;
#[cfg(test)]
pub(crate) use crate::testing::Count;

/// No hooks: each does nothing.
#[derive(Clone, Copy, Default)]
pub(crate) struct Unhooked;

impl Counting for Unhooked {}

/// What a count a test reads is told.
pub(crate) trait Counting {
    /// It's one more.
    fn up(&self) {}

    /// It's one less.
    fn down(&self) {}
}
