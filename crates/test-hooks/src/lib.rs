//! What the workspace's hooks share: where code tells a test that
//! something may have changed, counts a test reads, and no hooks at all.
//! Each does nothing but in tests, which turn on the `testing` feature:
//! then a test waits for what other threads do (`testing`). A file's own
//! hooks are in its `hooks` trait, and a test's in `tests/<file>_hooks.rs`
//! beside it.

#[cfg(any(test, feature = "testing"))]
pub mod testing;

/// Tell a test waiting for something to change that it may have: nothing,
/// but in tests.
pub fn changed() {
    #[cfg(any(test, feature = "testing"))]
    testing::changed();
}

/// A count a test reads, such as of a thread waiting: none, but in
/// tests.
#[cfg(not(any(test, feature = "testing")))]
pub type Count = Unhooked;
#[cfg(any(test, feature = "testing"))]
pub use testing::Count;

/// No hooks: each does nothing.
#[derive(Clone, Copy, Default)]
pub struct Unhooked;

impl Counting for Unhooked {}

/// What a count a test reads is told.
pub trait Counting {
    /// It's one more.
    fn up(&self) {}

    /// It's one less.
    fn down(&self) {}
}
